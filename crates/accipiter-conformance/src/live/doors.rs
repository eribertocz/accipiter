//! The translation of a call to the protocol of each door, and of its answer back (CFS-3.2).

use serde_json::{Map, Value, json};

use super::configuration::Ports;
use super::http::{Answer, Request, send};
use crate::case::Door;
use crate::failure::Failure;
use crate::functions::Function;

/// The version of the protocol of the MCP door (MCP-2.2).
const PROTOCOL_VERSION: &str = "2026-07-28";

/// The argument that carries the session ticket, which the API door reads in a header.
const SESSION: &str = "session";

/// What the API door adds to the document of an error (ERR-3.1).
const PROBLEM_MEMBERS: [&str; 3] = ["type", "title", "status"];

/// The media type of an error.
const PROBLEM: &str = "application/problem+json";

/// The answer of a door to a call, in the terms of the core.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// The answer as it arrived.
    pub answer: Answer,
    /// The document of the function, or that of the error, the same at every door.
    pub document: Value,
    /// The code and the class of the error, if it is one.
    pub error: Option<(String, String)>,
}

impl Reply {
    /// The identifier of the request, from the header or else the document.
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        let header = self.answer.header("accipiter-request-id");
        header.or_else(|| self.document.get("request_id")?.as_str())
    }

    /// Whether it is an error that the door answers with an HTTP status of its own.
    #[must_use]
    pub fn is_problem(&self) -> bool {
        is_problem(&self.answer)
    }
}

/// The audience of the tokens for `door`.
#[must_use]
pub fn audience(door: Door, ports: Ports) -> String {
    match door {
        Door::Mcp => format!("http://localhost:{}/mcp", ports.mcp),
        Door::Api | Door::Sql => format!("https://localhost:{}", ports.api),
    }
}

/// Calls `function` with `arguments` through `door`, with `token` if there is one.
///
/// # Errors
///
/// [`Failure`] when the door does not exist, does not answer, or answers in another form than its
/// protocol states.
pub fn call(
    door: Door,
    ports: Ports,
    function: &Function,
    arguments: &Map<String, Value>,
    token: Option<&str>,
) -> Result<Reply, Failure> {
    let (port, mut request) = match door {
        Door::Api => (ports.api, api_request(function, arguments.clone())),
        Door::Mcp => (ports.mcp, tool_request(function, arguments)),
        Door::Sql => return Err(Failure::new("call the SQL door", "it does not exist yet")),
    };
    if let Some(token) = token {
        let bearer = format!("Bearer {token}");
        request.headers.push(("Authorization", bearer));
    }
    let answer = send(port, &request)?;
    let read = if door == Door::Mcp && !is_problem(&answer) {
        tool_reply(&answer)
    } else {
        api_reply(&answer)
    };
    let (document, error) = read.ok_or_else(|| {
        let status = answer.status;
        Failure::new("read the answer", format!("{status}, not of the protocol"))
    })?;
    Ok(Reply {
        answer,
        document,
        error,
    })
}

/// The request of `function` at the API door: the ticket in its header, the arguments that the
/// path names in it, and the others in the query string or, for a `POST`, in the body.
fn api_request(function: &Function, mut arguments: Map<String, Value>) -> Request {
    let mut headers = Vec::new();
    if let Some(ticket) = arguments.remove(SESSION) {
        headers.push(("Accipiter-Session", plain(&ticket)));
    }
    let mut path = String::new();
    for part in function.path.split_inclusive(['{', '}']) {
        match part.strip_suffix('}') {
            Some(name) => {
                let value = arguments.remove(name).unwrap_or_default();
                path.push_str(&escaped(&plain(&value)));
            }
            None => path.push_str(part.trim_end_matches('{')),
        }
    }
    let body = if function.method == "POST" {
        api_body(function, arguments)
    } else {
        for (index, (name, value)) in arguments.iter().enumerate() {
            path.push(if index == 0 { '?' } else { '&' });
            path.push_str(&[escaped(name), escaped(&plain(value))].join("="));
        }
        None
    };
    Request {
        method: function.method,
        path,
        headers,
        body,
    }
}

/// The body of a `POST`. Every question in it takes what its contract requires of a request,
/// unless the case gives it.
fn api_body(function: &Function, mut arguments: Map<String, Value>) -> Option<String> {
    if function.name == "query" {
        complete(&mut arguments, "json");
    }
    // An export is of an Arrow result (JOB-5.1).
    let format = if function.name == "create_export" {
        "arrow"
    } else {
        "json"
    };
    if let Some(Value::Object(question)) = arguments.get_mut("request") {
        complete(question, format);
    }
    if let Some(Value::Array(questions)) = arguments.get_mut("requests") {
        let questions = questions.iter_mut().filter_map(Value::as_object_mut);
        questions.for_each(|question| complete(question, format));
    }
    (!arguments.is_empty()).then(|| Value::Object(arguments).to_string())
}

/// Gives `question` the members that its contract requires and it does not have, the
/// `result_format` being `format`.
fn complete(question: &mut Map<String, Value>, format: &str) {
    for (name, value) in [
        ("contract", "accipiter.request"),
        ("contract_version", "1.0.0"),
        ("result_format", format),
    ] {
        question
            .entry(name)
            .or_insert_with(|| Value::String(value.to_owned()));
    }
}

/// `value` as a header, a path or a query string writes it.
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// `text` with every byte that is not unreserved in percent-encoding (RFC 3986, section 2.3).
fn escaped(text: &str) -> String {
    let byte = |byte: u8| match byte {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(byte).collect()
}

/// The request of the tool of `function` at the MCP door.
fn tool_request(function: &Function, arguments: &Map<String, Value>) -> Request {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": function.name,
            "arguments": arguments,
            "_meta": {
                "io.modelcontextprotocol/clientCapabilities": {},
                "io.modelcontextprotocol/protocolVersion": PROTOCOL_VERSION,
            },
        },
    });
    Request {
        method: "POST",
        path: "/mcp".to_owned(),
        headers: vec![
            ("Accept", "application/json, text/event-stream".to_owned()),
            ("MCP-Protocol-Version", PROTOCOL_VERSION.to_owned()),
            ("Mcp-Method", "tools/call".to_owned()),
            ("Mcp-Name", function.name.to_owned()),
        ],
        body: Some(body.to_string()),
    }
}

fn is_problem(answer: &Answer) -> bool {
    answer.header("content-type") == Some(PROBLEM)
}

/// A document, with the code and the class of the error that it states.
type Read = (Value, Option<(String, String)>);

/// What the answer of the API door says. A signed receipt is the member `receipt` of a document,
/// as at the MCP door, and an error is its document without what the form of a problem adds,
/// whose status is that of the answer.
fn api_reply(answer: &Answer) -> Option<Read> {
    if answer.header("content-type") == Some("application/jose") {
        let receipt = std::str::from_utf8(&answer.body).ok()?;
        return Some((json!({ "receipt": receipt }), None));
    }
    if answer.body.is_empty() {
        return (answer.status == 204).then_some((Value::Null, None));
    }
    let mut document: Value = serde_json::from_slice(&answer.body).ok()?;
    if !is_problem(answer) {
        return [200, 202]
            .contains(&answer.status)
            .then_some((document, None));
    }
    let members = document.as_object_mut()?;
    if members.get("status")?.as_u64() != Some(u64::from(answer.status)) {
        return None;
    }
    members.retain(|name, _| !PROBLEM_MEMBERS.contains(&name.as_str()));
    let error = error_of(&document)?;
    Some((document, Some(error)))
}

/// What the answer of the MCP door to a call says.
fn tool_reply(answer: &Answer) -> Option<Read> {
    let message: Value = serde_json::from_slice(&answer.body).ok()?;
    let result = message.get("result")?;
    let document = result.get("structuredContent")?.clone();
    if result.get("isError") != Some(&Value::Bool(true)) {
        return Some((document, None));
    }
    let error = error_of(&document)?;
    Some((document, Some(error)))
}

/// The code and the class that the document of an error states.
fn error_of(document: &Value) -> Option<(String, String)> {
    let text = |name| document.get(name)?.as_str().map(str::to_owned);
    Some((text("code")?, text("class")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::function;

    fn request(name: &str, arguments: &Value) -> Request {
        let arguments = arguments.as_object().unwrap().clone();
        api_request(function(name).unwrap(), arguments)
    }

    #[test]
    fn cfs_3_2_each_question_of_a_body_has_what_its_contract_requires() {
        let body = |name, arguments: Value| -> Value {
            serde_json::from_str(&request(name, &arguments).body.unwrap()).unwrap()
        };
        let whole = |format: &str| json!({"contract": "accipiter.request", "contract_version": "1.0.0", "result_format": format});
        let batch = body(
            "create_batch",
            json!({"requests": [{}, {"result_format": "arrow"}]}),
        );
        assert_eq!(batch, json!({"requests": [whole("json"), whole("arrow")]}));
        let pages = body("create_pages", json!({"request": {}, "page_rows": 1}));
        assert_eq!(pages, json!({"request": whole("json"), "page_rows": 1}));
        let export = body("create_export", json!({"request": {}, "format": "csv"}));
        assert_eq!(export, json!({"request": whole("arrow"), "format": "csv"}));
    }

    #[test]
    fn cfs_3_2_the_arguments_go_where_the_route_takes_them() {
        let asked = request("get_page", &json!({"id": "a", "n": 2}));
        assert_eq!(
            (asked.method, asked.path.as_str()),
            ("GET", "/v1/pages/a/2")
        );
        let asked = request("get_receipt", &json!({"request_id": "a/b"}));
        assert_eq!(
            (asked.method, asked.path.as_str()),
            ("GET", "/v1/receipts/a%2Fb")
        );
        let asked = request(
            "list_catalog",
            &json!({"limit": 2, "view": "list", "session": "T"}),
        );
        assert_eq!(asked.path, "/v1/catalog?limit=2&view=list");
        assert_eq!(asked.headers, [("Accipiter-Session", "T".to_owned())]);
        assert_eq!(asked.body, None);
        assert_eq!(request("open_session", &json!({})).body, None);
        let asked = request("query", &json!({"sql": "x", "result_format": "arrow"}));
        let body: Value = serde_json::from_str(&asked.body.unwrap()).unwrap();
        let expected = json!({"contract": "accipiter.request", "contract_version": "1.0.0",
                              "result_format": "arrow", "sql": "x"});
        assert_eq!(body, expected);
    }

    #[test]
    fn cfs_3_8_an_error_has_the_same_document_at_both_doors() {
        let document = json!({"code": "CODE_X", "class": "gone", "request_id": "r"});
        let answer = |status, kind: &str, body: &Value| Answer {
            status,
            headers: vec![("content-type".to_owned(), kind.to_owned())],
            body: body.to_string().into_bytes(),
        };
        let mut problem = document.clone();
        problem["status"] = json!(410);
        problem["title"] = json!("Gone");
        problem["type"] = json!("urn:accipiter:error:CODE_X");
        let error = Some(("CODE_X".to_owned(), "gone".to_owned()));
        let expected = Some((document.clone(), error));
        assert_eq!(api_reply(&answer(410, PROBLEM, &problem)), expected);
        // A status other than the one of the document is not an answer of the door.
        assert_eq!(api_reply(&answer(400, PROBLEM, &problem)), None);
        let message = json!({"result": {"isError": true, "structuredContent": document}});
        assert_eq!(
            tool_reply(&answer(200, "application/json", &message)),
            expected
        );
    }
}
