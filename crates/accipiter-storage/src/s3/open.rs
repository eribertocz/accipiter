//! An object read part by part, once its size is known (CCH-3.5).

use std::future::poll_fn;
use std::pin::Pin;

use hyper::body::{Body, Incoming};
use hyper::{Method, StatusCode};

use super::client::{REQUEST_TIME_LIMIT, S3Bucket, S3Error, content_length};

/// An object whose response began.
#[derive(Debug)]
pub struct OpenedObject {
    /// The size the store states for the content.
    pub size: u64,
    body: Incoming,
}

impl S3Bucket {
    /// Begins to read the object at `key`, or `None` when there is none: the store answered, and
    /// nothing of the content was read.
    ///
    /// # Errors
    ///
    /// [`S3Error::Unavailable`] when the store cannot be reached, answers otherwise or states no
    /// size.
    pub async fn open(&self, key: &str) -> Result<Option<OpenedObject>, S3Error> {
        let request = self
            .request(Method::GET, key, &[], Vec::new(), None)
            .await?;
        let response = tokio::time::timeout(REQUEST_TIME_LIMIT, self.answer(request))
            .await
            .map_err(|_| S3Error::Unavailable)??;
        match (response.status(), content_length(&response)) {
            (StatusCode::OK, Some(size)) => Ok(Some(OpenedObject {
                size,
                body: response.into_body(),
            })),
            (StatusCode::NOT_FOUND, _) => Ok(None),
            _ => Err(S3Error::Unavailable),
        }
    }
}

impl OpenedObject {
    /// The next part of the content, never empty, or `None` after the last one.
    ///
    /// # Errors
    ///
    /// [`S3Error::Unavailable`] when the store stops before the size it stated.
    pub async fn next_part(&mut self) -> Result<Option<Vec<u8>>, S3Error> {
        loop {
            let frame = poll_fn(|context| Pin::new(&mut self.body).poll_frame(context));
            let frame = tokio::time::timeout(REQUEST_TIME_LIMIT, frame)
                .await
                .map_err(|_| S3Error::Unavailable)?;
            let Some(frame) = frame else {
                return Ok(None);
            };
            let frame = frame.map_err(|_| S3Error::Unavailable)?;
            match frame.into_data() {
                Ok(data) if !data.is_empty() => return Ok(Some(data.into())),
                _ => {}
            }
        }
    }
}
