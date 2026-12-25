//! AI Setup Center back-end: connection test, model discovery, model test, benchmark, configuration
//! profiles and usage statistics. Everything is async-friendly and talks to the same providers (and the
//! same diagnostics) as the analysis engine, so a test shows exactly what a real analysis would hit.
use super::provider::{self, http_fail, kind_fail, net_fail, Completion};
use super::{scoring, AiSettings};
use crate::store::Store;
use anyhow::{anyhow, Result};
use rusqlite::params;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const SETTINGS_KEY: &str = "ai.settings";
const PROFILES_KEY: &str = "ai.profiles";
const ACTIVE_KEY: &str = "ai.profile";
/// The answer to "connect" / "list models": what was reached and what the server offers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ConnReport {
    pub ok: bool,
    pub ms: u64,
    /// One-line outcome (title and cause when it failed).
    pub message: String,
    pub models: Vec<String>,
    /// MCP: `(name, description)`.
    pub tools: Vec<(String, String)>,
    /// The configured model is among `models` (`None` = could not tell).
    pub model_present: Option<bool>,
    pub local: bool,
    /// Fix steps when it failed.
    pub steps: Vec<String>,
}

fn failed(started: Instant, s: &AiSettings, e: anyhow::Error) -> ConnReport {
    ConnReport { ok: false, ms: started.elapsed().as_millis() as u64, message: e.to_string(), local: s.is_local(), steps: last_steps(), ..Default::default() }
}

/// Fix steps of the most recent diagnostics event (the one the failure just produced).
fn last_steps() -> Vec<String> {
    crate::diag::last_event().map(|e| e.steps).unwrap_or_default()
}

/// Check that the provider is reachable and, where the API allows it, list its models (or MCP tools).
pub async fn test_connection(s: &AiSettings) -> ConnReport {
    let started = Instant::now();
    let r = match s.provider.as_str() {
        "mcp" => mcp_tools(s).await,
        "ollama" => ollama_tags(s).await,
        _ => openai_models(s).await,
    };
    match r {
        Ok(mut rep) => {
            rep.ms = started.elapsed().as_millis() as u64;
            rep.local = s.is_local();
            rep
        }
        Err(e) => failed(started, s, e),
    }
}

async fn get_json(s: &AiSettings, service: &str, url: &str, bearer: Option<String>) -> Result<(u16, Value, String)> {
    let client = provider::http(s.timeout_s.min(30))?;
    let mut rq = client.get(url);
    if let Some(k) = bearer {
        rq = rq.bearer_auth(k);
    }
    let resp = rq.send().await.map_err(|e| net_fail(service, "models", url, e))?;
    let status = resp.status().as_u16();
    let body = resp.text().await.map_err(|e| net_fail(service, "models", url, e))?;
    Ok((status, serde_json::from_str(&body).unwrap_or(Value::Null), body))
}

async fn openai_models(s: &AiSettings) -> Result<ConnReport> {
    let url = format!("{}/models", s.endpoint);
    let (status, v, body) = get_json(s, "OpenAI-compatible", &url, s.api_key()).await?;
    // some compatible servers have no /models: the server is reachable, there is just no list to show
    if matches!(status, 404 | 405 | 501) {
        return Ok(ConnReport { ok: true, message: crate::i18n::tr("Сервер доступен, но не отдаёт список моделей: введите имя модели вручную"), ..Default::default() });
    }
    if !(200..300).contains(&status) {
        return Err(http_fail("OpenAI-compatible", "models", &url, status, &body));
    }
    let Some(list) = v["data"].as_array().or_else(|| v.as_array()) else {
        return Err(kind_fail("OpenAI-compatible", "models", &url, "api_bad_json", &body, ""));
    };
    let mut models: Vec<String> = list.iter().filter_map(|m| m["id"].as_str().or_else(|| m.as_str()).map(str::to_string)).collect();
    models.sort();
    models.dedup();
    let present = (!s.model.trim().is_empty() && !models.is_empty()).then(|| models.iter().any(|m| m == s.model.trim()));
    Ok(ConnReport { ok: true, message: crate::i18n::trf("Подключено, моделей: {0}", &[&models.len()]), models, model_present: present, ..Default::default() })
}

async fn ollama_tags(s: &AiSettings) -> Result<ConnReport> {
    let url = format!("{}/api/tags", s.endpoint);
    let (status, v, body) = get_json(s, "Ollama", &url, None).await?;
    if !(200..300).contains(&status) {
        return Err(http_fail("Ollama", "models", &url, status, &body));
    }
    let Some(list) = v["models"].as_array() else {
        return Err(kind_fail("Ollama", "models", &url, "api_bad_json", &body, ""));
    };
    let mut models: Vec<String> = list.iter().filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str()).map(str::to_string)).collect();
    models.sort();
    // `qwen3` and `qwen3:latest` are the same model for Ollama
    let want = s.model.trim();
    let present = (!want.is_empty()).then(|| models.iter().any(|m| m == want || m.strip_suffix(":latest") == Some(want) || (!want.contains(':') && m.starts_with(&format!("{want}:")) && m.ends_with(":latest"))));
    Ok(ConnReport { ok: true, message: crate::i18n::trf("Ollama доступна, моделей: {0}", &[&models.len()]), models, model_present: present, ..Default::default() })
}

async fn mcp_tools(s: &AiSettings) -> Result<ConnReport> {
    let p = super::mcp::McpProvider::new(s)?;
    let endpoint = p.endpoint();
    let client = tokio::time::timeout(Duration::from_secs(s.timeout_s), p.connect()).await.map_err(|_| super::mcp::mcp_fail("connect", &endpoint, "mcp_timeout", "", ""))??;
    let tools = client.list_all_tools().await.map_err(|e| super::mcp::mcp_fail("list_tools", &endpoint, "mcp_protocol", "", &e.to_string()))?;
    let list: Vec<(String, String)> = tools.iter().map(|t| (t.name.to_string(), t.description.as_deref().unwrap_or("").chars().take(200).collect())).collect();
    let _ = client.cancel().await;
    if !list.iter().any(|(n, _)| *n == s.mcp_tool) {
        let names = list.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(", ");
        let e = super::mcp::mcp_fail("list_tools", &endpoint, "mcp_tool_missing", "", &crate::i18n::trf("нужен «{0}», доступны: {1}", &[&s.mcp_tool, &names]));
        return Ok(ConnReport { ok: false, message: e.to_string(), tools: list, steps: last_steps(), ..Default::default() });
    }
    Ok(ConnReport { ok: true, message: crate::i18n::trf("MCP-сервер подключён, инструментов: {0}", &[&list.len()]), tools: list, ..Default::default() })
}

/// Provider, profile, model and the request parameters that produced an analysis (shown in the card).
pub fn meta_json(s: &AiSettings, profile: &str, model: &str, ms: i64, prompt: Option<i64>, completion: Option<i64>) -> String {
    let caps = AiSettings::capabilities(&s.provider);
    let mut m = json!({"provider": s.provider, "profile": profile, "model": model, "ms": ms, "local": s.is_local(), "prompt_tokens": prompt, "completion_tokens": completion, "custom_prompt": !s.system_prompt.trim().is_empty()});
    if caps["temperature"] == true {
        m["temperature"] = json!(s.temperature);
        m["top_p"] = json!(s.top_p);
        m["max_tokens"] = json!(s.max_tokens);
        m["structured_output"] = json!(s.structured_output);
    }
    if caps["context_window"] == true && s.context_window > 0 {
        m["context_window"] = json!(s.context_window);
    }
    m.to_string()
}

/// The built-in sample advertisement for tests and the benchmark.
pub fn sample_listing() -> Value {
    json!({
        "title": "Rower górski 26 cali, 21 biegów",
        "price": 650, "currency": "PLN", "condition": "used", "exchange_offered": false, "city": "Kraków",
        "marketplace": "olx.pl", "listing_language": super::listing_language("olx.pl"),
        "description": "Sprzedam rower górski, używany dwa sezony. Drobne rysy na ramie, hamulce tarczowe po wymianie klocków. Odbiór osobisty.",
        "price_history": [],
    })
}

/// Result of one test request to a model.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ModelReport {
    pub model: String,
    pub ok: bool,
    pub ms: u64,
    pub score: Option<i64>,
    pub verdict: String,
    pub summary: String,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    /// Estimated cost in the user's currency, only when prices are set.
    pub cost: Option<f64>,
    pub message: String,
    pub steps: Vec<String>,
}

/// Run the sample listing through the configured provider and validate the answer.
pub async fn test_model(store: &Store, s: &AiSettings, kind: &str) -> ModelReport {
    let started = Instant::now();
    let mut rep = ModelReport { model: s.model.clone(), ..Default::default() };
    let outcome: Result<(String, Completion)> = async {
        let p = provider::build(s)?;
        rep.model = p.model();
        let req = super::build_request_for(s, sample_listing());
        let c = tokio::time::timeout(Duration::from_secs(s.timeout_s + 15), p.complete(&req)).await.map_err(|_| anyhow!("{}", crate::i18n::tr("превышено время ожидания")))??;
        Ok((p.model(), c))
    }
    .await;
    rep.ms = started.elapsed().as_millis() as u64;
    let validated = outcome.and_then(|(model, c)| {
        let a = scoring::validate(&c.text, &model, &chrono::Utc::now().to_rfc3339()).map_err(|e| {
            let ev = crate::diag::report(crate::diag::Failure::kind(crate::diag::Category::Api, &s.provider, "parse", &s.endpoint, "api_bad_format", &e.to_string()).with_body(&c.text));
            anyhow!("{}: {}", ev.title, ev.cause)
        })?;
        Ok((a, c))
    });
    match validated {
        Ok((a, c)) => {
            rep.ok = true;
            rep.score = Some(a.score);
            rep.verdict = crate::verdict::Verdict::from_score(a.score).label();
            rep.summary = a.summary;
            rep.prompt_tokens = c.prompt_tokens;
            rep.completion_tokens = c.completion_tokens;
        }
        Err(e) => {
            rep.message = e.to_string();
            rep.steps = last_steps();
        }
    }
    rep.cost = cost_of(s, rep.prompt_tokens, rep.completion_tokens);
    let _ = store.ai_usage_add(&Usage { provider: s.provider.clone(), model: rep.model.clone(), kind: kind.into(), ok: rep.ok, ms: rep.ms as i64, prompt_tokens: rep.prompt_tokens, completion_tokens: rep.completion_tokens, cost: rep.cost, profile: active_profile(store) });
    rep
}

/// Estimated cost, only with known prices (per million tokens) and known token counts.
pub fn cost_of(s: &AiSettings, prompt: Option<i64>, completion: Option<i64>) -> Option<f64> {
    if s.price_in <= 0.0 && s.price_out <= 0.0 {
        return None;
    }
    Some((prompt? as f64 * s.price_in + completion? as f64 * s.price_out) / 1_000_000.0)
}

/// Compare models on the same sample listing: quality of the result (valid JSON, score), speed, cost.
/// Models run one after another so that the timings are comparable and a local server is not overloaded.
pub async fn benchmark(store: &Store, s: &AiSettings, models: &[String]) -> Vec<ModelReport> {
    let mut out = vec![];
    for m in models.iter().map(|m| m.trim()).filter(|m| !m.is_empty()).take(8) {
        let mut one = s.clone();
        one.model = m.to_string();
        out.push(test_model(store, &one, "benchmark").await);
    }
    out
}

// ------------------------------------------------------------------ profiles

#[derive(Debug, Clone, Serialize)]
pub struct ProfileInfo {
    pub name: String,
    pub provider: String,
    pub model: String,
    pub local: bool,
    pub active: bool,
}

fn profiles_map(store: &Store) -> BTreeMap<String, AiSettings> {
    store.get_setting(PROFILES_KEY).ok().flatten().and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
}

pub fn active_profile(store: &Store) -> String {
    store.get_setting(ACTIVE_KEY).ok().flatten().unwrap_or_default()
}

pub fn profile_list(store: &Store) -> Vec<ProfileInfo> {
    let active = active_profile(store);
    profiles_map(store).into_iter().map(|(name, p)| ProfileInfo { active: name == active, local: p.is_local(), provider: p.provider, model: p.model, name }).collect()
}

fn valid_name(name: &str) -> Result<String> {
    let n = name.trim();
    anyhow::ensure!(!n.is_empty() && n.chars().count() <= 40, "{}", crate::i18n::tr("Имя профиля: от 1 до 40 символов"));
    Ok(n.to_string())
}

/// Save the *current* settings under `name` and make it the active profile.
pub fn profile_save(store: &Store, name: &str) -> Result<()> {
    let n = valid_name(name)?;
    let mut m = profiles_map(store);
    m.insert(n.clone(), AiSettings::load(store));
    store.set_setting(PROFILES_KEY, &serde_json::to_string(&m)?)?;
    store.set_setting(ACTIVE_KEY, &n)
}

/// Make a saved profile the current configuration.
pub fn profile_activate(store: &Store, name: &str) -> Result<()> {
    let m = profiles_map(store);
    let p = m.get(name).ok_or_else(|| anyhow!("{}", crate::i18n::tr("Профиль не найден")))?;
    store.set_setting(SETTINGS_KEY, &serde_json::to_string(&p.clone().sanitized())?)?;
    store.set_setting(ACTIVE_KEY, name)
}

pub fn profile_delete(store: &Store, name: &str) -> Result<()> {
    let mut m = profiles_map(store);
    anyhow::ensure!(m.remove(name).is_some(), "{}", crate::i18n::tr("Профиль не найден"));
    store.set_setting(PROFILES_KEY, &serde_json::to_string(&m)?)?;
    if active_profile(store) == name {
        store.delete_setting(ACTIVE_KEY)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ usage statistics

#[derive(Debug, Clone, Default)]
pub struct Usage {
    pub provider: String,
    pub model: String,
    pub kind: String,
    pub ok: bool,
    pub ms: i64,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub cost: Option<f64>,
    pub profile: String,
}

impl Store {
    pub fn ai_usage_add(&self, u: &Usage) -> Result<()> {
        let c = self.c();
        c.execute(
            "INSERT INTO ai_usage(at,profile,provider,model,kind,ok,ms,prompt_tokens,completion_tokens,cost) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![chrono::Utc::now().to_rfc3339(), u.profile, u.provider, u.model, u.kind, u.ok as i64, u.ms, u.prompt_tokens, u.completion_tokens, u.cost],
        )?;
        c.execute("DELETE FROM ai_usage WHERE id NOT IN (SELECT id FROM ai_usage ORDER BY id DESC LIMIT 5000)", [])?;
        Ok(())
    }

    /// Totals and per-model breakdown. Analyses and comparisons count as "real" usage; tests and benchmarks are listed apart.
    pub fn ai_usage_stats(&self) -> Result<Value> {
        let c = self.c();
        let row = |filter: &str| -> Result<Value> {
            let sql = format!("SELECT COUNT(*), COALESCE(SUM(ok),0), COALESCE(AVG(CASE WHEN ok=1 THEN ms END),0), COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0), SUM(cost) FROM ai_usage WHERE {filter}");
            Ok(c.query_row(&sql, [], |r| {
                Ok(json!({"requests": r.get::<_, i64>(0)?, "ok": r.get::<_, i64>(1)?, "avg_ms": r.get::<_, f64>(2)?.round(), "prompt_tokens": r.get::<_, i64>(3)?, "completion_tokens": r.get::<_, i64>(4)?, "cost": r.get::<_, Option<f64>>(5)?}))
            })?)
        };
        let usage = row("kind IN ('analyze','compare')")?;
        let tests = row("kind IN ('test','benchmark')")?;
        let mut stmt = c.prepare("SELECT provider, model, COUNT(*), COALESCE(SUM(ok),0), COALESCE(AVG(CASE WHEN ok=1 THEN ms END),0), SUM(cost) FROM ai_usage WHERE kind IN ('analyze','compare') GROUP BY provider, model ORDER BY COUNT(*) DESC LIMIT 20")?;
        let by_model: Vec<Value> = stmt
            .query_map([], |r| Ok(json!({"provider": r.get::<_, String>(0)?, "model": r.get::<_, String>(1)?, "requests": r.get::<_, i64>(2)?, "ok": r.get::<_, i64>(3)?, "avg_ms": r.get::<_, f64>(4)?.round(), "cost": r.get::<_, Option<f64>>(5)?})))?
            .collect::<Result<_, _>>()?;
        Ok(json!({"usage": usage, "tests": tests, "by_model": by_model}))
    }

    pub fn ai_usage_clear(&self) -> Result<usize> {
        Ok(self.c().execute("DELETE FROM ai_usage", [])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::{method, path}, Mock, MockServer, ResponseTemplate};

    fn openai(url: String, model: &str) -> AiSettings {
        AiSettings { enabled: true, provider: "openai".into(), endpoint: url, model: model.into(), timeout_s: 10, ..Default::default() }
    }

    #[tokio::test]
    async fn openai_discovery_lists_models_and_checks_the_configured_one() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/models")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "b-model"}, {"id": "a-model"}, {"id": "a-model"}]}))).mount(&srv).await;
        let rep = test_connection(&openai(srv.uri(), "a-model")).await;
        assert!(rep.ok, "{}", rep.message);
        assert_eq!(rep.models, ["a-model", "b-model"]);
        assert_eq!(rep.model_present, Some(true));
        assert!(rep.local, "a wiremock server is on 127.0.0.1");
        assert_eq!(test_connection(&openai(srv.uri(), "zzz")).await.model_present, Some(false));
    }

    #[tokio::test]
    async fn openai_without_a_models_endpoint_is_still_reachable() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/models")).respond_with(ResponseTemplate::new(404)).mount(&srv).await;
        let rep = test_connection(&openai(srv.uri(), "m")).await;
        assert!(rep.ok && rep.models.is_empty(), "{}", rep.message);
    }

    #[tokio::test]
    async fn connection_failures_explain_themselves_and_hide_the_key() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/models")).respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": {"message": "Incorrect API key provided"}}))).mount(&srv).await;
        let rep = test_connection(&openai(srv.uri(), "m")).await;
        assert!(!rep.ok);
        assert!(rep.message.contains("401") && rep.message.contains("Incorrect API key"), "{}", rep.message);
        assert!(rep.steps.len() >= 2, "fix steps are returned");
        // nothing listens on this port
        let rep = test_connection(&openai("http://127.0.0.1:9".into(), "m")).await;
        assert!(!rep.ok && !rep.message.is_empty());
    }

    #[tokio::test]
    async fn ollama_tags_and_latest_suffix() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/api/tags")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"models": [{"name": "qwen3:latest"}, {"name": "llama3:8b"}]}))).mount(&srv).await;
        let mk = |m: &str| AiSettings { provider: "ollama".into(), endpoint: srv.uri(), model: m.into(), timeout_s: 10, ..Default::default() };
        let rep = test_connection(&mk("qwen3")).await;
        assert!(rep.ok && rep.models == ["llama3:8b", "qwen3:latest"], "{rep:?}");
        assert_eq!(rep.model_present, Some(true));
        assert_eq!(test_connection(&mk("llama3:8b")).await.model_present, Some(true));
        assert_eq!(test_connection(&mk("mistral")).await.model_present, Some(false));
    }

    #[tokio::test]
    async fn model_test_validates_the_answer_and_records_usage_and_cost() {
        let srv = MockServer::start().await;
        let answer = json!({"choices": [{"message": {"content": "{\"score\": 71, \"summary\": \"ok\", \"pros\": [], \"risks\": [], \"hidden_costs\": [], \"cost_level\": \"low\", \"confidence\": 0.7}"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 1000, "completion_tokens": 200}});
        Mock::given(method("POST")).and(path("/chat/completions")).respond_with(ResponseTemplate::new(200).set_body_json(answer)).mount(&srv).await;
        let st = Store::memory().unwrap();
        let mut s = openai(srv.uri(), "m1");
        s.price_in = 1.0;
        s.price_out = 2.0;
        let rep = test_model(&st, &s, "test").await;
        assert!(rep.ok, "{}", rep.message);
        assert_eq!((rep.score, rep.prompt_tokens, rep.completion_tokens), (Some(71), Some(1000), Some(200)));
        assert!((rep.cost.unwrap() - 0.0014).abs() < 1e-9);
        let bench = benchmark(&st, &s, &["m1".into(), "m2".into(), " ".into()]).await;
        assert_eq!(bench.len(), 2, "blank names are skipped");
        let stats = st.ai_usage_stats().unwrap();
        assert_eq!(stats["tests"]["requests"], 3);
        assert_eq!(stats["usage"]["requests"], 0, "tests are not counted as usage");
        assert!(cost_of(&AiSettings::default(), Some(1), Some(1)).is_none());
    }

    #[tokio::test]
    async fn model_test_reports_a_bad_answer_format() {
        let srv = MockServer::start().await;
        Mock::given(method("POST")).and(path("/chat/completions")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"choices": [{"message": {"content": "no json here"}, "finish_reason": "stop"}]}))).mount(&srv).await;
        let rep = test_model(&Store::memory().unwrap(), &openai(srv.uri(), "m"), "test").await;
        assert!(!rep.ok && !rep.message.is_empty());
        assert!(!rep.steps.is_empty());
    }

    #[test]
    fn profiles_roundtrip_and_switch() {
        let st = Store::memory().unwrap();
        AiSettings { provider: "ollama".into(), endpoint: "http://127.0.0.1:11434".into(), model: "qwen3".into(), enabled: true, ..Default::default() }.save(&st).unwrap();
        profile_save(&st, "local").unwrap();
        AiSettings { provider: "openai".into(), endpoint: "https://api.example.com/v1".into(), model: "big".into(), enabled: true, ..Default::default() }.save(&st).unwrap();
        profile_save(&st, "cloud").unwrap();
        let list = profile_list(&st);
        assert_eq!(list.iter().map(|p| (p.name.as_str(), p.active, p.local)).collect::<Vec<_>>(), [("cloud", true, false), ("local", false, true)]);
        profile_activate(&st, "local").unwrap();
        assert_eq!(AiSettings::load(&st).model, "qwen3");
        assert_eq!(active_profile(&st), "local");
        assert!(profile_activate(&st, "nope").is_err());
        assert!(profile_save(&st, "  ").is_err());
        profile_delete(&st, "local").unwrap();
        assert_eq!(profile_list(&st).len(), 1);
        assert_eq!(active_profile(&st), "");
        assert!(profile_delete(&st, "local").is_err());
    }

    #[test]
    fn usage_statistics_split_real_use_from_tests() {
        let st = Store::memory().unwrap();
        let u = |kind: &str, ok: bool, ms: i64, model: &str| Usage { provider: "openai".into(), model: model.into(), kind: kind.into(), ok, ms, prompt_tokens: Some(100), completion_tokens: Some(10), cost: Some(0.5), profile: String::new() };
        for (k, ok, ms, m) in [("analyze", true, 1000, "a"), ("analyze", true, 3000, "a"), ("analyze", false, 9000, "a"), ("compare", true, 500, "b"), ("test", true, 10, "a")] {
            st.ai_usage_add(&u(k, ok, ms, m)).unwrap();
        }
        let s = st.ai_usage_stats().unwrap();
        assert_eq!((s["usage"]["requests"].as_i64(), s["usage"]["ok"].as_i64(), s["usage"]["avg_ms"].as_f64()), (Some(4), Some(3), Some(1500.0)), "average over successful requests only");
        assert_eq!(s["tests"]["requests"], 1);
        assert_eq!(s["by_model"][0]["model"], "a");
        assert_eq!(s["usage"]["prompt_tokens"], 400);
        assert_eq!(st.ai_usage_clear().unwrap(), 5);
    }

    #[test]
    fn capabilities_hide_unsupported_parameters() {
        assert_eq!(AiSettings::capabilities("mcp")["temperature"], false);
        assert_eq!(AiSettings::capabilities("ollama")["context_window"], true);
        assert_eq!(AiSettings::capabilities("openai")["context_window"], false);
        assert_eq!(AiSettings::capabilities("openai")["api_key"], true);
    }
}
