//! Kaspi sources. They are independent of OLX and of each other: separate categories, ids, filters and logic
//! (the profile's `kind` selects the back-end); only the HTTP client, storage, notifications and AI are shared.
pub mod cities;
pub mod classifieds;
pub mod nuxt;
pub mod product;
pub mod reviews;
pub mod robots;
pub mod shop;

/// Network failure of a Kaspi request, worded for the user.
pub(crate) fn net_error(site: &str, e: reqwest::Error) -> anyhow::Error {
    anyhow::anyhow!("{}", crate::i18n::trf("{0}: ошибка сети — {1}", &[&site, &crate::errors::net_message(e)]))
}
