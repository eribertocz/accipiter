//! A request to the door, and what is wrong with it: each row of MCP-2.2a.

use axum::http::Request;
use serde_json::{Map, Value, json};

use super::{CAPABILITIES_MEMBER, MCP_TOKEN, VERSION, VERSION_MEMBER, token_with};
use accipiter_core::Scope;

/// The status and the code of an answer.
pub type Answered = (u16, String);

/// A request to `POST /mcp`, valid until a test changes it.
#[derive(Clone, Debug)]
pub struct Ask {
    pub http_method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub method: String,
    pub params: Map<String, Value>,
    /// What replaces the body made of `method` and `params`.
    pub body: Option<String>,
    /// How many spaces follow the body.
    pub padding: usize,
}

impl Ask {
    /// A valid request of `method` with the parameters `params`, besides its `_meta`.
    pub fn new(method: &str, params: Value) -> Self {
        let Value::Object(mut params) = params else {
            panic!("the parameters are an object");
        };
        let meta = json!({VERSION_MEMBER: VERSION, CAPABILITIES_MEMBER: {}});
        params.insert("_meta".to_owned(), meta);
        let mut headers = vec![
            ("authorization", format!("Bearer {MCP_TOKEN}")),
            ("content-type", "application/json".to_owned()),
            ("mcp-protocol-version", VERSION.to_owned()),
            ("mcp-method", method.to_owned()),
        ];
        if let Some(name) = params.get("name").and_then(Value::as_str) {
            headers.push(("mcp-name", name.to_owned()));
        }
        Self {
            http_method: "POST".to_owned(),
            target: "/mcp".to_owned(),
            headers: headers
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
            method: method.to_owned(),
            params,
            body: None,
            padding: 0,
        }
    }

    /// A valid call of the tool `name` with `arguments`.
    pub fn call(name: &str, arguments: Value) -> Self {
        let mut params = json!({"name": name});
        params["arguments"] = arguments;
        Self::new("tools/call", params)
    }

    /// The same request with the token `token`.
    #[must_use]
    pub fn with_token(self, token: &str) -> Self {
        self.with_header("authorization", &format!("Bearer {token}"))
    }

    /// The same request with the header `name`, in place of any other one of that name.
    #[must_use]
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self = self.without_header(name);
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The same request without the header `name`.
    #[must_use]
    pub fn without_header(mut self, name: &str) -> Self {
        self.headers.retain(|(other, _)| other != name);
        self
    }

    /// The same request with the member `name` of `_meta`, or without it.
    #[must_use]
    pub fn with_meta(mut self, name: &str, value: Option<Value>) -> Self {
        let meta = self.params["_meta"].as_object_mut().unwrap();
        match value {
            Some(value) => meta.insert(name.to_owned(), value),
            None => meta.remove(name),
        };
        self
    }

    /// The same request with the body `body`.
    #[must_use]
    pub fn with_body(mut self, body: &str) -> Self {
        self.body = Some(body.to_owned());
        self
    }

    /// The HTTP request.
    pub fn request(&self) -> Request<String> {
        let made = || {
            let (method, params) = (&self.method, &self.params);
            json!({"id": 7, "jsonrpc": "2.0", "method": method, "params": params}).to_string()
        };
        let mut body = self.body.clone().unwrap_or_else(made);
        body.push_str(&" ".repeat(self.padding));
        let mut request = Request::builder()
            .method(self.http_method.as_str())
            .uri(&self.target)
            .header("host", "accipiter.test.example");
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        request.body(body).unwrap()
    }
}

/// What can be wrong with a request, by the rows of MCP-2.2a, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Row {
    Origin,
    Token,
    Path,
    HttpMethod,
    QueryString,
    MediaType,
    Size,
    Json,
    Request,
    Meta,
    Headers,
    Version,
    Method,
    Tool,
    Scope,
    Arguments,
}

impl Row {
    /// Every row, in its order.
    pub const ALL: [Self; 16] = [
        Self::Origin,
        Self::Token,
        Self::Path,
        Self::HttpMethod,
        Self::QueryString,
        Self::MediaType,
        Self::Size,
        Self::Json,
        Self::Request,
        Self::Meta,
        Self::Headers,
        Self::Version,
        Self::Method,
        Self::Tool,
        Self::Scope,
        Self::Arguments,
    ];

    /// Makes `ask`, a call of `query`, fail this check too.
    pub fn spoil(self, ask: Ask) -> Ask {
        let mut ask = ask;
        match self {
            Self::Origin => return ask.with_header("origin", "https://attacker.example"),
            Self::Token => return ask.without_header("authorization"),
            Self::Path => ask.target = ask.target.replace("/mcp", "/other"),
            Self::HttpMethod => ask.http_method = "PUT".to_owned(),
            Self::QueryString => ask.target.push_str("?a=1"),
            Self::MediaType => return ask.with_header("content-type", "text/plain"),
            Self::Size => ask.padding = 1024 * 1024,
            Self::Json => return ask.with_body("{"),
            Self::Request => return ask.with_body("[]"),
            Self::Meta => return ask.with_meta(CAPABILITIES_MEMBER, None),
            Self::Headers => return ask.with_header("mcp-method", "tools/list"),
            Self::Version => {
                let other = "2025-11-25";
                let ask = ask.with_meta(VERSION_MEMBER, Some(json!(other)));
                return ask.with_header("mcp-protocol-version", other);
            }
            Self::Method => {
                ask.method = "resources/list".to_owned();
                return ask.with_header("mcp-method", "resources/list");
            }
            Self::Tool => {
                ask.params.insert("name".to_owned(), json!("no_such_tool"));
                return ask.with_header("mcp-name", "no_such_tool");
            }
            Self::Scope => return ask.with_token(&token_with(&[Scope::Discover])),
            Self::Arguments => {
                ask.params
                    .insert("arguments".to_owned(), json!({"other": 1}));
            }
        }
        ask
    }

    /// The answer when this is the first check that fails.
    pub fn answer(self) -> Answered {
        let (status, code) = match self {
            Self::Origin => (403, "ACC_MCP_ORIGIN_NOT_ALLOWED"),
            Self::Token => (401, "ACC_IDN_TOKEN_MISSING"),
            Self::Path => (404, "ACC_API_NOT_FOUND"),
            Self::HttpMethod => (405, "ACC_API_METHOD_NOT_ALLOWED"),
            Self::QueryString => (400, "ACC_API_UNKNOWN_PARAMETER"),
            Self::MediaType => (415, "ACC_API_UNSUPPORTED_MEDIA_TYPE"),
            Self::Size => (413, "ACC_REC_REQUEST_TOO_LARGE"),
            Self::Json => (400, "-32700"),
            Self::Request => (400, "-32600"),
            Self::Meta | Self::Tool | Self::Arguments => (400, "-32602"),
            Self::Scope => (403, "ACC_IDN_SCOPE_INSUFFICIENT"),
            Self::Headers => (400, "-32020"),
            Self::Version => (400, "-32022"),
            Self::Method => (404, "-32601"),
        };
        (status, code.to_owned())
    }

    /// Whether the order of this check and the later one `next` can be seen: both cannot be
    /// wrong in one body that is not JSON and not a request, and two that answer alike cannot be told apart. The token of
    /// `Scope` replaces the one that `Token` removes.
    pub fn is_seen_before(self, next: Self) -> bool {
        self < next && self.answer() != next.answer() && (self, next) != (Self::Json, Self::Request)
    }
}
