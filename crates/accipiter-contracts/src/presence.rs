//! Presence rules of fields: optional fields, fields that may be `null`, and arrays whose items
//! are unique.
//!
//! JSON Schema tells apart a field that is absent, a field that is `null` and a field with a
//! value. These types keep that difference, so that a document written back is the document
//! that was read.

use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::text::ValueError;

/// A value whose schema type also allows `null`.
///
/// A field of this type is still required when the schema requires it: a missing field fails,
/// and only an explicit `null` reads as [`Nullable::Null`]. An optional field that may be `null`
/// is an `Option<Nullable<T>>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nullable<T> {
    /// The field holds `null`.
    Null,
    /// The field holds a value.
    Value(T),
}

impl<T: Serialize> Serialize for Nullable<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Value(value) => value.serialize(serializer),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Nullable<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Read through `Value` (`deserialize_any`) so that a missing field is an error and not
        // `null`: serde reads a missing field as `none` only through `deserialize_option`.
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.is_null() {
            return Ok(Self::Null);
        }
        T::deserialize(value)
            .map(Self::Value)
            .map_err(|_| D::Error::custom("a value that does not match its schema"))
    }
}

/// Reads an optional field that is present. Used with `#[serde(default)]`, so that an absent
/// field is `None` and an explicit `null` is rejected unless the schema allows it.
///
/// # Errors
///
/// Fails when the value does not read as `T`.
pub(crate) fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// An array with `uniqueItems: true`. The order of the items is kept.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct UniqueItems<T>(Vec<T>);

impl<T> UniqueItems<T> {
    /// The items, in their order.
    #[must_use]
    pub fn items(&self) -> &[T] {
        &self.0
    }
}

impl<T: PartialEq> TryFrom<Vec<T>> for UniqueItems<T> {
    type Error = ValueError;

    fn try_from(items: Vec<T>) -> Result<Self, ValueError> {
        let repeated = items
            .iter()
            .enumerate()
            .any(|(index, item)| items.iter().take(index).any(|earlier| earlier == item));
        if repeated {
            Err(ValueError::new("an array with unique items"))
        } else {
            Ok(Self(items))
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for UniqueItems<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(&self.0).finish()
    }
}

impl<'de, T: Deserialize<'de> + PartialEq> Deserialize<'de> for UniqueItems<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let items = Vec::<T>::deserialize(deserializer)?;
        Self::try_from(items).map_err(D::Error::custom)
    }
}
