//! The interfaces of what the compiler says of a model without executing anything: what one
//! identity may ask of it (DIS-1.1), and the explanation of a question (DIS-8.1a).
//! `accipiter-semantic` implements them with Menura; nothing here names Menura (ENG-1).

use std::fmt;

use crate::{
    ActiveModel, CatalogDocuments, CompileFailure, CompileRequest, Identity, ModelRegistryError,
    ModelVersion, PortFuture,
};

/// A JSON document exactly as the compiler wrote it, with every member it has. Its `Debug` form
/// shows nothing of it: it holds names one identity may see, and an explanation repeats the
/// question (ENG-3.10).
#[derive(Clone, PartialEq, Eq)]
pub struct CompilerDocument(Vec<u8>);

impl CompilerDocument {
    /// The document `bytes`.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// The bytes of the document.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The bytes of the document, for the answer that is the document itself.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl fmt::Debug for CompilerDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CompilerDocument(..)")
    }
}

/// The model a description is asked for.
#[derive(Debug, Clone, Copy)]
pub enum DescribedModel<'a> {
    /// A model already read, such as the one the request pinned (REC-5.2).
    Read(&'a ActiveModel),
    /// A registered version, whether it is active or not, read from the registry (SES-6.7).
    Stored(&'a ModelVersion),
}

/// What one description receives.
#[derive(Debug, Clone, Copy)]
pub struct DescribeRequest<'a> {
    /// The model.
    pub model: DescribedModel<'a>,
    /// The catalog documents the model is read against. Only their schema is read: a
    /// description does not depend on the catalog state.
    pub catalog: &'a CatalogDocuments,
    /// The identity, from which the security context is built (REC-6.2, DIS-1.1).
    pub identity: &'a Identity,
}

/// What one identity may ask of one model (DIS-1.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDescription {
    /// The `model_hash` of the document.
    pub model_hash: String,
    /// The `security_fingerprint` of the document: what the identity may see (DIS-2.2).
    pub security_fingerprint: String,
    /// The document.
    pub document: CompilerDocument,
}

/// The answer of a description that did not fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescribeAnswer {
    /// The description.
    Described(ModelDescription),
    /// The version is not registered, or cannot be read by this version of the compiler or
    /// against the catalog given: there is nothing to describe (DIS-8.3b). No version can be
    /// withdrawn yet; when one can (0.12.0), it is to answer this too, also while a replica
    /// still keeps it loaded, which today is described without asking the registry.
    Unreadable,
}

/// Why a model was not described.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescribeFailure {
    /// The compiler does not admit the security context, with the diagnostics a question of the
    /// same identity gets, or failed (DIS-1.8).
    Compiler(CompileFailure),
    /// The registry could not be read.
    Registry(ModelRegistryError),
}

/// Describes models (DIS-1.1).
pub trait ModelDescriber: Send + Sync {
    /// What the identity of `request` may ask of its model.
    ///
    /// # Errors
    ///
    /// [`DescribeFailure`] when the security context is not admitted, the compiler fails or the
    /// registry cannot be read. A version that cannot be read is
    /// [`DescribeAnswer::Unreadable`], not an error.
    fn describe<'a>(
        &'a self,
        request: DescribeRequest<'a>,
    ) -> PortFuture<'a, Result<DescribeAnswer, DescribeFailure>>;
}

/// Explains questions without executing them (DIS-8.1a).
pub trait Explainer: Send + Sync {
    /// The explanation of the question of `request`, which is compiled as
    /// [`Compiler::compile`](crate::Compiler::compile) compiles it.
    ///
    /// # Errors
    ///
    /// The same [`CompileFailure`] as [`Compiler::compile`](crate::Compiler::compile) for the
    /// same request.
    fn explain<'a>(
        &'a self,
        request: &'a CompileRequest<'a>,
    ) -> PortFuture<'a, Result<CompilerDocument, CompileFailure>>;
}

#[cfg(test)]
mod tests {
    use super::CompilerDocument;

    #[test]
    fn eng_3_10_a_document_of_the_compiler_shows_nothing_in_its_debug_form() {
        let document = CompilerDocument::new(b"{\"datasets\": \"ORDERS\"}".to_vec());
        assert_eq!(format!("{document:?}"), "CompilerDocument(..)");
        assert_eq!(document.bytes(), document.clone().into_bytes());
    }
}
