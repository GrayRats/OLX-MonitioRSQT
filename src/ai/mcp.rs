//! MCP client provider: the app is an MCP *client* that calls an analysis tool on a user-configured
//! MCP server (spawned over stdio, or reached over streamable HTTP). The server decides which model
//! to use; it receives only the listing data collected by OLX Radar plus our prompt and schema.
use super::{provider::AiProvider, AiSettings, AnalysisRequest};
use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use rmcp::{
    model::{CallToolRequestParams, CallToolResult},
    service::RunningService,
    transport::{child_process::process_wrap::tokio::CommandWrap, StreamableHttpClientTransport, TokioChildProcess},
    RoleClient, ServiceExt,
};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::Mutex;

type Client = RunningService<RoleClient, ()>;

pub struct McpProvider {
    command: String,
    url: String,
    tool: String,
    compare_tool: String,
    timeout: Duration,
    label: String,
    /// Connection is created lazily and dropped on any error so the next job reconnects.
    client: Mutex<Option<Client>>,
}

/// Split a command line into program + arguments (supports simple "double" and 'single' quotes).
pub fn split_command(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote, mut has) = (vec![], String::new(), None::<char>, false);
    for ch in line.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(ch);
                has = true;
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl McpProvider {
    pub fn new(s: &AiSettings) -> Result<Self> {
        let label = if !s.model.trim().is_empty() {
            s.model.trim().to_string()
        } else {
            format!("mcp:{}", s.mcp_tool)
        };
        Ok(Self { command: s.mcp_command.trim().into(), url: s.endpoint.clone(), tool: s.mcp_tool.clone(), compare_tool: s.mcp_compare_tool.clone(), timeout: Duration::from_secs(s.timeout_s), label, client: Mutex::new(None) })
    }

    async fn connect(&self) -> Result<Client> {
        if !self.command.is_empty() {
            let parts = split_command(&self.command);
            let (prog, args) = parts.split_first().ok_or_else(|| anyhow!("{}", crate::i18n::tr("пустая команда запуска MCP-сервера")))?;
            let args = args.to_vec();
            let cmd = CommandWrap::with_new(prog, move |c| {
                c.args(&args);
            });
            let transport = TokioChildProcess::new(cmd).map_err(|e| anyhow!("{}", crate::i18n::trf("не удалось запустить MCP-сервер: {0}", &[&e])))?;
            ().serve(transport).await.map_err(|e| anyhow!("{}", crate::i18n::trf("MCP-сервер не ответил на рукопожатие: {0}", &[&e])))
        } else if !self.url.is_empty() {
            let transport = StreamableHttpClientTransport::from_uri(self.url.clone());
            ().serve(transport).await.map_err(|e| anyhow!("{}", crate::i18n::trf("MCP-сервер не ответил на рукопожатие: {0}", &[&e])))
        } else {
            bail!("{}", crate::i18n::tr("MCP-сервер не настроен (укажите команду или адрес)"))
        }
    }

    /// Call the analysis tool on an already connected client (also used by tests with an in-memory server).
    pub async fn call(client: &Client, tool: &str, req: &AnalysisRequest) -> Result<String> {
        let mut args = json!({
            "listing": req.listing,
            "instructions": req.system,
            "prompt": req.user,
        });
        if req.kind == super::Kind::Score {
            args["response_schema"] = super::scoring::response_schema();
        }
        let Value::Object(map) = args else { unreachable!() };
        let res = client.call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(map)).await.map_err(|e| anyhow!("{}", crate::i18n::trf("вызов MCP не удался: {0}", &[&e])))?;
        result_text(&res)
    }
}

/// Text of a tool result: structured content when present, otherwise the text blocks.
pub fn result_text(res: &CallToolResult) -> Result<String> {
    let text = res.content.iter().filter_map(|c| c.as_text().map(|t| t.text.as_str())).collect::<Vec<_>>().join("\n");
    if res.is_error == Some(true) {
        bail!("{}", crate::i18n::trf("MCP-инструмент вернул ошибку: {0}", &[&text.chars().take(300).collect::<String>()]));
    }
    if let Some(v) = &res.structured_content {
        return Ok(v.to_string());
    }
    if text.trim().is_empty() {
        bail!("{}", crate::i18n::tr("MCP-инструмент не вернул содержимого"));
    }
    Ok(text)
}

#[async_trait]
impl AiProvider for McpProvider {
    fn model(&self) -> String {
        self.label.clone()
    }

    async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
        let mut guard = self.client.lock().await;
        if guard.as_ref().is_none_or(|c| c.is_closed()) {
            *guard = Some(tokio::time::timeout(self.timeout, self.connect()).await.map_err(|_| anyhow!("{}", crate::i18n::tr("тайм-аут подключения к MCP-серверу")))??);
        }
        let client = guard.as_ref().expect("connected above");
        let tool = if req.kind == super::Kind::Compare { &self.compare_tool } else { &self.tool };
        let out = tokio::time::timeout(self.timeout, Self::call(client, tool, req)).await;
        match out {
            Ok(Ok(text)) => Ok(text),
            Ok(Err(e)) => {
                *guard = None; // reconnect next time
                Err(e)
            }
            Err(_) => {
                *guard = None;
                Err(anyhow!("{}", crate::i18n::trf("тайм-аут вызова MCP ({0} с)", &[&self.timeout.as_secs()])))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::{
        handler::server::{router::tool::ToolRouter, wrapper::Parameters},
        model::{CallToolResult, ContentBlock},
        schemars::{self, JsonSchema},
        tool, tool_handler, tool_router, ServerHandler,
    };
    use serde::Deserialize;
    use std::sync::{Arc, Mutex as StdMutex};

    #[derive(Deserialize, JsonSchema)]
    struct Args {
        /// Listing data collected by OLX Radar.
        listing: Value,
        /// System instructions.
        instructions: String,
        /// Full prompt.
        prompt: String,
        /// JSON schema of the expected answer.
        response_schema: Value,
    }

    #[derive(Clone)]
    struct MockServer {
        tool_router: ToolRouter<Self>,
        seen: Arc<StdMutex<Vec<String>>>,
        mode: &'static str,
    }

    #[tool_router(router = tool_router)]
    impl MockServer {
        /// Analyse one listing.
        #[tool(name = "analyze_listing", description = "Analyse one OLX listing and return the assessment JSON")]
        async fn analyze_listing(&self, Parameters(a): Parameters<Args>) -> Result<CallToolResult, rmcp::ErrorData> {
            self.seen.lock().unwrap().push(format!("{}|{}|{}", a.listing["title"], a.instructions.len() > 10, a.response_schema["type"]));
            let _ = a.prompt;
            match self.mode {
                "error" => Ok(CallToolResult::error(vec![ContentBlock::text("model overloaded")])),
                "empty" => Ok(CallToolResult::success(vec![])),
                _ => Ok(CallToolResult::success(vec![ContentBlock::text("Вот результат: {\"score\": 77, \"summary\": \"ok\"}")])),
            }
        }
    }

    #[tool_handler(router = self.tool_router)]
    impl ServerHandler for MockServer {}

    async fn connected(mode: &'static str) -> (Client, Arc<StdMutex<Vec<String>>>) {
        let seen = Arc::new(StdMutex::new(vec![]));
        let (server_t, client_t) = tokio::io::duplex(65536);
        let server = MockServer { tool_router: MockServer::tool_router(), seen: seen.clone(), mode };
        tokio::spawn(async move {
            let s = server.serve(server_t).await.unwrap();
            let _ = s.waiting().await;
        });
        (().serve(client_t).await.unwrap(), seen)
    }

    fn req() -> AnalysisRequest {
        super::super::build_request(json!({"title": "Rower"}))
    }

    #[tokio::test]
    async fn calls_the_tool_with_listing_prompt_and_schema() {
        let (client, seen) = connected("ok").await;
        let text = McpProvider::call(&client, "analyze_listing", &req()).await.unwrap();
        assert!(text.contains("\"score\": 77"));
        assert_eq!(seen.lock().unwrap().as_slice(), ["\"Rower\"|true|\"object\""]);
        // the answer goes through the same validator as every other provider
        assert_eq!(super::super::scoring::validate(&text, "mcp", "now").unwrap().score, 77);
    }

    #[tokio::test]
    async fn tool_errors_and_empty_results_are_errors() {
        let (client, _) = connected("error").await;
        let e = McpProvider::call(&client, "analyze_listing", &req()).await.unwrap_err().to_string();
        assert!(e.contains("model overloaded"), "{e}");
        let (client, _) = connected("empty").await;
        assert!(McpProvider::call(&client, "analyze_listing", &req()).await.is_err());
        let (client, _) = connected("ok").await;
        assert!(McpProvider::call(&client, "no_such_tool", &req()).await.is_err());
    }

    #[test]
    fn command_line_splitting() {
        assert_eq!(split_command("npx -y my-server --flag"), ["npx", "-y", "my-server", "--flag"]);
        assert_eq!(split_command(r#"python "/opt/my server/run.py" 'a b'"#), ["python", "/opt/my server/run.py", "a b"]);
        assert!(split_command("   ").is_empty());
    }

    #[tokio::test]
    async fn unconfigured_or_missing_server_is_a_clean_error() {
        let s = AiSettings { provider: "mcp".into(), ..Default::default() };
        let p = McpProvider::new(&s).unwrap();
        assert!(p.analyze(&req()).await.unwrap_err().to_string().contains("не настроен"));
        let s = AiSettings { provider: "mcp".into(), mcp_command: "/nonexistent/olx-radar-test-server".into(), timeout_s: 10, ..Default::default() };
        assert!(McpProvider::new(&s).unwrap().analyze(&req()).await.is_err());
    }
}
