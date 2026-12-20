//! `asked.filter` of the `audit_read` record of each read (AUD-2.4): the range and the filters
//! of the request, the cursor excluded. The same members, without `limit`, bind a cursor to its
//! filters (AUD-8.1a).

use serde_json::{Map, Value, json};

use super::request::{AuditRange, MineRequest, SearchFilter, SearchRequest, UsageDays};

impl AuditRange {
    /// `from` and `to`, as RFC 3339 instants in UTC with microseconds.
    #[must_use]
    pub fn asked_filter(&self) -> Map<String, Value> {
        let mut filter = Map::new();
        filter.insert("from".to_owned(), json!(self.from().rfc3339_microseconds()));
        filter.insert("to".to_owned(), json!(self.to().rfc3339_microseconds()));
        filter
    }
}

impl SearchFilter {
    /// The filters given, by the names of AUD-8.1a, added to `filter`.
    fn add_to(&self, filter: &mut Map<String, Value>) {
        if let Some(user) = &self.user {
            filter.insert("issuer_id".to_owned(), json!(user.issuer_id));
            filter.insert("subject".to_owned(), json!(user.subject));
        }
        if let Some(kind) = &self.kind {
            filter.insert("kind".to_owned(), json!(kind));
        }
        if let Some(door) = &self.door {
            filter.insert("door".to_owned(), json!(door));
        }
        if let Some(metric) = &self.metric {
            filter.insert("metric".to_owned(), json!(metric));
        }
        if let Some(status) = self.status {
            filter.insert("status".to_owned(), json!(status.text()));
        }
        if let Some(code) = &self.code {
            filter.insert("code".to_owned(), json!(code));
        }
    }
}

impl SearchRequest {
    /// The range and the filters, which a cursor of this search is bound to.
    #[must_use]
    pub fn cursor_filter(&self) -> Map<String, Value> {
        let mut filter = self.page.range.asked_filter();
        self.filter.add_to(&mut filter);
        filter
    }

    /// `asked.filter`: the range, the filters and `limit`, the cursor excluded.
    #[must_use]
    pub fn asked_filter(&self) -> Map<String, Value> {
        let mut filter = self.cursor_filter();
        filter.insert("limit".to_owned(), json!(self.page.limit.get()));
        filter
    }
}

impl MineRequest {
    /// The range and the user, which a cursor of these queries is bound to.
    #[must_use]
    pub fn cursor_filter(&self) -> Map<String, Value> {
        let mut filter = self.page.range.asked_filter();
        filter.insert("issuer_id".to_owned(), json!(self.user.issuer_id));
        filter.insert("subject".to_owned(), json!(self.user.subject));
        filter
    }

    /// `asked.filter`: the range and `limit`, the cursor excluded. The user is the reader the
    /// record names.
    #[must_use]
    pub fn asked_filter(&self) -> Map<String, Value> {
        let mut filter = self.page.range.asked_filter();
        filter.insert("limit".to_owned(), json!(self.page.limit.get()));
        filter
    }
}

impl UsageDays {
    /// `asked.filter`: the two days.
    #[must_use]
    pub fn asked_filter(&self) -> Map<String, Value> {
        let mut filter = Map::new();
        filter.insert("from".to_owned(), json!(self.from().text()));
        filter.insert("to".to_owned(), json!(self.to().text()));
        filter
    }
}

#[cfg(test)]
mod tests {
    use super::super::request::{OutcomeStatus, PageLimit, PageRequest, RecordedUser};
    use super::*;
    use crate::UtcTimestamp;

    #[test]
    fn aud_2_4_the_filter_holds_the_range_and_filters_without_the_cursor() {
        let range = AuditRange::new(
            UtcTimestamp::from_unix_nanoseconds(0),
            UtcTimestamp::from_unix_nanoseconds(86_400_000_000_000),
        )
        .unwrap();
        let request = SearchRequest {
            filter: SearchFilter {
                user: Some(RecordedUser {
                    issuer_id: "corp".to_owned(),
                    subject: "ana".to_owned(),
                }),
                status: Some(OutcomeStatus::Error),
                ..SearchFilter::default()
            },
            page: PageRequest {
                range,
                limit: PageLimit::default(),
                cursor: Some("abc".to_owned()),
            },
        };
        assert_eq!(
            Value::Object(request.asked_filter()),
            json!({
                "from": "1970-01-01T00:00:00.000000Z",
                "to": "1970-01-02T00:00:00.000000Z",
                "issuer_id": "corp",
                "subject": "ana",
                "status": "error",
                "limit": 100,
            })
        );
        assert!(!request.cursor_filter().contains_key("limit"));
    }
}
