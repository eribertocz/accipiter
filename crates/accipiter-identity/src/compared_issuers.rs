//! The fields of the trusted issuers that a change of the issuers compares, and the changes
//! between two of their sets (AUD-3.6).
//!
//! For each issuer: `id`, `issuer`, `user_type`, `lane`, the address of its keys (`jwks_uri`,
//! absent when its keys are found by discovery from `issuer`, IDN-2.4), `max_scopes`,
//! `machine_clients`, `agent_clients`, `allow_external_machines`, and the SHA-256 of the file of
//! `identity.tls_trust_bundle` (IDN-2.4a), never its content. None of them is a secret.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use accipiter_ports::{IssuerChange, IssuerChangeKind, ScopeChanges, UserType};
use aws_lc_rs::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};

use crate::IdentitySettings;

/// The compared fields of one issuer (AUD-3.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparedIssuer {
    /// `id`.
    pub id: String,
    /// `issuer`.
    pub issuer: String,
    /// `user_type`: `internal`, `external` or `machine`.
    pub user_type: String,
    /// `lane`.
    pub lane: String,
    /// `jwks_uri`, the declared address of its keys (IDN-2.4).
    pub jwks_uri: Option<String>,
    /// `max_scopes`, by name.
    pub max_scopes: BTreeSet<String>,
    /// `machine_clients`.
    pub machine_clients: BTreeSet<String>,
    /// `agent_clients`. An issuer that declares none is written without it, as its configuration
    /// is, so its absence is read as none (AUD-3.6).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub agent_clients: BTreeSet<String>,
    /// `allow_external_machines`.
    pub allow_external_machines: bool,
    /// The SHA-256 of the file of `identity.tls_trust_bundle`, `sha256:` and 64 lower-case
    /// hexadecimal digits, when it is declared.
    pub tls_trust_bundle: Option<String>,
}

/// The file of `identity.tls_trust_bundle` cannot be read (IDN-2.4a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustBundleUnreadable;

/// The compared fields of a set of issuers, sorted by `id` (AUD-3.6).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComparedIssuers(Vec<ComparedIssuer>);

impl ComparedIssuers {
    /// The compared fields of the issuers of `settings`, the file of its trust bundle read to
    /// hash it.
    ///
    /// # Errors
    ///
    /// [`TrustBundleUnreadable`] when the file of the trust bundle cannot be read.
    pub fn of(settings: &IdentitySettings) -> Result<Self, TrustBundleUnreadable> {
        let bundle = settings
            .tls_trust_bundle()
            .map(|path| std::fs::read(path).map(|bytes| sha256(&bytes)))
            .transpose()
            .map_err(|_| TrustBundleUnreadable)?;
        let issuers = settings
            .issuers()
            .iter()
            .map(|issuer| ComparedIssuer {
                id: issuer.id.as_str().to_owned(),
                issuer: issuer.issuer.clone(),
                user_type: user_type_name(issuer.user_type).to_owned(),
                lane: issuer.lane.as_str().to_owned(),
                jwks_uri: issuer.jwks_uri.clone(),
                max_scopes: issuer
                    .max_scopes
                    .iter()
                    .map(|scope| scope.name().to_owned())
                    .collect(),
                machine_clients: issuer.machine_clients.clone(),
                agent_clients: issuer.agent_clients.clone(),
                allow_external_machines: issuer.allow_external_machines,
                tls_trust_bundle: bundle.clone(),
            })
            .collect();
        Ok(Self::from_issuers(issuers))
    }

    /// The set of `issuers`, sorted by `id`.
    #[must_use]
    pub fn from_issuers(mut issuers: Vec<ComparedIssuer>) -> Self {
        issuers.sort_by(|first, second| first.id.cmp(&second.id));
        Self(issuers)
    }

    /// The issuers, sorted by `id`.
    #[must_use]
    pub fn issuers(&self) -> &[ComparedIssuer] {
        &self.0
    }

    /// The hash of the compared fields: `sha256:` and 64 lower-case hexadecimal digits of
    /// their JSON, in the order of `id`.
    #[must_use]
    pub fn hash(&self) -> String {
        let bytes = serde_json::to_vec(&self.0).unwrap_or_default();
        sha256(&bytes)
    }

    /// The changes from `previous` to these issuers, sorted by issuer `id` (AUD-3.6): an issuer
    /// only here is `added`, one only in `previous` is `removed`, and one in both whose
    /// compared fields differ is `changed`, with the names of those fields and, when
    /// `max_scopes` changed, the scopes added and removed.
    #[must_use]
    pub fn changes(&self, previous: &Self) -> Vec<IssuerChange> {
        let before: BTreeMap<&str, &ComparedIssuer> = previous
            .0
            .iter()
            .map(|issuer| (issuer.id.as_str(), issuer))
            .collect();
        let after: BTreeMap<&str, &ComparedIssuer> = self
            .0
            .iter()
            .map(|issuer| (issuer.id.as_str(), issuer))
            .collect();
        let identifiers: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
        identifiers
            .into_iter()
            .filter_map(|id| match (before.get(id), after.get(id)) {
                (None, Some(_)) => Some(entry(id, IssuerChangeKind::Added)),
                (Some(_), None) => Some(entry(id, IssuerChangeKind::Removed)),
                (Some(old), Some(new)) => changed(old, new),
                (None, None) => None,
            })
            .collect()
    }
}

/// The entry of an issuer `id` added or removed.
fn entry(id: &str, change: IssuerChangeKind) -> IssuerChange {
    IssuerChange {
        issuer_id: id.to_owned(),
        change,
        fields: Vec::new(),
        scopes: None,
    }
}

/// The entry of an issuer whose compared fields went from `old` to `new`, or `None` when none
/// differs.
fn changed(old: &ComparedIssuer, new: &ComparedIssuer) -> Option<IssuerChange> {
    let differences = [
        ("issuer", old.issuer != new.issuer),
        ("user_type", old.user_type != new.user_type),
        ("lane", old.lane != new.lane),
        ("jwks_uri", old.jwks_uri != new.jwks_uri),
        ("max_scopes", old.max_scopes != new.max_scopes),
        (
            "machine_clients",
            old.machine_clients != new.machine_clients,
        ),
        ("agent_clients", old.agent_clients != new.agent_clients),
        (
            "allow_external_machines",
            old.allow_external_machines != new.allow_external_machines,
        ),
        (
            "tls_trust_bundle",
            old.tls_trust_bundle != new.tls_trust_bundle,
        ),
    ];
    let fields: Vec<&'static str> = differences
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect();
    if fields.is_empty() {
        return None;
    }
    let scopes = (old.max_scopes != new.max_scopes).then(|| ScopeChanges {
        added: new
            .max_scopes
            .difference(&old.max_scopes)
            .cloned()
            .collect(),
        removed: old
            .max_scopes
            .difference(&new.max_scopes)
            .cloned()
            .collect(),
    });
    Some(IssuerChange {
        issuer_id: new.id.clone(),
        change: IssuerChangeKind::Changed,
        fields,
        scopes,
    })
}

/// The name of `user_type` in the configuration (IDN-2.1).
const fn user_type_name(user_type: UserType) -> &'static str {
    match user_type {
        UserType::Internal => "internal",
        UserType::External => "external",
        UserType::Machine => "machine",
    }
}

/// `sha256:` and the 64 lower-case hexadecimal digits of the SHA-256 of `bytes`.
fn sha256(bytes: &[u8]) -> String {
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, bytes).as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests;
