//! The interface of the compiler: a question compiled against a pinned model and publication
//! (REC-6). `accipiter-semantic` implements it with Menura; nothing here names Menura (ENG-1).

mod failure;
mod plan;

use accipiter_contracts::documents::request::RequestForm;

use crate::{ActiveModel, AdoptedPublication, AskedFilter, Identity, PortFuture};

pub use failure::{CompileDiagnostic, CompileFailure};
pub use plan::{
    ColumnMeaning, CompiledPlan, PlanDetail, PlanDocument, PlanFacts, PlanParameter, PlanVersions,
    ResultColumn,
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
    /// Readies what the compiler reads of the model of `request`, which may take long the first
    /// time, without holding a thread that serves other requests: it comes before
    /// [`Compiler::compile`]. A compiler that needs nothing, such as a test double, keeps this
    /// default.
    fn prepare<'a>(&'a self, request: &'a CompileRequest<'a>) -> PortFuture<'a, ()> {
        let _ = request;
        Box::pin(std::future::ready(()))
    }

    /// Compiles `request`.
    ///
    /// # Errors
    ///
    /// [`CompileFailure::Rejected`] with every diagnostic of the compiler, in its order
    /// (REC-6.4, ERR-2.3); [`CompileFailure::Internal`] for any other failure (ERR-1.9).
    fn compile(&self, request: &CompileRequest<'_>) -> Result<CompiledPlan, CompileFailure>;

    /// What `plan`, compiled for `request`, states of the versions of its data, without holding a
    /// thread that serves other requests (CCH-2.1, CCH-2.4c). A compiler that states none, such as
    /// a test double, keeps this default, and its results are neither stored nor shared.
    fn versions<'a>(
        &'a self,
        request: &'a CompileRequest<'a>,
        plan: &'a CompiledPlan,
    ) -> PortFuture<'a, PlanVersions> {
        let _ = (request, plan);
        Box::pin(std::future::ready(PlanVersions::Unknown))
    }

    /// What the auditor and operator levels of a receipt show of `plan`, compiled for
    /// `request`: its SQL, its parameters, each with its value only when the comparisons the
    /// compiler lists tie it to fields none of which is personal, and its lineage, explanation
    /// and warnings unchanged (RCP-6.4a, RCP-6.5a, AUD-4.11, AUD-4.12).
    ///
    /// # Errors
    ///
    /// [`CompileFailure::Internal`] when `plan` cannot be read.
    fn detail(
        &self,
        request: &CompileRequest<'_>,
        plan: &CompiledPlan,
    ) -> Result<PlanDetail, CompileFailure>;

    /// The producer this compiler writes in every plan, as [`PlanFacts::producer`] holds it;
    /// `None` when it cannot be told without compiling (RCP-5.2).
    fn producer(&self) -> Option<String>;

    /// The members of `asked.filters` of `plan`, compiled for `request`: one per comparison of
    /// its filters against values, in the compiler's order, with the values masked where the
    /// comparison reads personal data (AUD-4.11, AUD-4.12). A compiler that lists no comparison,
    /// such as a test double, keeps this default and gives none.
    ///
    /// # Errors
    ///
    /// [`CompileFailure::Internal`] when the comparisons or the values of `plan` cannot be read.
    fn asked_filters(
        &self,
        request: &CompileRequest<'_>,
        plan: &CompiledPlan,
    ) -> Result<Vec<AskedFilter>, CompileFailure> {
        let _ = (request, plan);
        Ok(Vec::new())
    }
}
