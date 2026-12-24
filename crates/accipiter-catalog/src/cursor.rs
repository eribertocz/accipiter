//! The cursors of the catalog and of its search (DIS-2.4b): a place in the list of elements or of
//! matches, with a checksum over what the cursor is valid for. It holds no name nor text; it is
//! not secret nor signed, because it only chooses a place in the catalog of the user who sends
//! it.

use accipiter_contracts::base64::{decode_url, encode_url};
use accipiter_contracts::{CatalogVersion, NonEmptyText};
use accipiter_ports::CatalogView;

use crate::digest::{self, Digest};

/// The bytes of the checksum: enough that damage is noticed.
const CHECKSUM_LEN: usize = 16;

/// What a cursor is valid for: the function, its parameters and the version of the catalog.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CursorScope<'a> {
    pub(crate) version: &'a CatalogVersion,
    pub(crate) view: CatalogView,
    pub(crate) limit: usize,
}

impl CursorScope<'_> {
    fn checksum(&self, position: usize) -> Vec<u8> {
        let view = match self.view {
            CatalogView::Full => "full",
            CatalogView::List => "list",
        };
        let (version, limit) = (self.version.as_str(), self.limit);
        let content = format!("getCatalog\n{view}\n{limit}\n{version}\n{position}");
        checksum(&content)
    }

    /// The cursor of the page that starts at `position`.
    pub(crate) fn cursor(&self, position: usize) -> Option<NonEmptyText> {
        let mut bytes = u64::try_from(position).ok()?.to_be_bytes().to_vec();
        bytes.extend(self.checksum(position));
        NonEmptyText::try_from(encode_url(&bytes)).ok()
    }

    /// The position that `cursor` names, if it is valid here.
    pub(crate) fn position(&self, cursor: &str) -> Option<usize> {
        let bytes = decode_url(cursor)?;
        let (position, checksum) = bytes.split_first_chunk()?;
        let position = usize::try_from(u64::from_be_bytes(*position)).ok()?;
        (self.checksum(position) == checksum).then_some(position)
    }
}

/// What a cursor of a search is valid for: its text, its parameters and the version of the
/// catalog.
#[derive(Clone, Copy)]
pub(crate) struct SearchScope<'a> {
    pub(crate) version: &'a CatalogVersion,
    pub(crate) text: &'a str,
    pub(crate) limit: usize,
}

impl SearchScope<'_> {
    fn checksum(&self, place: &[u8]) -> Vec<u8> {
        let (version, limit) = (self.version.as_str(), self.limit);
        let place = encode_url(place);
        // The text is last: it may hold a line break.
        checksum(&format!(
            "searchCatalog\n{limit}\n{version}\n{place}\n{}",
            self.text
        ))
    }

    /// The cursor of the page that starts at `position` of the matches ordered with the table of
    /// usage whose SHA-256 is `usage` (DIS-4.4b).
    pub(crate) fn cursor(&self, position: usize, usage: &Digest) -> Option<NonEmptyText> {
        let mut bytes = u64::try_from(position).ok()?.to_be_bytes().to_vec();
        bytes.extend(usage);
        bytes.extend(self.checksum(&bytes));
        NonEmptyText::try_from(encode_url(&bytes)).ok()
    }

    /// The position that `cursor` names, and the SHA-256 of its table, if it is valid here.
    pub(crate) fn position(&self, cursor: &str) -> Option<(usize, Digest)> {
        let bytes = decode_url(cursor)?;
        let place_len = bytes.len().checked_sub(CHECKSUM_LEN)?;
        let (place, checksum) = bytes.split_at_checked(place_len)?;
        let (position, usage) = place.split_first_chunk()?;
        let position = usize::try_from(u64::from_be_bytes(*position)).ok()?;
        let usage = Digest::try_from(usage).ok()?;
        (self.checksum(place) == checksum).then_some((position, usage))
    }
}

/// The checksum of a cursor over `content`.
fn checksum(content: &str) -> Vec<u8> {
    let digest = digest::of_bytes(content.as_bytes());
    digest.into_iter().take(CHECKSUM_LEN).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(digit: &str) -> CatalogVersion {
        format!("acc-cat1:{}", digit.repeat(64)).try_into().unwrap()
    }

    #[test]
    fn dis_2_4b_a_cursor_is_valid_only_for_what_produced_it() {
        let (version, other) = (version("a"), version("b"));
        let scope = CursorScope {
            version: &version,
            view: CatalogView::Full,
            limit: 100,
        };
        let cursor = scope.cursor(100).unwrap();
        assert_eq!(scope.position(cursor.as_str()), Some(100));
        let others = [
            CursorScope {
                version: &other,
                ..scope
            },
            CursorScope {
                view: CatalogView::List,
                ..scope
            },
            CursorScope { limit: 99, ..scope },
        ];
        for scope in others {
            assert_eq!(scope.position(cursor.as_str()), None, "{scope:?}");
        }
    }

    #[test]
    fn dis_2_4b_a_cursor_changed_in_any_byte_is_not_valid() {
        let version = version("a");
        let scope = CursorScope {
            version: &version,
            view: CatalogView::List,
            limit: 2,
        };
        let cursor = scope.cursor(4).unwrap();
        for index in 0..cursor.as_str().len() {
            for replacement in [b'A', b'z', b'_', b'=', b' ', 0] {
                let mut bytes = cursor.as_str().as_bytes().to_vec();
                if bytes[index] == replacement {
                    continue;
                }
                bytes[index] = replacement;
                let changed = String::from_utf8(bytes).unwrap();
                assert_eq!(scope.position(&changed), None, "{changed}");
            }
        }
        let without_the_first: String = cursor.as_str().chars().skip(1).collect();
        for damaged in ["", "A", "AAAA", &without_the_first, "é"] {
            assert_eq!(scope.position(damaged), None, "{damaged}");
        }
    }
}
