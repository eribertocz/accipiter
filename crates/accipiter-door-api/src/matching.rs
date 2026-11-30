//! Which route of the table a request names: by its path, then by its method.

use crate::route::{Method, Route};
use crate::routes::ROUTES;

/// What the path and the method of a request name in the route table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A route of the table.
    Route(Route),
    /// A path of the table that does not answer this method; the methods it answers, in the
    /// order of the table.
    WrongMethod(Vec<Method>),
    /// A path outside the table (API-2.9).
    Unknown,
    /// `POST /dev/token`, which only development mode adds to the table (IDN-12.7).
    DevelopmentToken,
}

/// The path of the token endpoint of development mode (IDN-12.7).
const DEVELOPMENT_TOKEN_PATH: &str = "/dev/token";

impl Target {
    /// The methods of the path, in the order of the table; empty for an unknown path.
    pub(crate) fn path_methods(&self) -> Vec<Method> {
        match self {
            Self::Route(route) => methods_of(route.path().as_str()),
            Self::WrongMethod(methods) => methods.clone(),
            Self::Unknown => Vec::new(),
            Self::DevelopmentToken => vec![Method::Post],
        }
    }
}

/// The target of `method path` in the route table, which holds `POST /dev/token` only in
/// development mode (IDN-12.7); without it, that path is unknown (API-2.9).
pub(crate) fn find_with(path: &str, method: &str, development: bool) -> Target {
    if !development || path != DEVELOPMENT_TOKEN_PATH {
        return find(path, method);
    }
    if Method::from_http_name(method) == Some(Method::Post) {
        Target::DevelopmentToken
    } else {
        Target::WrongMethod(vec![Method::Post])
    }
}

/// The target of `method path`.
///
/// A path matches a template when they have the same segments, a parameter in braces matching
/// any non-empty segment. When several templates match, the one with the fewest parameters is
/// the path, as `OpenAPI` prefers concrete paths to templated ones.
pub(crate) fn find(path: &str, method: &str) -> Target {
    let Some(template) = ROUTES
        .iter()
        .map(|route| route.path().as_str())
        .filter(|template| matches(template, path))
        .min_by_key(|template| parameters(template))
    else {
        return Target::Unknown;
    };
    let wanted = Method::from_http_name(method);
    ROUTES
        .iter()
        .find(|route| route.path().as_str() == template && Some(route.method()) == wanted)
        .map_or_else(
            || Target::WrongMethod(methods_of(template)),
            |route| Target::Route(*route),
        )
}

/// The methods of the routes of `template`, in the order of the table.
fn methods_of(template: &str) -> Vec<Method> {
    ROUTES
        .iter()
        .filter(|route| route.path().as_str() == template)
        .map(|route| route.method())
        .collect()
}

/// Whether `path` matches `template`.
fn matches(template: &str, path: &str) -> bool {
    let mut templates = template.split('/');
    let mut segments = path.split('/');
    loop {
        match (templates.next(), segments.next()) {
            (None, None) => return true,
            (Some(expected), Some(segment)) if is_parameter(expected) => {
                if segment.is_empty() {
                    return false;
                }
            }
            (Some(expected), Some(segment)) if expected == segment => {}
            _ => return false,
        }
    }
}

/// The number of parameters of `template`.
fn parameters(template: &str) -> usize {
    template
        .split('/')
        .filter(|segment| is_parameter(segment))
        .count()
}

fn is_parameter(segment: &str) -> bool {
    segment.len() > 2 && segment.starts_with('{') && segment.ends_with('}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operation(path: &str, method: &str) -> Option<&'static str> {
        match find(path, method) {
            Target::Route(route) => Some(route.operation()),
            _ => None,
        }
    }

    #[test]
    fn api_2_9_paths_and_methods_find_their_route() {
        assert_eq!(operation("/v1/query", "POST"), Some("query"));
        assert_eq!(
            operation("/v1/requests/abc", "DELETE"),
            Some("cancelRequest")
        );
        assert_eq!(operation("/v1/pages/abc/2", "GET"), Some("getPage"));
        assert_eq!(operation("/healthz", "GET"), Some("healthz"));
    }

    #[test]
    fn api_2_9_a_concrete_path_wins_over_a_template() {
        assert_eq!(
            operation("/v1/receipts/verify", "POST"),
            Some("verifyReceipt")
        );
        assert_eq!(
            find("/v1/receipts/verify", "GET"),
            Target::WrongMethod(vec![Method::Post])
        );
        assert_eq!(
            operation("/v1/admin/models/rollback", "POST"),
            Some("adminRollbackModel")
        );
    }

    #[test]
    fn api_2_9_unknown_paths_and_methods() {
        for path in [
            "/v1/nothing",
            "/v1/query/",
            "/v1/requests/",
            "/",
            "/v1",
            "/v2/query",
        ] {
            assert_eq!(find(path, "POST"), Target::Unknown, "{path}");
        }
        assert_eq!(
            find("/v1/requests/abc", "PUT"),
            Target::WrongMethod(vec![Method::Get, Method::Delete])
        );
        assert_eq!(
            find("/healthz", "HEAD"),
            Target::WrongMethod(vec![Method::Get])
        );
    }

    #[test]
    fn idn_12_7_the_token_path_exists_only_in_development_mode() {
        assert_eq!(find_with("/dev/token", "POST", false), Target::Unknown);
        assert_eq!(
            find_with("/dev/token", "POST", true),
            Target::DevelopmentToken
        );
        assert_eq!(
            find_with("/dev/token", "GET", true),
            Target::WrongMethod(vec![Method::Post])
        );
        assert_eq!(
            find_with("/v1/query", "POST", true),
            find("/v1/query", "POST")
        );
    }
}
