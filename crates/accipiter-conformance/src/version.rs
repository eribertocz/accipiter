//! Versions written `x.y.z`, as `since` and the workspace version are (CFS-3, CFS-4.4).

use std::fmt;

/// A version `major.minor.patch`, ordered by its three numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Version {
    /// Read a version written `x.y.z`: three numbers in decimal, without signs or leading zeros.
    /// Returns `None` for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut numbers = text.split('.').map(number);
        let (Some(Some(major)), Some(Some(minor)), Some(Some(patch)), None) = (
            numbers.next(),
            numbers.next(),
            numbers.next(),
            numbers.next(),
        ) else {
            return None;
        };
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One number of a version: digits only, and no leading zero unless it is `0`.
fn number(text: &str) -> Option<u64> {
    let digits_only = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits_only || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::Version;

    #[test]
    fn cfs_3_11_versions_are_three_numbers() {
        assert!(Version::parse("0.1.0").is_some());
        assert!(Version::parse("10.20.30").is_some());
        for text in ["0.1", "0.1.0.0", "v0.1.0", "0.01.0", "0.1.x", "", "0..1"] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }

    #[test]
    fn cfs_4_4_versions_order_by_number() {
        let parse = |text| Version::parse(text);
        assert!(parse("0.10.0") > parse("0.9.0"));
        assert!(parse("1.0.0") > parse("0.15.3"));
        assert_eq!(parse("0.1.0"), parse("0.1.0"));
    }
}
