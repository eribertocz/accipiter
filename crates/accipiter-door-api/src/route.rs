//! The types of one entry of the route table: method, path template, version and route.
//!
//! These types hold data only. They name no HTTP library and no handler: the transport builds
//! its router from them.

use core::fmt;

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

/// One route of the API: a method on a path template, offered from one version on.
///
/// Before `since`, the transport answers `ACC_NOT_YET_AVAILABLE` (RDM-4.1). `since` equals the
/// `x-accipiter-since` of the operation in the API description.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Route {
    method: Method,
    path: PathTemplate,
    since: Version,
}

impl Route {
    /// The route `method path`, offered from `since` on.
    #[must_use]
    pub const fn new(method: Method, path: PathTemplate, since: Version) -> Self {
        Self {
            method,
            path,
            since,
        }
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
    fn api_8_2_version_is_written_as_major_minor_patch() {
        assert_eq!(Version::new(0, 11, 2).to_string(), "0.11.2");
    }
}
