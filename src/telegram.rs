//! Minimal Telegram Bot API client. The token lives in the URL, so every reqwest error
//! passes through `without_url()` before it can reach logs or the GUI.
use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("rate limited, retry after {0}s")]
    RateLimited(u64),
    #[error("telegram: {0}")]
    Api(String),
    #[error("network: {0}")]
    Net(String),
}

#[derive(Clone)]
pub struct Telegram {
    http: Client,
    api: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Me {
    pub id: i64,
    pub username: Option<String>,
    pub first_name: String,
}

#[derive(Debug, Clone)]
pub struct Incoming {
    pub update_id: i64,
    pub chat_id: i64,
    pub chat_title: String,
    pub text: String,
}

pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Numeric bot id is the token prefix before ':'.
pub fn bot_id_from_token(token: &str) -> Option<i64> {
    token.split(':').next()?.parse().ok()
}

impl Telegram {
    pub fn new(api_base: Option<String>) -> Result<Self> {
        Ok(Self {
            http: Client::builder().timeout(Duration::from_secs(45)).build()?,
            api: api_base.unwrap_or_else(|| "https://api.telegram.org".into()),
        })
    }

    async fn call(&self, token: &str, method: &str, body: Value) -> std::result::Result<Value, SendError> {
        let url = format!("{}/bot{}/{}", self.api, token, method);
        let resp = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| SendError::Net(e.without_url().to_string()))?;
        let v: Value = resp.json().await.map_err(|e| SendError::Net(e.without_url().to_string()))?;
        if v["ok"].as_bool() == Some(true) {
            return Ok(v["result"].clone());
        }
        if v["error_code"].as_i64() == Some(429) {
            return Err(SendError::RateLimited(v["parameters"]["retry_after"].as_u64().unwrap_or(5)));
        }
        Err(SendError::Api(v["description"].as_str().unwrap_or("unknown error").to_string()))
    }

    pub async fn get_me(&self, token: &str) -> Result<Me> {
        let v = self.call(token, "getMe", json!({})).await.map_err(|e| anyhow!("{e}"))?;
        Ok(serde_json::from_value(v)?)
    }

    /// Sends an HTML message; waits and retries once on 429.
    pub async fn send(&self, token: &str, chat_id: i64, html: &str) -> std::result::Result<(), SendError> {
        let body = json!({"chat_id": chat_id, "text": html, "parse_mode": "HTML", "disable_web_page_preview": false});
        match self.call(token, "sendMessage", body.clone()).await {
            Err(SendError::RateLimited(s)) => {
                tokio::time::sleep(Duration::from_secs(s.min(60) + 1)).await;
                self.call(token, "sendMessage", body).await.map(|_| ())
            }
            r => r.map(|_| ()),
        }
    }

    pub async fn get_updates(&self, token: &str, offset: i64, timeout_s: u64) -> Result<Vec<Incoming>> {
        let v = self
            .call(token, "getUpdates", json!({"offset": offset, "timeout": timeout_s, "allowed_updates": ["message"]}))
            .await
            .map_err(|e| anyhow!("{e}"))?;
        let mut out = vec![];
        for u in v.as_array().cloned().unwrap_or_default() {
            let update_id = u["update_id"].as_i64().unwrap_or(0);
            let m = &u["message"];
            let (Some(chat_id), Some(text)) = (m["chat"]["id"].as_i64(), m["text"].as_str()) else {
                out.push(Incoming { update_id, chat_id: 0, chat_title: String::new(), text: String::new() });
                continue;
            };
            let title = m["chat"]["title"]
                .as_str()
                .or(m["chat"]["username"].as_str())
                .or(m["chat"]["first_name"].as_str())
                .unwrap_or("")
                .to_string();
            out.push(Incoming { update_id, chat_id, chat_title: title, text: text.to_string() });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

    #[test]
    fn escapes() {
        assert_eq!(escape_html("a<b>&c"), "a&lt;b&gt;&amp;c");
        assert_eq!(bot_id_from_token("123456:ABC"), Some(123456));
        assert_eq!(bot_id_from_token("nope"), None);
    }

    #[tokio::test]
    async fn retries_after_429_and_ok() {
        let s = MockServer::start().await;
        Mock::given(path("/bot1:T/sendMessage"))
            .respond_with(ResponseTemplate::new(429).set_body_json(json!({"ok":false,"error_code":429,"parameters":{"retry_after":0}})))
            .up_to_n_times(1)
            .mount(&s)
            .await;
        Mock::given(path("/bot1:T/sendMessage"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok":true,"result":{}})))
            .mount(&s)
            .await;
        let t = Telegram::new(Some(s.uri())).unwrap();
        t.send("1:T", 5, "hi").await.unwrap();
    }

    #[tokio::test]
    async fn api_error_does_not_leak_token() {
        let s = MockServer::start().await;
        Mock::given(path("/bot1:SECRET/sendMessage"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({"ok":false,"error_code":403,"description":"blocked"})))
            .mount(&s)
            .await;
        let t = Telegram::new(Some(s.uri())).unwrap();
        let e = t.send("1:SECRET", 5, "hi").await.unwrap_err().to_string();
        assert!(!e.contains("SECRET"));
        // network failure path
        let t = Telegram::new(Some("http://127.0.0.1:1".into())).unwrap();
        let e = t.send("1:SECRET", 5, "hi").await.unwrap_err().to_string();
        assert!(!e.contains("SECRET"), "{e}");
    }
}
