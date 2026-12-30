//! The calls of the tools: their scopes and their arguments (checks 11 and 12 of MCP-2.2a), the
//! function of the core that each one runs, the same as that of the API door (MCP-3.8), and its
//! answer.

mod catalog;
mod discover;
mod query;
mod receipts;
mod sessions;

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_core::{
    AuditCaller, DiscoverFunction, DiscoverReceived, Identity, MonotonicInstant, Received,
    RequestPlace,
};
use accipiter_functions::error_document;
use accipiter_http::accept::{accepts, languages};
use accipiter_http::identity_responses::scope_insufficient;
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::handler::Shared;
use crate::message::ProtocolRequest;
use crate::progress::{EVENT_STREAM, Progress, delivered};
use crate::protocol_error::ProtocolError;
use crate::results::tool_message;
use crate::schema;
use crate::tool::{Scopes, Tool};

/// A `tools/call` that passed the checks of the protocol, of an identified caller.
pub(crate) struct Asked<'a> {
    /// What the connections of the door share.
    pub(crate) shared: &'a Arc<Shared>,
    /// Its tool.
    pub(crate) tool: Tool,
    /// Its message.
    pub(crate) message: ProtocolRequest,
    /// Its headers.
    pub(crate) headers: &'a HeaderMap,
    /// The request, as the core received it for the checks of the protocol.
    pub(crate) received: &'a Received,
    /// Its caller.
    pub(crate) identity: &'a Identity,
    /// Its place among the requests in progress.
    pub(crate) place: &'a RequestPlace,
    /// The reading of the monotonic clock when it arrived.
    pub(crate) arrived: MonotonicInstant,
}

/// What a tool answers: its document, or that of its error (MCP-6.1).
pub(crate) type Answer = Result<Value, Box<ErrorDocument>>;

/// A call that runs, which owns what it needs to go on while its answer is being sent.
pub(crate) struct Call {
    shared: Arc<Shared>,
    tool: Tool,
    arguments: Map<String, Value>,
    /// The request to the function of the tool.
    received: Received,
    identity: Identity,
    /// `Accept-Language` (MCP-3.7).
    languages: Option<String>,
}

/// The answer to `asked`: 403 without its scopes, an error of the protocol for arguments that its
/// schema does not admit, both recorded as a request to its function (MCP-2.2b), and otherwise what
/// the tool answers.
pub(crate) async fn answer(asked: Asked<'_>) -> Response {
    let tool = asked.tool;
    let recorded = asked
        .received
        .to_function(tool.purpose(), Some(tool.operation()));
    if !has_scopes(&asked, &recorded).await {
        let address = asked.shared.metadata.address();
        return scope_insufficient(recorded.request_id, tool.scopes().named(), address);
    }
    let arguments = match arguments(tool, &asked.message.params) {
        Ok(arguments) => arguments,
        Err(error) => {
            let code = error.recorded_code();
            let path = &asked.shared.path;
            path.record_refused(&recorded, asked.identity, code).await;
            return error.response(&asked.message.id);
        }
    };
    let progress = progress(&asked);
    let call = Call {
        shared: Arc::clone(asked.shared),
        tool,
        arguments,
        received: recorded.answered_in(asked.place),
        identity: asked.identity.clone(),
        languages: languages(asked.headers),
    };
    let id = asked.message.id;
    let dropped = call.received.dropped();
    let work = async move {
        let request_id = call.received.request_id;
        tool_message(&id, call.run().await, request_id)
    };
    delivered(Box::pin(work), progress, dropped).await
}

/// Check 11: whether the caller has the scopes of the tool. The core records that it does not.
async fn has_scopes(asked: &Asked<'_>, recorded: &Received) -> bool {
    let path = &asked.shared.path;
    match asked.tool.scopes() {
        Scopes::All(scopes) => path
            .require_scopes(recorded, asked.identity, scopes)
            .await
            .is_ok(),
        Scopes::Any(scopes) => {
            let received = asked.received.to_session(asked.tool.operation());
            path.require_session_scopes(&received, asked.identity, scopes)
                .await
                .is_ok()
        }
    }
}

/// Check 12: the arguments of a call with the parameters `params`, none when it has no member
/// `arguments`.
fn arguments(tool: Tool, params: &Map<String, Value>) -> Result<Map<String, Value>, ProtocolError> {
    let none = Value::Object(Map::new());
    let given = params.get("arguments").unwrap_or(&none);
    let refused = |location| ProtocolError::InvalidArguments { location };
    let schema = schema::arguments::of(tool);
    schema::check(&schema, given, "").map_err(refused)?;
    let mut given = given.clone();
    schema::write_integers(&schema, &mut given);
    match given {
        Value::Object(arguments) => Ok(arguments),
        _ => Err(refused(String::new())),
    }
}

/// How the call tells its progress, if its tool does, its client asks for it with a
/// `progressToken` and takes a stream of events (MCP-7.2).
fn progress(asked: &Asked<'_>) -> Option<Progress> {
    let token = asked.message.progress_token()?;
    let told = asked.tool.tells_progress() && accepts(asked.headers, EVENT_STREAM);
    told.then(|| Progress {
        token: token.clone(),
        clock: asked.shared.path.clock(),
        arrived: asked.arrived,
    })
}

impl Call {
    /// What the function of the tool answers.
    async fn run(self) -> Answer {
        match self.tool {
            Tool::Capabilities => self.capabilities().await,
            Tool::OpenSession => self.open_session().await,
            Tool::DescribeSession => self.describe_session().await,
            Tool::RenewSession => self.renew_session().await,
            Tool::ListCatalog | Tool::DescribeElement | Tool::Combinable | Tool::ModelChanges => {
                self.catalog().await
            }
            Tool::SearchCatalog => self.search_catalog().await,
            Tool::Freshness => self.freshness().await,
            Tool::FieldValues => self.field_values().await,
            Tool::SearchValues => self.search_values().await,
            Tool::Query => self.query().await,
            Tool::GetReceipt => self.receipt().await,
            Tool::VerifyReceipt => self.verdict().await,
            Tool::CompareReceipts => self.comparison().await,
        }
    }

    const fn request_id(&self) -> RequestId {
        self.received.request_id
    }

    /// The request to a discover function, which needs the active model and uses the quota.
    fn discover(&self) -> DiscoverReceived {
        self.discover_as(DiscoverFunction::new(self.tool.operation()))
    }

    fn discover_as(&self, function: DiscoverFunction) -> DiscoverReceived {
        self.received.to_discover(function)
    }

    /// The caller of a function that reads the receipts of others with the scope of an auditor,
    /// which this door never uses (MCP-3.8).
    const fn caller<'a>(&self, identity: &'a Identity) -> AuditCaller<'a> {
        AuditCaller {
            request_id: self.request_id(),
            door: Door::Mcp,
            identity,
        }
    }

    /// The text of the argument `name`, if the call has it.
    fn text(&self, name: &str) -> Option<&str> {
        self.arguments.get(name).and_then(Value::as_str)
    }

    /// The session ticket of the arguments, for a function that takes it outside its body
    /// (MCP-3.7). A text that cannot be a ticket is one that is not valid.
    fn ticket(&self) -> Option<SessionTicket> {
        let text = self.text("session")?.to_owned();
        Some(SessionTicket::try_from(text).unwrap_or_else(|_| SessionTicket::unreadable()))
    }

    /// The body that the function reads: `members` as JSON.
    fn body(&self, members: &Map<String, Value>) -> Result<Vec<u8>, Box<ErrorDocument>> {
        serde_json::to_vec(members).map_err(|_| self.internal())
    }

    /// `answer` as the document of the result.
    fn document(&self, answer: &impl Serialize) -> Answer {
        serde_json::to_value(answer).map_err(|_| self.internal())
    }

    /// The document of `code`.
    fn failed(&self, code: ErrorCode) -> Box<ErrorDocument> {
        let request_id = self.request_id();
        error_document(AccipiterError::new(code, request_id), request_id)
    }

    fn internal(&self) -> Box<ErrorDocument> {
        self.failed(ErrorCode::Internal)
    }
}
