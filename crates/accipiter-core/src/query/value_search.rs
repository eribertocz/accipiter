//! The search by value (DIS-9): a discover function that reads the list of values of each
//! searchable field as a request of its own, with its records and its receipt, all over the
//! model and the publication the search pinned (DIS-9.4a). The searched text is compared here
//! and is only in the sealed part of the record of the search (DIS-4.6).

use std::sync::Arc;

use accipiter_contracts::codes::ExecutionCode;
use accipiter_contracts::discover::{DiscoverRejection, ValueMatch, ValueSearchAnswer};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_contracts::{RequestId, Uuid};
use accipiter_ports::{
    ConcurrencySlot, Identity, LimitedUser, SearchedField, SearchedValue, UserCatalog,
    ValueSearchScope, ValueSearches,
};
use arrow::array::{Array, RecordBatch, StringArray};
use serde_json::{Map, Value};

use super::admission::Admission;
use super::catalog::{Answered, internal, rejected};
use super::discover::{DiscoverChecked, DiscoverReceived};
use super::discover_pin::DiscoverPin;
use super::idempotency::Hold;
use super::pinning::{Pin, pin_for_queries};
use super::question::{Question, ValueList};
use super::refusal::RefusedAt;
use super::{QueryPath, ResultItem, ResultStream, failures};

impl QueryPath {
    /// Answers `received` of `identity` with the values that contain a text, whose body is
    /// `body`. `check` reads the body, checks its text with [`ValueSearches::text`] and then
    /// reads the ticket, once the limits admitted the request and before anything is pinned
    /// (DIS-3.1c).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, recorded with its exact code: a limit, the
    /// refusal of `check`, the pin, `ACC_LIM_RATE` when the lists do not all fit
    /// (DIS-9.1a), or the error of a list that was not read (DIS-9.4a).
    pub async fn search_values(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
        check: impl FnOnce(
            &dyn ValueSearches,
        )
            -> Result<DiscoverChecked<Arc<dyn SearchedValue>>, DiscoverRejection>,
    ) -> Result<ValueSearchAnswer, Box<ErrorDocument>> {
        let request_id = received.request_id();
        let searches = &self.components.discover.value_searches;
        let check = || check(&**searches).map_err(|one| rejected(&one, request_id));
        self.discover_refused_at(received, identity, body, check, async |pin, text| {
            let search = self.value_search(received, identity, &pin, text).await?;
            search.answer().await.map_err(|mut refusal| {
                refusal.document.request_id = Uuid::from(request_id);
                RefusedAt::ByWork(refusal)
            })
        })
        .await
    }

    /// The search of `text` over `pin`, whose lists were taken from the limit of `identity`.
    async fn value_search<'a>(
        &'a self,
        received: &'a DiscoverReceived,
        identity: &'a Identity,
        pin: &DiscoverPin,
        text: Arc<dyn SearchedValue>,
    ) -> Result<ValueSearch<'a>, RefusedAt> {
        let request_id = received.request_id();
        let components = &self.components;
        let catalog = self.user_catalog(pin, identity, request_id).await;
        let catalog = catalog.map_err(RefusedAt::ByWork)?;
        let pin = pin_for_queries(components, pin, received.received.received_at, request_id)?;
        let scope = scope(&pin, &*catalog);
        let searched = components.discover.value_searches.fields(&scope).await;
        components
            .limits
            .admit_lists(&LimitedUser::of(identity), searched.cost)
            .map_err(|rejection| failures::limit(rejection, request_id))?;
        Ok(ValueSearch {
            path: self,
            received,
            identity,
            pin,
            catalog,
            text,
            fields: searched.fields,
        })
    }
}

/// What `catalog` is searched over, with what `pin` holds.
fn scope<'a>(pin: &'a Pin, catalog: &'a dyn UserCatalog) -> ValueSearchScope<'a> {
    ValueSearchScope {
        model: &pin.model,
        publication: &pin.publication,
        catalog,
    }
}

/// A search by value that the limits admitted.
struct ValueSearch<'a> {
    path: &'a QueryPath,
    received: &'a DiscoverReceived,
    identity: &'a Identity,
    pin: Pin,
    catalog: Arc<dyn UserCatalog>,
    text: Arc<dyn SearchedValue>,
    fields: Vec<SearchedField>,
}

/// The list of values of a field, as its request gave it.
enum List {
    /// Its rows, with a receipt that is kept.
    Complete(RequestId, Vec<RecordBatch>),
    /// It has more rows than its plan or its lane allows.
    TooManyRows,
}

/// What a list has.
struct Found {
    /// How many values, without the null.
    values: usize,
    /// The first ones that match.
    matching: Vec<String>,
}

impl ValueSearch<'_> {
    /// Reads every list, one after another, whatever is found, so that neither the cost nor the
    /// records depend on the text (DIS-9.4a).
    async fn answer(self) -> Answered<ValueSearchAnswer> {
        let settings = &self.path.components.discover.settings;
        let maximum = usize::try_from(settings.value_search_max_matches).unwrap_or(usize::MAX);
        let mut matches = Vec::new();
        let mut excluded_fields = Vec::new();
        for field in &self.fields {
            // One more than the answer holds tells whether there are others.
            let wanted = maximum.saturating_add(1).saturating_sub(matches.len());
            match self.matches(field, wanted).await? {
                Ok(found) => matches.extend(found),
                Err(reference) => excluded_fields.push(reference.clone()),
            }
        }
        let may_have_more = matches.len() > maximum;
        matches.truncate(maximum);
        Ok(ValueSearchAnswer {
            matches,
            may_have_more,
            excluded_fields,
        })
    }

    /// The first `wanted` matches of `field`, or its reference when it is excluded (DIS-9.3).
    async fn matches<'f>(
        &self,
        field: &'f SearchedField,
        wanted: usize,
    ) -> Answered<Result<Vec<ValueMatch>, &'f String>> {
        let (reference, dataset, question) = match field {
            SearchedField::TooLarge { reference } => return Ok(Err(reference)),
            SearchedField::Read {
                reference,
                dataset,
                question,
            } => (reference, dataset, question),
        };
        let List::Complete(request_id, rows) = self.list(question).await? else {
            return Ok(Err(reference));
        };
        let text = Arc::clone(&self.text);
        // It only computes, over every value of the list, so it takes no thread that serves the
        // other requests.
        let found = tokio::task::spawn_blocking(move || found(&rows, &*text, wanted));
        let Ok(Some(found)) = found.await else {
            return Err(internal(request_id));
        };
        let searches = &self.path.components.discover.value_searches;
        if !searches.admits(&scope(&self.pin, &*self.catalog), reference, found.values) {
            return Ok(Err(reference));
        }
        let matched = |value| ValueMatch {
            field: reference.clone(),
            dataset: dataset.clone(),
            value,
            request_id: Uuid::from(request_id),
        };
        Ok(Ok(found.matching.into_iter().map(matched).collect()))
    }

    /// Runs `question` as a request of its own, under the turn of the search.
    async fn list(&self, question: &RequestForm) -> Answered<List> {
        let path = self.path;
        let Ok(request_id) = path.identity.start() else {
            return Err(internal(self.received.request_id()));
        };
        let of_search = self.received;
        let door = of_search.received.door;
        let mut received = path.received_discover(request_id, door, of_search.function);
        // Its lists are dropped with the search, for the same reason.
        received.received.dropped = of_search.received.dropped.clone();
        let list = ValueList::new(question.clone(), self.pin.clone());
        let turn = Arc::new(ConcurrencySlot::new(Box::new(|| ())));
        let question = Question::List(Arc::new(list));
        let admission = async { Ok(Admission::Runs(turn, question, Hold::default())) };
        let started = path.run_admitted(&received.received, self.identity, admission);
        match started.await {
            Ok(stream) => self.rows(request_id, stream).await,
            Err(refused) => Err(path.refuse(&received.received, *refused).await.into()),
        }
    }

    /// The rows of the request `request_id`, once its receipt is kept: a result without one is
    /// not valid (REC-11.4), and the user reads it by that identifier (DIS-9.5).
    async fn rows(&self, request_id: RequestId, mut stream: ResultStream) -> Answered<List> {
        let mut rows = Vec::new();
        while let Some(item) = stream.next().await {
            match item {
                ResultItem::Batch(batch) => rows.push(batch),
                ResultItem::Receipt(receipt) => {
                    let kept = self.path.keep_receipt(request_id, self.identity, &receipt);
                    kept.await?;
                    return Ok(List::Complete(request_id, rows));
                }
                ResultItem::Error(document) if is_of_rows(&document) => {
                    return Ok(List::TooManyRows);
                }
                ResultItem::Error(document) => return Err(document.into()),
                ResultItem::Moved(_) | ResultItem::Bytes(_) => break,
            }
        }
        Err(internal(request_id))
    }
}

/// Whether `document` says that a result has more rows than its plan or its lane allows.
fn is_of_rows(document: &ErrorDocument) -> bool {
    document.code.as_str() == ExecutionCode::ResultRowsExceeded.text()
}

/// What the list `rows` has, with the first `wanted` values that contain `text`; `None` when it
/// is not a list of texts.
fn found(rows: &[RecordBatch], text: &dyn SearchedValue, wanted: usize) -> Option<Found> {
    let mut found = Found {
        values: 0,
        matching: Vec::new(),
    };
    for batch in rows {
        let [column] = batch.columns() else {
            return None;
        };
        let values = column.as_any().downcast_ref::<StringArray>()?;
        found.values += values.len() - values.null_count();
        for value in values.iter().flatten() {
            if found.matching.len() == wanted {
                break;
            }
            if text.matches(value) {
                found.matching.push(value.to_owned());
            }
        }
    }
    Some(found)
}
