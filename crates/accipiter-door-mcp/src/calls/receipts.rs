//! The tools of the receipts: retrieving one, verifying one and comparing two own requests
//! (API-4.2, RCP-6.2a, RCP-6.7a).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::Scope;
use accipiter_functions::receipts::{read_comparison, read_receipt, verdict_value};
use serde_json::{Value, json};

use super::{Answer, Call};

impl Call {
    /// The receipt of a request of the caller, as an object (MCP-3.8).
    pub(super) async fn receipt(&self) -> Answer {
        let requested = self.text("request_id").unwrap_or_default();
        let path = &self.shared.path;
        let receipt = path.kept_receipt(self.request_id(), &self.identity, requested);
        Ok(json!({"receipt": receipt.await?.as_str()}))
    }

    /// Whether a receipt is valid and trustworthy (RCP-6.2a).
    pub(super) async fn verdict(&self) -> Answer {
        let body = self.body(&self.arguments)?;
        let receipt = read_receipt(&body).ok_or_else(|| self.failed(ErrorCode::RcpMalformed))?;
        match self.shared.path.verify_receipt(&receipt).await {
            Ok(verdict) => Ok(verdict_value(&verdict)),
            Err(failure) => Err(self.failed(failure.code())),
        }
    }

    /// In what two requests of the caller differ. The scope `accipiter:audit` adds nothing at this
    /// door, so a request of another user does not exist here (MCP-3.8).
    pub(super) async fn comparison(&self) -> Answer {
        let body = self.body(&self.arguments)?;
        let comparison =
            read_comparison(&body).ok_or_else(|| self.failed(ErrorCode::RcpMalformed))?;
        let mut identity = self.identity.clone();
        identity.scopes.remove(&Scope::Audit);
        let path = &self.shared.path;
        let answer = path.compare_receipts(self.caller(&identity), &comparison);
        Ok(Value::Object(answer.await?))
    }
}
