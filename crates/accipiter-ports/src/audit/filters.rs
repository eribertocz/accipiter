//! The members of `asked.filters` in the start record of a request (AUD-4.11, AUD-4.12): one
//! per comparison of the question's filters against values, as the compiler lists them, with
//! the value of each masked when the comparison reads personal data.

use serde_json::Value;

/// One member of `asked.filters`: one comparison of the question's filters against values
/// (AUD-4.11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedFilter {
    /// The fields the comparison reads, `<dataset>.<field>` as the compiler writes them, in its
    /// order; always written (AUD-4.2).
    pub fields: Vec<String>,
    /// The operator, as the compiler writes it; always written (AUD-4.2).
    pub operator: String,
    /// One item per bound parameter of the value side, in its order (AUD-4.11, AUD-4.12).
    pub values: Vec<FilterValue>,
    /// Whether the value side holds a literal written inline, which has no item in `values`
    /// (AUD-4.11).
    pub inlined: bool,
}

/// One item of `values` of a member of `asked.filters` (AUD-4.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterValue {
    /// The value of the parameter as bound, in the encoding of the plan.
    Bound(Value),
    /// The mark `"<masked>"`: the comparison reads a personal field, or one that cannot be
    /// determined (AUD-4.1, AUD-4.12).
    Masked,
}

impl FilterValue {
    /// The mark written instead of a masked value (AUD-4.1).
    pub const MASK: &'static str = "<masked>";

    /// The item as the audit record writes it: the bound value, or the mark `"<masked>"`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Bound(value) => value.clone(),
            Self::Masked => Value::String(Self::MASK.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_4_1_a_masked_value_is_written_as_the_mark() {
        assert_eq!(FilterValue::Masked.to_json(), Value::from("<masked>"));
        assert_eq!(
            FilterValue::Bound(Value::from("North")).to_json(),
            Value::from("North")
        );
    }
}
