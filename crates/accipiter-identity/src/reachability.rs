//! The read-only check of `accipiter check --connect`: whether each trusted issuer can be
//! reached and gives at least one usable key (ADM-2.4a, IDN-2.4, IDN-4.2).

use accipiter_ports::{Clock, IssuerId};

use crate::configuration::{DEVELOPMENT_ID, IdentitySettings};
use crate::fetching::HttpsTransport;
use crate::keys::{FetchedKeySource, KeySource};

/// Each issuer of `settings`, in the order of the configuration, with whether its keys can be
/// fetched with `transport` and hold at least one usable key, as the validator fetches them.
/// The test issuer of development mode is not listed: its keys live in the process (IDN-12.5).
/// Nothing is kept and nothing is written.
pub fn issuer_reachability<T: HttpsTransport + 'static, C: Clock + 'static>(
    settings: &IdentitySettings,
    transport: T,
    clock: C,
) -> Vec<(IssuerId, bool)> {
    let keys = FetchedKeySource::new(
        settings,
        transport,
        clock,
        settings.installation_transport(),
    );
    settings
        .issuers()
        .iter()
        .filter(|issuer| issuer.id().as_str() != DEVELOPMENT_ID)
        .map(|issuer| {
            let usable = keys.keys(issuer.id()).is_ok_and(|set| !set.is_empty());
            (issuer.id().clone(), usable)
        })
        .collect()
}
