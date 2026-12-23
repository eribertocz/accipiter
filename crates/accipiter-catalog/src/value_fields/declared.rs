//! The list `value_search_fields` of the configuration (DIS-9.1, DIS-9.2a).

use std::collections::BTreeSet;

/// The longest name of a dataset or of a field, in characters: no model has a longer one.
const MAX_NAME_CHARACTERS: usize = 128;

/// The references of the declared fields, in the order of the configuration: each could be that
/// of a field in some model, and none is written twice. No field is declared by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredFields(Vec<String>);

/// The list holds a text that cannot be the reference of a field in any model, or one written
/// twice: Accipiter does not start, with `ACC_DIS_VALUE_SEARCH_FIELD_INVALID` (DIS-9.2a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidFields;

impl DeclaredFields {
    /// The fields `references`.
    ///
    /// # Errors
    ///
    /// [`InvalidFields`] when one is not `<dataset>.<field>` or is written twice.
    pub fn new(references: Vec<String>) -> Result<Self, InvalidFields> {
        let different: BTreeSet<_> = references.iter().collect();
        let repeated = different.len() < references.len();
        if repeated || !references.iter().all(|text| is_reference(text)) {
            return Err(InvalidFields);
        }
        Ok(Self(references))
    }

    /// The references, in the order of the configuration.
    #[must_use]
    pub fn references(&self) -> &[String] {
        &self.0
    }

    /// Whether `reference` is one of them.
    pub(super) fn contains(&self, reference: &str) -> bool {
        self.0.iter().any(|declared| declared == reference)
    }
}

/// Whether `text` has exactly two parts, each a well-formed name.
fn is_reference(text: &str) -> bool {
    let parts: Vec<_> = text.split('.').collect();
    parts.len() == 2 && parts.into_iter().all(is_name)
}

/// Whether `text` can be the name of a dataset or of a field: 1 to 128 characters, none of them
/// a control character.
fn is_name(text: &str) -> bool {
    let length = text.chars().count();
    (1..=MAX_NAME_CHARACTERS).contains(&length) && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(texts: &[&str]) -> Result<DeclaredFields, InvalidFields> {
        DeclaredFields::new(texts.iter().map(|text| (*text).to_owned()).collect())
    }

    #[test]
    fn dis_9_2a_a_text_that_is_no_reference_in_any_model_or_is_repeated_is_invalid() {
        let long = format!("GEOGRAPHY.{}", "N".repeat(129));
        for texts in [
            &["GEOGRAPHY"][..],
            &[""],
            &["GEOGRAPHY."],
            &[".ZONE"],
            &["A.B.C"],
            &["GEOGRAPHY.ZO\nNE"],
            &[&long],
            &["GEOGRAPHY.ZONE", "GEOGRAPHY.NAME", "GEOGRAPHY.ZONE"],
        ] {
            assert_eq!(declared(texts), Err(InvalidFields), "{texts:?}");
        }
    }

    #[test]
    fn dis_9_1_the_declared_fields_keep_the_order_of_the_configuration() {
        let texts = ["ZONES.Seg Ment", "AREAS.NAME", "zones.name", "ZONES.NAME"];
        assert_eq!(declared(&texts).unwrap().references(), texts);
        assert_eq!(declared(&[]), Ok(DeclaredFields::default()));
    }
}
