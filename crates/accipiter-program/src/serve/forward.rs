//! Forwarding the audit log to the security system, when `[audit.forward]` is configured
//! (AUD-8.6, AUD-8.7, OPS-5.6).
//!
//! The secret of `authorization` is read from the secrets directory at start-up, like the other
//! secrets (OPS-4.1a). The forwarder runs on a task of its own: a request never waits for it,
//! and a receiver that fails never stops Accipiter (AUD-8.6). `service.instance.id` is the
//! `chain_id` of the replica: the one identifier a replica has, drawn when it starts (AUD-3.5).

use std::sync::Arc;

use accipiter_audit::{AuditLog, ForwardStatus};
use accipiter_core::{Clock, SystemClock};
use accipiter_ports::{AuditWait, ObjectStore};
use accipiter_storage::secrets::{Password, SecretsDirectory};

use super::ServeFailure;
use super::secrets::failure;
use crate::configuration::AuditForwardSettings;
use crate::telemetry::forward::{ForwardTarget, OtlpAuditDestination};
use crate::telemetry::{EXCHANGE_TIME, ExportFailure};

/// Starts forwarding `audit` as `settings` declares, if it declares anything, with the secret of
/// `authorization` read from `secrets`. It must run on the runtime of `serve`.
///
/// # Errors
///
/// [`ServeFailure::SecretInvalid`] or [`ServeFailure::SecretsPermissions`] when the secret cannot
/// be read; [`ServeFailure::CertificateAuthorities`] or [`ServeFailure::Telemetry`] when the
/// exporter cannot be built.
pub fn start_forwarding<S, C, W>(
    settings: Option<&AuditForwardSettings>,
    secrets: &SecretsDirectory,
    audit: &AuditLog<S, C, W>,
) -> Result<Option<ForwardStatus>, ServeFailure>
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    let Some(settings) = settings else {
        return Ok(None);
    };
    let authorization = settings
        .authorization
        .as_ref()
        .map(|name| secrets.password(name).map_err(|error| failure(&error)))
        .transpose()?;
    let instance = audit.chain_id().to_string();
    let target = ForwardTarget {
        endpoint: &settings.endpoint,
        authorization: authorization.as_ref().map(Password::as_str),
        instance: &instance,
        exchange_time: EXCHANGE_TIME,
    };
    let destination =
        OtlpAuditDestination::new(&target, Arc::new(SystemClock::new())).map_err(|failure| {
            match failure {
                ExportFailure::CertificateAuthorities => ServeFailure::CertificateAuthorities,
                ExportFailure::Exporter => ServeFailure::Telemetry,
            }
        })?;
    let forwarder = audit.forwarder(destination, settings.settings);
    let status = forwarder.status();
    tokio::spawn(forwarder.run());
    Ok(Some(status))
}
