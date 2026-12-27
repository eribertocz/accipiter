//! The generated models of the property tests of the catalog: datasets, fields, joins and metrics
//! that some roles may read and others not, each with texts that carry its name.

use std::collections::BTreeSet;

use accipiter_ports::{CatalogDocuments, PersonalColumns};
use proptest::prelude::*;
use serde_json::{Value, json};

/// The roles that may read an element. The role `nobody`, which no request has, reads them all,
/// so that a dataset and a field of it always share one, as Menura requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readers {
    Everyone,
    Analyst,
    Keeper,
    Nobody,
}

impl Readers {
    pub fn roles(self) -> Vec<&'static str> {
        match self {
            Self::Everyone => vec!["analyst", "keeper", "nobody"],
            Self::Analyst => vec!["analyst", "nobody"],
            Self::Keeper => vec!["keeper", "nobody"],
            Self::Nobody => vec!["nobody"],
        }
    }

    pub fn include(self, role: &str) -> bool {
        self.roles().contains(&role)
    }
}

/// A dataset with its fields, the first of which is its key. Every element has a number of its
/// own, which its name carries, so that adding one renames none. The names are in upper case, as
/// Menura writes references, so that `describe` gives them back unchanged.
#[derive(Debug, Clone)]
pub struct TestDataset {
    pub number: usize,
    pub readers: Readers,
    pub fields: Vec<(usize, Readers)>,
}

/// A model: its datasets, the joins from one to another and the metrics, each with the field it
/// counts. A join and a metric name their datasets by place.
#[derive(Debug, Clone)]
pub struct TestModel {
    pub datasets: Vec<TestDataset>,
    pub joins: Vec<(usize, usize, usize)>,
    pub metrics: Vec<(usize, usize, usize)>,
}

pub fn dataset_name(number: usize) -> String {
    format!("DATASET{number:03}Z")
}

pub fn field_name(number: usize) -> String {
    format!("FIELD{number:03}Z")
}

/// Whether Mergus labels the column of the field `name` as personal: every third one.
pub fn is_labelled(name: &str) -> bool {
    let last = name.trim_end_matches('Z').bytes().last().unwrap();
    last % 3 == 2
}

pub fn metric_name(number: usize) -> String {
    format!("METRIC{number:03}Z")
}

pub fn extension(data: &Value) -> Value {
    json!([{"vendor_name": "COMMON", "data": data.to_string()}])
}

/// The language tag that only the element `name` has a translation in, such as `da-900` for the
/// dataset 900.
pub fn own_tag(name: &str) -> String {
    let kind: String = name.chars().take(2).collect();
    let number: String = name.chars().filter(char::is_ascii_digit).collect();
    format!("{}-{number}", kind.to_lowercase())
}

/// What an element `name` says of itself: an `id`, and translations in its own tag and in the
/// tag `de`, which every third element lacks and some have only in part.
pub fn metadata(name: &str) -> Value {
    let last = name.trim_end_matches('Z').bytes().last().unwrap();
    let mut translations = json!({
        (own_tag(name)): {"display_name": format!("own {name}"), "synonyms": [name]},
    });
    match last % 3 {
        0 => {}
        1 => translations["de"] = json!({"display_name": format!("das {name}")}),
        _ => {
            translations["de"] = json!({"display_name": format!("das {name}"),
                "description": format!("alles von {name}")});
        }
    }
    json!({"namespace": "menura", "version": 1, "id": format!("id-{name}"),
        "business": {"owner": format!("owner of {name}"), "translations": translations}})
}

pub fn ai_context(name: &str) -> Value {
    json!({"instructions": format!("how to use {name}"), "synonyms": [format!("like {name}")]})
}

pub fn expression(text: &str) -> Value {
    json!({"dialects": [{"dialect": "ANSI_SQL", "expression": text}]})
}

impl TestDataset {
    /// The roles that read this dataset and are among `readers`.
    pub fn common(&self, readers: Readers) -> Vec<&'static str> {
        let mut roles = self.readers.roles();
        roles.retain(|role| readers.include(role));
        roles
    }

    /// The model gives a field its own roles only when they differ from those of its dataset.
    pub fn document(&self) -> Value {
        let name = dataset_name(self.number);
        let field = |(number, _): &(usize, Readers)| {
            let name = field_name(*number);
            json!({"name": name, "expression": expression(&name), "label": format!("the {name}"),
                "ai_context": ai_context(&name), "custom_extensions": extension(&metadata(&name))})
        };
        let restricted: Vec<Value> = self
            .fields
            .iter()
            .map(|(number, readers)| (field_name(*number), self.common(*readers)))
            .filter(|(_, roles)| *roles != self.readers.roles())
            .map(|(name, roles)| json!({"names": [name], "roles": roles}))
            .collect();
        let mut access = json!({"mode": "roles", "roles": self.readers.roles()});
        if !restricted.is_empty() {
            access["fields"] = json!(restricted);
        }
        let mut metadata = metadata(&name);
        metadata["access"] = access;
        json!({
            "name": name,
            "ai_context": ai_context(&name),
            "source": format!("main.{name}"),
            "description": format!("rows of {name}"),
            "primary_key": [field_name(self.fields[0].0)],
            "fields": self.fields.iter().map(field).collect::<Vec<_>>(),
            "custom_extensions": extension(&metadata),
        })
    }

    pub fn relation(&self) -> Value {
        let column = |(number, _): &(usize, Readers)| {
            json!({"name": field_name(*number), "nullable": false, "physical_type": "VARCHAR",
                "logical_type": {"kind": "text"}})
        };
        json!({
            "source": format!("main.{}", dataset_name(self.number)),
            "columns": self.fields.iter().map(column).collect::<Vec<_>>(),
        })
    }
}

impl TestModel {
    pub fn field(&self, dataset: usize, field: usize) -> (&TestDataset, String, Readers) {
        let dataset = &self.datasets[dataset];
        let (number, readers) = dataset.fields[field];
        (dataset, field_name(number), readers)
    }

    pub fn document(&self) -> Vec<u8> {
        let join = |(number, from, to): &(usize, usize, usize)| {
            let ((from, column, _), (to, key, _)) = (self.field(*from, 0), self.field(*to, 0));
            json!({"name": format!("join{number:03}z"), "from": dataset_name(from.number),
                "to": dataset_name(to.number), "from_columns": [column], "to_columns": [key]})
        };
        let metric = |(number, dataset, field): &(usize, usize, usize)| {
            let (dataset, field, _) = self.field(*dataset, *field);
            let count = format!("COUNT({}.{field})", dataset_name(dataset.number));
            let name = metric_name(*number);
            json!({"name": name, "expression": expression(&count),
                "description": format!("count of {name}"), "ai_context": ai_context(&name),
                "custom_extensions": extension(&metadata(&name))})
        };
        let security = json!({"namespace": "menura", "version": 1, "security_context":
            {"roles": ["analyst", "keeper", "nobody"], "attributes": []}});
        let mut model = json!({
            "name": "generated",
            "custom_extensions": extension(&security),
            "datasets": self.datasets.iter().map(TestDataset::document).collect::<Vec<_>>(),
        });
        if !self.joins.is_empty() {
            model["relationships"] = self.joins.iter().map(join).collect();
        }
        if !self.metrics.is_empty() {
            model["metrics"] = self.metrics.iter().map(metric).collect();
        }
        let document = json!({"version": "0.1.1", "semantic_model": [model]});
        document.to_string().into_bytes()
    }

    pub fn catalog(&self) -> CatalogDocuments {
        let mut relations: Vec<Value> = self.datasets.iter().map(TestDataset::relation).collect();
        relations.sort_by_key(|relation| relation["source"].as_str().unwrap().to_owned());
        let schema = json!({
            "contract": "menura.catalog_schema",
            "contract_version": "1.1.0",
            "document_id": {"origin": "generated", "snapshot": "1"},
            "engine": {"name": "duckdb", "version": "2.0.0"},
            "relations": relations,
        });
        CatalogDocuments::new(schema.to_string().into_bytes(), b"{}".to_vec())
    }

    /// The personal columns of its tables: those that [`is_labelled`] names.
    pub fn personal_columns(&self) -> PersonalColumns {
        self.columns(is_labelled)
    }

    /// The columns of its tables, none of which is personal.
    pub fn no_personal_columns(&self) -> PersonalColumns {
        self.columns(|_| false)
    }

    fn columns(&self, is_personal: impl Fn(&str) -> bool) -> PersonalColumns {
        let mut columns = PersonalColumns::new();
        for dataset in &self.datasets {
            let fields = dataset.fields.iter().map(|(number, _)| field_name(*number));
            let labelled = fields.filter(|field| is_personal(field));
            columns.add_table(&format!("main.{}", dataset_name(dataset.number)), labelled);
        }
        columns
    }

    /// The names of every element, each with the reference and the kind a request gives it.
    pub fn elements(&self) -> Vec<(&'static str, String, String)> {
        let mut elements = Vec::new();
        for dataset in &self.datasets {
            let name = dataset_name(dataset.number);
            elements.push(("dataset", name.clone(), name.clone()));
            for (number, _) in &dataset.fields {
                let field = field_name(*number);
                elements.push(("field", format!("{name}.{field}"), field));
            }
        }
        for (number, _, _) in &self.metrics {
            let name = metric_name(*number);
            elements.push(("metric", name.clone(), name));
        }
        elements
    }

    /// The model with elements that `role` may not read, each placed by `place`: a dataset with
    /// a join to and from the others, a field in each dataset, and a metric over each of them.
    pub fn with_hidden(&self, role: &str, place: usize) -> Self {
        let hidden = if role == "analyst" {
            Readers::Keeper
        } else {
            Readers::Analyst
        };
        let mut model = self.clone();
        for (index, dataset) in model.datasets.iter_mut().enumerate() {
            // After the key: the key stays the first field, and the metrics keep their fields.
            dataset.fields.push((800 + index, hidden));
        }
        for index in 0..self.datasets.len() {
            let field = model.datasets[index].fields.len() - 1;
            let at = (place + index) % (model.metrics.len() + 1);
            model.metrics.insert(at, (800 + index, index, field));
        }
        let secret = model.datasets.len();
        model.datasets.push(TestDataset {
            number: 900,
            readers: hidden,
            fields: vec![(900, Readers::Everyone), (901, Readers::Everyone)],
        });
        model
            .metrics
            .insert(place % (model.metrics.len() + 1), (900, secret, 1));
        let other = place % secret;
        model
            .joins
            .insert(place % (model.joins.len() + 1), (900, secret, other));
        // The place of the hidden dataset moves those after it.
        let at = place % (secret + 1);
        let dataset = model.datasets.pop().unwrap();
        model.datasets.insert(at, dataset);
        let moved = |index: usize| match index {
            _ if index == secret => at,
            _ if index >= at => index + 1,
            _ => index,
        };
        for (_, from, to) in &mut model.joins {
            (*from, *to) = (moved(*from), moved(*to));
        }
        for (_, dataset, _) in &mut model.metrics {
            *dataset = moved(*dataset);
        }
        model
    }
}

pub fn readers() -> impl Strategy<Value = Readers> {
    prop_oneof![
        3 => Just(Readers::Everyone),
        1 => Just(Readers::Analyst),
        1 => Just(Readers::Keeper),
        1 => Just(Readers::Nobody),
    ]
}

/// Up to five datasets of up to four fields, each join from a dataset to an earlier one.
pub fn models() -> impl Strategy<Value = TestModel> {
    let dataset = (readers(), prop::collection::vec(readers(), 1..4));
    let place = || any::<prop::sample::Index>();
    (
        prop::collection::vec(dataset, 1..6),
        prop::collection::vec((place(), place()), 0..6),
        prop::collection::vec((place(), place()), 0..6),
    )
        .prop_map(|(datasets, joins, metrics)| {
            let mut numbers = 0..;
            let datasets: Vec<TestDataset> = datasets
                .into_iter()
                .enumerate()
                .map(|(number, (readers, fields))| TestDataset {
                    number,
                    readers,
                    fields: fields
                        .into_iter()
                        .map(|readers| (numbers.next().unwrap(), readers))
                        .collect(),
                })
                .collect();
            let pairs: BTreeSet<(usize, usize)> = joins
                .into_iter()
                .filter_map(|(from, to)| {
                    let from = from.index(datasets.len());
                    (from > 0).then(|| (from, to.index(from)))
                })
                .collect();
            let joins = pairs.into_iter().enumerate();
            let joins = joins
                .map(|(number, (from, to))| (number, from, to))
                .collect();
            let metrics = metrics.into_iter().enumerate();
            let metrics = metrics
                .map(|(number, (dataset, field))| {
                    let dataset = dataset.index(datasets.len());
                    (number, dataset, field.index(datasets[dataset].fields.len()))
                })
                .collect();
            TestModel {
                datasets,
                joins,
                metrics,
            }
        })
}
