use super::*;

#[test]
fn idn_4_4_an_address_that_is_not_a_uri_fails_without_a_request() {
    let transport = HyperTransport::new(DevelopmentMode::Disabled).unwrap();
    assert_eq!(
        transport.get("not an address", FetchLimits::ISSUER),
        Err(TransportFailure::Connection)
    );
    assert_eq!(
        format!("{transport:?}"),
        "HyperTransport { mode: Disabled, .. }"
    );
}

#[test]
fn idn_2_4_plain_http_is_refused_by_the_client_outside_development_mode() {
    let transport = HyperTransport::new(DevelopmentMode::Disabled).unwrap();
    assert_eq!(
        transport.get("http://127.0.0.1:9/certs", FetchLimits::ISSUER),
        Err(TransportFailure::Connection)
    );
}
