//! Settings read from the environment and the name of the database file.

/// The value of an environment setting `OLX_RADARS_QT_<name>`.
pub fn env_os(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(format!("OLX_RADARS_QT_{name}"))
}

/// [`env_os`] as text; values that are not valid text are ignored.
pub fn env(name: &str) -> Option<String> {
    env_os(name).and_then(|v| v.into_string().ok())
}

/// Name of the database file in the data folder.
pub const DB_FILE: &str = "olx-radars-qt.db";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_new_names_of_settings_are_read() {
        // unique name: other tests of the process do not touch it
        // SAFETY: this name is used by this test only
        unsafe { std::env::set_var("OLX_RADAR_TEST_OLD_NAME_B", "old") };
        assert_eq!(env("TEST_OLD_NAME_B"), None, "the previous name is not read");
        unsafe {
            std::env::set_var("OLX_RADARS_QT_TEST_OLD_NAME_B", "new");
            std::env::remove_var("OLX_RADAR_TEST_OLD_NAME_B");
        }
        assert_eq!(env("TEST_OLD_NAME_B").as_deref(), Some("new"));
        unsafe { std::env::remove_var("OLX_RADARS_QT_TEST_OLD_NAME_B") };
    }
}
