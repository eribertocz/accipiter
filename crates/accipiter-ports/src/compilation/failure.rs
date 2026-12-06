//! Why a question did not compile (REC-6.4, ERR-2.3).

/// One diagnostic of a compilation error, as the compiler gives it (REC-6.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileDiagnostic {
    /// Its code.
    pub code: String,
    /// Its message.
    pub message: String,
    /// Its location: a JSON Pointer into the question (ERR-2.2), when it has one.
    pub location: Option<String>,
}

/// A question that did not compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileFailure {
    /// The compiler rejected the question.
    Rejected {
        /// Every diagnostic, in the compiler's order (ERR-2.3); never empty.
        diagnostics: Vec<CompileDiagnostic>,
        /// The codes of the warnings, for the audit log only (REC-6.6).
        warnings: Vec<String>,
    },
    /// The model or a document could not be read: an unexpected failure (ERR-1.9).
    Internal,
}
