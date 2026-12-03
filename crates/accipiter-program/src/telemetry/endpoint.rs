//! `telemetry.otlp_endpoint`: where the three signals go (OPS-5.1).

use super::client::Scheme;

/// The paths of the three signals under the endpoint (OPS-5.1).
pub const TRACES_PATH: &str = "/v1/traces";
/// The path of the metrics.
pub const METRICS_PATH: &str = "/v1/metrics";
/// The path of the logs.
pub const LOGS_PATH: &str = "/v1/logs";

/// Why a value of `telemetry.otlp_endpoint` is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointProblem {
    /// The address is not an absolute `https://` or `http://` address with a host.
    NotAnAddress,
    /// The address is `http://` outside development mode.
    HttpsRequired,
}

/// A valid OTLP endpoint: an HTTPS address, or an HTTP one in development mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtlpEndpoint {
    base: String,
    scheme: Scheme,
}

impl OtlpEndpoint {
    /// Checks `address`; `http://` is accepted only when `development` is true (OPS-5.1).
    ///
    /// # Errors
    ///
    /// [`EndpointProblem`] when the address is refused.
    pub fn new(address: &str, development: bool) -> Result<Self, EndpointProblem> {
        let uri: hyper::Uri = address.parse().map_err(|_| EndpointProblem::NotAnAddress)?;
        let has_host = uri.host().is_some_and(|host| !host.is_empty());
        if !has_host || uri.query().is_some() {
            return Err(EndpointProblem::NotAnAddress);
        }
        let scheme = match uri.scheme_str() {
            Some("https") => Scheme::HttpsOnly,
            Some("http") if development => Scheme::HttpsOrHttp,
            Some("http") => return Err(EndpointProblem::HttpsRequired),
            _ => return Err(EndpointProblem::NotAnAddress),
        };
        Ok(Self {
            base: address.trim_end_matches('/').to_owned(),
            scheme,
        })
    }

    /// The address of the signal whose path is `path`.
    pub fn signal(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Whether the client may also speak plain HTTP.
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_5_1_the_three_signals_go_under_the_endpoint() {
        let endpoint = OtlpEndpoint::new("https://otel.test.example:4318/", false).unwrap();
        assert_eq!(
            endpoint.signal(TRACES_PATH),
            "https://otel.test.example:4318/v1/traces"
        );
        assert_eq!(
            endpoint.signal(METRICS_PATH),
            "https://otel.test.example:4318/v1/metrics"
        );
        assert_eq!(
            endpoint.signal(LOGS_PATH),
            "https://otel.test.example:4318/v1/logs"
        );
        assert_eq!(endpoint.scheme(), Scheme::HttpsOnly);
    }

    #[test]
    fn ops_5_1_http_only_in_development_mode() {
        assert_eq!(
            OtlpEndpoint::new("http://127.0.0.1:4318", false),
            Err(EndpointProblem::HttpsRequired)
        );
        let endpoint = OtlpEndpoint::new("http://127.0.0.1:4318", true).unwrap();
        assert_eq!(endpoint.scheme(), Scheme::HttpsOrHttp);
    }

    #[test]
    fn ops_5_1_an_address_without_scheme_or_host_is_refused() {
        for address in [
            "otel.test.example",
            "ftp://otel.test.example",
            "https://",
            "",
        ] {
            assert_eq!(
                OtlpEndpoint::new(address, true),
                Err(EndpointProblem::NotAnAddress),
                "{address}"
            );
        }
    }
}
