//! What a reader of the audit log asks (AUD-8.1a, AUD-8.2a, AUD-8.3a, AUD-8.5a), already read
//! from the request: every value here is valid.

use std::num::NonZeroU16;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::AuditKind;

use super::instant::UtcDay;
use crate::UtcTimestamp;

/// The most records of one page (AUD-8.1a).
pub const PAGE_LIMIT_MAX: u16 = 500;
/// The records of a page when `limit` is absent (AUD-8.1a) **[Default]**.
pub const PAGE_LIMIT_DEFAULT: u16 = 100;
/// The most days between the two days of a usage request (AUD-8.5a) **[Default]**.
pub const USAGE_DAYS_MAX: i64 = 92;

/// A range of instants, [`from`, `to`), with `from` before `to` (AUD-8.1a, AUD-8.3a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditRange {
    from: UtcTimestamp,
    to: UtcTimestamp,
}

impl AuditRange {
    /// The range from `from` to `to`; `None` unless `from` is before `to`.
    #[must_use]
    pub fn new(from: UtcTimestamp, to: UtcTimestamp) -> Option<Self> {
        (from < to).then_some(Self { from, to })
    }

    /// Its first instant, included.
    #[must_use]
    pub const fn from(&self) -> UtcTimestamp {
        self.from
    }

    /// Its end, excluded.
    #[must_use]
    pub const fn to(&self) -> UtcTimestamp {
        self.to
    }

    /// Whether `instant` is in [`from`, `to`).
    #[must_use]
    pub fn contains(&self, instant: UtcTimestamp) -> bool {
        self.from <= instant && instant < self.to
    }
}

/// The number of records of a page: from 1 to [`PAGE_LIMIT_MAX`] (AUD-8.1a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageLimit(NonZeroU16);

impl PageLimit {
    /// The limit `count`; `None` outside 1 to [`PAGE_LIMIT_MAX`].
    #[must_use]
    pub fn new(count: u64) -> Option<Self> {
        let count = u16::try_from(count).ok()?;
        NonZeroU16::new(count)
            .filter(|count| count.get() <= PAGE_LIMIT_MAX)
            .map(Self)
    }

    /// The number of records.
    #[must_use]
    pub fn get(self) -> usize {
        usize::from(self.0.get())
    }
}

impl Default for PageLimit {
    fn default() -> Self {
        Self(NonZeroU16::new(PAGE_LIMIT_DEFAULT).unwrap_or(NonZeroU16::MIN))
    }
}

/// The `outcome.status` a search filters on (AUD-8.1a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutcomeStatus {
    /// `ok`.
    Ok,
    /// `error`.
    Error,
    /// `cancelled`.
    Cancelled,
}

impl OutcomeStatus {
    /// The status as a record writes it.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The user a search filters on: `issuer_id` and `subject`, given together (AUD-8.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedUser {
    /// `identity.issuer_id`.
    pub issuer_id: String,
    /// `identity.subject`.
    pub subject: String,
}

/// The optional filters of a search (AUD-8.1a); a record matches when it meets every one given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchFilter {
    /// `issuer_id` and `subject`.
    pub user: Option<RecordedUser>,
    /// `kind`.
    pub kind: Option<AuditKind>,
    /// `door`.
    pub door: Option<Door>,
    /// `metric`: among the record's `asked.metrics`.
    pub metric: Option<String>,
    /// `status`.
    pub status: Option<OutcomeStatus>,
    /// `code`: the record's `outcome.code`.
    pub code: Option<String>,
}

/// A page of a search, or of "my queries": the range, the page size and the cursor of the
/// previous page, if any (AUD-8.1a, AUD-8.2a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    /// The range of the records' `time`.
    pub range: AuditRange,
    /// The records of the page.
    pub limit: PageLimit,
    /// The `next_cursor` of the previous page, as the client gave it.
    pub cursor: Option<String>,
}

/// A search of the audit log (AUD-8.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    /// The filters.
    pub filter: SearchFilter,
    /// The page.
    pub page: PageRequest,
}

/// "My queries": the end records of kind `request` of the user who asks (AUD-8.2a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MineRequest {
    /// The user of the token that asks.
    pub user: RecordedUser,
    /// The page.
    pub page: PageRequest,
}

/// The requests of one session made by one user: the start records of kind `request` that
/// carry `session_id` and the user's `issuer_id` and `subject` (RCP-6.8a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRequests {
    /// The `session_id` of the start records.
    pub session_id: String,
    /// The user of the start records.
    pub user: RecordedUser,
}

/// The days of a usage request: two UTC days, both included, `from` not after `to`, at most
/// [`USAGE_DAYS_MAX`] days apart (AUD-8.5a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageDays {
    from: UtcDay,
    to: UtcDay,
}

impl UsageDays {
    /// The days from `from` to `to`; `None` when `from` is after `to` or they are more than
    /// [`USAGE_DAYS_MAX`] days apart.
    #[must_use]
    pub fn new(from: UtcDay, to: UtcDay) -> Option<Self> {
        let apart = to.days().checked_sub(from.days())?;
        (0..=USAGE_DAYS_MAX)
            .contains(&apart)
            .then_some(Self { from, to })
    }

    /// The first day.
    #[must_use]
    pub const fn from(&self) -> UtcDay {
        self.from
    }

    /// The last day, included.
    #[must_use]
    pub const fn to(&self) -> UtcDay {
        self.to
    }

    /// Whether `day` is one of the days.
    #[must_use]
    pub fn contains(&self, day: UtcDay) -> bool {
        self.from <= day && day <= self.to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_8_1a_limits_and_ranges_hold_only_valid_values() {
        assert_eq!(PageLimit::default().get(), 100);
        assert_eq!(PageLimit::new(500).map(PageLimit::get), Some(500));
        assert_eq!(PageLimit::new(0), None);
        assert_eq!(PageLimit::new(501), None);
        let instant = UtcTimestamp::from_unix_nanoseconds(5);
        assert_eq!(AuditRange::new(instant, instant), None);
        let range = AuditRange::new(instant, UtcTimestamp::from_unix_nanoseconds(9)).unwrap();
        assert!(range.contains(instant));
        assert!(!range.contains(range.to()));
    }

    #[test]
    fn aud_8_5a_usage_days_are_at_most_92_apart() {
        let day = UtcDay::from_days(100);
        assert!(UsageDays::new(day, day).is_some());
        assert!(UsageDays::new(day, day.plus(92)).is_some());
        assert_eq!(UsageDays::new(day, day.plus(93)), None);
        assert_eq!(UsageDays::new(day.plus(1), day), None);
    }
}
