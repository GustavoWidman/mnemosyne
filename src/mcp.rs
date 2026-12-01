//! The memory as MCP tools, over streamable HTTP at `/mcp/{bank}`. Each tool calls the
//! [`Service`] method its HTTP route calls and answers the same text, in [`Voice::Mcp`]; a
//! refusal comes back as a tool result marked as an error. The server keeps no session: every
//! request stands alone, and the gate admits each one before any tool runs.

use std::sync::Arc;

use axum::http::request::Parts;
use rmcp::handler::server::common::{AsRequestContext, FromContextPart};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::{self, BankName};
use crate::auth::Principal;
use crate::core::{self, Command, Part, Voice};
use crate::service::{Caller, Failure, Reply, Service};

/// Who the gate let in for one request, which bank it asked for, and the gate's refusal if it
/// may not write. The server attaches it to the request before any tool runs.
#[derive(Clone, Debug)]
pub struct Visit {
    pub bank: BankName,
    pub principal: Principal,
    pub write: Result<(), String>,
}

impl<C: AsRequestContext> FromContextPart<C> for Visit {
    fn from_context_part(context: &mut C) -> Result<Self, ErrorData> {
        let extensions = &context.as_request_context().extensions;
        extensions
            .get::<Parts>()
            .and_then(|parts| parts.extensions.get::<Self>())
            .cloned()
            .ok_or_else(|| ErrorData::internal_error("the request passed no gate", None))
    }
}

/// The MCP service for every bank.
pub fn service(service: Arc<Service>) -> StreamableHttpService<Memory, NeverSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .disable_allowed_hosts()
        .enforce_origin_validation();
    let memory = Memory {
        service,
        tool_router: Memory::tool_router(),
    };
    StreamableHttpService::new(move || Ok(memory.clone()), Arc::default(), config)
}

#[derive(Clone)]
pub struct Memory {
    service: Arc<Service>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct WakeArgs {
    /// The part to read, from 1. Leave it out to start from part 1.
    part: Option<usize>,
    /// The document's mark, as the previous part names it.
    mark: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct NoteArgs {
    /// One line.
    text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct NapArgs {
    /// The block the compression names, such as 0-1. Give it with text to save a summary.
    block: Option<String>,
    /// The summary, one line.
    text: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct RecallArgs {
    /// A case-insensitive regex, matched against each whole memory line.
    pattern: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ZoomArgs {
    /// A block the memory names, such as 0-15.
    block: String,
}

#[tool_router]
impl Memory {
    #[tool(
        description = "Read the memory. Call it first, every session, and read every part it \
                       names until \"End of memory.\""
    )]
    async fn wake(&self, visit: Visit, Parameters(args): Parameters<WakeArgs>) -> CallToolResult {
        let part = Part::Number(args.part.unwrap_or(1));
        let compress = visit.write.is_ok();
        self.run(move |s| s.wake(&visit.bank, part, args.mark, &Voice::Mcp, compress))
            .await
    }

    #[tool(description = "Save one memory: a durable fact, decision or lesson, as one line.")]
    async fn note(&self, visit: Visit, Parameters(args): Parameters<NoteArgs>) -> CallToolResult {
        let caller = match writer(&visit) {
            Ok(caller) => caller,
            Err(refusal) => return refusal,
        };
        let note = api::Note {
            text: args.text,
            date: chrono::Local::now().date_naive().to_string(),
            request: Uuid::now_v7(),
        };
        self.run(move |s| s.note(&visit.bank, &note, &caller)).await
    }

    #[tool(
        description = "With no arguments, get the next compression. With block and text, save \
                       the summary of that block."
    )]
    async fn nap(&self, visit: Visit, Parameters(args): Parameters<NapArgs>) -> CallToolResult {
        let caller = match writer(&visit) {
            Ok(caller) => caller,
            Err(refusal) => return refusal,
        };
        match (args.block, args.text) {
            (None, None) => {
                self.run(move |s| s.next_nap(&visit.bank, &Voice::Mcp))
                    .await
            }
            (Some(block), Some(text)) => {
                let nap = api::Nap { block, text };
                self.run(move |s| s.nap(&visit.bank, &nap, &caller)).await
            }
            _ => refused(format!(
                "Give both block and text to save a summary, or neither to get the next \
                 compression: {}",
                Voice::Mcp.say(Command::NextNap)
            )),
        }
    }

    #[tool(description = "Search every memory with a case-insensitive regex.")]
    async fn recall(
        &self,
        visit: Visit,
        Parameters(args): Parameters<RecallArgs>,
    ) -> CallToolResult {
        self.run(move |s| s.recall(&visit.bank, &args.pattern, &Voice::Mcp))
            .await
    }

    #[tool(description = "Open a block of the memory's tree into its two halves.")]
    async fn zoom(&self, visit: Visit, Parameters(args): Parameters<ZoomArgs>) -> CallToolResult {
        self.run(move |s| s.zoom(&visit.bank, &args.block, &Voice::Mcp))
            .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Memory {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("mnemosyne", env!("CARGO_PKG_VERSION")))
            .with_instructions(core::instructions(&Voice::Mcp))
    }
}

impl Memory {
    /// Runs `op` on a blocking thread, as the HTTP routes do, and turns its reply into a tool
    /// result.
    async fn run(&self, op: impl FnOnce(&Service) -> Reply + Send + 'static) -> CallToolResult {
        let service = Arc::clone(&self.service);
        match tokio::task::spawn_blocking(move || op(&service)).await {
            Ok(Ok(text)) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Ok(Err(Failure::Missing(text) | Failure::Refused(text))) => refused(text),
            Ok(Err(Failure::Store(error))) => {
                eprintln!("mnemosyned: {error}");
                refused(format!(
                    "The memory server could not use its database: {error}"
                ))
            }
            Err(_) => refused("The memory server failed while answering. Its log says why."),
        }
    }
}

/// The caller a write records as its source, or the gate's refusal.
fn writer(visit: &Visit) -> Result<Caller, CallToolResult> {
    match &visit.write {
        Ok(()) => Ok(Caller {
            voice: Voice::Mcp,
            source: visit.principal.to_string(),
        }),
        Err(refusal) => Err(refused(refusal.clone())),
    }
}

fn refused(text: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text)])
}
