//! The types of one entry of the route table: method, path template, version and route.
//!
//! These types hold data only. They name no HTTP library and no handler: the transport builds
//! its router from them.

use core::fmt;

use accipiter_core::Scope;

/// An HTTP method that a route of the API answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Method {
    /// `GET`.
    Get,
    /// `POST`.
    Post,
    /// `PUT`.
    Put,
    /// `DELETE`.
    Delete,
}

impl Method {
    /// The lower-case name of the method, as `OpenAPI` writes it in a path item.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Put => "put",
            Self::Delete => "delete",
        }
    }

    /// The name of the method in an HTTP request: `GET`, `POST`, `PUT` or `DELETE`.
    #[must_use]
    pub const fn http_name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }

    /// The method whose HTTP name is `name`, compared exactly (RFC 9110, section 9.1).
    #[must_use]
    pub fn from_http_name(name: &str) -> Option<Self> {
        [Self::Get, Self::Post, Self::Put, Self::Delete]
            .into_iter()
            .find(|method| method.http_name() == name)
    }
}

/// A version of Accipiter, `major.minor.patch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    major: u16,
    minor: u16,
    patch: u16,
}

impl Version {
    /// The version `major.minor.patch`.
    #[must_use]
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// The version of this build of Accipiter, from the version of the workspace.
    #[must_use]
    pub const fn running() -> Self {
        parse_version(env!("CARGO_PKG_VERSION"))
    }

    /// The major number.
    #[must_use]
    pub const fn major(self) -> u16 {
        self.major
    }

    /// The minor number.
    #[must_use]
    pub const fn minor(self) -> u16 {
        self.minor
    }

    /// The patch number.
    #[must_use]
    pub const fn patch(self) -> u16 {
        self.patch
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Reads `major.minor.patch` at compile time. A part that is not a number of `u16` reads as
/// far as its digits go.
const fn parse_version(text: &str) -> Version {
    let mut remaining = text.as_bytes();
    let (mut major, mut minor, mut patch) = (0_u16, 0_u16, 0_u16);
    let mut part = 0;
    while let [byte, rest @ ..] = remaining {
        if *byte == b'.' {
            part += 1;
            if part == 3 {
                break;
            }
        } else if byte.is_ascii_digit() {
            let digit = (*byte - b'0') as u16;
            let number = match part {
                0 => &mut major,
                1 => &mut minor,
                _ => &mut patch,
            };
            *number = number.saturating_mul(10).saturating_add(digit);
        } else {
            break;
        }
        remaining = rest;
    }
    Version::new(major, minor, patch)
}

/// The path template of a route, written as in `OpenAPI`: `/v1/requests/{id}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathTemplate(&'static str);

impl PathTemplate {
    /// The path template `template`, with its parameters in braces.
    #[must_use]
    pub const fn new(template: &'static str) -> Self {
        Self(template)
    }

    /// The template as written.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// One route of the API: a method on a path template, the operation it is, the scopes it
/// requires and the query parameters it declares, offered from one version on.
///
/// Before `since`, the transport answers `ACC_NOT_YET_AVAILABLE` (RDM-4.1, API-2.11). `since`
/// equals the `x-accipiter-since` of the operation in the API description, `operation` its
/// `operationId`, `scopes` its `x-accipiter-scopes` in their order, and `query_parameters` the
/// names of its parameters `in: query` (API-2.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Route {
    method: Method,
    path: PathTemplate,
    operation: &'static str,
    scopes: &'static [Scope],
    query_parameters: &'static [&'static str],
    since: Version,
}

impl Route {
    /// The route `method path`, the operation `operation`, which lists `scopes`, offered from
    /// `since` on. It declares no query parameter.
    #[must_use]
    pub const fn new(
        method: Method,
        path: PathTemplate,
        operation: &'static str,
        scopes: &'static [Scope],
        since: Version,
    ) -> Self {
        Self {
            method,
            path,
            operation,
            scopes,
            query_parameters: &[],
            since,
        }
    }

    /// The same route, declaring the query parameters `names` (API-2.5).
    #[must_use]
    pub const fn with_query_parameters(mut self, names: &'static [&'static str]) -> Self {
        self.query_parameters = names;
        self
    }

    /// The method the route answers.
    #[must_use]
    pub const fn method(self) -> Method {
        self.method
    }

    /// The path template of the route.
    #[must_use]
    pub const fn path(self) -> PathTemplate {
        self.path
    }

    /// The `operationId` of the route in the API description.
    #[must_use]
    pub const fn operation(self) -> &'static str {
        self.operation
    }

    /// The scopes the API description lists for the operation, in its order. Empty when any
    /// valid token, or none, is enough.
    #[must_use]
    pub const fn scopes(self) -> &'static [Scope] {
        self.scopes
    }

    /// The query parameters the API description declares for the operation (API-2.5).
    #[must_use]
    pub const fn query_parameters(self) -> &'static [&'static str] {
        self.query_parameters
    }

    /// The first version that offers the route.
    #[must_use]
    pub const fn since(self) -> Version {
        self.since
    }
}

#[cfg(test)]
mod tests {
    use super::{Method, Version};

    #[test]
    fn api_8_2_method_is_written_as_in_openapi() {
        let names: Vec<&str> = [Method::Get, Method::Post, Method::Put, Method::Delete]
            .into_iter()
            .map(Method::as_str)
            .collect();
        assert_eq!(names, ["get", "post", "put", "delete"]);
    }

    #[test]
    fn rdm_4_1_running_version_is_the_version_of_the_workspace() {
        assert_eq!(Version::running().to_string(), env!("CARGO_PKG_VERSION"));
        assert_eq!(super::parse_version("1.20.3"), Version::new(1, 20, 3));
    }

    #[test]
    fn api_2_6_method_has_its_http_name() {
        for method in [Method::Get, Method::Post, Method::Put, Method::Delete] {
            assert_eq!(Method::from_http_name(method.http_name()), Some(method));
        }
        assert_eq!(Method::from_http_name("get"), None);
        assert_eq!(Method::from_http_name("OPTIONS"), None);
    }

    #[test]
    fn api_8_2_version_is_written_as_major_minor_patch() {
        assert_eq!(Version::new(0, 11, 2).to_string(), "0.11.2");
    }
}
