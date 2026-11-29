//! The `contract` and `contract_version` fields every contract carries (CON-1.1).

use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The `contract_version` of a document whose major version is `MAJOR`.
///
/// It accepts exactly the strings of the schema pattern `^MAJOR\.\d+\.\d+$`, so a document of
/// another major version does not read (CON-1.4). Any minor and patch version reads.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ContractVersion<const MAJOR: u64>(String);

impl<const MAJOR: u64> ContractVersion<MAJOR> {
    /// The version text, for example `1.0.0`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const MAJOR: u64> ContractVersion<MAJOR> {
    /// A fixed version of this crate, such as the version of the documents it builds. The tests
    /// check that each document built with it reads back.
    pub(crate) fn fixed(text: &'static str) -> Self {
        Self(text.to_owned())
    }
}

impl<const MAJOR: u64> TryFrom<String> for ContractVersion<MAJOR> {
    type Error = crate::ValueError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match parts(&text) {
            Some((major, _, _)) if major == MAJOR.to_string() => Ok(Self(text)),
            _ => Err(crate::ValueError::new(
                "a contract version of the supported major version",
            )),
        }
    }
}

impl<const MAJOR: u64> fmt::Debug for ContractVersion<MAJOR> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ContractVersion")
            .field(&self.0)
            .finish()
    }
}

impl<const MAJOR: u64> Serialize for ContractVersion<MAJOR> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de, const MAJOR: u64> Deserialize<'de> for ContractVersion<MAJOR> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(String::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// The three numbers of `<digits>.<digits>.<digits>`, as text, or `None` for any other string.
pub(crate) fn parts(text: &str) -> Option<(&str, &str, &str)> {
    let mut numbers = text.split('.');
    let parsed = (numbers.next()?, numbers.next()?, numbers.next()?);
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    (numbers.next().is_none() && digits(parsed.0) && digits(parsed.1) && digits(parsed.2))
        .then_some(parsed)
}

/// Declares the type of the `contract` field of one contract: it reads only `$text`.
macro_rules! contract_name {
    ($name:ident, $text:literal) => {
        #[doc = concat!("The `contract` field of `", $text, "`: it reads only that name.")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        pub struct $name;

        impl $name {
            /// The name of the contract.
            pub const TEXT: &'static str = $text;
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str($text)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                if text == $text {
                    Ok(Self)
                } else {
                    Err(<D::Error as serde::de::Error>::custom(concat!(
                        "expected the contract ",
                        $text
                    )))
                }
            }
        }
    };
}

pub(crate) use contract_name;
