//! The names of the fields of a query string or of an `application/x-www-form-urlencoded`
//! body (WHATWG URL, section 5.1).

/// The decoded names of the fields of `text`, in order. Empty fields are skipped.
pub(crate) fn field_names(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split('&')
        .filter(|field| !field.is_empty())
        .map(|field| decode(field.split('=').next().unwrap_or_default()))
}

/// The decoded name and value of each field of `text`, in order. Empty fields are skipped; a
/// field without `=` has an empty value.
pub(crate) fn fields(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.split('&')
        .filter(|field| !field.is_empty())
        .map(|field| {
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            (decode(name), decode(value))
        })
}

/// Whether `query` has a field that `declared` does not name (API-2.5).
pub(crate) fn has_unknown_field(query: Option<&str>, declared: &[&str]) -> bool {
    query.is_some_and(|query| field_names(query).any(|name| !declared.contains(&name.as_str())))
}

/// Decodes `+` as a space and `%XX` as its byte. A `%` without two hexadecimal digits stays as
/// it is; bytes that are not UTF-8 are replaced.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let escaped = (byte == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok());
        match (byte, escaped) {
            (b'%', Some(value)) => {
                decoded.push(value);
                index += 3;
            }
            (b'+', _) => {
                decoded.push(b' ');
                index += 1;
            }
            _ => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_2_5_a_field_not_declared_is_unknown() {
        assert!(!has_unknown_field(None, &[]));
        assert!(!has_unknown_field(Some(""), &[]));
        assert!(!has_unknown_field(Some("page=2"), &["page"]));
        assert!(has_unknown_field(Some("page=2&session=abc"), &["page"]));
        assert!(has_unknown_field(Some("session=abc"), &[]));
    }

    #[test]
    fn aud_8_2a_fields_are_decoded_with_their_values() {
        let read: Vec<(String, String)> = fields("from=2026-11-28T00%3A00%3A00Z&&limit").collect();
        assert_eq!(
            read,
            [
                ("from".to_owned(), "2026-11-28T00:00:00Z".to_owned()),
                ("limit".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn idn_1_5_field_names_are_decoded() {
        let names: Vec<String> =
            field_names("a=1&&access%5Ftoken=x&b&c+d=2&%zz=3&e%2&%+1").collect();
        assert_eq!(
            names,
            ["a", "access_token", "b", "c d", "%zz", "e%2", "% 1"]
        );
    }
}
