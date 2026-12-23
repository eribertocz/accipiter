//! The table of personal-data marks: which fields and metrics of the model read personal data,
//! so that the audit log masks the values of the filters over them (AUD-4.1, AUD-4.5 to AUD-4.9).
//!
//! The model and Menura's catalog have no personal-data mark: the labels belong to Mergus, per
//! column, in the member `pii` of each manifest table (MG-REQ-1037). A field or a metric is
//! personal when one entry `{source, column}` of its `physical_inputs`, as Menura's
//! `dependencies` gives them (DEP-3.6, DEP-3.7), is a personal column of the manifest table whose
//! `physical` is that `source` (AUD-4.5). Columns match after one pair of surrounding double
//! quotes is removed and ASCII letters are lower-cased (AUD-4.6). Whatever cannot be determined
//! is personal (AUD-4.9). [`MarkTable`] recomputes the table when the active model or the
//! adopted publication changes (AUD-4.10).

mod table;

use std::collections::BTreeMap;

use accipiter_ports::{CatalogDocuments, PersonalColumns};
use menura_core::{Handle, LoadOptions, dependencies, load};

pub use table::MarkTable;

/// The prefix of the `object` of a field in Menura's `dependencies` (DEP-2).
const FIELD: &str = "field:";
/// The prefix of the `object` of a metric in Menura's `dependencies` (DEP-2).
const METRIC: &str = "metric:";

/// Whether each field and each metric of one model, over one publication, is personal (AUD-4.5).
/// A field or a metric it does not list is personal (AUD-4.9).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonalDataMarks {
    fields: BTreeMap<String, bool>,
    metrics: BTreeMap<String, bool>,
}

impl PersonalDataMarks {
    /// The marks of the fields and metrics of `model`, loaded against the catalog schema of
    /// `catalog` (`dependencies` reads no catalog state, DEP-3.1), from the
    /// personal columns `columns` of its publication; `None` for columns that were not read
    /// (AUD-4.9). A model that does not load gives no entry, so everything is personal.
    #[must_use]
    pub fn build(
        model: &[u8],
        catalog: &CatalogDocuments,
        columns: Option<&PersonalColumns>,
    ) -> Self {
        let loaded = load(model, catalog.schema(), None, &LoadOptions::default());
        Self::of(loaded.ok().as_ref(), columns)
    }

    /// The marks of the loaded model `model`, as [`Self::build`] gives them; `None` for a model
    /// that does not load.
    pub(crate) fn of(model: Option<&Handle>, columns: Option<&PersonalColumns>) -> Self {
        let Some(Ok(document)) = model.map(dependencies) else {
            return Self::default();
        };
        let fields = document
            .fields
            .iter()
            .filter_map(|entry| {
                let name = entry.object.strip_prefix(FIELD)?;
                let inputs = entry
                    .physical_inputs
                    .iter()
                    .map(|input| (input.source.as_str(), input.column.as_str()));
                Some((name.to_owned(), reads_personal(inputs, columns)))
            })
            .collect();
        let metrics = document
            .metrics
            .iter()
            .filter_map(|entry| {
                let name = entry.object.strip_prefix(METRIC)?;
                let inputs = entry
                    .physical_inputs
                    .iter()
                    .map(|input| (input.source.as_str(), input.column.as_str()));
                Some((name.to_owned(), reads_personal(inputs, columns)))
            })
            .collect();
        Self { fields, metrics }
    }

    /// Whether the field `reference` is personal: also when the model has no such field
    /// (AUD-4.9). `reference` is `<dataset>.<field>` with the normalized names Menura writes in
    /// its `object` (PLN-7.2), such as `ORDERS.EMAIL`: Accipiter does not normalize names itself
    /// (PRI-5).
    #[must_use]
    pub fn is_personal_field(&self, reference: &str) -> bool {
        self.fields.get(reference).copied().unwrap_or(true)
    }

    /// Whether the metric `reference` is personal: also when the model has no such metric
    /// (AUD-4.9). `reference` is its normalized name as Menura writes it in its `object`
    /// (PLN-7.2), such as `REVENUE`.
    #[must_use]
    pub fn is_personal_metric(&self, reference: &str) -> bool {
        self.metrics.get(reference).copied().unwrap_or(true)
    }
}

/// Whether one of `inputs` is a personal column of `columns`, or cannot be determined not to be:
/// the columns were not read, or no manifest table has its `source` (AUD-4.5, AUD-4.9).
fn reads_personal<'a>(
    mut inputs: impl Iterator<Item = (&'a str, &'a str)>,
    columns: Option<&PersonalColumns>,
) -> bool {
    let Some(columns) = columns else {
        return true;
    };
    inputs.any(|(source, column)| match columns.of_table(source) {
        None => true,
        Some(personal) => {
            let column = normalized(column);
            personal.iter().any(|listed| normalized(listed) == column)
        }
    })
}

/// `column` without one pair of surrounding double quotes, with its ASCII letters lower-cased
/// (AUD-4.6).
fn normalized(column: &str) -> String {
    let unquoted = column
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(column);
    unquoted.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::normalized;

    #[test]
    fn aud_4_6_columns_match_without_quotes_and_case() {
        assert_eq!(normalized("\"Email\""), "email");
        assert_eq!(normalized("EMAIL"), "email");
        assert_eq!(normalized("email"), "email");
        assert_eq!(normalized("\"\"x\"\""), "\"x\"");
        assert_eq!(normalized("\"open"), "\"open");
        assert_eq!(normalized("É"), "É");
    }
}
