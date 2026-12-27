//! The headers in which a request repeats its version, its method and its tool, compared with its
//! body (MCP-2.2, check 7 of MCP-2.2a).

use accipiter_contracts::base64::{self, Encoding};
use axum::http::HeaderMap;

use crate::message::ProtocolRequest;
use crate::methods::Method;
use crate::protocol_error::ProtocolError;

/// The header with the version of the protocol.
const VERSION: &str = "MCP-Protocol-Version";

/// The header with the method.
const METHOD: &str = "Mcp-Method";

/// The header with the name of the tool.
const NAME: &str = "Mcp-Name";

/// The headers of the protocol, which a preflight allows too (MCP-2.5).
pub(crate) const PROTOCOL_HEADERS: [&str; 3] = [VERSION, METHOD, NAME];

/// What surrounds the Base64 of a name that a header cannot carry as it is.
const ENCODED: (&str, &str) = ("=?base64?", "?=");

/// Checks that `headers` say what the body of `request` says, whose version is `version`.
pub(crate) fn check(
    headers: &HeaderMap,
    request: &ProtocolRequest,
    version: &str,
) -> Result<(), ProtocolError> {
    let names_its_tool = || {
        let name = only(headers, NAME).and_then(decoded);
        name.is_some() && name.as_deref() == request.tool_name()
    };
    let calls_a_tool = Method::of(&request.method) == Some(Method::CallTool);
    let matches = only(headers, VERSION) == Some(version)
        && only(headers, METHOD) == Some(request.method.as_str())
        && (!calls_a_tool || names_its_tool());
    if matches {
        Ok(())
    } else {
        Err(ProtocolError::HeaderMismatch)
    }
}

/// The value of the header `name`, when there is exactly one and it is text.
fn only<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok(),
        _ => None,
    }
}

/// The name that `value` carries: the text whose UTF-8 is in Base64 between the marks of the
/// protocol, or `value` itself without them. `None` when what is between the marks is not that.
fn decoded(value: &str) -> Option<String> {
    let (start, end) = ENCODED;
    let encoded = value
        .strip_prefix(start)
        .and_then(|rest| rest.strip_suffix(end));
    match encoded {
        Some(encoded) => {
            let bytes = base64::decode(encoded, Encoding::StandardPadded)?;
            String::from_utf8(bytes).ok()
        }
        None => Some(value.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_2_2_a_name_in_base64_is_decoded() {
        assert_eq!(decoded("query").as_deref(), Some("query"));
        assert_eq!(decoded("=?base64?cXVlcnk=?=").as_deref(), Some("query"));
        assert_eq!(decoded("=?base64?w7E=?=").as_deref(), Some("ñ"));
        assert_eq!(
            decoded("=?base64?cXVlcnk=").as_deref(),
            Some("=?base64?cXVlcnk=")
        );
        for invalid in ["=?base64?cXVlcnk?=", "=?base64?*?=", "=?base64?/w==?="] {
            assert_eq!(decoded(invalid), None, "{invalid}");
        }
    }
}
