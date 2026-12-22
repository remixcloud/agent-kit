//! The tools as an MCP server, shared by `remix mcp` (stdio) and the remote server (HTTP).
//!
//! A `Sessions` source turns each request into the signed-in person's `Session`. Locally that is
//! the CLI's own sign-in. Remotely it reads the verified caller the HTTP layer put in the request.

use std::future::Future;
use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, InitializeResult,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Map, Value, json};

use crate::Error;
use crate::tools::{self, Session, ToolSpec};

/// What the server tells every agent when it connects.
pub const INSTRUCTIONS: &str = "RemixCloud hosts this person's apps: servers, databases, buckets and clusters, hosted in the EU. \
Call whoami first. When the person has a connected repo and you have its checkout, change apps through files in the deploy folder \
(write_app_file), then commit and push or open a pull request. Otherwise plan_app and show the person the monthly price in plain words. \
When the change raises the monthly price, plan_app gives a link: the person approves the change there, in the panel, \
with a code from their authenticator app, and you call \
apply_app with the plan_id once they say they did. Any other change applies with apply_app after their yes in the chat. \
Never change an app the repo manages directly. Deletes repeat the exact name and \
need the person's yes. Secret values never pass through these tools; they stay in the dashboard. Speak plainly: many people here are not technical.";

/// Gives each request the session of the person who made it.
pub trait Sessions: Send + Sync + 'static {
    /// The session for a request; `parts` holds the HTTP request on the remote server.
    fn session(
        &self,
        parts: Option<&http::request::Parts>,
    ) -> impl Future<Output = Result<Session, Error>> + Send;
}

/// An MCP server over the toolkit's tools.
pub struct ToolServer<S> {
    sessions: Arc<S>,
    tools: Arc<Vec<Tool>>,
}

impl<S> Clone for ToolServer<S> {
    fn clone(&self) -> Self {
        Self {
            sessions: self.sessions.clone(),
            tools: self.tools.clone(),
        }
    }
}

impl<S: Sessions> ToolServer<S> {
    /// A server whose requests get their sessions from `sessions`.
    pub fn new(sessions: Arc<S>) -> Self {
        Self {
            sessions,
            tools: Arc::new(tools::specs().iter().map(to_tool).collect()),
        }
    }
}

impl<S: Sessions> ServerHandler for ToolServer<S> {
    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("remixcloud", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|tool| tool.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !self.tools.iter().any(|tool| tool.name == request.name) {
            return Err(ErrorData::invalid_params(
                format!("there is no tool `{}`", request.name),
                None,
            ));
        }
        let parts = context.extensions.get::<http::request::Parts>();
        let session = match self.sessions.session(parts).await {
            Ok(session) => session,
            Err(error) => {
                return Ok(
                    CallToolResult::structured_error(tools::outcome(Err(error)).value).into(),
                );
            }
        };
        let input = request
            .arguments
            .map(Value::Object)
            .unwrap_or_else(|| json!({}));
        let outcome = tools::call(&session, &request.name, input).await;
        let result = if outcome.failed {
            CallToolResult::structured_error(outcome.value)
        } else {
            CallToolResult::structured(outcome.value)
        };
        Ok(result.into())
    }
}

/// A tool spec as rmcp's `Tool`, with its hints.
fn to_tool(spec: &ToolSpec) -> Tool {
    let schema: Map<String, Value> = spec.input_schema.as_object().cloned().unwrap_or_default();
    let mut tool = Tool::new(spec.name, spec.description, Arc::new(schema));
    tool.title = Some(spec.title.to_string());
    tool.annotations = Some(
        ToolAnnotations::with_title(spec.title)
            .read_only(spec.read_only)
            .destructive(spec.destructive)
            .idempotent(spec.idempotent)
            .open_world(false),
    );
    tool
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spec_becomes_a_tool_with_hints() {
        let tools: Vec<Tool> = tools::specs().iter().map(to_tool).collect();
        assert_eq!(tools.len(), tools::specs().len());
        let delete = tools.iter().find(|tool| tool.name == "delete_app").unwrap();
        assert_eq!(
            delete
                .annotations
                .as_ref()
                .and_then(|hints| hints.destructive_hint),
            Some(true)
        );
        let list = tools.iter().find(|tool| tool.name == "list_apps").unwrap();
        assert_eq!(
            list.annotations
                .as_ref()
                .and_then(|hints| hints.read_only_hint),
            Some(true)
        );
        assert!(!INSTRUCTIONS.contains('\u{2014}'));
    }
}
