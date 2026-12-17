//! The `veritas-knowledge` MCP server: serves a constitution that was verified at startup.
//!
//! The server holds the verified text in memory, so editing a file on disk after startup changes
//! nothing it serves until it is restarted and verified again. It exposes one read-only tool and
//! has no write path.

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock as Content, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::{ErrorData as McpError, ServerHandler, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use veritas_constitution::Constitution;

/// Arguments of `constitution_get`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ConstitutionGetArgs {
    /// Manifest path of the file to read, for example `PRINCIPLES.md`. Omit it to list every file.
    #[serde(default)]
    pub path: Option<String>,
}

/// MCP server over a verified [`Constitution`].
#[derive(Clone)]
pub struct KnowledgeServer {
    constitution: std::sync::Arc<Constitution>,
    // Read by the `#[tool_handler]` expansion.
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl KnowledgeServer {
    /// Wrap an already verified constitution.
    #[must_use]
    pub fn new(constitution: Constitution) -> Self {
        Self {
            constitution: std::sync::Arc::new(constitution),
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        description = "Read the verified constitution. With `path`, returns that file's text; \
        without it, lists the available files. The constitution is read-only and was checked \
        against its SHA-256 manifest when the server started."
    )]
    async fn constitution_get(
        &self,
        Parameters(args): Parameters<ConstitutionGetArgs>,
    ) -> Result<CallToolResult, McpError> {
        let text = match args.path.as_deref() {
            None => self.constitution.files().collect::<Vec<_>>().join("\n"),
            Some(path) => self
                .constitution
                .file(path)
                .ok_or_else(|| {
                    McpError::invalid_params(format!("no constitution file `{path}`"), None)
                })?
                .to_owned(),
        };
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }
}

#[tool_handler]
impl ServerHandler for KnowledgeServer {
    fn get_info(&self) -> ServerConfig {
        // `from_build_env` reads rmcp's own package metadata, so patch the fields.
        let mut implementation = Implementation::from_build_env();
        implementation.name = "veritas-knowledge".into();
        implementation.version = env!("CARGO_PKG_VERSION").into();
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(implementation)
            .with_instructions(
                "Serves the VeritasAxiom constitution, read-only. Call `constitution_get` to list \
                 files or read one.",
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> (KnowledgeServer, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("A.md"), "# a\n").unwrap();
        let manifest = dir.path().join("..").join(format!(
            "manifest-{}",
            dir.path().file_name().unwrap().to_string_lossy()
        ));
        std::fs::write(
            &manifest,
            veritas_constitution::generate_manifest(dir.path()).unwrap(),
        )
        .unwrap();
        let constitution = Constitution::load(dir.path(), &manifest).unwrap();
        std::fs::remove_file(manifest).unwrap();
        (KnowledgeServer::new(constitution), dir)
    }

    fn text(result: &CallToolResult) -> String {
        serde_json::to_value(result).unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn lists_and_reads_verified_files() {
        let (server, _dir) = server();
        let listed = server
            .constitution_get(Parameters(ConstitutionGetArgs { path: None }))
            .await
            .unwrap();
        assert_eq!(text(&listed), "A.md");
        let read = server
            .constitution_get(Parameters(ConstitutionGetArgs {
                path: Some("A.md".into()),
            }))
            .await
            .unwrap();
        assert_eq!(text(&read), "# a\n");
    }

    #[tokio::test]
    async fn serves_the_verified_text_even_if_the_file_changes_on_disk() {
        let (server, dir) = server();
        std::fs::write(dir.path().join("A.md"), "# tampered\n").unwrap();
        let read = server
            .constitution_get(Parameters(ConstitutionGetArgs {
                path: Some("A.md".into()),
            }))
            .await
            .unwrap();
        assert_eq!(text(&read), "# a\n");
    }

    #[tokio::test]
    async fn refuses_paths_outside_the_manifest() {
        let (server, _dir) = server();
        for path in ["../etc/passwd", "/etc/passwd", "B.md", ""] {
            let result = server
                .constitution_get(Parameters(ConstitutionGetArgs {
                    path: Some(path.into()),
                }))
                .await;
            assert!(result.is_err(), "{path:?} must be refused");
        }
    }
}
