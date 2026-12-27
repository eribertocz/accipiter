//! The protected resource metadata of this Accipiter (RFC 9728, IDN-11.1, IDN-11.2).

use accipiter_contracts::canonical::canonical_json;
use serde_json::json;

use super::{SettingsError, SettingsProblem};

/// The path where the door publishes the document (IDN-11.1).
pub const METADATA_PATH: &str = "/.well-known/oauth-protected-resource";

/// The `resource_name` when `identity.resource_name` is not configured (IDN-11.2).
const DEFAULT_RESOURCE_NAME: &str = "Accipiter";

/// The scopes the document lists (IDN-11.2).
const SCOPES_SUPPORTED: [&str; 2] = ["accipiter:discover", "accipiter:query"];

/// The protected resource metadata document and its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceMetadata {
    origin: String,
    address: String,
    served_path: String,
    document: Vec<u8>,
}

/// The scheme of the address of an installation.
#[derive(Clone, Copy, Debug)]
enum Scheme {
    Https,
    /// Plain HTTP on one computer (API-2.2a).
    Http,
}

impl Scheme {
    /// The start of an address of this scheme.
    const fn prefix(self) -> &'static str {
        match self {
            Self::Https => "https://",
            Self::Http => "http://",
        }
    }
}

impl ResourceMetadata {
    /// The document of the resource `resource` (`identity.resource`, an HTTPS address),
    /// served by the issuers `authorization_servers` (the `issuer` of each issuer with
    /// `advertise = true`, in the order of the file) under the name `resource_name`, or
    /// `Accipiter` when it is not configured.
    ///
    /// Its address is that of RFC 9728, section 3.1: the well-known path inserted between the
    /// host and the path of `resource`. The door serves the document at the path of that
    /// address, and also at `/.well-known/oauth-protected-resource`.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] for `identity.resource` when it is not an HTTPS address of printable
    /// ASCII without quotes or backslashes, which a `WWW-Authenticate` parameter can carry.
    pub fn new(
        resource: &str,
        authorization_servers: &[String],
        resource_name: Option<&str>,
    ) -> Result<Self, SettingsError> {
        Self::with_scheme(
            Scheme::Https,
            resource,
            authorization_servers,
            resource_name,
        )
    }

    /// [`Self::new`] for an installation with plain HTTP on one computer, whose `resource` is an
    /// `http://` address (API-2.2a, IDN-11.2). The caller has checked that the installation is
    /// one.
    ///
    /// # Errors
    ///
    /// As [`Self::new`], when `resource` is not an `http://` address.
    pub fn on_one_computer(
        resource: &str,
        authorization_servers: &[String],
        resource_name: Option<&str>,
    ) -> Result<Self, SettingsError> {
        Self::with_scheme(Scheme::Http, resource, authorization_servers, resource_name)
    }

    /// The document of `resource`, whose address has the scheme `scheme`.
    fn with_scheme(
        scheme: Scheme,
        resource: &str,
        authorization_servers: &[String],
        resource_name: Option<&str>,
    ) -> Result<Self, SettingsError> {
        let resource_name = resource_name.unwrap_or(DEFAULT_RESOURCE_NAME);
        let invalid = || {
            SettingsError::new(
                "identity.resource".to_owned(),
                SettingsProblem::HttpsRequired,
            )
        };
        let printable = resource
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'"' && byte != b'\\');
        if !printable {
            return Err(invalid());
        }
        let rest = resource.strip_prefix(scheme.prefix()).ok_or_else(invalid)?;
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if host.is_empty() {
            return Err(invalid());
        }
        let document = json!({
            "resource": resource,
            "authorization_servers": authorization_servers,
            "scopes_supported": SCOPES_SUPPORTED,
            "bearer_methods_supported": ["header"],
            "resource_name": resource_name,
        });
        let document = canonical_json(&document)
            .map_err(|_| invalid())?
            .into_bytes();
        let served_path = format!("{METADATA_PATH}{path}");
        let origin = format!("{}{host}", scheme.prefix());
        Ok(Self {
            address: format!("{origin}{served_path}"),
            origin,
            served_path,
            document,
        })
    }

    /// The address of the document, for `resource_metadata` (IDN-11.3).
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The origin of the resource, its scheme and its host with its port, to which the door adds the path of a
    /// request to form the URI a `DPoP` proof is bound to (IDN-10.3).
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// The path of [`ResourceMetadata::address`], where the door serves the document.
    #[must_use]
    pub fn served_path(&self) -> &str {
        &self.served_path
    }

    /// The document, in canonical JSON.
    #[must_use]
    pub fn document(&self) -> &[u8] {
        &self.document
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn idn_11_2_document_has_the_members_of_the_rule() {
        let servers = ["https://login.company.example".to_owned()];
        let metadata = ResourceMetadata::new(
            "https://accipiter.company.example",
            &servers,
            Some("Accipiter"),
        )
        .unwrap();
        let document: Value = serde_json::from_slice(metadata.document()).unwrap();
        assert_eq!(
            document,
            json!({
                "resource": "https://accipiter.company.example",
                "authorization_servers": ["https://login.company.example"],
                "scopes_supported": ["accipiter:discover", "accipiter:query"],
                "bearer_methods_supported": ["header"],
                "resource_name": "Accipiter",
            })
        );
        assert!(
            !String::from_utf8(metadata.document().to_vec())
                .unwrap()
                .contains("offline_access")
        );
        assert_eq!(
            metadata.address(),
            "https://accipiter.company.example/.well-known/oauth-protected-resource"
        );
    }

    #[test]
    fn idn_11_2_address_inserts_the_well_known_path_before_the_resource_path() {
        let metadata = ResourceMetadata::new("https://company.example/data", &[], None).unwrap();
        assert_eq!(
            metadata.address(),
            "https://company.example/.well-known/oauth-protected-resource/data"
        );
        assert_eq!(
            metadata.served_path(),
            "/.well-known/oauth-protected-resource/data"
        );
        assert_eq!(metadata.origin(), "https://company.example");
    }

    #[test]
    fn idn_11_2_resource_name_defaults_to_accipiter() {
        let metadata = ResourceMetadata::new("https://company.example", &[], None).unwrap();
        let document: Value = serde_json::from_slice(metadata.document()).unwrap();
        assert_eq!(document["resource_name"], "Accipiter");
    }

    #[test]
    fn api_2_2a_the_addresses_of_one_computer_use_plain_http() {
        let resource = "http://localhost:8443/data";
        let metadata = ResourceMetadata::on_one_computer(resource, &[], None).unwrap();
        let document: Value = serde_json::from_slice(metadata.document()).unwrap();
        assert_eq!(document["resource"], resource);
        assert_eq!(
            metadata.address(),
            "http://localhost:8443/.well-known/oauth-protected-resource/data"
        );
        assert_eq!(metadata.origin(), "http://localhost:8443");
        for refused in ["https://localhost:8443", "localhost:8443", "http://"] {
            assert!(ResourceMetadata::on_one_computer(refused, &[], None).is_err());
        }
    }

    #[test]
    fn idn_11_2_resource_must_be_an_https_address() {
        for resource in [
            "http://company.example",
            "https://",
            "company.example",
            "https://company.example/a b",
            "https://company.example/\"",
        ] {
            let refused = ResourceMetadata::new(resource, &[], None).unwrap_err();
            assert_eq!(refused.key(), "identity.resource");
        }
    }
}
