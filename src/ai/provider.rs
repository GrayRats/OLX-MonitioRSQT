//! Model back-ends. `AiProvider` returns the model's raw text; validation happens in `scoring`.
//! Every failure is classified by [`crate::diag`] (HTTP status, server wording, network kind) so the
//! Diagnostics tab can explain it; the returned error carries the same title and cause.
use super::{mcp::McpProvider, scoring, AiSettings, AnalysisRequest, Kind};
use crate::diag::{self, Category, Failure};
use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// A model answer with the token counts the server reported (when it did).
#[derive(Debug, Clone, Default)]
pub struct Completion {
    pub text: String,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
}

#[async_trait]
pub trait AiProvider: Send + Sync {
    /// Model name recorded with every analysis (part of the cache key).
    fn model(&self) -> String;
    /// Raw answer text for one listing.
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String>;
    /// Like [`analyze`](Self::analyze) plus token usage. Providers that know the usage override it.
    async fn complete(&self, req: &AnalysisRequest) -> Result<Completion> {
        Ok(Completion { text: self.analyze(req).await?, ..Default::default() })
    }
}

pub fn build(s: &AiSettings) -> Result<Arc<dyn AiProvider>> {
    if !s.is_ready() {
        bail!("{}", crate::i18n::tr("AI-провайдер не настроен"));
    }
    Ok(match s.provider.as_str() {
        "mcp" => Arc::new(McpProvider::new(s)?),
        "ollama" => Arc::new(Ollama::new(s)?),
        _ => Arc::new(OpenAiCompatible::new(s)?),
    })
}

pub(crate) fn http(timeout_s: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(timeout_s)).build()?)
}

fn message_of(ev: &diag::Event, status: Option<u16>) -> anyhow::Error {
    match status {
        Some(s) => anyhow!("{} (HTTP {s}): {}", ev.title, ev.cause),
        None => anyhow!("{}: {}", ev.title, ev.cause),
    }
}

/// Record and describe a non-success HTTP answer.
pub(crate) fn http_fail(service: &str, stage: &str, endpoint: &str, status: u16, body: &str) -> anyhow::Error {
    let ev = diag::report(Failure::http(Category::Api, service, stage, endpoint, status, body));
    message_of(&ev, Some(status))
}

/// Record and describe a failure before any answer. The URL stays out of the message: it may carry credentials.
pub(crate) fn net_fail(service: &str, stage: &str, endpoint: &str, e: reqwest::Error) -> anyhow::Error {
    let kind = diag::net_kind(&e);
    let ev = diag::report(Failure::net(Category::Api, service, stage, endpoint, kind, &crate::errors::net_message(e)));
    message_of(&ev, None)
}

/// Record and describe a failure whose kind is known from the context.
pub(crate) fn kind_fail(service: &str, stage: &str, endpoint: &str, kind: &'static str, body: &str, message: &str) -> anyhow::Error {
    let ev = diag::report(Failure::kind(Category::Api, service, stage, endpoint, kind, message).with_body(body));
    message_of(&ev, None)
}

fn usage(v: &Value, prompt: &str, completion: &str) -> (Option<i64>, Option<i64>) {
    (v[prompt].as_i64(), v[completion].as_i64())
}

/// `POST {endpoint}/chat/completions` (OpenAI, LM Studio, llama.cpp server, vLLM, OpenRouter…).
pub struct OpenAiCompatible {
    http: reqwest::Client,
    base: String,
    model: String,
    key: Option<String>,
    max_tokens: u32,
    no_think: bool,
    temperature: f64,
    top_p: Option<f64>,
    structured: bool,
}

impl OpenAiCompatible {
    pub fn new(s: &AiSettings) -> Result<Self> {
        Ok(Self {
            http: http(s.timeout_s)?,
            base: s.endpoint.clone(),
            model: s.model.clone(),
            key: s.api_key(),
            max_tokens: s.max_tokens,
            no_think: s.disable_thinking,
            temperature: s.temperature,
            top_p: s.top_p,
            structured: s.structured_output,
        })
    }

    fn url(&self) -> String {
        format!("{}/chat/completions", self.base)
    }

    /// `structured`: send the JSON schema; `extras`: send the non-standard `chat_template_kwargs`.
    async fn call(&self, req: &AnalysisRequest, structured: bool, extras: bool, no_think: bool) -> Result<(reqwest::StatusCode, String)> {
        let mut body = json!({
            "model": self.model,
            "temperature": self.temperature,
            "max_tokens": self.max_tokens,
            "messages": [
                {"role": "system", "content": req.system},
                {"role": "user", "content": req.user},
            ],
        });
        if let Some(p) = self.top_p {
            body["top_p"] = json!(p);
        }
        if extras && no_think {
            body["chat_template_kwargs"] = json!({"enable_thinking": false});
        }
        if structured && self.structured && req.kind == Kind::Score {
            body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "listing_assessment", "strict": true, "schema": scoring::response_schema()}});
        }
        let mut r = self.http.post(self.url()).json(&body);
        if let Some(k) = &self.key {
            r = r.bearer_auth(k);
        }
        let resp = r.send().await.map_err(|e| net_fail("OpenAI-compatible", "request", &self.url(), e))?;
        let status = resp.status();
        Ok((status, resp.text().await.map_err(|e| net_fail("OpenAI-compatible", "request", &self.url(), e))?))
    }
}

#[async_trait]
impl AiProvider for OpenAiCompatible {
    fn model(&self) -> String {
        self.model.clone()
    }
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
        Ok(self.complete(req).await?.text)
    }
    async fn complete(&self, req: &AnalysisRequest) -> Result<Completion> {
        match self.ask(req, self.no_think).await? {
            // the whole budget went into thinking: the same request would end the same way, so ask once without it
            Asked::Truncated(_) if !self.no_think => match self.ask(req, true).await? {
                Asked::Done(c) => Ok(c),
                Asked::Truncated(body) => Err(self.truncated(&body)),
            },
            Asked::Done(c) => Ok(c),
            Asked::Truncated(body) => Err(self.truncated(&body)),
        }
    }
}

/// An answer, or the response body when it was cut at the token limit.
enum Asked {
    Done(Completion),
    Truncated(String),
}

impl OpenAiCompatible {
    fn truncated(&self, body: &str) -> anyhow::Error {
        kind_fail("OpenAI-compatible", "parse", &self.url(), "api_truncated", body, &crate::i18n::trf("лимит токенов: {0}", &[&self.max_tokens]))
    }

    async fn ask(&self, req: &AnalysisRequest, no_think: bool) -> Result<Asked> {
        let rejected = |s: reqwest::StatusCode| s == reqwest::StatusCode::BAD_REQUEST || s == reqwest::StatusCode::UNPROCESSABLE_ENTITY;
        let (mut status, mut body) = self.call(req, true, true, no_think).await?;
        if rejected(status) {
            // server without structured-output support: ask again with the prompt alone
            (status, body) = self.call(req, false, true, no_think).await?;
        }
        if rejected(status) && no_think {
            // …or one that does not know chat_template_kwargs either: the plainest request
            (status, body) = self.call(req, false, false, no_think).await?;
        }
        if !status.is_success() {
            return Err(http_fail("OpenAI-compatible", "request", &self.url(), status.as_u16(), &body));
        }
        let v: Value = serde_json::from_str(&body).map_err(|e| kind_fail("OpenAI-compatible", "parse", &self.url(), "api_bad_json", &body, &e.to_string()))?;
        let choice = &v["choices"][0];
        let (prompt_tokens, completion_tokens) = usage(&v["usage"], "prompt_tokens", "completion_tokens");
        let cut = choice["finish_reason"] == "length";
        match choice["message"]["content"].as_str().filter(|c| !c.trim().is_empty()) {
            // half a JSON object is of no use; half a comparison still is
            Some(c) if !cut || req.kind == Kind::Compare => Ok(Asked::Done(Completion { text: c.to_string(), prompt_tokens, completion_tokens })),
            _ if cut => Ok(Asked::Truncated(body)),
            _ if choice["finish_reason"] == "content_filter" => Err(kind_fail("OpenAI-compatible", "parse", &self.url(), "api_filtered", &body, "")),
            _ => Err(kind_fail("OpenAI-compatible", "parse", &self.url(), "api_empty", &body, "")),
        }
    }
}

/// `POST {endpoint}/api/generate` with a JSON schema in `format` (Ollama ≥ 0.5).
pub struct Ollama {
    http: reqwest::Client,
    base: String,
    model: String,
    max_tokens: u32,
    no_think: bool,
    temperature: f64,
    top_p: Option<f64>,
    num_ctx: u32,
    structured: bool,
}

impl Ollama {
    pub fn new(s: &AiSettings) -> Result<Self> {
        Ok(Self {
            http: http(s.timeout_s)?,
            base: s.endpoint.clone(),
            model: s.model.clone(),
            max_tokens: s.max_tokens,
            no_think: s.disable_thinking,
            temperature: s.temperature,
            top_p: s.top_p,
            num_ctx: s.context_window,
            structured: s.structured_output,
        })
    }
    fn url(&self) -> String {
        format!("{}/api/generate", self.base)
    }
}

#[async_trait]
impl AiProvider for Ollama {
    fn model(&self) -> String {
        self.model.clone()
    }
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
        Ok(self.complete(req).await?.text)
    }
    async fn complete(&self, req: &AnalysisRequest) -> Result<Completion> {
        let mut options = json!({"temperature": self.temperature, "num_predict": self.max_tokens});
        if let Some(p) = self.top_p {
            options["top_p"] = json!(p);
        }
        if self.num_ctx > 0 {
            options["num_ctx"] = json!(self.num_ctx);
        }
        let mut body = json!({"model": self.model, "stream": false, "system": req.system, "prompt": req.user, "options": options});
        if req.kind == Kind::Score && self.structured {
            body["format"] = scoring::response_schema();
        }
        if self.no_think {
            body["think"] = json!(false);
        }
        let resp = self.http.post(self.url()).json(&body).send().await.map_err(|e| net_fail("Ollama", "request", &self.url(), e))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| net_fail("Ollama", "request", &self.url(), e))?;
        if !status.is_success() {
            return Err(http_fail("Ollama", "request", &self.url(), status.as_u16(), &text));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| kind_fail("Ollama", "parse", &self.url(), "api_bad_json", &text, &e.to_string()))?;
        let (prompt_tokens, completion_tokens) = usage(&v, "prompt_eval_count", "eval_count");
        match v["response"].as_str() {
            Some(r) if !r.trim().is_empty() => Ok(Completion { text: r.to_string(), prompt_tokens, completion_tokens }),
            Some(_) if v["done_reason"] == "length" => Err(kind_fail("Ollama", "parse", &self.url(), "api_truncated", &text, "")),
            Some(_) => Err(kind_fail("Ollama", "parse", &self.url(), "api_empty", &text, "")),
            None => Err(kind_fail("Ollama", "parse", &self.url(), "api_bad_format", &text, "")),
        }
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
        assert_eq!((sent["temperature"].as_f64(), sent["max_tokens"].clone()), (Some(0.0), json!(2048)));
        assert!(sent.get("chat_template_kwargs").is_none(), "thinking switch is opt-in");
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
    async fn an_answer_lost_to_thinking_is_asked_once_more_without_it() {
        let srv = MockServer::start().await;
        let cut = json!({"choices": [{"message": {"content": "", "reasoning_content": "hm"}, "finish_reason": "length"}]});
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(cut.clone())).up_to_n_times(1).mount(&srv).await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(chat("ok"))).mount(&srv).await;
        let p = OpenAiCompatible::new(&settings("openai", srv.uri(), "")).unwrap();
        assert_eq!(p.analyze(&req()).await.unwrap(), "ok");
        let reqs = srv.received_requests().await.unwrap();
        let second: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!((reqs.len(), second["chat_template_kwargs"]["enable_thinking"].as_bool()), (2, Some(false)));
        // still nothing: an error after two requests, not a loop
        let srv = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(cut)).mount(&srv).await;
        assert!(OpenAiCompatible::new(&settings("openai", srv.uri(), "")).unwrap().analyze(&req()).await.is_err());
        assert_eq!(srv.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn thinking_can_be_disabled_and_unsupported_servers_still_work() {
        let srv = MockServer::start().await;
        let mut s = settings("openai", srv.uri(), "");
        s.disable_thinking = true;
        s.max_tokens = 777;
        // server rejects everything non-standard (schema, then chat_template_kwargs) with 400
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(400).set_body_string("unknown field")).up_to_n_times(2).mount(&srv).await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(chat("fine"))).mount(&srv).await;
        assert_eq!(OpenAiCompatible::new(&s).unwrap().analyze(&req()).await.unwrap(), "fine");
        let sent: Vec<Value> = srv.received_requests().await.unwrap().iter().map(|r| serde_json::from_slice(&r.body).unwrap()).collect();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0]["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(sent[0]["max_tokens"], 777);
        assert!(sent[1].get("response_format").is_none() && sent[1].get("chat_template_kwargs").is_some());
        assert!(sent[2].get("response_format").is_none() && sent[2].get("chat_template_kwargs").is_none());
    }

    #[tokio::test]
    async fn reasoning_model_out_of_tokens_gives_an_actionable_error() {
        let srv = MockServer::start().await;
        let body = json!({"choices": [{"finish_reason": "length", "message": {"role": "assistant", "content": "", "reasoning_content": "hmm…"}}]});
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&srv).await;
        let e = OpenAiCompatible::new(&settings("openai", srv.uri(), "")).unwrap().analyze(&req()).await.unwrap_err().to_string();
        assert!(e.contains("Отключить размышления") && e.contains("2048"), "{e}");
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
        assert_eq!(sent["options"]["num_predict"], 2048);
        assert!(sent.get("think").is_none());
    }

    #[test]
    fn build_requires_configuration() {
        assert!(build(&AiSettings::default()).is_err());
        assert!(build(&settings("openai", "http://x/v1".into(), "")).is_ok());
    }

    /// Real model, real HTTP: `OLX_TEST_AI_URL=http://[::1]:8090/v1 OLX_TEST_AI_MODEL=qwen-coder \
    ///   cargo test live_openai_compatible -- --ignored --nocapture`. Uses a built-in sample ad only.
    #[tokio::test]
    #[ignore]
    async fn live_openai_compatible() {
        let (Ok(url), Ok(model)) = (std::env::var("OLX_TEST_AI_URL"), std::env::var("OLX_TEST_AI_MODEL")) else {
            eprintln!("OLX_TEST_AI_URL / OLX_TEST_AI_MODEL not set: skipped");
            return;
        };
        let mut s = settings("openai", url, "");
        s.model = model;
        s.timeout_s = 240;
        s.disable_thinking = std::env::var("OLX_TEST_AI_NOTHINK").is_ok();
        let p = OpenAiCompatible::new(&s).unwrap();
        let listing = json!({"title": "Горный велосипед Trek, 21 скорость", "price": 15000, "currency": "KZT", "condition": "used",
            "description": "Продаю горный велосипед, два сезона. Царапины на раме, всё работает. Самовывоз, торг.", "city": "Алматы"});
        let raw = p.analyze(&super::super::build_request(listing)).await.unwrap();
        eprintln!("--- raw answer ---\n{raw}\n------------------");
        let a = scoring::validate(&raw, &p.model(), "now").unwrap();
        eprintln!("score={} verdict={} cost={} conf={} pros={:?} risks={:?}", a.score, a.verdict, a.cost_level, a.confidence, a.pros, a.risks);
        assert!(!a.summary.is_empty());
    }
}
