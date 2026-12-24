use olx_radar::{core::Core, olx::OlxClient, store::Store, telegram::Telegram};
use std::{path::PathBuf, sync::Arc};

fn data_dir() -> PathBuf {
    std::env::var_os("OLX_RADAR_HOME").map(PathBuf::from).unwrap_or_else(|| {
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
        base.join("olx-radar")
    })
}

pub fn build_core() -> anyhow::Result<Arc<Core>> {
    let _ = olx_radar::core::DATA_DIR.set(data_dir());
    // extra marketplace profiles can be dropped into <data dir>/profiles/*.toml
    olx_radar::olx::profile::init(Some(&data_dir().join("profiles")))?;
    let store = Store::open(&data_dir().join("olx-radar.db"))?;
    let proxy = std::env::var("OLX_RADAR_PROXY").ok();
    let olx = OlxClient::new(proxy.as_deref(), std::env::var("OLX_API_BASE").ok())?;
    let tg = Telegram::new(std::env::var("TELEGRAM_API_BASE").ok())?;
    Ok(Core::new(store, olx, tg))
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "olx_radar=info".into())).init();
    let headless = std::env::args().any(|a| a == "--headless") || cfg!(not(feature = "gui"));
    let core = build_core()?;
    // Optional: register a bot from the environment (keeps the token out of argv / shell history).
    if let Ok(token) = std::env::var("OLX_RADAR_BOT_TOKEN") {
        let rt = tokio::runtime::Runtime::new()?;
        match rt.block_on(core.add_bot(&token)) {
            Ok(m) => tracing::info!("{m}"),
            Err(e) => tracing::error!("OLX_RADAR_BOT_TOKEN: {e}"),
        }
    }
    if headless {
        let rt = tokio::runtime::Runtime::new()?;
        rt.block_on(async {
            core.start();
            tracing::info!("olx-radar running headless (db in {})", data_dir().display());
            tokio::signal::ctrl_c().await
        })?;
        return Ok(());
    }
    #[cfg(feature = "gui")]
    olx_radar::gui::run(core);
    Ok(())
}
