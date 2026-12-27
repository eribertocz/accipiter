//! Where the token of a request is: only in `Authorization: Bearer` or `Authorization: DPoP`
//! (IDN-1.5, API-2.3).

use accipiter_core::{AccessToken, PresentedToken, ProofContext, TokenScheme};
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::{HeaderMap, HeaderName};
use serde_json::Value;

use crate::form::field_names;
use crate::media::{BodyKind, body_kind};

/// The name a misplaced token takes (RFC 6750, sections 2.2 and 2.3).
const MISPLACED_NAME: &str = "access_token";

/// The header of a `DPoP` proof (RFC 9449, section 4.1).
const DPOP: HeaderName = HeaderName::from_static("dpop");

/// The request a `DPoP` proof is bound to: its method and its absolute URI (RFC 9449, section 4.3).
pub(crate) struct BoundRequest<'a> {
    /// The method, such as `POST`.
    pub(crate) method: &'a str,
    /// The absolute URI: the origin of `identity.resource` and the path of the request.
    pub(crate) uri: String,
}

/// The token a request presents, from its headers, its query string and its body.
///
/// A token outside the `Authorization` header is [`PresentedToken::Misplaced`], even when the
/// header carries one (IDN-1.5). The schemes are compared without regard to case (RFC 9110,
/// section 11.1); any other scheme is no token. Cookies are read only for this check (IDN-1.6).
///
/// The token comes with its scheme, the values of the `DPoP` headers and `bound`, for the
/// verification of a `DPoP` proof (IDN-10.3).
pub(crate) fn presented_token(
    headers: &HeaderMap,
    query: Option<&str>,
    body: &[u8],
    bound: BoundRequest<'_>,
) -> PresentedToken {
    if is_misplaced(headers, query, body) {
        return PresentedToken::Misplaced;
    }
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return if headers.contains_key(AUTHORIZATION) {
            PresentedToken::Unreadable
        } else {
            PresentedToken::Absent
        };
    };
    let Ok(text) = value.to_str() else {
        return PresentedToken::Unreadable;
    };
    let (scheme, token) = text.split_once(' ').unwrap_or((text, ""));
    let scheme = if scheme.eq_ignore_ascii_case("bearer") {
        TokenScheme::Bearer
    } else if scheme.eq_ignore_ascii_case("dpop") {
        TokenScheme::Dpop
    } else {
        return PresentedToken::Absent;
    };
    let proofs = headers
        .get_all(DPOP)
        .iter()
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
        .collect();
    let method = bound.method.to_owned();
    PresentedToken::Header {
        token: AccessToken::new(token.trim_start_matches(' ').to_owned()),
        proof: Some(ProofContext::new(scheme, proofs, method, bound.uri)),
    }
}

/// Whether the request carries a token in its query string, its body or a cookie (IDN-1.5).
fn is_misplaced(headers: &HeaderMap, query: Option<&str>, body: &[u8]) -> bool {
    let in_query = query.is_some_and(|query| field_names(query).any(|name| name == MISPLACED_NAME));
    in_query || in_cookie(headers) || in_body(headers, body)
}

/// Whether a cookie is named `access_token`.
fn in_cookie(headers: &HeaderMap) -> bool {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|text| text.split(';'))
        .any(|pair| pair.split('=').next().unwrap_or_default().trim() == MISPLACED_NAME)
}

/// Whether a JSON body has a top-level member, or a form body a field, `access_token`.
fn in_body(headers: &HeaderMap, body: &[u8]) -> bool {
    match body_kind(headers) {
        BodyKind::Json => serde_json::from_slice::<Value>(body)
            .is_ok_and(|value| value.get(MISPLACED_NAME).is_some()),
        BodyKind::Form => std::str::from_utf8(body)
            .is_ok_and(|text| field_names(text).any(|name| name == MISPLACED_NAME)),
        BodyKind::Untyped | BodyKind::Other => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use axum::http::header::CONTENT_TYPE;

    fn headers(pairs: &[(axum::http::HeaderName, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(name, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    fn presented_token(headers: &HeaderMap, query: Option<&str>, body: &[u8]) -> PresentedToken {
        let bound = BoundRequest {
            method: "POST",
            uri: "https://accipiter.test.example/v1/query".to_owned(),
        };
        super::presented_token(headers, query, body, bound)
    }

    fn token_of(presented: PresentedToken) -> Option<String> {
        match presented {
            PresentedToken::Header { token, .. } => Some(token.expose().to_owned()),
            _ => None,
        }
    }

    fn proof_of(presented: PresentedToken) -> Option<ProofContext> {
        match presented {
            PresentedToken::Header { proof, .. } => proof,
            _ => None,
        }
    }

    #[test]
    fn idn_10_3_the_scheme_the_proofs_the_method_and_the_uri_are_passed() {
        let dpop = headers(&[(AUTHORIZATION, "dpop abc"), (DPOP, "proof-1")]);
        let proof = proof_of(presented_token(&dpop, None, b"")).unwrap();
        assert_eq!(proof.scheme(), TokenScheme::Dpop);
        assert_eq!(proof.expose_proofs(), ["proof-1"]);
        assert_eq!(proof.method(), "POST");
        assert_eq!(proof.uri(), "https://accipiter.test.example/v1/query");
        let twice = headers(&[
            (AUTHORIZATION, "DPoP abc"),
            (DPOP, "proof-1"),
            (DPOP, "proof-2"),
        ]);
        let proof = proof_of(presented_token(&twice, None, b"")).unwrap();
        assert_eq!(proof.expose_proofs(), ["proof-1", "proof-2"]);
        let bearer = headers(&[(AUTHORIZATION, "Bearer abc")]);
        let proof = proof_of(presented_token(&bearer, None, b"")).unwrap();
        assert_eq!(proof.scheme(), TokenScheme::Bearer);
        assert_eq!(proof.expose_proofs(), Vec::<String>::new());
    }

    #[test]
    fn idn_1_5_bearer_and_dpop_carry_the_token() {
        for value in ["Bearer abc", "bearer abc", "DPoP abc", "BEARER  abc"] {
            let found = presented_token(&headers(&[(AUTHORIZATION, value)]), None, b"");
            assert_eq!(token_of(found).as_deref(), Some("abc"), "{value}");
        }
        let empty = presented_token(&headers(&[(AUTHORIZATION, "Bearer")]), None, b"");
        assert_eq!(token_of(empty).as_deref(), Some(""));
    }

    #[test]
    fn idn_1_5_other_schemes_and_repeated_headers() {
        let basic = presented_token(&headers(&[(AUTHORIZATION, "Basic abc")]), None, b"");
        assert!(matches!(basic, PresentedToken::Absent));
        assert!(matches!(
            presented_token(&HeaderMap::new(), None, b""),
            PresentedToken::Absent
        ));
        let twice = headers(&[(AUTHORIZATION, "Bearer a"), (AUTHORIZATION, "Bearer b")]);
        assert!(matches!(
            presented_token(&twice, None, b""),
            PresentedToken::Unreadable
        ));
    }

    #[test]
    fn idn_1_5_a_token_in_the_query_string_is_misplaced() {
        let valid = headers(&[(AUTHORIZATION, "Bearer abc")]);
        for query in ["access_token=abc", "a=1&access%5Ftoken=abc", "access_token"] {
            let found = presented_token(&valid, Some(query), b"");
            assert!(matches!(found, PresentedToken::Misplaced), "{query}");
        }
        let other = presented_token(&valid, Some("token=abc"), b"");
        assert!(matches!(other, PresentedToken::Header { .. }));
    }

    #[test]
    fn idn_1_5_a_token_in_a_cookie_is_misplaced() {
        let cookie = headers(&[(COOKIE, "theme=dark; access_token=abc")]);
        assert!(matches!(
            presented_token(&cookie, None, b""),
            PresentedToken::Misplaced
        ));
        let other = headers(&[(COOKIE, "theme=dark; my_access_token=abc")]);
        assert!(matches!(
            presented_token(&other, None, b""),
            PresentedToken::Absent
        ));
    }

    #[test]
    fn idn_1_5_a_token_in_the_body_is_misplaced() {
        let json = headers(&[(CONTENT_TYPE, "application/json")]);
        let body = br#"{"access_token":"abc"}"#;
        assert!(matches!(
            presented_token(&json, None, body),
            PresentedToken::Misplaced
        ));
        let nested = br#"{"session":{"access_token":"abc"}}"#;
        assert!(matches!(
            presented_token(&json, None, nested),
            PresentedToken::Absent
        ));
        let form = headers(&[(CONTENT_TYPE, "application/x-www-form-urlencoded")]);
        assert!(matches!(
            presented_token(&form, None, b"a=1&access_token=abc"),
            PresentedToken::Misplaced
        ));
    }
}
