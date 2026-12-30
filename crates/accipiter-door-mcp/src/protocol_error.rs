//! The JSON-RPC errors of the protocol, with their HTTP status, their fixed text and what the
//! audit log says of them (MCP-2.2a, MCP-2.2b, MCP-5.4).

use accipiter_contracts::documents::error::ErrorClass;
use accipiter_http::responses::json_response;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

/// The one version of the protocol the door speaks (MCP-2.2).
pub(crate) const PROTOCOL_VERSION: &str = "2026-07-28";

/// The most characters of the version of a client that an answer repeats (MCP-2.2a).
const MAXIMUM_REPEATED: usize = 64;

/// An error of the protocol, by the check of MCP-2.2a that fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProtocolError {
    /// The body is not JSON (check 5).
    ParseError,
    /// The body is not one JSON-RPC 2.0 request (check 5).
    InvalidRequest,
    /// `_meta` lacks what the protocol requires, or the tool does not exist (checks 6 and 10).
    InvalidParams,
    /// The arguments do not meet the schema of the tool (check 12).
    InvalidArguments {
        /// The JSON Pointer of what does not, which stops at a member that the schema declares.
        location: String,
    },
    /// A header is missing or does not match the body (check 7).
    HeaderMismatch,
    /// The version of the protocol is another one (check 8).
    UnsupportedVersion {
        /// The version the client asked for.
        requested: String,
    },
    /// The door does not know the method (check 9).
    MethodNotFound,
}

impl ProtocolError {
    /// The code of the JSON-RPC error.
    pub(crate) const fn code(&self) -> i64 {
        match self {
            Self::ParseError => -32700,
            Self::InvalidRequest => -32600,
            Self::MethodNotFound => -32601,
            Self::InvalidParams | Self::InvalidArguments { .. } => -32602,
            Self::HeaderMismatch => -32020,
            Self::UnsupportedVersion { .. } => -32022,
        }
    }

    /// The code as the record of the rejection says it (MCP-2.2b, IDN-11.8).
    pub(crate) const fn recorded_code(&self) -> &'static str {
        match self {
            Self::ParseError => "-32700",
            Self::InvalidRequest => "-32600",
            Self::MethodNotFound => "-32601",
            Self::InvalidParams | Self::InvalidArguments { .. } => "-32602",
            Self::HeaderMismatch => "-32020",
            Self::UnsupportedVersion { .. } => "-32022",
        }
    }

    /// The fixed text of the error, which repeats nothing of the client (MCP-5.4).
    const fn message(&self) -> &'static str {
        match self {
            Self::ParseError => "Parse error",
            Self::InvalidRequest => "Invalid Request",
            Self::MethodNotFound => "Method not found",
            Self::InvalidParams | Self::InvalidArguments { .. } => "Invalid params",
            Self::HeaderMismatch => "Header mismatch",
            Self::UnsupportedVersion { .. } => "Unsupported protocol version",
        }
    }

    /// The HTTP status of the answer (MCP-2.2a).
    const fn status(&self) -> StatusCode {
        match self {
            Self::MethodNotFound => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_REQUEST,
        }
    }

    /// The class the request count gives the answer (OPS-5.4).
    const fn class(&self) -> ErrorClass {
        match self {
            Self::MethodNotFound => ErrorClass::NotFound,
            _ => ErrorClass::InvalidRequest,
        }
    }

    /// What the error says besides its text.
    fn data(&self) -> Option<Value> {
        match self {
            Self::UnsupportedVersion { requested } => {
                Some(json!({"requested": repeated(requested), "supported": [PROTOCOL_VERSION]}))
            }
            Self::InvalidArguments { location } => Some(json!({"location": location})),
            _ => None,
        }
    }

    /// The answer to the request `id`, `null` when its identifier could not be read.
    pub(crate) fn response(&self, id: &Value) -> Response {
        let mut error = Map::new();
        error.insert("code".to_owned(), json!(self.code()));
        error.insert("message".to_owned(), json!(self.message()));
        if let Some(data) = self.data() {
            error.insert("data".to_owned(), data);
        }
        let body = json!({"error": error, "id": id, "jsonrpc": "2.0"});
        let mut response = json_response(self.status(), &body);
        response.extensions_mut().insert(self.class());
        response
    }
}

/// What an answer repeats of the version `requested`: all of it when it is short visible ASCII
/// text, and nothing otherwise (MCP-2.2a).
fn repeated(requested: &str) -> &str {
    let visible = requested.bytes().all(|byte| byte.is_ascii_graphic());
    if visible && requested.len() <= MAXIMUM_REPEATED {
        requested
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_2_2a_only_a_short_visible_version_is_repeated() {
        let longest = "9".repeat(64);
        for text in ["2025-11-25", "", longest.as_str(), "<b>!~"] {
            assert_eq!(repeated(text), text);
        }
        let longer = "9".repeat(65);
        for text in [longer.as_str(), "2025 11 25", "2025\n", "versión"] {
            assert_eq!(repeated(text), "", "{text}");
        }
    }

    /// One error of each kind.
    fn every() -> [ProtocolError; 7] {
        [
            ProtocolError::ParseError,
            ProtocolError::InvalidRequest,
            ProtocolError::InvalidParams,
            ProtocolError::InvalidArguments {
                location: String::new(),
            },
            ProtocolError::HeaderMismatch,
            ProtocolError::UnsupportedVersion {
                requested: String::new(),
            },
            ProtocolError::MethodNotFound,
        ]
    }

    #[test]
    fn mcp_2_2b_the_recorded_code_is_the_code_as_text() {
        for error in every() {
            assert_eq!(error.recorded_code(), error.code().to_string());
        }
    }

    #[test]
    fn mcp_6_4_no_code_of_accipiter_is_in_the_range_of_the_protocol() {
        let reserved = -32099..=-32020;
        // The two of the range are those the protocol defines; the door invents none.
        let codes = every().map(|error| error.code());
        let of_protocol: Vec<_> = codes
            .iter()
            .filter(|code| reserved.contains(*code))
            .collect();
        assert_eq!(of_protocol, [&-32020, &-32022]);
        for code in accipiter_contracts::codes::ErrorCode::ALL {
            assert!(code.text().starts_with("ACC_"), "{}", code.text());
            assert!(code.text().parse::<i64>().is_err(), "{}", code.text());
        }
    }
}
