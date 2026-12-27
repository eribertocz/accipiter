//! The identity of a validated token: scopes, roles, attributes, actor and user type
//! (IDN-5 to IDN-8).
//!
//! A claim that these rules read, present with another JSON type than its rule gives, makes the
//! token malformed: `ACC_IDN_TOKEN_MALFORMED` (IDN-3.2).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::common::Door;
use accipiter_ports::{
    DroppedScope, Identity, IdentityRejection, REGISTERED_CLAIMS, Scope, SecurityEvent, Subject,
    UserType, UtcTimestamp, ValidatedIdentity,
};
use serde_json::{Map, Value};

use super::claims::text_member;
use crate::configuration::{AttributeMapping, IssuerSettings, MachineMarker, SCOPE, ScopeSource};

type Claims = Map<String, Value>;

/// An optional string claim; any other JSON type rejects the token.
fn optional_text(claims: &Claims, name: &str) -> Result<Option<String>, IdentityRejection> {
    match claims.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(IdentityRejection::TokenMalformed),
    }
}

/// The names of the scopes in the claim `claim`, separated by spaces; none without the claim.
fn scope_names<'a>(claims: &'a Claims, claim: &str) -> Result<Vec<&'a str>, IdentityRejection> {
    let text = text_member(claims, claim)?.unwrap_or_default();
    Ok(text.split(' ').filter(|name| !name.is_empty()).collect())
}

/// The names of the scopes of the token, in its order: those of its one claim (IDN-6.2), or those
/// of `scope` that the other claim also holds (IDN-6.2a).
fn token_scopes<'a>(
    source: &ScopeSource,
    claims: &'a Claims,
) -> Result<Vec<&'a str>, IdentityRejection> {
    match source {
        ScopeSource::Claim(claim) => scope_names(claims, claim),
        ScopeSource::AlsoIn(other) => {
            let mut asked = scope_names(claims, SCOPE)?;
            let allowed: BTreeSet<&str> = scope_names(claims, other)?.into_iter().collect();
            asked.retain(|name| allowed.contains(name));
            Ok(asked)
        }
    }
}

/// The intersection of the scopes of the token with the ceiling, and one event per distinct
/// scope dropped, in the order of the token (IDN-6.3).
fn scopes(
    issuer: &IssuerSettings,
    claims: &Claims,
) -> Result<(BTreeSet<Scope>, Vec<SecurityEvent>), IdentityRejection> {
    let mut effective = BTreeSet::new();
    let mut dropped = Vec::new();
    let mut seen = BTreeSet::new();
    for name in token_scopes(&issuer.scopes, claims)? {
        if !seen.insert(name) {
            continue;
        }
        match Scope::from_name(name) {
            Some(scope) if issuer.max_scopes.contains(&scope) => {
                effective.insert(scope);
            }
            Some(scope) => dropped.push(SecurityEvent::ScopeAboveCeiling(DroppedScope::Service(
                scope,
            ))),
            None => dropped.push(SecurityEvent::ScopeAboveCeiling(DroppedScope::Foreign)),
        }
    }
    Ok((effective, dropped))
}

/// The roles of `roles_claim`, renamed by `roles_map` and kept only if in `roles_allow`
/// (IDN-7.1 to IDN-7.3).
fn roles(issuer: &IssuerSettings, claims: &Claims) -> Result<BTreeSet<String>, IdentityRejection> {
    let Some(value) = issuer
        .roles_claim
        .as_ref()
        .and_then(|path| path.find(claims))
    else {
        return Ok(BTreeSet::new());
    };
    let names = value.as_array().ok_or(IdentityRejection::TokenMalformed)?;
    let mut roles = BTreeSet::new();
    for name in names {
        let name = name.as_str().ok_or(IdentityRejection::TokenMalformed)?;
        let role = issuer.roles_map.get(name).map_or(name, String::as_str);
        if issuer
            .roles_allow
            .as_ref()
            .is_none_or(|allowed| allowed.contains(role))
        {
            roles.insert(role.to_owned());
        }
    }
    Ok(roles)
}

/// The attributes, unconverted; a missing claim is a missing attribute (IDN-7.4, IDN-7.5). The
/// test issuer takes every top-level claim that is not registered (IDN-12.8).
fn attributes(issuer: &IssuerSettings, claims: &Claims) -> BTreeMap<String, Value> {
    match &issuer.attributes {
        AttributeMapping::Declared(paths) => paths
            .iter()
            .filter_map(|(attribute, path)| Some((attribute.clone(), path.find(claims)?.clone())))
            .collect(),
        AttributeMapping::Unregistered => claims
            .iter()
            .filter(|(name, _)| !REGISTERED_CLAIMS.contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    }
}

/// The actor: the `sub` of `act`, else `client_id`, else `azp` (IDN-8.1).
fn actor(claims: &Claims) -> Result<Option<String>, IdentityRejection> {
    if let Some(act) = claims.get("act") {
        let subject = act.get("sub").and_then(Value::as_str);
        return subject
            .map(|subject| Some(subject.to_owned()))
            .ok_or(IdentityRejection::TokenMalformed);
    }
    match optional_text(claims, "client_id")? {
        Some(client) => Ok(Some(client)),
        None => optional_text(claims, "azp"),
    }
}

/// Whether the claim of `machine_claim` begins with `machine_claim_prefix` (IDN-8.3). A value
/// that is present but not a string makes the token malformed (IDN-3.2).
fn marked_as_machine(
    marker: Option<&MachineMarker>,
    claims: &Claims,
) -> Result<bool, IdentityRejection> {
    let Some(marker) = marker else {
        return Ok(false);
    };
    match marker.claim.find(claims) {
        None => Ok(false),
        Some(Value::String(text)) => Ok(text.starts_with(&marker.prefix)),
        Some(_) => Err(IdentityRejection::TokenMalformed),
    }
}

/// The user type (IDN-8.3): that of the issuer, or `machine` for a client of `machine_clients`.
///
/// In an `internal` or `external` issuer, a token of a machine is rejected unless its client is
/// in `machine_clients`: one whose `sub` equals its `client_id` (RFC 9068, section 2.2), or one
/// marked by the issuer's `machine_claim` and `machine_claim_prefix`. A token without
/// `client_id`, whose `client` is `None`, has no client in `machine_clients`.
fn user_type(
    issuer: &IssuerSettings,
    claims: &Claims,
    subject: &Subject,
    client: Option<&str>,
) -> Result<UserType, IdentityRejection> {
    let marked = marked_as_machine(issuer.machine_marker.as_ref(), claims)?;
    if client.is_some_and(|client| issuer.machine_clients.contains(client)) {
        return Ok(UserType::Machine);
    }
    let machine = marked || client == Some(subject.as_str());
    if issuer.user_type != UserType::Machine && machine {
        return Err(IdentityRejection::MachineNotAllowed);
    }
    Ok(issuer.user_type)
}

/// Builds the identity of a token that passed every check of IDN-3 at `door`, which decides its
/// lane (MCP-1.4).
pub(crate) fn identity(
    door: Door,
    issuer: &IssuerSettings,
    claims: &Claims,
    subject: Subject,
    expires_at: UtcTimestamp,
) -> Result<ValidatedIdentity, IdentityRejection> {
    let (scopes, events) = scopes(issuer, claims)?;
    let client = optional_text(claims, "client_id")?;
    let user_type = user_type(issuer, claims, &subject, client.as_deref())?;
    let identity = Identity {
        issuer_id: issuer.id.clone(),
        subject,
        user_type,
        lane: issuer.lane_at(door, user_type, client.as_deref()),
        scopes,
        roles: roles(issuer, claims)?,
        attributes: attributes(issuer, claims),
        actor: actor(claims)?,
        token_id: optional_text(claims, "jti")?,
        expires_at,
    };
    Ok(ValidatedIdentity { identity, events })
}
