//! Reading the input of the two functions over values: the values of a field (DIS-5) and the search
//! by value (DIS-9).

use std::sync::Arc;

use accipiter_contracts::discover::{DiscoverRejection, ValueSearchBody, ValuesBody};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::interfaces::{DiscoverSettings, SearchedValue, ValueSearches, ValuesAsked};
use accipiter_core::{DiscoverChecked, RequestId};

use crate::body::RequestBody;
use crate::rejection::error_document;
use crate::ticket::{OutsideTicket, only_ticket};

/// The checks of a request for the values of a field, before anything is pinned: its body, the
/// limit that `settings` admits and then its ticket (API-2.3a, DIS-3.1c).
///
/// # Errors
///
/// The document, for the request `request_id`, of the first check that fails.
pub fn read_values(
    body: RequestBody<'_>,
    outside: OutsideTicket,
    settings: &DiscoverSettings,
    request_id: RequestId,
) -> Result<DiscoverChecked<ValuesAsked>, Box<ErrorDocument>> {
    let read = || {
        let (body, in_body, _) = body.discover::<ValuesBody>()?;
        let limit = body.limit(settings.values_max)?;
        Ok(DiscoverChecked {
            ticket: only_ticket(outside, in_body)?,
            request: ValuesAsked {
                field: body.field,
                contains: body.contains,
                filter: body.filter,
                limit,
            },
        })
    };
    read().map_err(|rejection: DiscoverRejection| {
        error_document(rejection.error(request_id), request_id)
    })
}

/// The checks of a search by value: its body, its text by `searches` and then its ticket (DIS-9.5,
/// DIS-3.1c).
///
/// # Errors
///
/// The [`DiscoverRejection`] of the first check that fails.
pub fn read_value_search(
    body: RequestBody<'_>,
    outside: OutsideTicket,
    searches: &dyn ValueSearches,
) -> Result<DiscoverChecked<Arc<dyn SearchedValue>>, DiscoverRejection> {
    let (body, in_body, _) = body.discover::<ValueSearchBody>()?;
    let request = searches.text(&body.text)?;
    Ok(DiscoverChecked {
        ticket: only_ticket(outside, in_body)?,
        request,
    })
}
