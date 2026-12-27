use olx_radars_qt::{core::Core, olx::OlxClient, store::Store, telegram::Telegram};
use std::{path::PathBuf, sync::Arc};

fn data_dir() -> PathBuf {
    std::env::var_os("OLX_RADARS_QT_HOME").map(PathBuf::from).unwrap_or_else(|| {
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
        base.join("olx-radars-qt")
    })
}

/// The folder of the previous name of the program, whose data is moved once (see `datadir`).
fn legacy_dir() -> Option<PathBuf> {
    if std::env::var_os("OLX_RADARS_QT_HOME").is_some() {
        return None;
    }
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    Some(base.join("olx-radar"))
}

pub fn build_core() -> anyhow::Result<Arc<Core>> {
    if let Some(old) = legacy_dir() {
        match olx_radars_qt::datadir::migrate_legacy(&data_dir(), &old) {
            Ok(true) => tracing::info!("data moved from {} to {}", old.display(), data_dir().display()),
            Ok(false) => {}
            Err(e) => return Err(e.context(format!("moving the data from {}; the old folder is kept", old.display()))),
        }
    }
    let _ = olx_radars_qt::core::DATA_DIR.set(data_dir());
    // extra marketplace profiles can be dropped into <data dir>/profiles/*.toml
    olx_radars_qt::olx::profile::init(Some(&data_dir().join("profiles")))?;
    let store = Store::open(&data_dir().join(olx_radars_qt::datadir::DB_FILE))?;
    let proxy = std::env::var("OLX_RADARS_QT_PROXY").ok();
    let olx = OlxClient::new(proxy.as_deref(), std::env::var("OLX_API_BASE").ok())?;
    let tg = Telegram::new(std::env::var("TELEGRAM_API_BASE").ok())?;
    Ok(Core::new(store, olx, tg))
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "olx_radars_qt=info".into())).init();
    let headless = std::env::args().any(|a| a == "--headless") || cfg!(not(feature = "gui"));
    let core = build_core()?;
    // Optional: register a bot from the environment (keeps the token out of argv / shell history).
    if let Ok(token) = std::env::var("OLX_RADARS_QT_BOT_TOKEN") {
        let rt = tokio::runtime::Runtime::new()?;
        match rt.block_on(core.add_bot(&token)) {
            Ok(m) => tracing::info!("{m}"),
            Err(e) => tracing::error!("OLX_RADARS_QT_BOT_TOKEN: {e}"),
        }
    }
    if headless {
        let rt = tokio::runtime::Runtime::new()?;
        rt.block_on(async {
            core.start();
            tracing::info!("olx-radars-qt running headless (db in {})", data_dir().display());
            tokio::signal::ctrl_c().await
        })?;
        return Ok(());
    }
    #[cfg(feature = "gui")]
    olx_radars_qt::gui::run(core);
    Ok(())
}
