//! Optional listing images. Nothing is downloaded or stored by this program: the card loads an image
//! straight from its URL for display, and Telegram receives only the URL (Telegram fetches the picture
//! itself). This module only decides *which* URLs are acceptable and what the user switched on.
use crate::store::Store;
use reqwest::Url;
use serde::{Deserialize, Serialize};

/// IMG 1 and IMG 2.
pub const MAX_IMAGES: usize = 2;
const SETTINGS_KEY: &str = "images.settings";
const MAX_URL_CHARS: usize = 2000;

/// Two independent switches; both only affect presentation, never collecting or processing listings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ImageSettings {
    /// Show IMG 1 / IMG 2 in the listing card (on by default: that is how the card always worked).
    pub card: bool,
    /// Send IMG 1 / IMG 2 with Telegram notifications (opt-in).
    pub telegram: bool,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self { card: true, telegram: false }
    }
}

impl ImageSettings {
    pub fn load(store: &Store) -> Self {
        store.get_setting(SETTINGS_KEY).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, store: &Store) -> anyhow::Result<()> {
        store.set_setting(SETTINGS_KEY, &serde_json::to_string(self)?)
    }
}

/// Returns true if `host` is an acceptable DNS name for loading a remote image.
pub fn is_public_host(host: &str) -> bool {
    let host = host.trim();

    // (a) empty after trimming
    if host.is_empty() {
        return false;
    }

    // (b) local / reserved names, case-insensitive
    let lower = host.to_ascii_lowercase();
    let is_local_name = lower == "localhost"
        || [".localhost", ".local", ".internal", ".lan", ".home.arpa"]
            .iter()
            .any(|suffix| lower.ends_with(suffix));
    if is_local_name {
        return false;
    }

    // (c) single-label names
    if !host.contains('.') {
        return false;
    }

    // (d) reject any IP literal (v4 or v6), stripping one pair of brackets
    let unbracketed = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    if unbracketed.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }

    true
}

/// A URL that is safe to hand to Qt or to Telegram, normalised; `None` for anything else.
/// Only `http`/`https` with a real DNS name and no credentials are accepted, so a hostile or broken
/// API answer cannot make the app (or Telegram) fetch `file:`/`data:` URLs, a LAN address or `localhost`.
pub fn clean_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().count() > MAX_URL_CHARS || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    // OLX sends a size template; ask for a size that suits both a card and Telegram
    let raw = raw.replace("{width}x{height}", "800x600");
    let url = Url::parse(&raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if !is_public_host(url.host_str()?) {
        return None;
    }
    // `Url` already drops default ports (`https://cdn:443/x` → `https://cdn/x`)
    Some(url.to_string())
}

/// The first [`MAX_IMAGES`] usable, distinct URLs, in the order of the listing.
pub fn pick(urls: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for u in urls {
        if let Some(c) = clean_url(u)
            && !out.contains(&c)
        {
            out.push(c);
            if out.len() == MAX_IMAGES {
                break;
            }
        }
    }
    out
}

/// What the card gets: whether images are enabled and the URLs to show (none when disabled, so that a
/// switched-off feature does not even hand addresses to the interface).
pub fn for_card(settings: &ImageSettings, photos: &[String]) -> (bool, Vec<String>) {
    if settings.card { (true, pick(photos)) } else { (false, vec![]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_names_only() {
        assert!(is_public_host("frankfurt.apollo.olxcdn.com"));
        assert!(is_public_host("IMG.Example.COM"));
        for bad in ["", "  ", "localhost", "LOCALHOST", "x.localhost", "printer.local", "db.internal", "nas.lan", "router.home.arpa", "intranet", "127.0.0.1", "10.0.0.5", "8.8.8.8", "[::1]", "::1", "[2001:db8::1]", "169.254.1.1"] {
            assert!(!is_public_host(bad), "{bad:?}");
        }
    }

    #[test]
    fn real_olx_template_is_rendered_and_normalised() {
        let raw = "https://frankfurt.apollo.olxcdn.com:443/v1/files/wqdgk1j6461w-KZ/image;s={width}x{height}";
        assert_eq!(clean_url(raw).as_deref(), Some("https://frankfurt.apollo.olxcdn.com/v1/files/wqdgk1j6461w-KZ/image;s=800x600"));
        assert_eq!(clean_url("  http://img.example.com/a.jpg ").as_deref(), Some("http://img.example.com/a.jpg"));
        // already rendered by the parser: unchanged apart from the default port
        assert_eq!(clean_url("https://cdn.example.com:443/x/image;s=800x600").as_deref(), Some("https://cdn.example.com/x/image;s=800x600"));
        assert_eq!(clean_url("https://cdn.example.com:8443/x").as_deref(), Some("https://cdn.example.com:8443/x"), "non-default ports are kept");
    }

    #[test]
    fn dangerous_or_broken_urls_are_rejected() {
        let long = format!("https://cdn.example.com/{}", "a".repeat(2100));
        for bad in [
            "file:///etc/passwd", "data:image/png;base64,AAAA", "javascript:alert(1)", "ftp://cdn.example.com/a.jpg", "qrc:/x.png", "/relative/path.jpg", "not a url",
            "https://127.0.0.1/a.jpg", "http://localhost/a.jpg", "https://192.168.0.1/a.jpg", "https://[::1]/a.jpg", "https://nas.local/a.jpg", "https://intranet/a.jpg",
            "https://user:pass@cdn.example.com/a.jpg", "https://cdn.example.com/a b.jpg", "https://cdn.example.com/a\n.jpg", "", "   ", "https://", &long,
        ] {
            assert_eq!(clean_url(bad), None, "must reject {bad:?}");
        }
    }

    #[test]
    fn pick_takes_two_distinct_usable_urls_in_order() {
        let u = |s: &str| s.to_string();
        let list = vec![u("file:///x"), u("https://a.example.com/1.jpg"), u("https://a.example.com:443/1.jpg"), u("https://a.example.com/2.jpg"), u("https://a.example.com/3.jpg")];
        assert_eq!(pick(&list), vec!["https://a.example.com/1.jpg", "https://a.example.com/2.jpg"], "bad skipped, duplicate (same URL after normalising) collapsed, max two");
        assert_eq!(pick(&[u("https://a.example.com/1.jpg")]), vec!["https://a.example.com/1.jpg"], "one image is fine");
        assert!(pick(&[]).is_empty() && pick(&[u("junk")]).is_empty());
    }

    #[test]
    fn settings_default_roundtrip_and_card_gating() {
        let st = Store::memory().unwrap();
        let d = ImageSettings::load(&st);
        assert_eq!(d, ImageSettings { card: true, telegram: false }, "card as before, Telegram opt-in");
        ImageSettings { card: false, telegram: true }.save(&st).unwrap();
        assert_eq!(ImageSettings::load(&st), ImageSettings { card: false, telegram: true });
        st.set_setting(SETTINGS_KEY, "garbage").unwrap();
        assert_eq!(ImageSettings::load(&st), ImageSettings::default(), "unreadable settings fall back to defaults");
        let photos = vec!["https://a.example.com/1.jpg".to_string(), "https://a.example.com/2.jpg".to_string()];
        assert_eq!(for_card(&ImageSettings { card: true, telegram: false }, &photos), (true, photos.clone()));
        assert_eq!(for_card(&ImageSettings { card: false, telegram: true }, &photos), (false, vec![]), "switched off: no addresses reach the interface");
    }
}
