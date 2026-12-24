//! The question "values of a field" asks the compiler: the wide-table form with that field as
//! its only dimension (DIS-5.3a, DIS-5.3b).
//!
//! The text of the user enters the question in one place, inside a text literal whose quotes are
//! doubled, which the compiler turns into a bound parameter. Their filter goes unread, as one
//! more entry of `filters` (PRI-5). The names of the field come from its entry of the catalog.

use accipiter_contracts::documents::catalog::{DatasetField, Described};
use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{FieldValueList, ValuesAsked, ValuesQuestions, ValuesRefusal};
use serde_json::{Value, json};

use crate::description::Description;

/// The kind of the logical type whose values can be narrowed by a text (DIS-5.3b).
const TEXT: &str = "text";

/// Writes the questions of "values of a field".
#[derive(Debug, Clone, Copy, Default)]
pub struct FieldQuestions;

impl ValuesQuestions for FieldQuestions {
    fn question(
        &self,
        description: &[u8],
        asked: &ValuesAsked,
    ) -> Result<RequestForm, ValuesRefusal> {
        let description = Description::read(description).ok_or(ValuesRefusal::Unreadable)?;
        let field = Field::find(&description, &asked.field)?;
        if asked.contains.is_some() && !field.is_text {
            return Err(ValuesRefusal::ContainsNotText);
        }
        let reference = field.delimited();
        let narrowings: Vec<String> = asked
            .contains
            .iter()
            .map(|text| contains(&reference, text))
            .chain(asked.filter.clone())
            .collect();
        field.question(asked.limit, &narrowings)
    }
}

/// The list of at most `limit` values of `field`, a field of the dataset `dataset`, for the
/// search by value (DIS-9.4). `None` when its reference is not the one of a field of `dataset`,
/// which a description never holds.
pub(crate) fn value_list(
    dataset: &Described,
    field: &DatasetField,
    limit: u32,
) -> Option<FieldValueList> {
    let dataset = dataset.reference.as_str();
    let field = Field::of(dataset, field)?;
    if !field.is_text {
        return Some(FieldValueList::OtherType);
    }
    Some(FieldValueList::Text {
        dataset: dataset.to_owned(),
        question: field.question(limit, &[]).ok()?,
    })
}

/// A field of the catalog of the user.
struct Field<'a> {
    /// The normalized name of its dataset.
    dataset: &'a str,
    /// Its own normalized name.
    name: &'a str,
    is_text: bool,
}

impl<'a> Field<'a> {
    /// The question whose rows are at most `limit` values of the field, in their order, narrowed
    /// by the conditions `narrowings`.
    fn question(&self, limit: u32, narrowings: &[String]) -> Result<RequestForm, ValuesRefusal> {
        let mut extension = json!({
            "namespace": "menura",
            "version": 1,
            "order_by": [{ "output": self.name, "direction": "asc", "nulls": "last" }],
            "limit": limit,
        });
        if !narrowings.is_empty()
            && let Value::Object(members) = &mut extension
        {
            members.insert("filters".to_owned(), json!(narrowings));
        }
        let question = json!({
            "dimensions": [self.delimited()],
            "nonportable_extensions": [{ "vendor_name": "COMMON", "data": extension }],
        });
        match question {
            Value::Object(question) => Ok(RequestForm::Query(question)),
            _ => Err(ValuesRefusal::Unreadable),
        }
    }

    /// The field whose reference is `reference`, byte for byte. Its own name is what follows the
    /// name of its dataset, never what follows a dot: a name may hold one.
    fn find(description: &'a Description, reference: &str) -> Result<Self, ValuesRefusal> {
        let (dataset, field) = description
            .datasets
            .iter()
            .flat_map(|dataset| {
                let fields = dataset.fields.iter().flatten();
                fields.map(move |field| (&dataset.described.reference, field))
            })
            .find(|(_, field)| field.described.reference.as_str() == reference)
            .ok_or(ValuesRefusal::NotFound)?;
        Self::of(dataset.as_str(), field).ok_or(ValuesRefusal::Unreadable)
    }

    /// `field`, a field of `dataset`.
    fn of(dataset: &'a str, field: &'a DatasetField) -> Option<Self> {
        let name = field
            .described
            .reference
            .as_str()
            .strip_prefix(dataset)
            .and_then(|rest| rest.strip_prefix('.'))?;
        Some(Self {
            dataset,
            name,
            is_text: field.logical_type.kind.as_str() == TEXT,
        })
    }

    /// The reference of the field in delimited identifiers, which the compiler compares exactly.
    fn delimited(&self) -> String {
        format!("{}.{}", quoted(self.dataset, '"'), quoted(self.name, '"'))
    }
}

/// The condition that the text of the field `reference` contains `text` in any case.
fn contains(reference: &str, text: &str) -> String {
    format!(
        "CONTAINS(LOWER({reference}), LOWER({}))",
        quoted(text, '\'')
    )
}

/// `text` between two `quote`, with every `quote` inside it doubled.
fn quoted(text: &str, quote: char) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push(quote);
    for character in text.chars() {
        if character == quote {
            quoted.push(quote);
        }
        quoted.push(character);
    }
    quoted.push(quote);
    quoted
}

#[cfg(test)]
mod tests;
