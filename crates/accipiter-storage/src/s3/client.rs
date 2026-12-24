//! The S3 client of one bucket: put, conditional put, get, head, list and delete (TEC-4.3).
//!
//! Requests go through `hyper` over `rustls` with the `aws-lc-rs` provider, as the client of
//! the identity issuers does (ENG-1.6). Each request is signed with Signature Version 4 at the
//! time of the injected clock (ENG-4.2).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::Clock;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_LENGTH, ETAG, HeaderName};
use hyper::{Method, StatusCode};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

use crate::secrets::S3Credentials;

use super::address::{query_string, split_endpoint};
use super::body::{RequestBody, read_body};
use super::date::AmzDate;
use super::encoding::encode_path;
use super::list::{ListedObject, parse_page};
use super::payload::hashed;
use super::signing::{SignedRequest, SigningCredentials, authorization};

/// The longest an exchange with the store may take.
pub(super) const REQUEST_TIME_LIMIT: Duration = Duration::from_secs(30);

/// The most keys one page of a listing asks for.
const PAGE_SIZE: &str = "1000";

/// A request to the bucket failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum S3Error {
    /// The store cannot be reached, or answered with an unexpected status or document.
    Unavailable,
    /// The store does not implement what the request asked (`501 Not Implemented`).
    NotImplemented,
}

/// The condition of a put (OPS-2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutCondition<'tag> {
    /// No condition: the object is replaced.
    None,
    /// "Only if absent": `If-None-Match: *`.
    IfAbsent,
    /// "Only if unchanged": `If-Match: <ETag>`.
    IfUnchanged(&'tag str),
}

/// The outcome of a put.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutOutcome {
    /// The object was written, with this entity tag when the store gave one.
    Written(Option<String>),
    /// The condition did not hold; nothing was written.
    PreconditionFailed,
}

/// An object read from the bucket.
#[derive(Clone, PartialEq, Eq)]
pub struct FetchedObject {
    /// The content.
    pub bytes: Vec<u8>,
    /// The entity tag, when the store gave one.
    pub entity_tag: Option<String>,
}

impl fmt::Debug for FetchedObject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FetchedObject")
            .field("size", &self.bytes.len())
            .field("entity_tag", &self.entity_tag)
            .finish()
    }
}

/// Where a bucket is reached (OPS-2.1, `[storage.s3]`).
#[derive(Debug, Clone, Copy)]
pub struct BucketAddress<'a> {
    /// `https://host[:port]`, or `http://…` when `allow_http`.
    pub endpoint: &'a str,
    /// The region of the signatures.
    pub region: &'a str,
    /// Path-style addressing (`/bucket/key`) instead of virtual-hosted (`bucket.host/key`).
    pub path_style: bool,
    /// The bucket.
    pub bucket: &'a str,
    /// Whether plain HTTP is allowed: development mode only.
    pub allow_http: bool,
}

/// One response, read whole.
struct Response {
    status: StatusCode,
    entity_tag: Option<String>,
    length: Option<u64>,
    body: Vec<u8>,
}

/// The client of one bucket.
pub struct S3Bucket {
    client: Client<HttpsConnector<HttpConnector>, RequestBody>,
    scheme: &'static str,
    authority: String,
    path_prefix: String,
    region: String,
    credentials: S3Credentials,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for S3Bucket {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("S3Bucket")
            .field("authority", &self.authority)
            .field("path_prefix", &self.path_prefix)
            .field("region", &self.region)
            .finish_non_exhaustive()
    }
}

impl S3Bucket {
    /// The client of the bucket at `address`, signing with `credentials` at the time of `clock`.
    ///
    /// # Errors
    ///
    /// [`S3Error::Unavailable`] when the endpoint is not `https://host[:port]` (or `http://…`
    /// with `allow_http`), or the certificate authorities of the platform cannot be read.
    pub fn new(
        address: &BucketAddress<'_>,
        credentials: S3Credentials,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, S3Error> {
        let (scheme, host) = split_endpoint(address.endpoint, address.allow_http)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = HttpsConnectorBuilder::new()
            .with_provider_and_native_roots(provider)
            .map_err(|_| S3Error::Unavailable)?;
        let builder = if address.allow_http {
            builder.https_or_http()
        } else {
            builder.https_only()
        };
        let client = Client::builder(TokioExecutor::new()).build(builder.enable_http1().build());
        let (authority, path_prefix) = if address.path_style {
            (host.to_owned(), format!("/{}", address.bucket))
        } else {
            (format!("{}.{host}", address.bucket), String::new())
        };
        Ok(Self {
            client,
            scheme,
            authority,
            path_prefix,
            region: address.region.to_owned(),
            credentials,
            clock,
        })
    }

    /// Writes `bytes` at `key` under `condition`.
    ///
    /// # Errors
    ///
    /// [`S3Error::NotImplemented`] when the store refuses the condition as not implemented;
    /// [`S3Error::Unavailable`] otherwise.
    pub async fn put(
        &self,
        key: &str,
        bytes: Vec<u8>,
        condition: PutCondition<'_>,
    ) -> Result<PutOutcome, S3Error> {
        let header = match condition {
            PutCondition::None => None,
            PutCondition::IfAbsent => Some(("if-none-match", "*")),
            PutCondition::IfUnchanged(tag) => Some(("if-match", tag)),
        };
        let response = self.send(Method::PUT, key, &[], bytes, header).await?;
        match response.status {
            StatusCode::OK => Ok(PutOutcome::Written(response.entity_tag)),
            StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT
                if condition != PutCondition::None =>
            {
                Ok(PutOutcome::PreconditionFailed)
            }
            StatusCode::NOT_FOUND if matches!(condition, PutCondition::IfUnchanged(_)) => {
                Ok(PutOutcome::PreconditionFailed)
            }
            StatusCode::NOT_IMPLEMENTED => Err(S3Error::NotImplemented),
            _ => Err(S3Error::Unavailable),
        }
    }

    /// The object at `key`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`S3Error::Unavailable`] when the store cannot be reached or answers otherwise.
    pub async fn get(&self, key: &str) -> Result<Option<FetchedObject>, S3Error> {
        let response = self.send(Method::GET, key, &[], Vec::new(), None).await?;
        match response.status {
            StatusCode::OK => Ok(Some(FetchedObject {
                bytes: response.body,
                entity_tag: response.entity_tag,
            })),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(S3Error::Unavailable),
        }
    }

    /// The size of the object at `key`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// As [`Self::get`].
    pub async fn head(&self, key: &str) -> Result<Option<u64>, S3Error> {
        let response = self.send(Method::HEAD, key, &[], Vec::new(), None).await?;
        match (response.status, response.length) {
            (StatusCode::OK, Some(length)) => Ok(Some(length)),
            (StatusCode::NOT_FOUND, _) => Ok(None),
            _ => Err(S3Error::Unavailable),
        }
    }

    /// Every object whose key starts with `prefix`, page after page (`ListObjectsV2`).
    ///
    /// # Errors
    ///
    /// As [`Self::get`], and when a page is not a listing.
    pub async fn list(&self, prefix: &str) -> Result<Vec<ListedObject>, S3Error> {
        let mut objects = Vec::new();
        self.list_each(prefix, |object| objects.push(object))
            .await?;
        Ok(objects)
    }

    /// Hands to `each` every object whose key starts with `prefix`, holding one page at a time.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    pub async fn list_each(
        &self,
        prefix: &str,
        mut each: impl FnMut(ListedObject) + Send,
    ) -> Result<(), S3Error> {
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("max-keys", PAGE_SIZE)];
            if !prefix.is_empty() {
                query.push(("prefix", prefix));
            }
            if let Some(token) = &token {
                query.push(("continuation-token", token.as_str()));
            }
            let response = self.send(Method::GET, "", &query, Vec::new(), None).await?;
            if response.status != StatusCode::OK {
                return Err(S3Error::Unavailable);
            }
            let text = String::from_utf8(response.body).map_err(|_| S3Error::Unavailable)?;
            let page = parse_page(&text).ok_or(S3Error::Unavailable)?;
            page.objects.into_iter().for_each(&mut each);
            match page.next {
                Some(next) => token = Some(next),
                None => return Ok(()),
            }
        }
    }

    /// Deletes the object at `key`; deleting a key with no object succeeds.
    ///
    /// # Errors
    ///
    /// As [`Self::get`].
    pub async fn delete(&self, key: &str) -> Result<(), S3Error> {
        let response = self
            .send(Method::DELETE, key, &[], Vec::new(), None)
            .await?;
        match response.status {
            StatusCode::OK | StatusCode::NO_CONTENT | StatusCode::NOT_FOUND => Ok(()),
            _ => Err(S3Error::Unavailable),
        }
    }

    /// Sends one request for `key` (the bucket itself when empty) and reads its response whole,
    /// bounded by the time limit.
    async fn send(
        &self,
        method: Method,
        key: &str,
        query: &[(&str, &str)],
        body: Vec<u8>,
        condition: Option<(&str, &str)>,
    ) -> Result<Response, S3Error> {
        let request = self.request(method, key, query, body, condition).await?;
        tokio::time::timeout(REQUEST_TIME_LIMIT, self.exchange(request))
            .await
            .map_err(|_| S3Error::Unavailable)?
    }

    /// The signed request for `key` (the bucket itself when empty).
    pub(super) async fn request(
        &self,
        method: Method,
        key: &str,
        query: &[(&str, &str)],
        body: Vec<u8>,
        condition: Option<(&str, &str)>,
    ) -> Result<hyper::Request<RequestBody>, S3Error> {
        let (body, payload) = hashed(body).await?;
        let date = AmzDate::from_timestamp(self.clock.now_utc()).ok_or(S3Error::Unavailable)?;
        let path = if key.is_empty() {
            format!("{}/", self.path_prefix)
        } else {
            format!("{}/{key}", self.path_prefix)
        };
        let mut headers = vec![
            ("host", self.authority.as_str()),
            ("x-amz-content-sha256", payload.as_str()),
            ("x-amz-date", date.timestamp()),
        ];
        headers.extend(condition);
        let signed = SignedRequest {
            method: method.as_str(),
            path: &path,
            query,
            headers: &headers,
            payload_sha256: &payload,
        };
        let credentials = SigningCredentials {
            access_key_id: self.credentials.access_key_id(),
            secret_access_key: self.credentials.secret_access_key(),
        };
        let authorization = authorization(&signed, &credentials, &date, &self.region);
        let uri = format!(
            "{}://{}{}{}",
            self.scheme,
            self.authority,
            encode_path(&path),
            query_string(query)
        );
        let mut request = hyper::Request::builder().method(method).uri(uri);
        for (name, value) in &headers {
            request = request.header(*name, *value);
        }
        request
            .header("authorization", authorization)
            .body(RequestBody::new(Bytes::from(body)))
            .map_err(|_| S3Error::Unavailable)
    }

    /// The response to `request`, with its body still to be read.
    pub(super) async fn answer(
        &self,
        request: hyper::Request<RequestBody>,
    ) -> Result<hyper::Response<Incoming>, S3Error> {
        let answer = self.client.request(request).await;
        answer.map_err(|_| S3Error::Unavailable)
    }

    async fn exchange(&self, request: hyper::Request<RequestBody>) -> Result<Response, S3Error> {
        let response = self.answer(request).await?;
        let entity_tag = header(&response, &ETAG).map(str::to_owned);
        let length = content_length(&response);
        let status = response.status();
        let body = read_body(response.into_body())
            .await
            .map_err(|_| S3Error::Unavailable)?;
        Ok(Response {
            status,
            entity_tag,
            length,
            body,
        })
    }
}

/// The text of the header `name` of `response`.
fn header<'a>(response: &'a hyper::Response<Incoming>, name: &HeaderName) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}

/// The size `response` states for its body.
pub(super) fn content_length(response: &hyper::Response<Incoming>) -> Option<u64> {
    header(response, &CONTENT_LENGTH)?.parse().ok()
}
