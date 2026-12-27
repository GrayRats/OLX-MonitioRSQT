//! MCP client provider: the app is an MCP *client* that calls an analysis tool on a user-configured
//! MCP server (spawned over stdio, or reached over streamable HTTP). The server decides which model
//! to use; it receives only the listing data collected by OLX-RadaRS-QT plus our prompt and schema.
use super::{provider::AiProvider, AiSettings, AnalysisRequest};
use crate::diag::{self, Category, Failure};
use anyhow::{anyhow, Result};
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

/// Record an MCP failure of a known kind; returns the error with the same title and cause.
pub(crate) fn mcp_fail(stage: &str, endpoint: &str, kind: &'static str, body: &str, message: &str) -> anyhow::Error {
    let ev = diag::report(Failure::kind(Category::Mcp, "MCP", stage, endpoint, kind, message).with_body(body));
    anyhow!("{}: {}", ev.title, ev.cause)
}

/// What to show as the endpoint of an MCP server: the program name only (arguments may hold secrets) or the URL.
pub(crate) fn endpoint_label(command: &str, url: &str) -> String {
    if command.trim().is_empty() { url.to_string() } else { format!("stdio: {}", split_command(command).first().cloned().unwrap_or_default()) }
}

/// Pick the failure kind of a tool call from the client error text.
fn call_kind(e: &str) -> &'static str {
    let l = e.to_lowercase();
    if l.contains("-32602") || l.contains("invalid params") || l.contains("invalid argument") {
        "mcp_bad_args"
    } else if l.contains("-32601") || l.contains("unknown tool") || l.contains("tool not found") || l.contains("method not found") {
        "mcp_tool_missing"
    } else if l.contains("closed") || l.contains("disconnect") || l.contains("eof") || l.contains("broken pipe") {
        "mcp_disconnected"
    } else if l.contains("timeout") || l.contains("timed out") {
        "mcp_timeout"
    } else if l.contains("version") || l.contains("protocol") {
        "mcp_protocol"
    } else {
        "mcp_tool_failed"
    }
}

/// After a failed handshake: is this a model server with an OpenAI-compatible API (a common mix-up)?
async fn is_openai_server(url: &str) -> bool {
    let base = url.trim_end_matches('/');
    let base = base.strip_suffix("/mcp").unwrap_or(base);
    let base = base.strip_suffix("/v1").unwrap_or(base);
    let Ok(http) = super::provider::http(3) else { return false };
    let Ok(resp) = http.get(format!("{base}/v1/models")).send().await else { return false };
    if !resp.status().is_success() {
        return false;
    }
    let body = resp.text().await.unwrap_or_default();
    serde_json::from_str::<Value>(&body).is_ok_and(|v| v["data"].is_array())
}

/// `NAME=value` lines → pairs (`NAME` alone, comments and blank lines are ignored: those variables are inherited).
pub fn parse_env(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (k, v) = l.split_once('=')?;
            (!l.starts_with('#') && !k.trim().is_empty()).then(|| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

pub struct McpProvider {
    env: Vec<(String, String)>,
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
        Ok(Self { env: parse_env(&s.mcp_env), command: s.mcp_command.trim().into(), url: s.endpoint.clone(), tool: s.mcp_tool.clone(), compare_tool: s.mcp_compare_tool.clone(), timeout: Duration::from_secs(s.timeout_s), label, client: Mutex::new(None) })
    }

    pub(crate) fn endpoint(&self) -> String {
        endpoint_label(&self.command, &self.url)
    }

    pub(crate) async fn connect(&self) -> Result<Client> {
        let endpoint = self.endpoint();
        if !self.command.is_empty() {
            let parts = split_command(&self.command);
            let (prog, args) = parts.split_first().ok_or_else(|| mcp_fail("connect", &endpoint, "mcp_config", "", ""))?;
            let args = args.to_vec();
            let env = self.env.clone();
            let cmd = CommandWrap::with_new(prog, move |c| {
                c.args(&args);
                for (k, v) in &env {
                    c.env(k, v);
                }
            });
            let transport = TokioChildProcess::new(cmd).map_err(|e| mcp_fail("connect", &endpoint, "mcp_not_started", "", &e.to_string()))?;
            ().serve(transport).await.map_err(|e| {
                let m = e.to_string();
                mcp_fail("initialize", &endpoint, if call_kind(&m) == "mcp_protocol" { "mcp_protocol" } else { "mcp_init" }, "", &m)
            })
        } else if !self.url.is_empty() {
            let transport = StreamableHttpClientTransport::from_uri(self.url.clone());
            match ().serve(transport).await {
                Ok(client) => Ok(client),
                Err(e) => {
                    let m = e.to_string();
                    let kind = if is_openai_server(&self.url).await { "mcp_is_llm" } else if call_kind(&m) == "mcp_protocol" { "mcp_protocol" } else { "mcp_connect" };
                    Err(mcp_fail("initialize", &endpoint, kind, "", &m))
                }
            }
        } else {
            Err(mcp_fail("connect", &endpoint, "mcp_config", "", ""))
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
        let res = client.call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(map)).await.map_err(|e| {
            let m = e.to_string();
            mcp_fail("call_tool", &format!("tool: {tool}"), call_kind(&m), "", &m)
        })?;
        result_text(&res, tool)
    }
}

/// Text of a tool result: structured content when present, otherwise the text blocks.
pub fn result_text(res: &CallToolResult, tool: &str) -> Result<String> {
    let text = res.content.iter().filter_map(|c| c.as_text().map(|t| t.text.as_str())).collect::<Vec<_>>().join("\n");
    if res.is_error == Some(true) {
        return Err(mcp_fail("call_tool", &format!("tool: {tool}"), "mcp_tool_failed", &text, ""));
    }
    if let Some(v) = &res.structured_content {
        return Ok(v.to_string());
    }
    if text.trim().is_empty() {
        return Err(mcp_fail("call_tool", &format!("tool: {tool}"), "mcp_empty", "", ""));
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
            *guard = Some(tokio::time::timeout(self.timeout, self.connect()).await.map_err(|_| mcp_fail("connect", &self.endpoint(), "mcp_timeout", "", ""))??);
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
                Err(mcp_fail("call_tool", &self.endpoint(), "mcp_timeout", "", &crate::i18n::trf("{0} с", &[&self.timeout.as_secs()])))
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
        /// Listing data collected by OLX-RadaRS-QT.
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

    #[tokio::test]
    async fn a_model_server_given_as_mcp_is_named_as_such() {
        use wiremock::{matchers::{method, path}, Mock, MockServer as Http, ResponseTemplate};
        let srv = Http::start().await;
        Mock::given(method("GET")).and(path("/v1/models")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "m"}]}))).mount(&srv).await;
        for url in [srv.uri(), format!("{}/v1", srv.uri())] {
            let s = AiSettings { provider: "mcp".into(), endpoint: url, timeout_s: 10, ..Default::default() };
            let e = McpProvider::new(&s).unwrap().analyze(&req()).await.unwrap_err().to_string();
            assert!(e.contains("OpenAI"), "{e}");
        }
        let plain = Http::start().await;
        assert!(!is_openai_server(&plain.uri()).await, "a 404 everywhere is just an unreachable MCP server");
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
        assert!(p.analyze(&req()).await.unwrap_err().to_string().contains("настройки MCP"));
        let s = AiSettings { provider: "mcp".into(), mcp_command: "/nonexistent/olx-radars-qt-test-server".into(), timeout_s: 10, ..Default::default() };
        assert!(McpProvider::new(&s).unwrap().analyze(&req()).await.is_err());
    }
}
