//! The objects of a place: their keys, versions, conditional writes and listings (OPS-2.3,
//! OPS-2.7).

mod key;
mod object;

pub use key::ObjectKey;
pub use object::{ConditionalWrite, ObjectEntry, StoredObject, Version};
