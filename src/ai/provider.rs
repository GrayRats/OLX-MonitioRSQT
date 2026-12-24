//! Model back-ends. `AiProvider` returns the model's raw text; validation happens in `scoring`.
use super::{mcp::McpProvider, scoring, AiSettings, AnalysisRequest};
use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

#[async_trait]
pub trait AiProvider: Send + Sync {
    /// Model name recorded with every analysis (part of the cache key).
    fn model(&self) -> String;
    /// Raw answer text for one listing.
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String>;
}

pub fn build(s: &AiSettings) -> Result<Arc<dyn AiProvider>> {
    if !s.is_ready() {
        bail!("AI provider is not configured");
    }
    Ok(match s.provider.as_str() {
        "mcp" => Arc::new(McpProvider::new(s)?),
        "ollama" => Arc::new(Ollama::new(s)?),
        _ => Arc::new(OpenAiCompatible::new(s)?),
    })
}

fn http(timeout_s: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(timeout_s)).build()?)
}

fn net(e: reqwest::Error) -> anyhow::Error {
    // the URL may carry credentials or internal hosts: never put it into logs or the GUI
    anyhow!("network error: {}", e.without_url())
}

/// `POST {endpoint}/chat/completions` (OpenAI, LM Studio, llama.cpp server, vLLM, OpenRouter…).
pub struct OpenAiCompatible {
    http: reqwest::Client,
    base: String,
    model: String,
    key: Option<String>,
}

impl OpenAiCompatible {
    pub fn new(s: &AiSettings) -> Result<Self> {
        let key = (!s.api_key_env.trim().is_empty()).then(|| std::env::var(s.api_key_env.trim()).ok()).flatten().filter(|k| !k.is_empty());
        Ok(Self { http: http(s.timeout_s)?, base: s.endpoint.clone(), model: s.model.clone(), key })
    }

    async fn call(&self, req: &AnalysisRequest, structured: bool) -> Result<(reqwest::StatusCode, String)> {
        let mut body = json!({
            "model": self.model,
            "temperature": 0,
            "messages": [
                {"role": "system", "content": req.system},
                {"role": "user", "content": req.user},
            ],
        });
        if structured {
            body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "listing_assessment", "strict": true, "schema": scoring::response_schema()}});
        }
        let mut r = self.http.post(format!("{}/chat/completions", self.base)).json(&body);
        if let Some(k) = &self.key {
            r = r.bearer_auth(k);
        }
        let resp = r.send().await.map_err(net)?;
        let status = resp.status();
        Ok((status, resp.text().await.map_err(net)?))
    }
}

#[async_trait]
impl AiProvider for OpenAiCompatible {
    fn model(&self) -> String {
        self.model.clone()
    }
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
        let (mut status, mut body) = self.call(req, true).await?;
        if status == reqwest::StatusCode::BAD_REQUEST || status == reqwest::StatusCode::UNPROCESSABLE_ENTITY {
            // server without structured-output support: ask again with the prompt alone
            (status, body) = self.call(req, false).await?;
        }
        if !status.is_success() {
            bail!("provider HTTP {status}: {}", body.chars().take(200).collect::<String>());
        }
        let v: Value = serde_json::from_str(&body).map_err(|e| anyhow!("provider answer is not JSON: {e}"))?;
        v["choices"][0]["message"]["content"].as_str().map(str::to_string).ok_or_else(|| anyhow!("provider answer has no message content"))
    }
}

/// `POST {endpoint}/api/generate` with a JSON schema in `format` (Ollama ≥ 0.5).
pub struct Ollama {
    http: reqwest::Client,
    base: String,
    model: String,
}

impl Ollama {
    pub fn new(s: &AiSettings) -> Result<Self> {
        Ok(Self { http: http(s.timeout_s)?, base: s.endpoint.clone(), model: s.model.clone() })
    }
}

#[async_trait]
impl AiProvider for Ollama {
    fn model(&self) -> String {
        self.model.clone()
    }
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
        let body = json!({
            "model": self.model, "stream": false, "format": scoring::response_schema(),
            "system": req.system, "prompt": req.user, "options": {"temperature": 0},
        });
        let resp = self.http.post(format!("{}/api/generate", self.base)).json(&body).send().await.map_err(net)?;
        let status = resp.status();
        let text = resp.text().await.map_err(net)?;
        if !status.is_success() {
            bail!("ollama HTTP {status}: {}", text.chars().take(200).collect::<String>());
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| anyhow!("ollama answer is not JSON: {e}"))?;
        v["response"].as_str().map(str::to_string).ok_or_else(|| anyhow!("ollama answer has no 'response'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::{header, method, path}, Mock, MockServer, ResponseTemplate};

    fn req() -> AnalysisRequest {
        super::super::build_request(json!({"title": "t"}))
    }
    fn settings(provider: &str, endpoint: String, key_env: &str) -> AiSettings {
        AiSettings { enabled: true, provider: provider.into(), model: "test-model".into(), endpoint, api_key_env: key_env.into(), ..Default::default() }
    }
    fn chat(content: &str) -> Value {
        json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
    }

    #[tokio::test]
    async fn openai_sends_schema_and_key_and_returns_content() {
        let srv = MockServer::start().await;
        unsafe { std::env::set_var("OLX_TEST_KEY_1", "sekret") };
        Mock::given(method("POST")).and(path("/v1/chat/completions")).and(header("authorization", "Bearer sekret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(chat("{\"score\": 80}"))).expect(1).mount(&srv).await;
        let p = OpenAiCompatible::new(&settings("openai", format!("{}/v1", srv.uri()), "OLX_TEST_KEY_1")).unwrap();
        assert_eq!(p.analyze(&req()).await.unwrap(), "{\"score\": 80}");
        let sent: Value = serde_json::from_slice(&srv.received_requests().await.unwrap()[0].body).unwrap();
        assert_eq!(sent["response_format"]["type"], "json_schema");
        assert_eq!(sent["temperature"], 0);
        assert!(sent["messages"][1]["content"].as_str().unwrap().contains("\"title\": \"t\""));
    }

    #[tokio::test]
    async fn openai_falls_back_when_structured_output_is_rejected() {
        let srv = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(400).set_body_string("response_format unsupported")).up_to_n_times(1).mount(&srv).await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(chat("ok"))).mount(&srv).await;
        let p = OpenAiCompatible::new(&settings("openai", srv.uri(), "")).unwrap();
        assert_eq!(p.analyze(&req()).await.unwrap(), "ok");
        let reqs = srv.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 2);
        let second: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert!(second.get("response_format").is_none());
    }

    #[tokio::test]
    async fn openai_errors_are_reported_without_secrets() {
        let srv = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(401).set_body_string("bad key")).mount(&srv).await;
        let e = OpenAiCompatible::new(&settings("openai", srv.uri(), "")).unwrap().analyze(&req()).await.unwrap_err().to_string();
        assert!(e.contains("401") && e.contains("bad key"), "{e}");
        let dead = OpenAiCompatible::new(&settings("openai", "http://127.0.0.1:1/v1?token=SECRET".into(), "")).unwrap();
        let e = dead.analyze(&req()).await.unwrap_err().to_string();
        assert!(!e.contains("SECRET") && !e.contains("127.0.0.1"), "{e}");
        let garbage = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_string("<html>")).mount(&garbage).await;
        assert!(OpenAiCompatible::new(&settings("openai", garbage.uri(), "")).unwrap().analyze(&req()).await.is_err());
    }

    #[tokio::test]
    async fn ollama_generate_roundtrip() {
        let srv = MockServer::start().await;
        Mock::given(method("POST")).and(path("/api/generate")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"response": "{\"score\": 55}", "done": true}))).mount(&srv).await;
        let p = Ollama::new(&settings("ollama", srv.uri(), "")).unwrap();
        assert_eq!(p.analyze(&req()).await.unwrap(), "{\"score\": 55}");
        let sent: Value = serde_json::from_slice(&srv.received_requests().await.unwrap()[0].body).unwrap();
        assert_eq!((sent["stream"].clone(), sent["format"]["type"].clone()), (json!(false), json!("object")));
    }

    #[test]
    fn build_requires_configuration() {
        assert!(build(&AiSettings::default()).is_err());
        assert!(build(&settings("openai", "http://x/v1".into(), "")).is_ok());
    }
}
