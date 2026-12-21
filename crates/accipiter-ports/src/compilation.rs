//! The interface of the compiler: a question compiled against a pinned model and publication
//! (REC-6). `accipiter-semantic` implements it with Menura; nothing here names Menura (ENG-1).

mod failure;
mod plan;

use accipiter_contracts::documents::request::RequestForm;

use crate::{ActiveModel, AdoptedPublication, Identity};

pub use failure::{CompileDiagnostic, CompileFailure};
pub use plan::{
    ColumnMeaning, CompiledPlan, PlanDetail, PlanDocument, PlanFacts, PlanParameter, ResultColumn,
};

/// What one compilation receives (REC-6.1, REC-6.2).
#[derive(Debug, Clone, Copy)]
pub struct CompileRequest<'a> {
    /// The pinned model (REC-5.2).
    pub model: &'a ActiveModel,
    /// The pinned publication, whose catalog state the compiler reads (REC-6.2).
    pub publication: &'a AdoptedPublication,
    /// The question of the request, unchanged (REC-2.2, REC-6.1).
    pub question: &'a RequestForm,
    /// The pinned time zone (REC-2.6).
    pub time_zone: &'a str,
    /// The pinned reference time, RFC 3339 (REC-2.7).
    pub reference_time: &'a str,
    /// The identity, from which the security context and the actor are built (REC-6.2).
    pub identity: &'a Identity,
}

/// Compiles questions (REC-6).
pub trait Compiler: Send + Sync {
    /// Compiles `request`.
    ///
    /// # Errors
    ///
    /// [`CompileFailure::Rejected`] with every diagnostic of the compiler, in its order
    /// (REC-6.4, ERR-2.3); [`CompileFailure::Internal`] for any other failure (ERR-1.9).
    fn compile(&self, request: &CompileRequest<'_>) -> Result<CompiledPlan, CompileFailure>;

    /// What the auditor and operator levels of a receipt show of `plan`, a document this
    /// compiler produced: its SQL, its parameters without their values, and its lineage,
    /// explanation and warnings unchanged (RCP-6.4a, RCP-6.5a).
    ///
    /// # Errors
    ///
    /// [`CompileFailure::Internal`] when `plan` cannot be read.
    fn detail(&self, plan: &PlanDocument) -> Result<PlanDetail, CompileFailure>;

    /// The producer this compiler writes in every plan, as [`PlanFacts::producer`] holds it;
    /// `None` when it cannot be told without compiling (RCP-5.2).
    fn producer(&self) -> Option<String>;
}
