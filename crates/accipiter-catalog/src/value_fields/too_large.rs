//! The fields with too many values, remembered so that their lists are not read again (DIS-9.3).

use std::collections::VecDeque;
use std::sync::Mutex;

use accipiter_ports::ValueSearchScope;
use serde_json::json;

use super::held;
use crate::digest::{self, Digest};

/// The most fields remembered **[Default]**.
const MAX_REMEMBERED: usize = 1_000;

/// The fields found with too many values, each for one model, publication and permissions, by
/// their digest: at most [`MAX_REMEMBERED`], and the first remembered leaves first.
#[derive(Debug, Default)]
pub(super) struct TooLargeFields(Mutex<VecDeque<Digest>>);

impl TooLargeFields {
    /// Whether the field `reference` over `scope` is remembered.
    pub(super) fn hold(&self, scope: &ValueSearchScope<'_>, reference: &str) -> bool {
        digest_of(scope, reference).is_some_and(|field| held(&self.0).contains(&field))
    }

    /// Remembers the field `reference` over `scope`.
    pub(super) fn remember(&self, scope: &ValueSearchScope<'_>, reference: &str) {
        let Some(field) = digest_of(scope, reference) else {
            return;
        };
        let mut remembered = held(&self.0);
        if remembered.contains(&field) {
            return;
        }
        if remembered.len() == MAX_REMEMBERED {
            remembered.pop_front();
        }
        remembered.push_back(field);
    }
}

fn digest_of(scope: &ValueSearchScope<'_>, reference: &str) -> Option<Digest> {
    digest::of_json(&json!([
        scope.model.version().as_str(),
        scope.publication.manifest_id().as_str(),
        scope.catalog.permissions(),
        reference,
    ]))
}
