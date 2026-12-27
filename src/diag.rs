//! Diagnostics centre: every failure of the AI provider (OpenAI-compatible / Ollama), of MCP and of
//! Telegram is classified into a *kind* with a title, a cause and concrete fix steps, kept in a history
//! (deduplicated, with a repeat counter) and shown in the "Diagnostics" tab.
//!
//! Secrets never get in: every text that is stored, shown or exported goes through [`crate::secrets`].
//! The classification works on facts (HTTP status, server error text, network error kind, the stage of the
//! request), not on the wording of our own messages, so the real reason from the server is preserved.
use crate::i18n::tr;
use crate::secrets;
use crate::store::Store;
use rusqlite::params;
use serde::Serialize;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Api,
    Mcp,
    Telegram,
}

impl Category {
    pub fn key(self) -> &'static str {
        match self {
            Category::Api => "api",
            Category::Mcp => "mcp",
            Category::Telegram => "telegram",
        }
    }
}

/// What went wrong at the network level (before any HTTP answer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetKind {
    Timeout,
    Dns,
    Tls,
    Refused,
    Connect,
    Other,
}

/// Classify a `reqwest` error by walking its source chain (reqwest has no stable accessor for DNS/TLS).
pub fn net_kind(e: &reqwest::Error) -> NetKind {
    if e.is_timeout() {
        return NetKind::Timeout;
    }
    let mut chain = String::new();
    let mut cur: Option<&dyn std::error::Error> = Some(e);
    while let Some(err) = cur {
        chain.push_str(&err.to_string().to_lowercase());
        chain.push(' ');
        cur = err.source();
    }
    if chain.contains("dns") || chain.contains("failed to lookup") || chain.contains("name or service not known") || chain.contains("no address associated") {
        NetKind::Dns
    } else if chain.contains("certificate") || chain.contains("tls") || chain.contains("ssl") || chain.contains("handshake") {
        NetKind::Tls
    } else if chain.contains("refused") {
        NetKind::Refused
    } else if e.is_connect() {
        NetKind::Connect
    } else {
        NetKind::Other
    }
}

/// The facts about one failure. Build it with [`Failure::http`], [`Failure::net`] or [`Failure::kind`].
#[derive(Debug, Clone)]
pub struct Failure {
    pub category: Category,
    /// Human name of the service ("OpenAI-compatible", "Ollama", "MCP", "Telegram").
    pub service: String,
    /// Stage of the request: "request", "models", "connect", "initialize", "list_tools", "call_tool", "parse", "sendMessage"…
    pub stage: String,
    pub endpoint: String,
    pub status: Option<u16>,
    pub code: Option<String>,
    pub body: String,
    pub net: Option<NetKind>,
    pub hint: Option<&'static str>,
    /// Extra text (for example the underlying error) that is not a server answer.
    pub message: String,
}

impl Failure {
    fn base(category: Category, service: &str, stage: &str, endpoint: &str) -> Self {
        Self { category, service: service.into(), stage: stage.into(), endpoint: endpoint.into(), status: None, code: None, body: String::new(), net: None, hint: None, message: String::new() }
    }
    /// An HTTP answer that is not a success.
    pub fn http(category: Category, service: &str, stage: &str, endpoint: &str, status: u16, body: &str) -> Self {
        Self { status: Some(status), body: body.into(), ..Self::base(category, service, stage, endpoint) }
    }
    /// A failure before any answer arrived.
    pub fn net(category: Category, service: &str, stage: &str, endpoint: &str, kind: NetKind, message: &str) -> Self {
        Self { net: Some(kind), message: message.into(), ..Self::base(category, service, stage, endpoint) }
    }
    /// A failure whose kind is known from the context (bad JSON, missing tool, …).
    pub fn kind(category: Category, service: &str, stage: &str, endpoint: &str, kind: &'static str, message: &str) -> Self {
        Self { hint: Some(kind), message: message.into(), ..Self::base(category, service, stage, endpoint) }
    }
    pub fn with_body(mut self, body: &str) -> Self {
        self.body = body.into();
        self
    }
    pub fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }
    pub fn with_code(mut self, code: &str) -> Self {
        self.code = Some(code.into());
        self
    }
}

struct Kind {
    id: &'static str,
    title: &'static str,
    cause: &'static str,
    /// Fix steps, one per line.
    fix: &'static str,
}

const KINDS: &[Kind] = &[
    // ---- network (shared)
    Kind { id: "timeout", title: "Тайм-аут", cause: "Сервер не ответил за отведённое время.", fix: "Проверьте, что сервер запущен и не перегружен.\nУвеличьте «Тайм-аут» в настройках AI.\nДля локальных моделей первый запрос после запуска может быть долгим: повторите." },
    Kind { id: "dns", title: "Не удалось найти адрес сервера (DNS)", cause: "Имя хоста не превращается в IP-адрес.", fix: "Проверьте написание адреса.\nПроверьте интернет и настройки DNS.\nЕсли адрес локальный, используйте 127.0.0.1 вместо имени." },
    Kind { id: "tls", title: "Ошибка защищённого соединения (TLS)", cause: "Сертификат сервера не принят или узел не поддерживает HTTPS.", fix: "Проверьте, что адрес начинается с https:// только для серверов с HTTPS.\nДля локального сервера без HTTPS используйте http://.\nПроверьте дату и время на компьютере." },
    Kind { id: "refused", title: "Соединение отклонено", cause: "По этому адресу и порту никто не слушает.", fix: "Запустите сервер (Ollama, LM Studio, MCP-сервер).\nПроверьте порт в адресе.\nПроверьте, что сервер слушает нужный интерфейс." },
    Kind { id: "unreachable", title: "Сервер недоступен", cause: "Не удалось установить соединение с сервером.", fix: "Проверьте интернет, брандмауэр и прокси.\nПроверьте адрес и порт." },
    Kind { id: "network", title: "Сетевая ошибка", cause: "Запрос прервался из-за сетевой ошибки.", fix: "Повторите запрос.\nПроверьте интернет, прокси и VPN." },
    // ---- API
    Kind { id: "api_auth", title: "Неверный или отсутствующий API-ключ", cause: "Сервер ответил 401: ключ не принят.", fix: "Проверьте имя переменной окружения с ключом в настройках AI.\nУбедитесь, что переменная задана в окружении, из которого запущено приложение.\nПроверьте, что ключ не отозван и принадлежит этому провайдеру." },
    Kind { id: "api_forbidden", title: "Доступ запрещён", cause: "Сервер ответил 403: ключ верный, но прав недостаточно.", fix: "Проверьте, что ключу разрешён доступ к выбранной модели и API.\nПроверьте регион и ограничения аккаунта.\nПроверьте, не заблокирован ли ваш IP-адрес." },
    Kind { id: "api_url", title: "Неверный адрес или endpoint", cause: "Сервер ответил 404: по этому пути ничего нет.", fix: "Для OpenAI-совместимого API адрес должен заканчиваться на /v1 (например http://127.0.0.1:1234/v1).\nДля Ollama укажите http://127.0.0.1:11434 без пути.\nНе добавляйте /chat/completions: приложение дописывает его само." },
    Kind { id: "api_bad_request", title: "Сервер отклонил запрос (400)", cause: "Запрос содержит параметры, которые сервер не принимает.", fix: "Посмотрите ответ сервера в технических подробностях.\nОтключите «Структурированный ответ» или уменьшите «Макс. токенов».\nПроверьте, что выбрана модель для чата, а не для эмбеддингов." },
    Kind { id: "api_unsupported", title: "Модель или API не поддерживает параметр", cause: "Сервер не поддерживает функцию, которую просит приложение (например структурированный ответ).", fix: "Отключите «Структурированный ответ» в параметрах AI.\nУбедитесь, что сервер действительно OpenAI-совместим.\nВыберите другую модель." },
    Kind { id: "api_model", title: "Модель не найдена или недоступна", cause: "Сервер не знает такую модель или у вас нет к ней доступа.", fix: "Нажмите «Получить список моделей» и выберите модель из списка.\nДля Ollama загрузите модель: ollama pull <имя>.\nПроверьте написание имени и доступ аккаунта к модели." },
    Kind { id: "api_context", title: "Превышено контекстное окно модели", cause: "Объявление и инструкции не помещаются в контекст модели.", fix: "Выберите модель с большим контекстом.\nДля Ollama увеличьте «Контекстное окно».\nУкоротите системный промпт." },
    Kind { id: "api_too_large", title: "Запрос слишком большой (413)", cause: "Сервер или прокси отклонил запрос из-за размера.", fix: "Укоротите системный промпт.\nПроверьте лимиты обратного прокси (nginx и т. п.)." },
    Kind { id: "api_rate", title: "Превышен лимит запросов (429)", cause: "Слишком много запросов за короткое время.", fix: "Уменьшите «Запросов в минуту» и число параллельных задач.\nПодождите и повторите: ошибочные задания будут повторены автоматически." },
    Kind { id: "api_quota", title: "Недостаточно средств или исчерпана квота", cause: "Провайдер сообщает об исчерпанной квоте или отсутствии средств на счёте.", fix: "Проверьте баланс и лимиты в кабинете провайдера.\nПроверьте, что у ключа есть доступ к платной модели.\nИспользуйте локальную модель (Ollama)." },
    Kind { id: "api_unavailable", title: "Сервис временно недоступен (502/503/504)", cause: "Сервер или шлюз перегружен или перезапускается.", fix: "Подождите и повторите.\nПроверьте страницу статуса провайдера.\nДля локального сервера проверьте, что он не упал при загрузке модели." },
    Kind { id: "api_server", title: "Внутренняя ошибка сервера (5xx)", cause: "Сервер сообщил о внутренней ошибке.", fix: "Посмотрите текст ответа в технических подробностях.\nДля локального сервера загляните в его журнал (нехватка памяти, неподходящая модель).\nПовторите позже." },
    Kind { id: "api_http", title: "Неожиданный HTTP-ответ", cause: "Сервер вернул код, который приложение не ожидало.", fix: "Посмотрите код и ответ сервера в технических подробностях.\nПроверьте адрес и тип провайдера." },
    Kind { id: "api_bad_json", title: "Ответ сервера — не JSON", cause: "Адрес указывает не на API (например на веб-страницу) или сервер вернул обрезанный ответ.", fix: "Проверьте адрес: для OpenAI-совместимого API он оканчивается на /v1.\nПроверьте, что выбран правильный тип провайдера." },
    Kind { id: "api_bad_format", title: "Модель вернула ответ в неверном формате", cause: "Ответ не содержит корректного JSON с оценкой.", fix: "Включите «Структурированный ответ», если модель его поддерживает.\nПопробуйте более сильную instruct-модель.\nПроверьте системный промпт: он должен требовать один JSON-объект." },
    Kind { id: "api_empty", title: "Пустой ответ модели", cause: "Модель ничего не ответила.", fix: "Увеличьте «Макс. токенов» или отключите режим размышлений.\nПроверьте, что модель предназначена для чата." },
    Kind { id: "api_truncated", title: "Ответ оборван по лимиту токенов", cause: "Модель исчерпала лимит токенов (часто на размышления) и не успела ответить: включите «Отключить размышления» или увеличьте лимит токенов.", fix: "Увеличьте «Макс. токенов».\nОтключите режим размышлений." },
    Kind { id: "api_filtered", title: "Генерация остановлена фильтром провайдера", cause: "Провайдер прервал генерацию (фильтр содержимого или отмена запроса).", fix: "Повторите запрос.\nПроверьте политику провайдера для содержимого объявлений." },
    Kind { id: "api_cancelled", title: "Запрос отменён", cause: "Запрос был прерван до завершения.", fix: "Повторите запрос." },
    // ---- MCP
    Kind { id: "mcp_not_started", title: "MCP-сервер не запускается", cause: "Команда запуска не найдена или завершилась сразу.", fix: "Проверьте команду в настройках MCP: программа должна быть установлена и доступна в PATH.\nЗапустите ту же команду в терминале и посмотрите её вывод.\nПроверьте права на запуск." },
    Kind { id: "mcp_config", title: "Ошибка настройки MCP", cause: "Не указана команда запуска или адрес сервера.", fix: "Укажите команду запуска (stdio) или адрес HTTP-сервера в настройках AI." },
    Kind { id: "mcp_connect", title: "Не удалось подключиться к MCP-серверу", cause: "Сервер недоступен по указанному адресу.", fix: "Проверьте адрес и порт MCP-сервера (HTTP).\nУбедитесь, что сервер запущен и поддерживает streamable HTTP." },
    Kind { id: "mcp_is_llm", title: "Это сервер модели, а не MCP-сервер", cause: "По указанному адресу отвечает OpenAI-совместимый API (llama.cpp, LM Studio, vLLM…), а не MCP.", fix: "Выберите провайдер «OpenAI-совместимый» вместо MCP.\nУкажите URL этого сервера с /v1 на конце, например http://127.0.0.1:8090/v1.\nНажмите «Проверить подключение» и выберите модель из списка." },
    Kind { id: "mcp_init", title: "MCP-сервер не прошёл инициализацию", cause: "Сервер не ответил на рукопожатие протокола.", fix: "Проверьте, что программа по команде — именно MCP-сервер (stdio), а не обычная утилита.\nУбедитесь, что в вывод stdout сервер не пишет ничего, кроме протокола.\nПроверьте версию протокола MCP сервера." },
    Kind { id: "mcp_protocol", title: "Ошибка протокола или несовместимая версия MCP", cause: "Сервер и клиент не смогли согласовать протокол.", fix: "Обновите MCP-сервер до актуальной версии.\nПроверьте журнал сервера." },
    Kind { id: "mcp_tool_missing", title: "У сервера нет нужного инструмента (Tool)", cause: "Указанного в настройках инструмента нет в списке инструментов сервера.", fix: "Нажмите «Показать инструменты» и скопируйте точное имя.\nДля сравнения объявлений нужен отдельный инструмент (по умолчанию compare_listings)." },
    Kind { id: "mcp_tool_failed", title: "Инструмент MCP вернул ошибку", cause: "Сервер выполнил вызов, но сообщил об ошибке.", fix: "Посмотрите текст ошибки в технических подробностях.\nПроверьте журнал MCP-сервера и его ключи доступа." },
    Kind { id: "mcp_bad_args", title: "Некорректные аргументы инструмента", cause: "Сервер отклонил аргументы вызова.", fix: "Проверьте, что инструмент принимает аргументы listing, instructions, prompt.\nСверьтесь со схемой инструмента (кнопка «Показать инструменты»)." },
    Kind { id: "mcp_timeout", title: "Тайм-аут MCP", cause: "Сервер не ответил за отведённое время.", fix: "Увеличьте «Тайм-аут».\nПроверьте, не зависает ли сервер на запросе к модели." },
    Kind { id: "mcp_disconnected", title: "Соединение с MCP-сервером оборвано", cause: "Сервер завершился или закрыл соединение.", fix: "Посмотрите журнал сервера.\nПовторите: приложение переподключится само." },
    Kind { id: "mcp_empty", title: "Инструмент MCP не вернул данных", cause: "Ответ инструмента пуст.", fix: "Проверьте реализацию инструмента: он должен вернуть текст с JSON." },
    // ---- Telegram
    Kind { id: "tg_token", title: "Неверный или отозванный токен бота", cause: "Telegram не узнаёт этот токен (401/404).", fix: "Получите токен заново у @BotFather (/mybots → API Token).\nУдалите бота на вкладке Telegram и добавьте с новым токеном." },
    Kind { id: "tg_chat_id", title: "Неверный Chat ID", cause: "Telegram не находит такой чат.", fix: "Проверьте Chat ID (для групп и каналов он начинается с -100).\nУзнать ID чата можно командой /id у бота.\nУбедитесь, что бот добавлен в чат." },
    Kind { id: "tg_not_started", title: "Пользователь не запустил бота", cause: "Бот не может писать первым: пользователь не нажимал /start.", fix: "Откройте бота в Telegram и отправьте /start.\nЗатем подтвердите чат на вкладке Telegram." },
    Kind { id: "tg_blocked", title: "Пользователь заблокировал бота", cause: "Telegram запрещает писать в чат, где бот заблокирован.", fix: "Разблокируйте бота в Telegram и отправьте /start." },
    Kind { id: "tg_kicked", title: "Бот удалён из чата", cause: "Бот больше не состоит в этом чате.", fix: "Добавьте бота в чат снова.\nПроверьте Chat ID." },
    Kind { id: "tg_no_rights", title: "У бота нет прав отправлять сообщения", cause: "В этом чате или канале боту запрещена отправка.", fix: "Дайте боту право «Отправлять сообщения» (в каналах — сделайте администратором).\nПроверьте, не включён ли режим «только администраторы»." },
    Kind { id: "tg_forbidden", title: "Telegram запретил действие (403)", cause: "Боту отказано в доступе к чату.", fix: "Посмотрите ответ Telegram в технических подробностях.\nПроверьте членство и права бота в чате." },
    Kind { id: "tg_flood", title: "Ограничение частоты (Flood Control)", cause: "Telegram просит подождать из-за слишком частых сообщений.", fix: "Подождите указанное время: приложение повторит отправку само.\nУвеличьте интервал проверки поисков, уменьшите число уведомлений." },
    Kind { id: "tg_parse", title: "Telegram не смог разобрать форматирование", cause: "В тексте сообщения есть недопустимая HTML-разметка.", fix: "Сообщите об ошибке: приложение экранирует текст, но заголовок мог содержать необычные символы.\nСкопируйте диагностический отчёт." },
    Kind { id: "tg_too_long", title: "Сообщение слишком длинное", cause: "Текст превысил лимит Telegram.", fix: "Сообщение делится на части автоматически; если ошибка повторяется, отправьте отчёт." },
    Kind { id: "tg_photo", title: "Telegram не принял изображение", cause: "Telegram не смог загрузить картинку по ссылке или формат не поддерживается.", fix: "Отключите изображения в уведомлениях (Настройки → Изображения) — текст будет приходить без них.\nКартинка может быть недоступна извне или слишком большой." },
    Kind { id: "tg_bad_request", title: "Telegram отклонил запрос (400)", cause: "Запрос содержит некорректные данные.", fix: "Посмотрите ответ Telegram в технических подробностях." },
    Kind { id: "tg_conflict", title: "Конфликт опроса (409)", cause: "Этот токен одновременно использует другая программа или копия приложения.", fix: "Остановите другую копию OLX-RadaRS-QT или другую программу, использующую токен.\nПри необходимости получите новый токен у @BotFather." },
    Kind { id: "tg_server", title: "Ошибка на стороне Telegram (5xx)", cause: "Серверы Telegram временно недоступны.", fix: "Подождите и повторите." },
    Kind { id: "tg_api", title: "Ошибка Telegram API", cause: "Telegram вернул ошибку, для которой нет отдельного объяснения.", fix: "Посмотрите ответ Telegram в технических подробностях." },
    Kind { id: "tg_not_approved", title: "Чат не подтверждён", cause: "Уведомления отправляются только в подтверждённые чаты.", fix: "Откройте вкладку Telegram и нажмите «Подтвердить» у этого чата." },
    Kind { id: "tg_no_chat", title: "У поиска нет чата для уведомлений", cause: "Для поиска не выбран получатель или чат удалён.", fix: "Откройте поиск (Править) и выберите получателя." },
    Kind { id: "tg_bot_down", title: "Бот недоступен", cause: "Не удалось связаться с Telegram API.", fix: "Проверьте интернет и прокси.\nПроверьте, что токен бота действителен." },
];

fn kind_by_id(id: &str) -> &'static Kind {
    KINDS.iter().find(|k| k.id == id).unwrap_or_else(|| KINDS.iter().find(|k| k.id == "network").expect("network kind exists"))
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

/// Pick the kind from the facts. Server wording is only used to separate cases of one HTTP status.
fn decide(f: &Failure) -> &'static str {
    if let Some(h) = f.hint {
        return h;
    }
    if let Some(n) = f.net {
        return match n {
            NetKind::Timeout if f.category == Category::Mcp => "mcp_timeout",
            NetKind::Timeout => "timeout",
            NetKind::Dns => "dns",
            NetKind::Tls => "tls",
            NetKind::Refused if f.category == Category::Mcp => "mcp_connect",
            NetKind::Refused | NetKind::Other if f.category == Category::Telegram => "tg_bot_down",
            NetKind::Refused => "refused",
            NetKind::Connect if f.category == Category::Telegram => "tg_bot_down",
            NetKind::Connect => "unreachable",
            NetKind::Other => "network",
        };
    }
    let status = f.status.unwrap_or(0);
    let text = format!("{} {}", f.body, f.code.clone().unwrap_or_default()).to_lowercase();
    match f.category {
        Category::Telegram => match status {
            401 | 404 => "tg_token",
            400 if contains_any(&text, &["chat not found", "peer_id_invalid", "chat_id is empty"]) => "tg_chat_id",
            400 if text.contains("can't parse entities") => "tg_parse",
            400 if text.contains("message is too long") => "tg_too_long",
            400 if contains_any(&text, &["wrong file identifier", "failed to get http url content", "wrong type of the web page content", "wrong http url", "image_process_failed", "photo_invalid", "webpage_"]) => "tg_photo",
            400 => "tg_bad_request",
            403 if text.contains("blocked by the user") => "tg_blocked",
            403 if contains_any(&text, &["can't initiate conversation", "user is deactivated"]) => "tg_not_started",
            403 if contains_any(&text, &["kicked", "not a member", "chat was deleted"]) => "tg_kicked",
            403 if contains_any(&text, &["not enough rights", "have no rights", "write_forbidden", "need administrator"]) => "tg_no_rights",
            403 => "tg_forbidden",
            409 => "tg_conflict",
            429 => "tg_flood",
            500..=599 => "tg_server",
            _ => "tg_api",
        },
        Category::Api => match status {
            401 => "api_auth",
            402 => "api_quota",
            403 if contains_any(&text, &["quota", "billing", "credit", "balance"]) => "api_quota",
            403 => "api_forbidden",
            404 if text.contains("model") => "api_model",
            404 => "api_url",
            408 => "timeout",
            413 => "api_too_large",
            400 if contains_any(&text, &["context length", "context_length", "maximum context", "too many tokens", "context window", "context size"]) => "api_context",
            400 if text.contains("model") && contains_any(&text, &["not found", "does not exist", "unknown", "not supported", "invalid model"]) => "api_model",
            400 if contains_any(&text, &["response_format", "json_schema", "unsupported", "not supported", "unrecognized"]) => "api_unsupported",
            400 => "api_bad_request",
            422 => "api_unsupported",
            429 if contains_any(&text, &["insufficient_quota", "quota", "billing", "credit", "balance"]) => "api_quota",
            429 => "api_rate",
            502..=504 => "api_unavailable",
            500..=599 => "api_server",
            _ => "api_http",
        },
        Category::Mcp => "mcp_tool_failed",
    }
}

/// The server's own explanation, if the body carries one (`error.message`, `error`, `description`, `message`).
pub fn server_message(body: &str) -> String {
    let t = body.trim();
    if t.is_empty() {
        return String::new();
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
        for path in [&["error", "message"][..], &["error"], &["description"], &["message"], &["detail"]] {
            let mut cur = &v;
            for p in path {
                cur = &cur[*p];
            }
            if let Some(s) = cur.as_str().filter(|s| !s.is_empty()) {
                return s.chars().take(400).collect();
            }
        }
    }
    // JSON without a recognisable reason is shown in full under "server response", not repeated as the cause
    if serde_json::from_str::<serde_json::Value>(t).is_ok() {
        return String::new();
    }
    t.chars().take(300).collect::<String>().replace('\n', " ")
}

/// One diagnostic entry as shown in the GUI and exported.
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub id: i64,
    pub category: String,
    pub kind: String,
    pub title: String,
    pub cause: String,
    pub steps: Vec<String>,
    pub status: Option<u16>,
    pub code: String,
    pub endpoint: String,
    pub stage: String,
    pub service: String,
    pub response: String,
    pub first_at: String,
    pub last_at: String,
    pub count: i64,
}

const RESPONSE_CHARS: usize = 2000;

static STORE: OnceLock<Arc<Store>> = OnceLock::new();
static HOOK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static KNOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
thread_local! {
    static LAST: std::cell::RefCell<Option<Event>> = const { std::cell::RefCell::new(None) };
}

/// The most recent event reported on this thread (used to attach fix steps to the failure that just happened).
pub fn last_event() -> Option<Event> {
    LAST.with(|l| l.borrow().clone())
}

/// Connect the history to the database and tell the GUI when something new arrives.
pub fn install(store: Arc<Store>, on_change: impl Fn() + Send + Sync + 'static) {
    let _ = STORE.set(store);
    let _ = HOOK.set(Box::new(on_change));
}

/// Register secrets the program knows exactly (API key value, bot tokens): they are masked everywhere.
pub fn set_known_secrets(values: Vec<String>) {
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = values.into_iter().filter(|v| v.len() >= 4).collect();
}

/// Mask `text` with the generic patterns and the registered secrets.
pub fn scrub(text: &str) -> String {
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let refs: Vec<&str> = known.iter().map(String::as_str).collect();
    secrets::mask_with(text, &refs)
}

/// Endpoint without query string and credentials, secrets masked.
fn clean_endpoint(e: &str) -> String {
    scrub(e.split(['?', '#']).next().unwrap_or(""))
}

/// Turn the facts into a full event (not stored).
pub fn classify(f: &Failure) -> Event {
    let kind = kind_by_id(decide(f));
    let server = scrub(&server_message(&f.body));
    let mut cause = tr(kind.cause);
    if !server.is_empty() {
        cause = format!("{cause} {}: «{server}»", tr("Ответ сервера"));
    } else if !f.message.is_empty() {
        cause = format!("{cause} {}", scrub(&f.message.chars().take(300).collect::<String>()));
    }
    let now = chrono::Utc::now().to_rfc3339();
    Event {
        id: 0,
        category: f.category.key().into(),
        kind: kind.id.into(),
        title: tr(kind.title),
        cause,
        steps: tr(kind.fix).lines().map(str::to_string).collect(),
        status: f.status,
        code: f.code.clone().unwrap_or_default(),
        endpoint: clean_endpoint(&f.endpoint),
        stage: f.stage.clone(),
        service: f.service.clone(),
        response: scrub(&f.body.chars().take(RESPONSE_CHARS).collect::<String>()),
        first_at: now.clone(),
        last_at: now,
        count: 1,
    }
}

/// Classify, store (deduplicated) and notify the GUI. Returns the event.
pub fn report(f: Failure) -> Event {
    let ev = classify(&f);
    LAST.with(|l| *l.borrow_mut() = Some(ev.clone()));
    if let Some(store) = STORE.get() {
        if let Err(e) = store.diag_record(&ev) {
            tracing::warn!("diagnostics: {e}");
        }
        if let Some(h) = HOOK.get() {
            h();
        }
    }
    ev
}

impl Store {
    /// Insert an event or, if the same failure is already in the history, bump its counter.
    pub fn diag_record(&self, e: &Event) -> anyhow::Result<()> {
        let fp = format!("{}|{}|{}|{}|{}", e.category, e.kind, e.endpoint, e.status.unwrap_or(0), e.stage);
        let c = self.c();
        let steps = serde_json::to_string(&e.steps)?;
        let n = c.execute(
            "UPDATE diag_events SET count=count+1, last_at=?2, response=?3, cause=?4 WHERE fingerprint=?1",
            params![fp, e.last_at, e.response, e.cause],
        )?;
        if n == 0 {
            c.execute(
                "INSERT INTO diag_events(fingerprint,category,kind,title,cause,steps,status,code,endpoint,stage,service,response,first_at,last_at,count)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,1)",
                params![fp, e.category, e.kind, e.title, e.cause, steps, e.status, e.code, e.endpoint, e.stage, e.service, e.response, e.first_at, e.last_at],
            )?;
            c.execute("DELETE FROM diag_events WHERE id NOT IN (SELECT id FROM diag_events ORDER BY last_at DESC, id DESC LIMIT 300)", [])?;
        }
        Ok(())
    }

    /// History, newest first; `category` = `api` | `mcp` | `telegram` or `None` for all. Titles and fix steps
    /// are re-translated into the current language when the kind is known.
    pub fn diag_list(&self, category: Option<&str>, limit: i64) -> anyhow::Result<Vec<Event>> {
        let c = self.c();
        let mut stmt = c.prepare(
            "SELECT id,category,kind,title,cause,steps,status,code,endpoint,stage,service,response,first_at,last_at,count
             FROM diag_events WHERE (?1 IS NULL OR category=?1) ORDER BY last_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![category, limit], |r| {
            let steps: String = r.get(5)?;
            Ok(Event {
                id: r.get(0)?,
                category: r.get(1)?,
                kind: r.get(2)?,
                title: r.get(3)?,
                cause: r.get(4)?,
                steps: serde_json::from_str(&steps).unwrap_or_default(),
                status: r.get::<_, Option<i64>>(6)?.map(|s| s as u16),
                code: r.get(7)?,
                endpoint: r.get(8)?,
                stage: r.get(9)?,
                service: r.get(10)?,
                response: r.get(11)?,
                first_at: r.get(12)?,
                last_at: r.get(13)?,
                count: r.get(14)?,
            })
        })?;
        let mut out: Vec<Event> = rows.collect::<Result<_, _>>()?;
        for e in &mut out {
            // show the history in the language that is active now
            if let Some(k) = KINDS.iter().find(|k| k.id == e.kind) {
                e.title = tr(k.title);
                e.steps = tr(k.fix).lines().map(str::to_string).collect();
            }
        }
        Ok(out)
    }

    pub fn diag_get(&self, id: i64) -> anyhow::Result<Option<Event>> {
        Ok(self.diag_list(None, 300)?.into_iter().find(|e| e.id == id))
    }

    pub fn diag_clear(&self) -> anyhow::Result<usize> {
        Ok(self.c().execute("DELETE FROM diag_events", [])?)
    }
}

/// A plain-text report for the support request: no secrets, no personal data besides what the user sees.
pub fn report_text(events: &[Event]) -> String {
    let mut out = format!("OLX-RadaRS-QT {} — {}\n", env!("CARGO_PKG_VERSION"), tr("диагностический отчёт"));
    out += &format!("{}: {}\n\n", tr("Создан"), chrono::Utc::now().to_rfc3339());
    for e in events {
        out += &format!("[{}] {} ({})\n", e.category.to_uppercase(), e.title, e.kind);
        out += &format!("  {}: {} · {}: {}\n", tr("Время"), e.last_at, tr("Повторений"), e.count);
        out += &format!("  {}: {}\n", tr("Причина"), e.cause);
        if !e.service.is_empty() || !e.stage.is_empty() {
            out += &format!("  {}: {} / {}\n", tr("Сервис и этап"), e.service, e.stage);
        }
        if !e.endpoint.is_empty() {
            out += &format!("  Endpoint: {}\n", e.endpoint);
        }
        if let Some(s) = e.status {
            out += &format!("  HTTP: {s}\n");
        }
        if !e.code.is_empty() {
            out += &format!("  {}: {}\n", tr("Код"), e.code);
        }
        if !e.response.is_empty() {
            out += &format!("  {}: {}\n", tr("Ответ сервера"), e.response.replace('\n', " "));
        }
        for (i, s) in e.steps.iter().enumerate() {
            out += &format!("  {}. {}\n", i + 1, s);
        }
        out.push('\n');
    }
    scrub(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(f: Failure) -> String {
        classify(&f).kind
    }

    #[test]
    fn every_kind_has_text_and_unique_id() {
        let mut ids = std::collections::HashSet::new();
        for k in KINDS {
            assert!(ids.insert(k.id), "duplicate {}", k.id);
            assert!(!k.title.is_empty() && !k.cause.is_empty() && k.fix.lines().count() >= 1, "{}", k.id);
        }
    }

    #[test]
    fn api_statuses_map_to_specific_kinds() {
        let api = |s: u16, body: &str| kind_of(Failure::http(Category::Api, "OpenAI", "request", "http://h/v1/chat/completions", s, body));
        assert_eq!(api(401, r#"{"error":{"message":"Incorrect API key"}}"#), "api_auth");
        assert_eq!(api(403, ""), "api_forbidden");
        assert_eq!(api(404, ""), "api_url");
        assert_eq!(api(404, r#"{"error":"model 'x' not found, try pulling it first"}"#), "api_model");
        assert_eq!(api(400, r#"{"error":{"message":"maximum context length is 8192 tokens"}}"#), "api_context");
        assert_eq!(api(400, r#"{"error":{"message":"response_format json_schema is not supported"}}"#), "api_unsupported");
        assert_eq!(api(400, "nope"), "api_bad_request");
        assert_eq!(api(408, ""), "timeout");
        assert_eq!(api(413, ""), "api_too_large");
        assert_eq!(api(429, r#"{"error":{"code":"insufficient_quota"}}"#), "api_quota");
        assert_eq!(api(429, ""), "api_rate");
        assert_eq!(api(402, ""), "api_quota");
        assert_eq!(api(500, ""), "api_server");
        assert_eq!(api(502, ""), "api_unavailable");
        assert_eq!(api(503, ""), "api_unavailable");
        assert_eq!(api(418, ""), "api_http");
    }

    #[test]
    fn telegram_descriptions_map_to_specific_kinds() {
        let tg = |s: u16, d: &str| kind_of(Failure::http(Category::Telegram, "Telegram", "sendMessage", "https://api.telegram.org/bot1:x/sendMessage", s, &format!(r#"{{"ok":false,"description":"{d}"}}"#)));
        assert_eq!(tg(401, "Unauthorized"), "tg_token");
        assert_eq!(tg(404, "Not Found"), "tg_token");
        assert_eq!(tg(400, "Bad Request: chat not found"), "tg_chat_id");
        assert_eq!(tg(400, "Bad Request: can't parse entities: x"), "tg_parse");
        assert_eq!(tg(400, "Bad Request: wrong file identifier/HTTP URL specified"), "tg_photo");
        assert_eq!(tg(403, "Forbidden: bot was blocked by the user"), "tg_blocked");
        assert_eq!(tg(403, "Forbidden: bot can't initiate conversation with a user"), "tg_not_started");
        assert_eq!(tg(403, "Forbidden: bot was kicked from the group chat"), "tg_kicked");
        assert_eq!(tg(403, "Forbidden: not enough rights to send text messages to the chat"), "tg_no_rights");
        assert_eq!(tg(409, "Conflict: terminated by other getUpdates request"), "tg_conflict");
        assert_eq!(tg(429, "Too Many Requests: retry after 5"), "tg_flood");
        assert_eq!(tg(502, ""), "tg_server");
    }

    #[test]
    fn network_and_hinted_failures() {
        let n = |k, c| kind_of(Failure::net(c, "x", "request", "http://h", k, ""));
        assert_eq!(n(NetKind::Timeout, Category::Api), "timeout");
        assert_eq!(n(NetKind::Timeout, Category::Mcp), "mcp_timeout");
        assert_eq!(n(NetKind::Dns, Category::Api), "dns");
        assert_eq!(n(NetKind::Tls, Category::Telegram), "tls");
        assert_eq!(n(NetKind::Refused, Category::Api), "refused");
        assert_eq!(n(NetKind::Connect, Category::Telegram), "tg_bot_down");
        assert_eq!(n(NetKind::Refused, Category::Telegram), "tg_bot_down");
        assert_eq!(kind_of(Failure::kind(Category::Mcp, "MCP", "list_tools", "stdio", "mcp_tool_missing", "")), "mcp_tool_missing");
    }

    #[test]
    fn server_reason_is_kept_and_secrets_are_masked() {
        let ev = classify(&Failure::http(
            Category::Api,
            "OpenAI",
            "request",
            "https://api.example.com/v1/chat/completions?key=SECRETVALUE123",
            401,
            r#"{"error":{"message":"Incorrect API key provided: sk-abcdefghijklmnopqrstuv","type":"invalid_request_error"}}"#,
        ));
        assert!(ev.cause.contains("Incorrect API key"), "{}", ev.cause);
        assert!(!ev.cause.contains("abcdefghijklmnop") && !ev.response.contains("abcdefghijklmnop"));
        assert!(!ev.endpoint.contains("SECRETVALUE123") && !ev.endpoint.contains("key="), "{}", ev.endpoint);
        assert_eq!(ev.status, Some(401));
        assert!(ev.steps.len() >= 2);
        let tg = classify(&Failure::http(Category::Telegram, "Telegram", "sendMessage", "https://api.telegram.org/bot1234567890:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/sendMessage", 401, ""));
        assert!(!tg.endpoint.contains("AAAAAAAAAA"), "{}", tg.endpoint);
        set_known_secrets(vec!["hunter22xyz".into()]);
        assert!(!scrub("failed with hunter22xyz here").contains("hunter22xyz"));
        set_known_secrets(vec![]);
    }

    #[test]
    fn history_dedups_counts_filters_and_clears() {
        let st = Store::memory().unwrap();
        let mk = |s: u16| classify(&Failure::http(Category::Api, "OpenAI", "request", "http://h/v1/chat/completions", s, r#"{"error":{"message":"boom"}}"#));
        for _ in 0..3 {
            st.diag_record(&mk(500)).unwrap();
        }
        st.diag_record(&mk(401)).unwrap();
        st.diag_record(&classify(&Failure::http(Category::Telegram, "Telegram", "sendMessage", "https://api.telegram.org/bot***/sendMessage", 403, r#"{"description":"bot was blocked by the user"}"#))).unwrap();
        let all = st.diag_list(None, 50).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all.iter().find(|e| e.kind == "api_server").unwrap().count, 3);
        assert_eq!(st.diag_list(Some("telegram"), 50).unwrap().len(), 1);
        assert_eq!(st.diag_list(Some("mcp"), 50).unwrap().len(), 0);
        let id = all[0].id;
        assert!(st.diag_get(id).unwrap().is_some());
        let text = report_text(&all);
        assert!(text.contains("[API]") && text.contains("[TELEGRAM]") && text.contains("boom"));
        assert_eq!(st.diag_clear().unwrap(), 3);
        assert!(st.diag_list(None, 50).unwrap().is_empty());
    }

    #[test]
    fn fix_steps_are_translated_as_a_whole_and_keep_their_count() {
        for k in KINDS {
            let ru = k.fix.lines().count();
            for lang in ["en", "uk", "pl"] {
                let t = crate::i18n::tr_in(lang, k.fix);
                assert_eq!(t.lines().count(), ru, "{} in {lang}", k.id);
                if lang == "en" {
                    assert_ne!(t, k.fix, "{} has no English text", k.id);
                }
            }
        }
    }

    #[test]
    fn history_is_bounded() {
        let st = Store::memory().unwrap();
        for i in 0..320 {
            st.diag_record(&classify(&Failure::http(Category::Api, "x", "request", &format!("http://h/{i}"), 500, ""))).unwrap();
        }
        assert_eq!(st.diag_list(None, 1000).unwrap().len(), 300);
    }

    #[test]
    fn server_message_extraction() {
        assert_eq!(server_message(r#"{"error":{"message":"m1"}}"#), "m1");
        assert_eq!(server_message(r#"{"error":"m2"}"#), "m2");
        assert_eq!(server_message(r#"{"ok":false,"description":"m3"}"#), "m3");
        assert_eq!(server_message("plain\ntext"), "plain text");
        assert_eq!(server_message(""), "");
    }
}
