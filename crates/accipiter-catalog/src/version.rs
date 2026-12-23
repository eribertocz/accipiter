//! The version of a catalog (DIS-2.2a).

use accipiter_contracts::documents::catalog::Catalog;
use accipiter_contracts::{CatalogVersion, Contract};
use serde_json::json;

use crate::digest;

/// The version of the catalog of `model_hash` and `security_fingerprint`, in `language`, made by
/// `compiler_version` of Menura.
pub(crate) fn catalog_version(
    model_hash: &str,
    security_fingerprint: &str,
    language: &str,
    compiler_version: &str,
) -> Option<CatalogVersion> {
    let content = json!([
        model_hash,
        security_fingerprint,
        language,
        <Catalog as Contract>::VERSION,
        compiler_version
    ]);
    let digest = digest::of_json(&content)?;
    CatalogVersion::try_from(format!("acc-cat1:{}", digest::hexadecimal(&digest))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value is `sha256` of `["m","s","de","1.0.0","1.6.2"]`, computed apart with
    /// `sha256sum`.
    #[test]
    fn dis_2_2a_the_version_is_the_hash_of_the_canonical_array() {
        let version = catalog_version("m", "s", "de", "1.6.2").unwrap();
        assert_eq!(
            version.as_str(),
            "acc-cat1:8cdd2d71675dc3ceac8470e06f163ce4060b8f577a4cef626e2ebdf8f005a0e5"
        );
    }

    #[test]
    fn dis_2_2a_every_member_of_the_array_changes_the_version() {
        let versions = [
            catalog_version("m", "s", "und", "1.6.2"),
            catalog_version("n", "s", "und", "1.6.2"),
            catalog_version("m", "t", "und", "1.6.2"),
            catalog_version("m", "s", "de", "1.6.2"),
            catalog_version("m", "s", "und", "1.6.3"),
        ];
        for (index, version) in versions.iter().enumerate() {
            assert!(version.is_some());
            assert!(!versions[..index].contains(version), "{index}");
        }
    }
}
