//! The introspection form posted under the limits of IDN-4.4 (IDN-9.5).

use accipiter_ports::Clock;

use super::document::checked;
use super::{FetchFailure, FetchLimits, FormPost, HttpsTransport};
use crate::installation_transport::InstallationTransport;

/// Posts `form` to `address` with the limits of IDN-4.4, and returns the body of the answer.
///
/// As for a document, the limits are checked here as well as in the transport, the time is
/// measured with the injected clock (ENG-4.2), and a redirect is never followed.
pub(crate) fn post_form<T: HttpsTransport, C: Clock>(
    transport: &T,
    clock: &C,
    mode: InstallationTransport,
    address: &str,
    form: &FormPost,
) -> Result<Vec<u8>, FetchFailure> {
    if !mode.permits(address) {
        return Err(FetchFailure::InsecureAddress);
    }
    let limits = FetchLimits::ISSUER;
    let start = clock.now_monotonic();
    let response = transport
        .post_form(address, form, limits)
        .map_err(FetchFailure::Transport)?;
    let (_, body) = checked(clock, start, limits, response)?.into_parts();
    Ok(body)
}
