//! `doors.api.allowed_origins`: the web origins the door answers (API-2.6).

use super::{SettingsError, SettingsProblem};

/// The web origins whose pages may read the responses of the door. No wildcard (API-2.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllowedOrigins(Vec<String>);

impl AllowedOrigins {
    /// Checks the list `origins`.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] for `doors.api.allowed_origins[<index>]` when an origin holds a `*`:
    /// the list accepts no wildcards, and Accipiter does not start (API-2.6).
    pub fn new(origins: Vec<String>) -> Result<Self, SettingsError> {
        if let Some(index) = origins.iter().position(|origin| origin.contains('*')) {
            let key = format!("doors.api.allowed_origins[{index}]");
            return Err(SettingsError::new(key, SettingsProblem::WildcardOrigin));
        }
        Ok(Self(origins))
    }

    /// Whether `origin` is in the list, compared exactly.
    #[must_use]
    pub(crate) fn allows(&self, origin: &str) -> bool {
        self.0.iter().any(|allowed| allowed == origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_2_6_a_wildcard_origin_is_refused() {
        let refused = AllowedOrigins::new(vec![
            "https://ceyx.company.example".to_owned(),
            "*".to_owned(),
        ]);
        assert_eq!(refused.unwrap_err().key(), "doors.api.allowed_origins[1]");
        let refused = AllowedOrigins::new(vec!["https://*.company.example".to_owned()]);
        assert_eq!(refused.unwrap_err().key(), "doors.api.allowed_origins[0]");
    }

    #[test]
    fn api_2_6_origins_are_compared_exactly() {
        let origins = AllowedOrigins::new(vec!["https://ceyx.company.example".to_owned()]).unwrap();
        assert!(origins.allows("https://ceyx.company.example"));
        assert!(!origins.allows("https://ceyx.company.example:443"));
        assert!(!origins.allows("https://other.company.example"));
    }
}
