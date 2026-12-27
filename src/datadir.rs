//! Moving the data of the previous name of the program (`olx-radar`) to the current one, once and without loss.
//! The old folder is left untouched: the copy is made into a staging folder that is renamed only when complete,
//! so a failure never leaves a half-filled database under the new name.
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::Path;

/// The value of an environment setting: `OLX_RADARS_QT_<name>`, or the same name of the previous program
/// (`OLX_RADAR_<name>`) when only that is set. Both names keep working.
pub fn env_os(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(format!("OLX_RADARS_QT_{name}")).or_else(|| std::env::var_os(format!("OLX_RADAR_{name}")))
}

/// [`env_os`] as text; values that are not valid text are ignored.
pub fn env(name: &str) -> Option<String> {
    env_os(name).and_then(|v| v.into_string().ok())
}

/// Name of the database file in both folders.
pub const DB_FILE: &str = "olx-radars-qt.db";
/// The database file of the previous name.
const OLD_DB_FILE: &str = "olx-radar.db";

/// Copy the data of `legacy` into `target` when `target` does not exist yet and `legacy` has a database.
/// Returns `true` when something was copied.
pub fn migrate_legacy(target: &Path, legacy: &Path) -> Result<bool> {
    let old_db = legacy.join(OLD_DB_FILE);
    if target.exists() || !old_db.is_file() {
        return Ok(false);
    }
    let staging = target.with_extension("part");
    // only our own staging folder of an earlier, interrupted copy: it is never the user's data
    if staging.exists() {
        fs::remove_dir_all(&staging).with_context(|| format!("staging folder {}", staging.display()))?;
    }
    fs::create_dir_all(&staging)?;
    restrict(&staging)?;
    let res = copy_into(&staging, legacy, &old_db);
    if let Err(e) = res {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    fs::rename(&staging, target).with_context(|| format!("renaming {} to {}", staging.display(), target.display()))?;
    Ok(true)
}

fn copy_into(staging: &Path, legacy: &Path, old_db: &Path) -> Result<()> {
    // a consistent copy of the database, including what is still in its write-ahead log
    let src = Connection::open_with_flags(old_db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("opening {}", old_db.display()))?;
    let dst = staging.join(DB_FILE);
    src.execute("VACUUM INTO ?1", [dst.to_string_lossy().as_ref()]).context("copying the database")?;
    drop(src);
    restrict(&dst)?;
    // everything else of the folder, except the database files themselves
    for entry in fs::read_dir(legacy)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // the database itself (copied above, its log files are not needed); backups are kept as they are
        if matches!(name.as_ref(), n if n == OLD_DB_FILE || n == format!("{OLD_DB_FILE}-wal") || n == format!("{OLD_DB_FILE}-shm")) {
            continue;
        }
        let from = entry.path();
        let to = staging.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else if from.is_file() {
            fs::copy(&from, &to).with_context(|| format!("copying {}", from.display()))?;
        }
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dst = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &dst)?;
        } else {
            fs::copy(entry.path(), &dst)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(p: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if p.is_dir() { 0o700 } else { 0o600 };
    fs::set_permissions(p, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_previous_names_of_settings_still_work() {
        // unique names: other tests of the process do not touch them
        let (new, old) = ("OLX_RADARS_QT_TEST_FALLBACK_A", "OLX_RADAR_TEST_FALLBACK_A");
        // SAFETY: these names are used by this test only
        unsafe {
            std::env::remove_var(new);
            std::env::set_var(old, "old");
        }
        assert_eq!(env("TEST_FALLBACK_A").as_deref(), Some("old"));
        unsafe { std::env::set_var(new, "new") };
        assert_eq!(env("TEST_FALLBACK_A").as_deref(), Some("new"), "the new name wins");
        unsafe {
            std::env::remove_var(new);
            std::env::remove_var(old);
        }
        assert_eq!(env("TEST_FALLBACK_A"), None);
    }

    fn legacy_with_data(dir: &Path) {
        let db = Connection::open(dir.join(OLD_DB_FILE)).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute_batch("CREATE TABLE t(v INTEGER); INSERT INTO t VALUES (41), (42);").unwrap();
        // still in the write-ahead log: a plain file copy would miss it
        fs::create_dir_all(dir.join("profiles")).unwrap();
        fs::write(dir.join("profiles/shop.toml"), "name = 'x'").unwrap();
        fs::write(dir.join("olx-radar.db.bak-v11"), b"backup").unwrap();
        std::mem::forget(db);
    }

    #[test]
    fn copies_database_profiles_and_backups_and_keeps_the_old_folder() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("olx-radar");
        let target = root.path().join("olx-radars-qt");
        fs::create_dir_all(&legacy).unwrap();
        legacy_with_data(&legacy);
        assert!(migrate_legacy(&target, &legacy).unwrap());
        let db = Connection::open_with_flags(target.join(DB_FILE), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let sum: i64 = db.query_row("SELECT SUM(v) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(sum, 83);
        assert_eq!(fs::read_to_string(target.join("profiles/shop.toml")).unwrap(), "name = 'x'");
        assert!(target.join("olx-radar.db.bak-v11").is_file());
        assert!(legacy.join(OLD_DB_FILE).is_file(), "the old folder is not touched");
        assert!(!target.with_extension("part").exists());
    }

    #[test]
    fn does_nothing_when_target_exists_or_no_legacy_database() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("olx-radar");
        let target = root.path().join("olx-radars-qt");
        fs::create_dir_all(&legacy).unwrap();
        assert!(!migrate_legacy(&target, &legacy).unwrap(), "no database to move");
        legacy_with_data(&legacy);
        fs::create_dir_all(&target).unwrap();
        assert!(!migrate_legacy(&target, &legacy).unwrap(), "the new folder already exists");
        assert!(!target.join(DB_FILE).exists());
    }

    #[test]
    fn a_failed_copy_leaves_no_database_under_the_new_name() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("olx-radar");
        let target = root.path().join("olx-radars-qt");
        fs::create_dir_all(&legacy).unwrap();
        // not a database: the copy must fail
        fs::write(legacy.join(OLD_DB_FILE), b"not a sqlite file at all, just text").unwrap();
        assert!(migrate_legacy(&target, &legacy).is_err());
        assert!(!target.exists());
        assert!(!target.with_extension("part").exists());
        assert!(legacy.join(OLD_DB_FILE).is_file());
    }
}
