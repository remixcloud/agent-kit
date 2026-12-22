//! The tool server with one log line per tool call: the tool, the caller's hash, the outcome and the time.
//!
//! Inputs and results are never logged, since they may hold values the person typed.

use std::time::Instant;

use http::request::Parts;
use remix_core::mcp::ToolServer;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, InitializeResult, ListToolsResult,
    PaginatedRequestParams,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use sha2::{Digest, Sha256};

use crate::auth::Caller;
use crate::sessions::RemoteSessions;

/// The core's tool server, logging each call.
#[derive(Clone)]
pub struct Logged {
    tools: ToolServer<RemoteSessions>,
}

impl Logged {
    /// Wraps a tool server.
    pub fn new(tools: ToolServer<RemoteSessions>) -> Self {
        Self { tools }
    }
}

impl ServerHandler for Logged {
    fn get_info(&self) -> InitializeResult {
        self.tools.get_info()
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.tools.list_tools(request, context).await
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let started = Instant::now();
        let tool = request.name.to_string();
        let subject = hash_subject(&context);
        let response = self.tools.call_tool(request, context).await;
        let duration = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        tracing::info!(
            tool,
            subject,
            outcome = describe(&response),
            duration_ms = duration,
            "tool call"
        );
        response
    }
}

/// The first 12 hex digits of the SHA-256 of the caller's subject, or of nothing.
fn hash_subject(context: &RequestContext<RoleServer>) -> String {
    let subject = context
        .extensions
        .get::<Parts>()
        .and_then(|parts| parts.extensions.get::<Caller>())
        .map(|caller| caller.customer.claims().sub.as_str())
        .unwrap_or_default();
    Sha256::digest(subject.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One word for how a call ended.
fn describe(response: &Result<CallToolResponse, ErrorData>) -> &'static str {
    match response {
        Ok(CallToolResponse::Complete(result)) if result.is_error == Some(true) => "failed",
        Ok(CallToolResponse::Complete(_)) => "ok",
        Ok(_) => "pending",
        Err(_) => "error",
    }
}
