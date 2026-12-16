//! `remix mcp`: the tools over stdio for a local agent, with this machine's sign-in.
//!
//! Standard output carries only MCP messages. Logs go to standard error.

use std::future::Future;
use std::sync::Arc;

use remix_core::Error;
use remix_core::mcp::{Sessions, ToolServer};
use remix_core::tools::Session;
use rmcp::ServiceExt;

use crate::exit::Exit;
use crate::session::Source;

/// Gives every request a session from the CLI's own sign-in.
struct LocalSessions {
    source: Source,
}

impl Sessions for LocalSessions {
    fn session(
        &self,
        _parts: Option<&http::request::Parts>,
    ) -> impl Future<Output = Result<Session, Error>> + Send {
        self.source.make_session()
    }
}

/// Serves the tools until the agent closes standard input.
pub async fn run(source: Source) -> anyhow::Result<Exit> {
    let server = ToolServer::new(Arc::new(LocalSessions { source }));
    let service = server.serve(rmcp::transport::stdio()).await?;
    tracing::info!("serving the RemixCloud tools over stdio");
    service.waiting().await?;
    Ok(Exit::Success)
}
