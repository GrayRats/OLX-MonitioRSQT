//! Human-readable (Russian) error texts for network failures. Raw `reqwest`/hyper messages are
//! English and often useless ("error sending request"); users get the cause and a hint instead.
//! Messages never contain URLs: those may carry tokens or internal host names.
use reqwest::StatusCode;

pub fn net_message(e: reqwest::Error) -> String {
    if e.is_timeout() {
        crate::i18n::tr("превышено время ожидания ответа")
    } else if e.is_connect() {
        crate::i18n::tr("нет соединения с сервером (проверьте интернет, адрес и прокси)")
    } else if e.is_decode() {
        crate::i18n::tr("не удалось разобрать ответ сервера")
    } else {
        crate::i18n::trf("сетевая ошибка: {0}", &[&e.without_url()])
    }
}

/// A refusal of a site with its status: the loader decides by it whether trying again makes sense.
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    message: String,
}
impl HttpError {
    pub fn new(status: StatusCode, message: String) -> Self {
        Self { status: status.as_u16(), message }
    }
}
impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for HttpError {}

/// `service` is a short name shown to the user ("OLX", "AI-провайдер", "MCP").
pub fn http_message(service: &str, status: StatusCode, body: &str) -> String {
    let tail: String = body.chars().take(160).collect::<String>().replace('\n', " ");
    match status.as_u16() {
        401 | 403 => crate::i18n::trf("{0}: доступ запрещён (HTTP {1}). Проверьте ключ или не заблокирован ли ваш адрес. {2}", &[&service, &status.as_u16(), &tail]),
        404 => crate::i18n::trf("{0}: адрес не найден (HTTP 404). Проверьте URL. {1}", &[&service, &tail]),
        429 => crate::i18n::trf("{0}: слишком много запросов (HTTP 429), увеличьте интервал проверки. {1}", &[&service, &tail]),
        500..=599 => crate::i18n::trf("{0}: сервер временно недоступен (HTTP {1}). {2}", &[&service, &status.as_u16(), &tail]),
        c => format!("{service}: HTTP {c}. {tail}"),
    }
    .trim_end()
    .to_string()
}

/// Telegram's `description` texts are English; translate the common ones, keep the rest as is.
pub fn tg_description(d: &str) -> String {
    let l = d.to_lowercase();
    let known = [
        ("bot was blocked", "пользователь заблокировал бота"),
        ("chat not found", "чат не найден: бот не добавлен в чат или неверный Chat ID"),
        ("unauthorized", "неверный токен бота"),
        ("bot is not a member", "бот не состоит в этом чате"),
        ("not enough rights", "у бота недостаточно прав в чате"),
        ("message is too long", "сообщение слишком длинное"),
        ("too many requests", "слишком много запросов к Telegram"),
        ("conflict", "токен уже используется другой программой (одновременный опрос)"),
    ];
    for (needle, text) in known {
        if l.contains(needle) {
            return format!("{} [{d}]", crate::i18n::tr(text));
        }
    }
    d.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_get_actionable_hints() {
        assert!(http_message("OLX", StatusCode::TOO_MANY_REQUESTS, "").contains("увеличьте интервал"));
        assert!(http_message("AI-провайдер", StatusCode::UNAUTHORIZED, "bad key").contains("Проверьте ключ"));
        assert!(http_message("OLX", StatusCode::BAD_GATEWAY, "").contains("временно недоступен"));
        let m = http_message("X", StatusCode::IM_A_TEAPOT, "short\nbody");
        assert!(m.contains("HTTP 418") && m.contains("short body") && !m.ends_with(' '), "{m}");
        assert!(http_message("X", StatusCode::NOT_FOUND, "").contains("404"));
    }

    #[test]
    fn telegram_descriptions_are_translated_but_not_lost() {
        let t = tg_description("Forbidden: bot was blocked by the user");
        assert!(t.contains("заблокировал бота") && t.contains("Forbidden: bot was blocked"), "{t}");
        assert!(tg_description("Bad Request: chat not found").contains("неверный Chat ID"));
        assert!(tg_description("Unauthorized").contains("неверный токен"));
        assert_eq!(tg_description("Something new"), "Something new");
    }

    #[tokio::test]
    async fn connection_failures_are_explained_without_the_url() {
        let e = reqwest::Client::new().get("http://127.0.0.1:1/secret-path?token=SECRET").send().await.unwrap_err();
        let m = net_message(e);
        assert!(m.contains("нет соединения") && !m.contains("SECRET") && !m.contains("127.0.0.1"), "{m}");
        let c = reqwest::Client::builder().timeout(std::time::Duration::from_millis(50)).build().unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        let e = c.get(url).send().await.unwrap_err();
        assert!(net_message(e).contains("время ожидания"));
    }
}
