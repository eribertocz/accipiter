//! Invented model descriptions, in the form Menura writes them, and the catalogs made of them.

#![cfg(test)]
#![allow(dead_code, reason = "each test program uses a part of this module")]

use std::sync::Arc;

use accipiter_catalog::KeptCatalogs;
use accipiter_contracts::discover::{CombinableBody, DiscoverBody, ElementBody};
use accipiter_contracts::documents::catalog::Catalog;
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_ports::{
    CatalogDocuments, CatalogKey, CatalogPage, CatalogPageRequest, CatalogView, CompilerDocument,
    Identity, IssuerId, KnownVersions, Lane, ModelDescription, ModelPrivacy, ModelRegistryError,
    ModelVersion, PageLimit, PersonalColumns, PersonalMarks, PortFuture, Subject, UserCatalog,
    UserType, UtcTimestamp,
};
use serde_json::{Map, Value, json};

/// The marks of a test, from the personal columns it gives: the field `ZONES.NAME` is personal if
/// the table `ZONES` lists `NAME`, and a metric if the table `METRICS` lists it. Without columns
/// everything is personal, as nothing can be determined.
pub struct Columns(Option<PersonalColumns>);

impl Columns {
    pub fn of(documents: &CatalogDocuments) -> Self {
        Self(documents.personal_columns().cloned())
    }

    fn list(&self, table: &str, column: &str) -> bool {
        let Some(columns) = &self.0 else {
            return true;
        };
        let listed = columns.of_table(table);
        listed.is_some_and(|listed| listed.contains(column))
    }
}

impl PersonalMarks for Columns {
    fn is_personal_field(&self, reference: &str) -> bool {
        let (table, column) = reference.split_once('.').unwrap();
        self.list(table, column)
    }

    fn is_personal_metric(&self, reference: &str) -> bool {
        self.list("METRICS", reference)
    }
}

/// Gives the [`Columns`] of the documents of each request.
pub struct ByColumns;

impl ModelPrivacy for ByColumns {
    fn marks<'a>(
        &'a self,
        _version: &'a ModelVersion,
        catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Result<Arc<dyn PersonalMarks>, ModelRegistryError>> {
        Box::pin(async { Ok(Arc::new(Columns::of(catalog)) as _) })
    }
}

/// No catalog kept, with the marks of [`ByColumns`].
pub fn no_catalogs() -> KeptCatalogs {
    KeptCatalogs::new(Arc::new(ByColumns))
}

/// Catalog documents with the personal columns `tables`, each a table and one of its columns.
pub fn documents(schema: &str, tables: &[(&str, &str)]) -> CatalogDocuments {
    let mut columns = PersonalColumns::new();
    for (table, column) in tables {
        columns.add_table(table, [(*column).to_owned()]);
    }
    CatalogDocuments::new(schema.as_bytes().to_vec(), b"{}".to_vec()).with_personal_columns(columns)
}

/// The version of the models of these tests.
pub fn version() -> ModelVersion {
    ModelVersion::new(&"a1".repeat(32)).unwrap()
}

pub fn identity(subject: &str, roles: &[&str], attributes: Value) -> Identity {
    let Value::Object(attributes) = attributes else {
        panic!("the attributes are an object");
    };
    Identity {
        issuer_id: IssuerId::new("corp".to_owned()).unwrap(),
        subject: Subject::new(subject.to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: std::collections::BTreeSet::new(),
        roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        attributes: attributes.into_iter().collect(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}

/// `element` with the other `members` of an object.
pub fn with(mut element: Value, members: Value) -> Value {
    let members: Map<String, Value> = serde_json::from_value(members).unwrap();
    element.as_object_mut().unwrap().extend(members);
    element
}

pub fn dataset(name: &str, fields: &[Value]) -> Value {
    json!({"name": name, "fields": fields})
}

pub fn field(reference: &str) -> Value {
    json!({
        "reference": reference,
        "logical_type": {"kind": "text"},
        "is_time": false,
        "time_grains": []
    })
}

pub fn metric(reference: &str, reachable: &[&str]) -> Value {
    json!({
        "reference": reference,
        "logical_type": {"kind": "decimal", "precision": 18, "scale": 2},
        "kind": "base",
        "reachable_datasets": reachable
    })
}

/// `ai_context` as Menura delivers it, read at `pointer` of the model.
pub fn ai_context(value: &Value, pointer: &str) -> Value {
    json!({
        "value": value,
        "source": {"pointer": pointer, "model_hash": format!("sha256:{}", "7".repeat(64))},
        "trust": "untrusted_model_content"
    })
}

/// The translations `{tag: [display_name, description]}`, with `null` for a text without one.
pub fn translated(tags: Value) -> Value {
    let tags: Map<String, Value> = serde_json::from_value(tags).unwrap();
    let translations = tags.into_iter().map(|(tag, texts)| {
        let names = ["display_name", "description"];
        let texts = names.iter().zip(texts.as_array().unwrap().clone());
        let texts = texts.filter(|(_, text)| !text.is_null());
        let texts: Map<String, Value> = texts.map(|(k, v)| ((*k).to_owned(), v)).collect();
        (tag, Value::Object(texts))
    });
    json!({"translations": Value::Object(translations.collect())})
}

pub fn description(datasets: &[Value], metrics: &[Value], paths: &[Value]) -> ModelDescription {
    let mut document = json!({
        "contract": "menura.model_description",
        "contract_version": "1.5.0",
        "model_hash": format!("sha256:{}", "1".repeat(64)),
        "security_fingerprint": format!("sha256:{}", "2".repeat(64)),
        "datasets": datasets,
        "metrics": metrics,
        "capabilities": {"compiler_version": "1.6.2", "dialects": ["duckdb"]}
    });
    if !paths.is_empty() {
        document["ambiguous_paths"] = json!(paths);
    }
    described(&document)
}

pub fn described(document: &Value) -> ModelDescription {
    ModelDescription {
        model_hash: document["model_hash"].as_str().unwrap().to_owned(),
        security_fingerprint: document["security_fingerprint"]
            .as_str()
            .unwrap()
            .to_owned(),
        document: CompilerDocument::new(document.to_string().into_bytes()),
    }
}

pub fn made(description: &ModelDescription) -> Arc<dyn UserCatalog> {
    try_made(description).unwrap()
}

pub fn try_made(description: &ModelDescription) -> Option<Arc<dyn UserCatalog>> {
    kept_in(&no_catalogs(), description)
}

/// The catalog of `description` whose personal columns are `tables`, as [`documents`] has them.
pub fn made_with(description: &ModelDescription, tables: &[(&str, &str)]) -> Arc<dyn UserCatalog> {
    kept_with(&no_catalogs(), description, &documents("{}", tables)).unwrap()
}

/// The catalog that `catalogs` makes of `description` and keeps.
pub fn kept_in(
    catalogs: &KeptCatalogs,
    description: &ModelDescription,
) -> Option<Arc<dyn UserCatalog>> {
    kept_with(catalogs, description, &documents("{}", &[]))
}

fn kept_with(
    catalogs: &KeptCatalogs,
    description: &ModelDescription,
    documents: &CatalogDocuments,
) -> Option<Arc<dyn UserCatalog>> {
    let identity = identity("ana", &[], json!({}));
    let key = CatalogKey {
        version: &version(),
        catalog: documents,
        identity: &identity,
    };
    catalogs.keep(&key, description, &Columns::of(documents))
}

pub fn request(view: CatalogView, limit: u64, cursor: Option<String>) -> CatalogPageRequest {
    CatalogPageRequest {
        view,
        limit: PageLimit::new(limit).unwrap(),
        cursor,
        known: KnownVersions::These(Vec::new()),
    }
}

/// The page that `request` asks for, which is not one the client already has.
pub fn page(catalog: &dyn UserCatalog, languages: &str, request: &CatalogPageRequest) -> Catalog {
    match catalog.page(Some(languages), request).unwrap() {
        CatalogPage::Page(page) => *page,
        CatalogPage::NotModified { .. } => panic!("the client knows no version"),
    }
}

/// The first page of at most 500 elements, complete.
pub fn whole(catalog: &dyn UserCatalog, languages: &str) -> Catalog {
    page(catalog, languages, &request(CatalogView::Full, 500, None))
}

pub fn element_body(kind: &str, reference: &str) -> ElementBody {
    body(&json!({"kind": kind, "reference": reference}))
}

pub fn combinable_body(metrics: &[&str]) -> CombinableBody {
    body(&json!({"metrics": metrics}))
}

pub fn body<B: DiscoverBody>(body: &Value) -> B {
    let bytes = body.to_string().into_bytes();
    B::read(&bytes, RequestSizeLimit::DEFAULT).unwrap().0
}
