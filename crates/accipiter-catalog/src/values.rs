//! The question "values of a field" asks the compiler: the wide-table form with that field as
//! its only dimension (DIS-5.3a, DIS-5.3b).
//!
//! The text of the user enters the question in one place, inside a text literal whose quotes are
//! doubled, which the compiler turns into a bound parameter. Their filter goes unread, as one
//! more entry of `filters` (PRI-5). The names of the field come from its entry of the catalog.

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{ValuesAsked, ValuesQuestions, ValuesRefusal};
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
        let mut extension = json!({
            "namespace": "menura",
            "version": 1,
            "order_by": [{ "output": field.name, "direction": "asc", "nulls": "last" }],
            "limit": asked.limit,
        });
        if !narrowings.is_empty()
            && let Value::Object(members) = &mut extension
        {
            members.insert("filters".to_owned(), json!(narrowings));
        }
        let question = json!({
            "dimensions": [reference],
            "nonportable_extensions": [{ "vendor_name": "COMMON", "data": extension }],
        });
        match question {
            Value::Object(question) => Ok(RequestForm::Query(question)),
            _ => Err(ValuesRefusal::Unreadable),
        }
    }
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
        let name = field
            .described
            .reference
            .as_str()
            .strip_prefix(dataset.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .ok_or(ValuesRefusal::Unreadable)?;
        Ok(Self {
            dataset: dataset.as_str(),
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
