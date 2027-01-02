//! Compare (RCP-6.7, RCP-6.7a): in what two requests with kept receipts differ. With
//! `accipiter:query` alone, both must be the caller's; an auditor compares any, and is told the
//! detail of the permissions, by name only. The sealed parts of both start records are decrypted
//! to compare the requests and the attribute values (AUD-5.3); no value of them is returned.

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{ReadAction, ReceiptOwner, Scope};
use serde_json::{Map, Value, json};

use super::QueryPath;
use super::audit_reading::AuditCaller;
use super::receipt_levels::{Finder, KeptDetail, Unsealed, failure, read_failure};

/// The two requests a client compares, as it wrote their `request_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// `first`.
    pub first: String,
    /// `second`.
    pub second: String,
}

/// One of the two requests compared: its receipt, its records and its sealed part.
struct Compared {
    detail: KeptDetail,
    unsealed: Unsealed,
}

impl QueryPath {
    /// The answer of Compare for `comparison`, asked by `caller` (RCP-6.7a). An auditor that
    /// compares a request of another identity is recorded before the answer is delivered.
    ///
    /// # Errors
    ///
    /// `ACC_RCP_NOT_FOUND`, the same for a request that is not kept and one the caller may not
    /// compare (ERR-1.7); `ACC_AUD_UNAVAILABLE` when a record cannot be read or the
    /// `audit_read` record is not confirmed.
    pub async fn compare_receipts(
        &self,
        caller: AuditCaller<'_>,
        comparison: &Comparison,
    ) -> Result<Map<String, Value>, Box<ErrorDocument>> {
        let auditor = caller.identity.scopes.contains(&Scope::Audit);
        let owner = ReceiptOwner::of(caller.identity);
        let finder = if auditor {
            Finder::Anyone
        } else {
            Finder::Owner(&owner)
        };
        let first = self.compared(caller, &comparison.first, finder).await?;
        let second = self.compared(caller, &comparison.second, finder).await?;
        let mut answer = Map::new();
        answer.insert("first".to_owned(), json!(comparison.first));
        answer.insert("second".to_owned(), json!(comparison.second));
        answer.insert(
            "same_result".to_owned(),
            json!(same_result(&first, &second)),
        );
        answer.insert(
            "differences".to_owned(),
            json!(differences(&first, &second)),
        );
        let detail = auditor.then(|| permissions_detail(&first, &second));
        answer.insert(
            "permissions_detail".to_owned(),
            detail.map_or(Value::Null, Value::Object),
        );
        let others = [&first, &second]
            .iter()
            .any(|compared| !is_of(compared, &owner));
        if auditor && others {
            let mut filter = Map::new();
            filter.insert("first".to_owned(), json!(comparison.first));
            filter.insert("second".to_owned(), json!(comparison.second));
            self.record_read(caller, ReadAction::CompareReceipts, filter)
                .await
                .map_err(|error| read_failure(error, caller.request_id))?;
        }
        Ok(answer)
    }

    /// The request `requested` that `finder` may find, with its sealed part decrypted.
    async fn compared(
        &self,
        caller: AuditCaller<'_>,
        requested: &str,
        finder: Finder<'_>,
    ) -> Result<Compared, Box<ErrorDocument>> {
        let reading = caller.request_id;
        let detail = self
            .kept_detail(reading, requested, finder)
            .await?
            .ok_or_else(|| failure(ErrorCode::RcpNotFound, reading))?;
        let unsealed = self.unseal(&detail.request, reading).await?;
        Ok(Compared { detail, unsealed })
    }
}

/// Whether the request of `compared` was made by `owner`.
fn is_of(compared: &Compared, owner: &ReceiptOwner) -> bool {
    compared.detail.request.owner() == Some((owner.issuer_id.as_str(), owner.subject.as_str()))
}

/// Whether the two `result.fingerprint` are equal, or `None` when they are of different
/// algorithms, and so neither equal nor different (RCP-3.4a).
fn same_result(first: &Compared, second: &Compared) -> Option<bool> {
    let (first, second) = (fingerprint(first), fingerprint(second));
    (algorithm(first) == algorithm(second)).then(|| first == second)
}

/// The `result.fingerprint` of the receipt of `compared`.
fn fingerprint(compared: &Compared) -> Option<&str> {
    let result = compared.detail.payload.get("result")?;
    result.get("fingerprint")?.as_str()
}

/// The name of the algorithm of `fingerprint`, which its prefix states (RCP-3.4a).
fn algorithm(fingerprint: Option<&str>) -> Option<&str> {
    fingerprint?.split_once(':').map(|(name, _)| name)
}

/// `differences`, in the order of RCP-6.7a.
fn differences(first: &Compared, second: &Compared) -> Vec<&'static str> {
    let differs = |of: &dyn Fn(&Compared) -> Vec<Option<Value>>| of(first) != of(second);
    let pinned =
        |name: &'static str| move |compared: &Compared| vec![clear(compared, "pinned", name)];
    let checks: [(&'static str, bool); 7] = [
        ("query", query(first) != query(second)),
        ("model", differs(&pinned("model"))),
        ("reference_time", differs(&pinned("reference_time"))),
        ("time_zone", differs(&pinned("time_zone"))),
        (
            "data",
            differs(&|compared| receipt(compared, &["manifest_id", "data_versions_hash"])),
        ),
        (
            "engine",
            differs(&|compared| receipt(compared, &["engine"])),
        ),
        ("permissions", permissions(first) != permissions(second)),
    ];
    checks
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect()
}

/// The RFC 8785 form of the sealed request, without `session` (RCP-6.7a, AUD-3.2).
fn query(compared: &Compared) -> Option<String> {
    canonical_json(compared.unsealed.0.request()).ok()
}

/// The members `names` of the receipt payload.
fn receipt(compared: &Compared, names: &[&str]) -> Vec<Option<Value>> {
    names
        .iter()
        .map(|name| compared.detail.payload.get(*name).cloned())
        .collect()
}

/// The member `name` of the object `object` of the clear part of the start record.
fn clear(compared: &Compared, object: &str, name: &str) -> Option<Value> {
    compared
        .detail
        .request
        .start()
        .get(object)
        .and_then(|object| object.get(name))
        .cloned()
}

/// The permissions of a request: the names of its roles, scopes and attributes, and the values
/// of its attributes (RCP-6.7a).
type Permissions = (
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeMap<String, Value>,
);

/// The permissions of `compared`.
fn permissions(compared: &Compared) -> Permissions {
    let start = compared.detail.request.start();
    let names = |member: &str| -> BTreeSet<String> {
        start
            .get(member)
            .and_then(Value::as_array)
            .map_or_else(BTreeSet::new, |names| {
                names
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    };
    let values = compared.unsealed.0.security_context().attributes.clone();
    (
        names("roles"),
        names("scopes"),
        names("attribute_names"),
        values,
    )
}

/// `permissions_detail`, from the first to the second: names only, never attribute values
/// (RCP-6.7a).
fn permissions_detail(first: &Compared, second: &Compared) -> Map<String, Value> {
    let (first_roles, first_scopes, first_names, first_values) = permissions(first);
    let (second_roles, second_scopes, second_names, second_values) = permissions(second);
    let difference = |from: &BTreeSet<String>, to: &BTreeSet<String>| -> Vec<String> {
        to.difference(from).cloned().collect()
    };
    let changed: BTreeSet<&String> = first_names
        .iter()
        .chain(&second_names)
        .chain(first_values.keys())
        .chain(second_values.keys())
        .filter(|name| {
            first_names.contains(*name) != second_names.contains(*name)
                || first_values.get(*name) != second_values.get(*name)
        })
        .collect();
    let mut detail = Map::new();
    detail.insert(
        "roles_added".to_owned(),
        json!(difference(&first_roles, &second_roles)),
    );
    detail.insert(
        "roles_removed".to_owned(),
        json!(difference(&second_roles, &first_roles)),
    );
    detail.insert(
        "scopes_added".to_owned(),
        json!(difference(&first_scopes, &second_scopes)),
    );
    detail.insert(
        "scopes_removed".to_owned(),
        json!(difference(&second_scopes, &first_scopes)),
    );
    detail.insert("attributes_changed".to_owned(), json!(changed));
    detail
}
