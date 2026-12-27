//! The body of a request, as a door read it.

use accipiter_contracts::discover::{DiscoverBody, DiscoverRejection, ReadBody};
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit};
use serde_json::{Map, Value};

/// The body of a request, or what stands for it.
#[derive(Clone, Copy)]
pub enum RequestBody<'a> {
    /// The whole body.
    Read(&'a [u8]),
    /// The body passed the size limit and was not read (REC-2.5).
    TooLarge,
}

impl<'a> RequestBody<'a> {
    /// The bytes read: none for a body over the size limit.
    #[must_use]
    pub const fn bytes(self) -> &'a [u8] {
        match self {
            Self::Read(bytes) => bytes,
            Self::TooLarge => &[],
        }
    }
    /// The JSON object of the body, if it is one.
    #[must_use]
    pub fn object(self) -> Option<Map<String, Value>> {
        serde_json::from_slice(self.bytes()).ok()
    }

    /// The bytes of the whole body, or the rejection of one over the size limit.
    pub(crate) const fn whole(self) -> Result<&'a [u8], Rejection> {
        match self {
            Self::Read(bytes) => Ok(bytes),
            Self::TooLarge => Err(Rejection::TooLarge),
        }
    }

    /// Reads it as the body of a discover function: its size, its members and their form
    /// (DIS-3.1b).
    pub(crate) fn discover<B: DiscoverBody>(self) -> Result<ReadBody<B>, DiscoverRejection> {
        let bytes = self.whole().map_err(DiscoverRejection::Request)?;
        B::read(bytes, RequestSizeLimit::DEFAULT)
    }
}
