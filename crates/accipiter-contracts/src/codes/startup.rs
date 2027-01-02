//! The codes that stop Accipiter from starting (ERR-1.10).

/// Declares [`StartupCode`] from one line per code: variant, text and fixed message.
macro_rules! startup_codes {
    ($($variant:ident => $text:literal, $message:literal;)*) => {
        /// A code that stops Accipiter from starting (class "Does not start" of the registry).
        ///
        /// It never reaches a client, so it has no class of ERR-3 and no error document: it is
        /// only an event, with the fixed message of the ERR-1.10 table (ERR-1.5).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum StartupCode {
            $(
                #[doc = concat!("`", $text, "`: ", $message)]
                $variant,
            )*
        }

        impl StartupCode {
            /// Every code, in the order of the ERR-1.10 table.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The text of the code, as the registry writes it.
            #[must_use]
            pub const fn text(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            /// The fixed English message of the code (ERR-1.5, ERR-1.10).
            #[must_use]
            pub const fn message(self) -> &'static str {
                match self {
                    $(Self::$variant => $message,)*
                }
            }
        }
    };
}

startup_codes! {
    OpsSecretInvalid => "ACC_OPS_SECRET_INVALID",
        "A secret does not have the form its use requires.";
    OpsSecretsPermissions => "ACC_OPS_SECRETS_PERMISSIONS",
        "The secrets store has unsafe permissions.";
    OpsSealsNotSeparate => "ACC_OPS_SEALS_NOT_SEPARATE",
        "The seals place must be separate from the durable store.";
    OpsConditionalWriteUnsupported => "ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED",
        "The durable store does not support conditional writes.";
    OpsLocalPlaceShared => "ACC_OPS_LOCAL_PLACE_SHARED",
        "A local storage directory is already used by another replica.";
    OpsKeyReused => "ACC_OPS_KEY_REUSED",
        "Two uses of keys share the same key.";
    LimMemoryBudget => "ACC_LIM_MEMORY_BUDGET",
        "The declared memory exceeds the budget.";
    ExdEngineVersion => "ACC_EXD_ENGINE_VERSION",
        "The version of the data store engine is not supported.";
    DisValueSearchFieldInvalid => "ACC_DIS_VALUE_SEARCH_FIELD_INVALID",
        "A field listed for the search by value cannot be searched.";
    IdnTrustBundleInvalid => "ACC_IDN_TRUST_BUNDLE_INVALID",
        "The file of trusted authorities is not valid.";
}
