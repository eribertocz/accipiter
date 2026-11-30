//! A plain HTTP client for the admin and token endpoints of the providers, on loopback only.

#![cfg(test)]

use std::convert::Infallible;
use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::Value;

/// The body of a request: nothing, or one chunk.
struct Payload(Option<Bytes>);

impl Body for Payload {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.take().map(|data| Ok(Frame::data(data))))
    }
}

/// A response: its status and its body.
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    /// The body as JSON; fails the test with the status, never the body, if it is not a
    /// success: an error page of a token endpoint may echo a credential.
    pub fn json(&self, what: &str) -> Value {
        assert!(
            (200..300).contains(&self.status),
            "{what}: status {}",
            self.status
        );
        if self.body.is_empty() {
            return Value::Null;
        }
        serde_json::from_slice(&self.body).unwrap()
    }

    /// Fails the test if the status is not a success.
    pub fn success(&self, what: &str) {
        self.json(what);
    }
}

/// One request to build: method, address, headers and optional body with its content type.
pub struct Request<'a> {
    pub method: &'a str,
    pub address: &'a str,
    pub headers: Vec<(&'a str, String)>,
    pub body: Option<(&'a str, Vec<u8>)>,
}

impl<'a> Request<'a> {
    pub fn new(method: &'a str, address: &'a str) -> Self {
        Self {
            method,
            address,
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn bearer(mut self, token: &str) -> Self {
        self.headers
            .push(("authorization", format!("Bearer {token}")));
        self
    }

    pub fn header(mut self, name: &'a str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }

    pub fn json(mut self, value: &Value) -> Self {
        self.body = Some(("application/json", serde_json::to_vec(value).unwrap()));
        self
    }

    pub fn form(mut self, fields: &[(&str, &str)]) -> Self {
        let encoded: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
            .collect();
        let body = encoded.join("&").into_bytes();
        self.body = Some(("application/x-www-form-urlencoded", body));
        self
    }

    /// Sends the request and reads the whole response.
    pub fn send(self) -> Response {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(exchange(self))
    }
}

/// Percent-encodes a form value (RFC 3986 unreserved characters stay).
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

async fn exchange(request: Request<'_>) -> Response {
    let mut builder = hyper::Request::builder()
        .method(request.method)
        .uri(request.address);
    for (name, value) in &request.headers {
        builder = builder.header(*name, value.as_str());
    }
    let body = match request.body {
        Some((content_type, bytes)) => {
            builder = builder.header("content-type", content_type);
            Payload(Some(Bytes::from(bytes)))
        }
        None => Payload(None),
    };
    let client = Client::builder(TokioExecutor::new()).build::<_, Payload>(HttpConnector::new());
    let response = client.request(builder.body(body).unwrap()).await.unwrap();
    let status = response.status().as_u16();
    let mut incoming = response.into_body();
    let mut collected = Vec::new();
    while let Some(frame) = poll_fn(|context| Pin::new(&mut incoming).poll_frame(context)).await {
        if let Ok(data) = frame.unwrap().into_data() {
            collected.extend_from_slice(&data);
        }
    }
    Response {
        status,
        body: collected,
    }
}
