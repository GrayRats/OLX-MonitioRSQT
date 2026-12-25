//! Model back-ends. `AiProvider` returns the model's raw text; validation happens in `scoring`.
use super::{mcp::McpProvider, scoring, AiSettings, AnalysisRequest, Kind};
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
        bail!("{}", crate::i18n::tr("AI-провайдер не настроен"));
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
    anyhow!("{}", crate::errors::net_message(e))
}

/// `POST {endpoint}/chat/completions` (OpenAI, LM Studio, llama.cpp server, vLLM, OpenRouter…).
pub struct OpenAiCompatible {
    http: reqwest::Client,
    base: String,
    model: String,
    key: Option<String>,
    max_tokens: u32,
    no_think: bool,
}

impl OpenAiCompatible {
    pub fn new(s: &AiSettings) -> Result<Self> {
        let key = (!s.api_key_env.trim().is_empty()).then(|| std::env::var(s.api_key_env.trim()).ok()).flatten().filter(|k| !k.is_empty());
        Ok(Self { http: http(s.timeout_s)?, base: s.endpoint.clone(), model: s.model.clone(), key, max_tokens: s.max_tokens, no_think: s.disable_thinking })
    }

    /// `structured`: send the JSON schema; `extras`: send the non-standard `chat_template_kwargs`.
    async fn call(&self, req: &AnalysisRequest, structured: bool, extras: bool) -> Result<(reqwest::StatusCode, String)> {
        let mut body = json!({
            "model": self.model,
            "temperature": 0,
            "max_tokens": self.max_tokens,
            "messages": [
                {"role": "system", "content": req.system},
                {"role": "user", "content": req.user},
            ],
        });
        if extras && self.no_think {
            body["chat_template_kwargs"] = json!({"enable_thinking": false});
        }
        if structured && req.kind == Kind::Score {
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
        let rejected = |s: reqwest::StatusCode| s == reqwest::StatusCode::BAD_REQUEST || s == reqwest::StatusCode::UNPROCESSABLE_ENTITY;
        let (mut status, mut body) = self.call(req, true, true).await?;
        if rejected(status) {
            // server without structured-output support: ask again with the prompt alone
            (status, body) = self.call(req, false, true).await?;
        }
        if rejected(status) && self.no_think {
            // …or one that does not know chat_template_kwargs either: the plainest request
            (status, body) = self.call(req, false, false).await?;
        }
        if !status.is_success() {
            bail!("{}", crate::errors::http_message(&crate::i18n::tr("AI-провайдер"), status, &body));
        }
        let v: Value = serde_json::from_str(&body).map_err(|e| anyhow!("{}", crate::i18n::trf("ответ провайдера — не JSON: {0}", &[&e])))?;
        let choice = &v["choices"][0];
        match choice["message"]["content"].as_str().filter(|c| !c.trim().is_empty()) {
            Some(c) => Ok(c.to_string()),
            None if choice["finish_reason"] == "length" => bail!(
                "{}",
                crate::i18n::trf("модель исчерпала лимит токенов ({0}) на размышления и не успела ответить: включите «Отключить размышления» или увеличьте лимит токенов", &[&self.max_tokens])
            ),
            None => bail!("{}", crate::i18n::tr("в ответе провайдера нет текста")),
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
}

impl Ollama {
    pub fn new(s: &AiSettings) -> Result<Self> {
        Ok(Self { http: http(s.timeout_s)?, base: s.endpoint.clone(), model: s.model.clone(), max_tokens: s.max_tokens, no_think: s.disable_thinking })
    }
}

#[async_trait]
impl AiProvider for Ollama {
    fn model(&self) -> String {
        self.model.clone()
    }
    async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
        let mut body = json!({
            "model": self.model, "stream": false,
            "system": req.system, "prompt": req.user, "options": {"temperature": 0, "num_predict": self.max_tokens},
        });
        if req.kind == Kind::Score {
            body["format"] = scoring::response_schema();
        }
        if self.no_think {
            body["think"] = json!(false);
        }
        let resp = self.http.post(format!("{}/api/generate", self.base)).json(&body).send().await.map_err(net)?;
        let status = resp.status();
        let text = resp.text().await.map_err(net)?;
        if !status.is_success() {
            bail!("{}", crate::errors::http_message("Ollama", status, &text));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| anyhow!("{}", crate::i18n::trf("ответ Ollama — не JSON: {0}", &[&e])))?;
        v["response"].as_str().map(str::to_string).ok_or_else(|| anyhow!("{}", crate::i18n::tr("в ответе Ollama нет поля response")))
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
        assert_eq!((sent["temperature"].clone(), sent["max_tokens"].clone()), (json!(0), json!(2048)));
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
