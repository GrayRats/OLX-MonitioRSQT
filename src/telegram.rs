//! Minimal Telegram Bot API client. The token lives in the URL, so every reqwest error
//! passes through `without_url()` before it can reach logs or the GUI.
use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("{}", crate::i18n::trf("Telegram просит подождать {0} с (лимит запросов)", &[.0]))]
    RateLimited(u64),
    #[error("Telegram: {0}")]
    Api(String),
    #[error("{}", crate::i18n::trf("нет связи с Telegram: {0}", &[.0]))]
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
    /// Inline-button press: `(callback_query id, data)`. `text` is empty then.
    pub callback: Option<(String, String)>,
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
        let shown = format!("{}/bot***/{}", self.api, method);
        let net = |e: reqwest::Error| {
            let kind = crate::diag::net_kind(&e);
            let msg = crate::errors::net_message(e);
            crate::diag::report(crate::diag::Failure::net(crate::diag::Category::Telegram, "Telegram", method, &shown, kind, &msg));
            SendError::Net(msg)
        };
        let resp = self.http.post(url).json(&body).send().await.map_err(net)?;
        let http_status = resp.status().as_u16();
        let raw = resp.text().await.map_err(net)?;
        let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        if v["ok"].as_bool() == Some(true) {
            return Ok(v["result"].clone());
        }
        let code = v["error_code"].as_u64().map(|c| c as u16).unwrap_or(http_status);
        crate::diag::report(crate::diag::Failure::http(crate::diag::Category::Telegram, "Telegram", method, &shown, code, &raw));
        if code == 429 {
            return Err(SendError::RateLimited(v["parameters"]["retry_after"].as_u64().unwrap_or(5)));
        }
        Err(SendError::Api(crate::errors::tg_description(v["description"].as_str().unwrap_or("unknown error"))))
    }

    pub async fn get_me(&self, token: &str) -> Result<Me> {
        let v = self.call(token, "getMe", json!({})).await.map_err(|e| anyhow!("{e}"))?;
        Ok(serde_json::from_value(v)?)
    }

    /// Sends an HTML message; waits and retries once on 429.
    pub async fn send(&self, token: &str, chat_id: i64, html: &str) -> std::result::Result<(), SendError> {
        self.send_with(token, chat_id, html, None).await
    }

    /// Like [`send`](Self::send) with an optional inline keyboard (`reply_markup` JSON).
    pub async fn send_with(&self, token: &str, chat_id: i64, html: &str, markup: Option<Value>) -> std::result::Result<(), SendError> {
        let mut body = json!({"chat_id": chat_id, "text": html, "parse_mode": "HTML", "disable_web_page_preview": false});
        if let Some(m) = markup {
            body["reply_markup"] = m;
        }
        match self.call(token, "sendMessage", body.clone()).await {
            Err(SendError::RateLimited(s)) => {
                tokio::time::sleep(Duration::from_secs(s.min(60) + 1)).await;
                self.call(token, "sendMessage", body).await.map(|_| ())
            }
            r => r.map(|_| ()),
        }
    }

    /// Attach up to two pictures **by URL** (nothing is downloaded here: Telegram fetches them itself).
    /// One picture → `sendPhoto`, two → one album. Silent (no extra notification sound). If the album is
    /// refused (typically one bad URL) each picture is tried on its own; `Ok` means at least one arrived,
    /// so callers may treat an `Err` as "continue without images".
    pub async fn send_photos(&self, token: &str, chat_id: i64, urls: &[String]) -> std::result::Result<(), SendError> {
        let call = |method: &'static str, body: Value| async move {
            match self.call(token, method, body.clone()).await {
                Err(SendError::RateLimited(s)) => {
                    tokio::time::sleep(Duration::from_secs(s.min(60) + 1)).await;
                    self.call(token, method, body).await.map(|_| ())
                }
                r => r.map(|_| ()),
            }
        };
        let single = |u: &String| json!({"chat_id": chat_id, "photo": u, "disable_notification": true});
        match urls {
            [] => Ok(()),
            [one] => call("sendPhoto", single(one)).await,
            [a, b, ..] => {
                let media = json!([{"type": "photo", "media": a}, {"type": "photo", "media": b}]);
                if call("sendMediaGroup", json!({"chat_id": chat_id, "media": media, "disable_notification": true})).await.is_ok() {
                    return Ok(());
                }
                let first = call("sendPhoto", single(a)).await;
                let second = call("sendPhoto", single(b)).await;
                first.or(second)
            }
        }
    }

    /// Acknowledge an inline-button press (stops the spinner on the button).
    pub async fn answer_callback(&self, token: &str, callback_id: &str, text: &str) -> std::result::Result<(), SendError> {
        self.call(token, "answerCallbackQuery", json!({"callback_query_id": callback_id, "text": text})).await.map(|_| ())
    }

    /// Upload a file as a document (Telegram accepts up to 50 MB from bots).
    pub async fn send_document(&self, token: &str, chat_id: i64, filename: &str, bytes: Vec<u8>, caption: &str) -> std::result::Result<(), SendError> {
        if bytes.len() > 49 * 1024 * 1024 {
            return Err(SendError::Api(crate::i18n::tr("файл больше 50 МБ — Telegram его не примет")));
        }
        let part = reqwest::multipart::Part::bytes(bytes).file_name(filename.to_string());
        let form = reqwest::multipart::Form::new().text("chat_id", chat_id.to_string()).text("caption", caption.to_string()).text("parse_mode", "HTML").part("document", part);
        let url = format!("{}/bot{}/sendDocument", self.api, token);
        let resp = self.http.post(url).multipart(form).send().await.map_err(|e| SendError::Net(crate::errors::net_message(e)))?;
        let v: Value = resp.json().await.map_err(|e| SendError::Net(crate::errors::net_message(e)))?;
        if v["ok"].as_bool() == Some(true) {
            return Ok(());
        }
        Err(SendError::Api(crate::errors::tg_description(v["description"].as_str().unwrap_or("unknown error"))))
    }

    pub async fn get_updates(&self, token: &str, offset: i64, timeout_s: u64) -> Result<Vec<Incoming>> {
        let v = self
            .call(token, "getUpdates", json!({"offset": offset, "timeout": timeout_s, "allowed_updates": ["message", "callback_query"]}))
            .await
            .map_err(|e| anyhow!("{e}"))?;
        let mut out = vec![];
        for u in v.as_array().cloned().unwrap_or_default() {
            let update_id = u["update_id"].as_i64().unwrap_or(0);
            if let Some(cb) = u.get("callback_query") {
                let chat = &cb["message"]["chat"];
                out.push(Incoming {
                    update_id,
                    chat_id: chat["id"].as_i64().unwrap_or(0),
                    chat_title: chat["title"].as_str().or(chat["username"].as_str()).or(chat["first_name"].as_str()).unwrap_or("").to_string(),
                    text: String::new(),
                    callback: cb["id"].as_str().zip(cb["data"].as_str()).map(|(i, d)| (i.to_string(), d.to_string())),
                });
                continue;
            }
            let m = &u["message"];
            let (Some(chat_id), Some(text)) = (m["chat"]["id"].as_i64(), m["text"].as_str()) else {
                out.push(Incoming { update_id, chat_id: 0, chat_title: String::new(), text: String::new(), callback: None });
                continue;
            };
            let title = m["chat"]["title"]
                .as_str()
                .or(m["chat"]["username"].as_str())
                .or(m["chat"]["first_name"].as_str())
                .unwrap_or("")
                .to_string();
            out.push(Incoming { update_id, chat_id, chat_title: title, text: text.to_string(), callback: None });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::{path, path_regex}, Mock, MockServer, ResponseTemplate};

    #[test]
    fn escapes() {
        assert_eq!(escape_html("a<b>&c"), "a&lt;b&gt;&amp;c");
        assert_eq!(bot_id_from_token("123456:ABC"), Some(123456));
        assert_eq!(bot_id_from_token("nope"), None);
    }

    #[tokio::test]
    async fn api_failures_are_classified_with_a_masked_endpoint_and_the_real_reason() {
        let srv = MockServer::start().await;
        Mock::given(path("/bot1234567890:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/sendMessage"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({"ok": false, "error_code": 403, "description": "Forbidden: bot was blocked by the user"})))
            .mount(&srv)
            .await;
        let tg = Telegram::new(Some(srv.uri())).unwrap();
        let e = tg.send("1234567890:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", 5, "hi").await.unwrap_err().to_string();
        assert!(!e.contains("AAAAAAAAAA"), "{e}");
        let ev = crate::diag::last_event().expect("the failure was recorded");
        assert_eq!((ev.category.as_str(), ev.kind.as_str(), ev.status, ev.stage.as_str()), ("telegram", "tg_blocked", Some(403), "sendMessage"));
        assert!(ev.endpoint.contains("/bot***/sendMessage") && !ev.endpoint.contains("AAAA"), "{}", ev.endpoint);
        assert!(ev.response.contains("bot was blocked by the user") && ev.steps.len() >= 1);
        // nothing is listening: a network failure, not an API one
        let down = Telegram::new(Some("http://127.0.0.1:9".into())).unwrap();
        assert!(down.send("1:TOKEN", 5, "hi").await.is_err());
        assert_eq!(crate::diag::last_event().unwrap().kind, "tg_bot_down");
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

    #[tokio::test]
    async fn callback_presses_and_messages_are_parsed() {
        let s = MockServer::start().await;
        let updates = json!({"ok": true, "result": [
            {"update_id": 10, "callback_query": {"id": "cbq1", "data": "fav:olx.pl:5", "message": {"chat": {"id": -100123, "title": "Группа"}}}},
            {"update_id": 11, "message": {"chat": {"id": 7, "first_name": "Ann"}, "text": "/top"}},
            {"update_id": 12, "message": {"chat": {"id": 7}, "photo": []}}
        ]});
        Mock::given(path("/bot1:T/getUpdates")).respond_with(ResponseTemplate::new(200).set_body_json(updates)).mount(&s).await;
        let u = Telegram::new(Some(s.uri())).unwrap().get_updates("1:T", 0, 0).await.unwrap();
        assert_eq!(u.len(), 3);
        assert_eq!((u[0].chat_id, u[0].callback.clone()), (-100123, Some(("cbq1".into(), "fav:olx.pl:5".into()))));
        assert_eq!((u[1].chat_id, u[1].text.as_str(), u[1].callback.is_none()), (7, "/top", true));
        assert_eq!((u[2].chat_id, u[2].update_id), (0, 12), "non-text messages are returned with chat 0: skipped, but the offset still advances");
        let sent: Value = serde_json::from_slice(&s.received_requests().await.unwrap()[0].body).unwrap();
        assert!(sent["allowed_updates"].as_array().unwrap().iter().any(|a| a == "callback_query"));
    }

    fn urls(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("https://img.example.com/{i}.jpg")).collect()
    }
    async fn methods(s: &MockServer) -> Vec<String> {
        s.received_requests().await.unwrap().iter().map(|r| r.url.path().rsplit('/').next().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn photos_go_out_by_url_as_photo_or_album() {
        let s = MockServer::start().await;
        Mock::given(path_regex(r"/bot1:T/(sendPhoto|sendMediaGroup)")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true, "result": {}}))).mount(&s).await;
        let t = Telegram::new(Some(s.uri())).unwrap();
        t.send_photos("1:T", 5, &[]).await.unwrap();
        assert!(methods(&s).await.is_empty(), "no images: no request at all");
        t.send_photos("1:T", 5, &urls(1)).await.unwrap();
        t.send_photos("1:T", 5, &urls(3)).await.unwrap();
        assert_eq!(methods(&s).await, ["sendPhoto", "sendMediaGroup"], "one → photo, several → one album of the first two");
        let reqs = s.received_requests().await.unwrap();
        let photo: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!((photo["photo"].clone(), photo["disable_notification"].clone()), (json!("https://img.example.com/1.jpg"), json!(true)), "a URL, not file contents");
        let album: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(album["media"].as_array().unwrap().len(), 2, "IMG 1 and IMG 2 only");
        assert_eq!(album["media"][1]["media"], "https://img.example.com/2.jpg");
        assert!(reqs[0].headers.get("content-type").unwrap().to_str().unwrap().starts_with("application/json"), "no multipart upload of image data");
    }

    #[tokio::test]
    async fn a_refused_album_falls_back_to_single_photos_and_total_failure_is_reported() {
        let s = MockServer::start().await;
        let bad = ResponseTemplate::new(400).set_body_json(json!({"ok": false, "error_code": 400, "description": "Bad Request: failed to get HTTP URL content"}));
        Mock::given(path("/bot1:T/sendMediaGroup")).respond_with(bad.clone()).mount(&s).await;
        Mock::given(path("/bot1:T/sendPhoto")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true, "result": {}}))).up_to_n_times(1).mount(&s).await;
        Mock::given(path("/bot1:T/sendPhoto")).respond_with(bad.clone()).mount(&s).await;
        let t = Telegram::new(Some(s.uri())).unwrap();
        t.send_photos("1:T", 5, &urls(2)).await.expect("one of the two pictures arrived");
        assert_eq!(methods(&s).await, ["sendMediaGroup", "sendPhoto", "sendPhoto"]);
        // nothing works at all → an error the caller can ignore
        let s2 = MockServer::start().await;
        Mock::given(path_regex(r"/bot1:T/.*")).respond_with(bad).mount(&s2).await;
        assert!(Telegram::new(Some(s2.uri())).unwrap().send_photos("1:T", 5, &urls(2)).await.is_err());
    }

    #[tokio::test]
    async fn keyboard_document_and_toast_requests() {
        let s = MockServer::start().await;
        Mock::given(path_regex(r"/bot1:T/(sendMessage|sendDocument|answerCallbackQuery)")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true, "result": {}}))).mount(&s).await;
        let t = Telegram::new(Some(s.uri())).unwrap();
        t.send_with("1:T", 5, "hi", Some(json!({"inline_keyboard": [[{"text": "⭐", "callback_data": "fav:d:1"}]]}))).await.unwrap();
        t.send_document("1:T", 5, "отчёт.xlsx", b"PKdata".to_vec(), "Экспорт: 3").await.unwrap();
        t.answer_callback("1:T", "cbq1", "Готово").await.unwrap();
        let reqs = s.received_requests().await.unwrap();
        let msg: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(msg["reply_markup"]["inline_keyboard"][0][0]["callback_data"], "fav:d:1");
        let ct = reqs[1].headers.get("content-type").unwrap().to_str().unwrap();
        assert!(ct.starts_with("multipart/form-data"), "{ct}");
        let body = String::from_utf8_lossy(&reqs[1].body);
        assert!(body.contains("PKdata") && body.contains("filename=\"отчёт.xlsx\"") && body.contains("Экспорт: 3") && body.contains("name=\"chat_id\""), "{body}");
        let cb: Value = serde_json::from_slice(&reqs[2].body).unwrap();
        assert_eq!((cb["callback_query_id"].clone(), cb["text"].clone()), (json!("cbq1"), json!("Готово")));
        // oversize files are refused locally, without an upload
        let e = t.send_document("1:T", 5, "big.xlsx", vec![0; 50 * 1024 * 1024], "").await.unwrap_err().to_string();
        assert!(e.contains("50 МБ"), "{e}");
        assert_eq!(s.received_requests().await.unwrap().len(), 3);
    }
}
