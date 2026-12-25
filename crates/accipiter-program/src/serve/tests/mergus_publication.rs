//! A publication written by the `mergus` program itself, adopted by `serve` and queried through
//! the API (TST-3.5a): every table, a count of rows that reads no column, a join, a sum of integers
//! in gold, the receipt and the masking of the personal column. Mergus 0.9.1 cannot write a summary nor periods with
//! different versions, as that text explains; `accipiter-worker` tests both with its own data.
//!
//! The project is in `tests/mergus_publication`, whose `README.md` states how it was published.
//! No table, name, version nor path is written here for it: the test copies the gold zone and
//! replaces the folder it was published in by the folder of the copy, and nothing else. A direct
//! read of the physical tables, which passes through nothing of Accipiter, gives the rows each
//! answer must have (case 7a of EXD). Without the worker binary each test prints one skip line,
//! or fails when `CI` is set.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{Clock, SystemClock, UtcTimestamp};
use accipiter_executor_duckdb::fixtures::{create_database, write_sqlite_ducklake};
use accipiter_ports::MonotonicInstant;
use accipiter_session::{
    MergusEnvironment, Publication, Publications, read_manifest, read_pointer,
};
use accipiter_storage::mergus::MergusDirectory;
use serde_json::{Value, json};

use super::super::clock::ReplicaClock;
use super::super::publication::{AdoptionSource, Catalog};
use super::configuration;
use super::end_to_end::{
    DEVELOPMENT, Replica, activate, audit_records, exchange, header, post, verifies, worker_binary,
};
use crate::configuration::Configuration;
use crate::connect::{report, target_lines};

/// The folder the project was published in, as its `README.md` states.
const PUBLISHED_IN: &str = "/srv/shop";
/// The environment Mergus published to.
const ENVIRONMENT: &str = "prod";
/// The most the whole project may take (TST-3.5a).
const MOST_BYTES: u64 = 5_000_000;
/// The invented address the masking test asks for.
const ADDRESS: &str = "ana@shop.example";

/// The committed project.
fn project() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/mergus_publication")
}

/// `path` with `/` on every platform, as a manifest writes it.
fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Every file under `directory`, at any depth.
fn files(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).unwrap().map(Result::unwrap) {
        if entry.path().is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.push(entry.path());
        }
    }
    found
}

/// The committed manifest the pointer names.
fn committed_manifest() -> Value {
    let catalog = MergusDirectory::new(project().join("gold/catalog"));
    let environment = MergusEnvironment::new(ENVIRONMENT).unwrap();
    let id = futures(read_pointer(&catalog, &environment)).unwrap();
    let file = files(&project().join("gold"))
        .into_iter()
        .find(|file| slashes(file).ends_with(&format!("manifests/{}.json", id.as_str())))
        .unwrap();
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The committed catalog document `kind`, `schema` or `state`, that `id` names in a manifest.
fn committed_document(kind: &str, id: &Value) -> Value {
    let ending = format!("/{kind}/{}.json", id["snapshot"].as_str().unwrap());
    let file = files(&project().join("gold/catalog"))
        .into_iter()
        .find(|file| slashes(file).ends_with(&ending))
        .unwrap();
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The relation of `source` in a catalog document.
fn relation<'a>(document: &'a Value, source: &str) -> &'a Value {
    let relations = document["relations"].as_array().unwrap();
    let found = relations.iter().find(|entry| entry["source"] == source);
    found.unwrap()
}

/// The output of `future`.
fn futures<T>(future: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(future)
}

/// The table `name` of `manifest`.
fn table<'a>(manifest: &'a Value, name: &str) -> &'a Value {
    let tables = manifest["tables"].as_array().unwrap();
    tables.iter().find(|table| table["name"] == name).unwrap()
}

/// A clock that starts at `start` and advances as that of the system.
struct StartedAt {
    start: i128,
    system: SystemClock,
}

impl Clock for StartedAt {
    fn now_utc(&self) -> UtcTimestamp {
        let elapsed = self
            .system
            .now_monotonic()
            .duration_since(MonotonicInstant::from_origin(Duration::ZERO));
        let elapsed = i128::try_from(elapsed.as_nanos()).unwrap();
        UtcTimestamp::from_unix_nanoseconds(self.start + elapsed)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.system.now_monotonic()
    }
}

/// One hour, in nanoseconds.
const HOUR: i128 = 3_600_000_000_000;

/// A copy of the gold zone in a directory of the test.
struct Gold {
    root: PathBuf,
    extensions: PathBuf,
}

impl Gold {
    /// Copies the gold zone under the new directory `directory`, with the extensions of the engine
    /// in `extensions`, which stay locked on Windows once loaded (EXD-3.5a), and replaces the folder it was published in by
    /// the folder of the copy, in the JSON documents and in the metadata of `DuckLake`. The path
    /// written in the metadata is the one the engine itself writes for that folder.
    fn copied(directory: &Path, extensions: &Path) -> Self {
        let (from, root) = (project().join("gold"), directory.join("gold"));
        let gold = Self {
            extensions: extensions.to_path_buf(),
            root,
        };
        fs::create_dir_all(&gold.extensions).unwrap();
        let published = format!("{PUBLISHED_IN}/gold");
        for file in files(&from) {
            let target = gold.root.join(file.strip_prefix(&from).unwrap());
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            if file
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                let text = fs::read_to_string(&file).unwrap();
                fs::write(target, text.replace(&published, &slashes(&gold.root))).unwrap();
            } else {
                fs::copy(&file, target).unwrap();
            }
        }
        let probe = directory.join("probe.sqlite");
        gold.write(&probe, "CREATE TABLE lake.probe (n INTEGER);");
        let extension = files(&gold.extensions)
            .into_iter()
            .find(|file| slashes(file).contains("sqlite"))
            .unwrap();
        let script = format!(
            "LOAD '{}'; ATTACH '{}' AS copied (TYPE sqlite); ATTACH '{}' AS probe (TYPE sqlite); \
             UPDATE copied.ducklake_metadata SET value = \
             (SELECT value FROM probe.ducklake_metadata WHERE key = 'data_path') \
             WHERE key = 'data_path'; DETACH copied; DETACH probe;",
            slashes(&extension),
            slashes(&gold.metadata()),
            slashes(&probe),
        );
        create_database(&directory.join("replacing.duckdb"), &[], &script).unwrap();
        gold
    }

    /// The metadata file of the `DuckLake` catalog.
    fn metadata(&self) -> PathBuf {
        self.root.join("catalog.sqlite")
    }

    /// Runs `script` over the catalog of the metadata file `metadata`, attached as `lake`.
    fn write(&self, metadata: &Path, script: &str) {
        let data = PathBuf::from(format!("{}/data/", slashes(&self.root)));
        write_sqlite_ducklake(metadata, Some(&data), &self.extensions, script).unwrap();
    }

    /// The Mergus catalog of the copy.
    fn catalog(&self) -> MergusDirectory {
        MergusDirectory::new(self.root.join("catalog"))
    }
}

/// What a replica over a copy of the publication starts from, with the model over it active.
struct Installed {
    configuration: Configuration,
    directory: PathBuf,
    gold: Gold,
    environment: MergusEnvironment,
    publication: Publication,
}

impl Installed {
    /// Prepares it for the test `name`.
    fn new(name: &str) -> Self {
        let mut configuration = configuration(name, DEVELOPMENT);
        let secrets = configuration.secrets_directory.clone().unwrap();
        let directory = secrets.parent().unwrap().to_path_buf();
        let manifest = committed_manifest();
        let origin = manifest["state_document_id"]["origin"].as_str().unwrap();
        configuration.startup.sources = [origin.to_owned()].into();
        let gold = Gold::copied(&directory, &directory.join("fixture-extensions"));
        let model = fs::read(project().join("ossie/shop.yaml")).unwrap();
        let environment = MergusEnvironment::new(ENVIRONMENT).unwrap();
        let publication = futures(async {
            let id = read_pointer(&gold.catalog(), &environment).await.unwrap();
            read_manifest(&gold.catalog(), &id).await.unwrap()
        });
        let staged = Publications::new();
        staged.adopt(publication.clone(), UtcTimestamp::from_unix_nanoseconds(0));
        activate(model, &configuration, &staged.state());
        Self {
            configuration,
            directory,
            gold,
            environment,
            publication,
        }
    }
}

/// `serve` over a copy of the publication, which it adopted, with the model over it active.
struct Shop {
    replica: Replica,
    directory: PathBuf,
    token: String,
    manifest: Value,
    /// How many direct reads there were.
    reads: Cell<u32>,
}

impl Shop {
    /// Starts it for the test `name`, or `None` when the worker binary is absent, one hour before
    /// the publication stops being readable, whatever the day the test runs.
    fn open(name: &str) -> Option<Self> {
        Self::open_at(name, -HOUR)
    }

    /// [`Self::open`], `after` nanoseconds after the end of the window of the publication.
    fn open_at(name: &str, after: i128) -> Option<Self> {
        let worker = worker_binary()?;
        let Installed {
            mut configuration,
            directory,
            gold,
            environment,
            publication,
        } = Installed::new(name);
        configuration.mergus.poll_interval = Duration::from_secs(3600);
        let clock = ReplicaClock::of(Arc::new(StartedAt {
            start: publication.readable_until.unix_nanoseconds() + after,
            system: SystemClock::new(),
        }));
        let adoption = AdoptionSource {
            catalog: Box::leak(Box::new(Catalog::Directory(gold.catalog()))),
            environment,
        };
        let publications = Arc::new(Publications::new());
        let replica =
            Replica::start_adopting(clock, configuration, publications, Some(adoption), worker);
        let body = r#"{"subject": "analyst-1", "roles": ["analyst"],
            "scopes": ["accipiter:query", "accipiter:audit", "accipiter:operate"]}"#;
        let (status, _, document) = post(replica.address, "/dev/token", None, body);
        assert!(status.ends_with("200 OK"), "{status}");
        let document: Value = serde_json::from_slice(&document).unwrap();
        Some(Self {
            replica,
            directory,
            token: document["access_token"].as_str().unwrap().to_owned(),
            manifest: committed_manifest(),
            reads: Cell::new(0),
        })
    }

    /// The status line, the headers and the body the API answers to `query`.
    fn post(&self, query: &Value) -> (String, String, String) {
        let body = json!({"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": query, "reference_time": "2026-12-01T12:00:00Z", "result_format": "json"});
        let address = self.replica.address;
        let (status, headers, body) =
            post(address, "/v1/query", Some(&self.token), &body.to_string());
        (status, headers, String::from_utf8(body).unwrap())
    }

    /// The answer to `query` through the API: its rows, each value as text, and its document.
    fn ask(&self, query: &Value) -> Answer {
        let (status, headers, text) = self.post(query);
        assert!(status.ends_with("200 OK"), "{query}: {status} {text}");
        let document: Value = serde_json::from_str(&text).unwrap();
        let rows = document["rows"].as_array().unwrap().iter();
        Answer {
            rows: rows.map(texts).collect(),
            request_id: header(&headers, "accipiter-request-id").unwrap().to_owned(),
            receipt: document["receipt"].as_str().unwrap().to_owned(),
        }
    }

    /// The document of the receipt of `answer` at `level`, `full` or `technical`.
    fn receipt(&self, answer: &Answer, level: &str) -> Value {
        let request = format!(
            "GET /v1/receipts/{}/{level} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {}\r\n\
             Connection: close\r\n\r\n",
            answer.request_id, self.token
        );
        let (status, _, body) = exchange(self.replica.address, &request);
        let text = String::from_utf8(body).unwrap();
        assert!(status.ends_with("200 OK"), "{status} {text}");
        serde_json::from_str(&text).unwrap()
    }

    /// The tables the full receipt of `answer` states, with the version of each.
    fn tables_read(&self, answer: &Answer) -> BTreeMap<String, String> {
        let full = self.receipt(answer, "full");
        let tables = full["tables"].as_array().unwrap().iter();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        tables
            .map(|table| (text(&table["table"]), text(&table["version"])))
            .collect()
    }

    /// `name` and the `data_token` of its table in the manifest.
    fn published(&self, name: &str) -> (String, String) {
        let version = &table(&self.manifest, name)["data_token"];
        (name.to_owned(), version.as_str().unwrap().to_owned())
    }

    /// Asserts that a direct read, `sql` over the physical tables, gives `expected`. In `sql`,
    /// `{table}` stands for the physical table of `gold.sales.<table>`.
    fn assert_direct(&self, sql: &str, expected: &[Vec<String>]) {
        self.reads.set(self.reads.get() + 1);
        let directory = self.directory.join(format!("direct-{}", self.reads.get()));
        fs::create_dir(&directory).unwrap();
        let gold = Gold::copied(&directory, &self.directory.join("direct-extensions"));
        let mut sql = sql.to_owned();
        for table in self.manifest["tables"].as_array().unwrap() {
            let name = table["name"].as_str().unwrap().rsplit('.').next().unwrap();
            let physical = table["physical"].as_str().unwrap();
            sql = sql.replace(&format!("{{{name}}}"), &format!("lake.main.\"{physical}\""));
        }
        let rows: Vec<String> = expected.iter().map(|row| row.join("|")).collect();
        gold.write(
            &gold.metadata(),
            &format!(
                "CREATE TEMP TABLE compared AS SELECT CASE WHEN string_agg(line, ';' ORDER BY line) \
                 = '{}' THEN 1 ELSE error('another result: ' || string_agg(line, ';' ORDER BY line)) \
                 END AS same FROM ({sql}) AS direct(line);",
                rows.join(";")
            ),
        );
    }

    fn close(self) {
        self.replica.stop();
    }
}

/// An answer of the API.
struct Answer {
    rows: Vec<Vec<String>>,
    request_id: String,
    receipt: String,
}

/// The values of a row as text, whatever their JSON type.
fn texts(row: &Value) -> Vec<String> {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    row.as_array().unwrap().iter().map(text).collect()
}

/// A question for `metrics` by `dimensions`, with the filter `filter` when there is one.
fn question(metrics: &[&str], dimensions: &[&str], filter: Option<&str>) -> Value {
    let metrics: Vec<Value> = metrics
        .iter()
        .map(|metric| json!({"metric": metric, "alias": metric}))
        .collect();
    let mut query = json!({"metrics": metrics, "dimensions": dimensions});
    if let Some(filter) = filter {
        query["filter"] = json!(filter);
    }
    query
}

/// `rows` in the order of their text.
fn sorted(mut rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    rows.sort();
    rows
}

#[test]
fn tst_3_5a_the_project_is_what_mergus_left_and_holds_what_the_rule_asks_for() {
    let size: u64 = files(&project())
        .iter()
        .map(|file| fs::metadata(file).unwrap().len())
        .sum();
    assert!(size <= MOST_BYTES, "{size} bytes");
    let manifest = committed_manifest();
    for table in manifest["tables"].as_array().unwrap() {
        let name = table["name"].as_str().unwrap();
        let physical = table["physical"].as_str().unwrap();
        let hash = physical.strip_prefix(&format!("{name}__")).unwrap();
        assert_eq!(hash.len(), 8, "{physical}");
        let fingerprint = table["fingerprint"].as_str().unwrap();
        assert_eq!(fingerprint.len(), 64, "{name}: contract 1.5.0 (ADM-2.8)");
    }
    let labels = &table(&manifest, "gold.sales.customers")["pii"];
    assert_eq!(*labels, json!([{"column": "email", "labels": ["pii"]}]));
    let state = committed_document("state", &manifest["state_document_id"]);
    let partitions = &relation(&state, "gold.sales.orders")["partitions"];
    assert_eq!(partitions["grain"], "day");
    let token = &table(&manifest, "gold.sales.orders")["data_token"];
    assert_eq!(token, "3", "written by every publication");
    let schema = committed_document("schema", &manifest["schema_document_id"]);
    let visits = &relation(&schema, "gold.sales.stores")["columns"][2];
    assert_eq!(visits["name"], "visits");
    assert_eq!(visits["physical_type"], "DECIMAL(38,0)");
}

#[test]
fn rec_1_4_a_sum_of_integers_in_gold_reaches_the_client_whole() {
    let Some(shop) = Shop::open("real-integers") else {
        return;
    };
    let visits = shop.ask(&question(&["most_visits"], &["stores.city"], None));
    let whole = [
        ["LIMA", "9223372036854775809"],
        ["QUITO", "9007199254740993"],
    ];
    assert_eq!(
        sorted(visits.rows.clone()),
        whole,
        "beyond 64 bits and beyond the integers a double holds"
    );
    shop.assert_direct(
        "SELECT city || '|' || visits FROM {stores}",
        &sorted(visits.rows),
    );
    let total = shop.ask(&question(&["total_visits"], &[], None));
    assert_eq!(total.rows, [["9232379236109516802"]]);
    shop.close();
}

#[test]
fn exd_4_1b_a_real_publication_answers_what_a_direct_read_of_its_physical_tables_gives() {
    let Some(shop) = Shop::open("real-tables") else {
        return;
    };
    let cases = [
        (
            question(&["customer_count"], &["customers.region"], None),
            "SELECT region || '|' || count(customer_id) FROM {customers} GROUP BY region",
        ),
        (
            question(&["product_count"], &["products.category"], None),
            "SELECT category || '|' || count(product_id) FROM {products} GROUP BY category",
        ),
        (
            question(&["store_count"], &["stores.city"], None),
            "SELECT city || '|' || count(store_id) FROM {stores} GROUP BY city",
        ),
        (
            question(&["largest_amount"], &["orders.placed_on"], None),
            "SELECT placed_on || '|' || max(amount) FROM {orders} GROUP BY placed_on",
        ),
        (
            question(&["order_rows"], &[], None),
            "SELECT CAST(count(*) AS VARCHAR) FROM {orders}",
        ),
        (
            question(&["largest_amount"], &["customers.region"], None),
            "SELECT region || '|' || max(amount) FROM {orders} JOIN {customers} \
             USING (customer_id) GROUP BY region",
        ),
    ];
    for (query, direct) in cases {
        let answer = shop.ask(&query);
        assert!(!answer.rows.is_empty(), "{query}");
        shop.assert_direct(direct, &sorted(answer.rows));
    }
    shop.close();
}

#[test]
fn exd_4_6_a_table_by_day_published_twice_is_read_and_the_receipt_states_its_data_token() {
    let Some(shop) = Shop::open("real-versions") else {
        return;
    };
    let orders = shop.ask(&question(&["order_rows"], &[], None));
    assert!(verifies(&orders.receipt));
    assert_eq!(
        shop.tables_read(&orders),
        BTreeMap::from([shop.published("gold.sales.orders")]),
        "RCP-2.3: a table read without any of its columns, at its data_token"
    );
    let joined = shop.ask(&question(&["largest_amount"], &["customers.region"], None));
    assert_eq!(
        shop.tables_read(&joined),
        BTreeMap::from([
            shop.published("gold.sales.customers"),
            shop.published("gold.sales.orders"),
        ])
    );
    let by_day = shop.ask(&question(&["total_amount"], &["orders.placed_on"], None));
    shop.assert_direct(
        "SELECT placed_on || '|' || sum(amount) FROM {orders} GROUP BY placed_on",
        &sorted(by_day.rows),
    );
    shop.close();
}

#[test]
fn aud_4_5_the_personal_column_of_a_real_publication_is_masked() {
    let Some(shop) = Shop::open("real-personal") else {
        return;
    };
    let filter = format!("customers.email = '{ADDRESS}'");
    let answer = shop.ask(&question(&["customer_count"], &[], Some(&filter)));
    assert_eq!(answer.rows, [["1"]]);
    let parameters = shop.receipt(&answer, "technical")["parameters"].clone();
    assert_eq!(parameters[0]["value"], "<masked>");
    let region = shop.ask(&question(
        &["customer_count"],
        &[],
        Some("customers.region = 'NORTH'"),
    ));
    let shown = shop.receipt(&region, "technical")["parameters"].clone();
    assert_eq!(shown[0]["value"], "NORTH", "the column is not personal");
    let durable = shop.directory.join("durable");
    shop.close();
    let records = Value::from(audit_records(&durable, &answer.request_id)).to_string();
    assert!(records.contains("<masked>"), "AUD-4.12");
    assert!(!records.contains(ADDRESS));
}

#[test]
fn exd_4_7_a_real_publication_is_not_read_after_its_window() {
    let Some(shop) = Shop::open_at("real-expired", HOUR) else {
        return;
    };
    let (status, _, text) = shop.post(&question(&["order_rows"], &[], None));
    assert!(status.contains(" 410 "), "{status}");
    assert!(text.contains("ACC_EXD_VERSION_EXPIRED"), "{text}");
    shop.close();
}

#[test]
fn adm_2_4a_a_real_publication_is_a_data_source_that_can_be_read() {
    let mut installed = Installed::new("real-connect");
    let sources = &mut installed.configuration.startup.sources;
    sources.insert("gold".to_owned());
    let check = || {
        let publication = Some(&installed.publication);
        let lines = futures(target_lines(&installed.configuration, publication));
        let lines = report(&lines).text;
        lines.lines().take(2).collect::<Vec<_>>().join("\n")
    };
    let metadata = installed.gold.metadata();
    let before = fs::read(&metadata).unwrap();
    let readable = "ok data_source ducklake:prod\nok data_source gold";
    assert_eq!(
        check(),
        readable,
        "the data_source of the plans, and the first part of its names"
    );
    assert_eq!(fs::read(&metadata).unwrap(), before, "nothing is written");
    fs::remove_file(&metadata).unwrap();
    assert_eq!(
        check(),
        "FAIL data_source ducklake:prod ACC_EXD_SOURCE_UNAVAILABLE\n\
         FAIL data_source gold ACC_EXD_SOURCE_UNAVAILABLE"
    );
}
