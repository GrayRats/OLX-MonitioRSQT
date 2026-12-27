//! Process-level tests of the real binary in `--headless` mode: no display, private files,
//! clean shutdown, and migration of a database written by v0.1.
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

fn spawn(home: &Path, log: &Path) -> Child {
    let out = std::fs::File::create(log).unwrap();
    Command::new(env!("CARGO_BIN_EXE_olx-radars-qt"))
        .arg("--headless")
        .env("OLX_RADARS_QT_HOME", home)
        .env("OLX_RADARS_QT_OFFLINE", "1") // never touch OLX or Telegram from tests
        .env("RUST_LOG", "olx_radars_qt=info")
        // prove that no graphical session is needed
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("XDG_SESSION_TYPE")
        .env_remove("QT_QPA_PLATFORM")
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .expect("start olx-radars-qt --headless")
}

fn wait_until(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < timeout, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Ctrl+C like a user would, then require a clean exit (status 0) shortly after.
fn stop(mut child: Child) {
    let status = Command::new("kill").args(["-INT", &child.id().to_string()]).status().expect("kill");
    assert!(status.success());
    let t = Instant::now();
    loop {
        if let Some(st) = child.try_wait().unwrap() {
            assert!(st.success(), "headless server must exit cleanly on SIGINT, got {st}");
            return;
        }
        if t.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            panic!("server did not stop within 10 s after SIGINT");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn running(log: &Path) -> bool {
    std::fs::read_to_string(log).map(|s| s.contains("running headless")).unwrap_or(false)
}

fn migrations_count() -> i64 {
    std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations")).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "sql")).count() as i64
}

fn mode(p: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[test]
fn headless_runs_without_a_display_keeps_files_private_and_stops_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("fresh-home"); // does not exist yet: the app must create it
    let log = tmp.path().join("run.log");
    let child = spawn(&home, &log);
    wait_until("headless startup", Duration::from_secs(20), || running(&log));
    let db = home.join("olx-radars-qt.db");
    assert!(db.exists());
    assert_eq!(mode(&db), 0o600, "database holds bot tokens");
    assert_eq!(mode(&home), 0o700, "a directory the app creates is private too");
    stop(child);
    let c = rusqlite::Connection::open(&db).unwrap();
    let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(v, migrations_count(), "fresh database is fully migrated");
    let log_text = std::fs::read_to_string(&log).unwrap();
    assert!(!log_text.contains("panicked") && !log_text.to_lowercase().contains("could not connect to display"), "{log_text}");
}

#[test]
fn v01_database_is_migrated_by_the_real_binary_without_data_loss_and_restarts_are_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    let home: PathBuf = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let db = home.join("olx-radars-qt.db");
    {
        // exactly what v0.1 left on disk: schema 001, user_version 0, readable by others
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch(include_str!("../migrations/001_init.sql")).unwrap();
        c.execute_batch(
            "INSERT INTO bots(id,name,token) VALUES(1,'old','1:SECRET');
             INSERT INTO targets(bot_id,chat_id,approved) VALUES(1,42,1);
             INSERT INTO searches(name,domain,query,target_id,seeded_at) VALUES('s','olx.pl','rower',1,'2020-01-01T00:00:00+00:00');
             INSERT INTO listings(search_id,listing_id,title,url,price,first_seen,notified) VALUES(1,77,'Stary rower','u',10,'2020-01-01T00:00:00+00:00',1);",
        )
        .unwrap();
    }
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    for round in 1..=2 {
        let log = tmp.path().join(format!("run{round}.log"));
        let child = spawn(&home, &log);
        wait_until("headless startup", Duration::from_secs(20), || running(&log));
        stop(child);
    }
    let c = rusqlite::Connection::open(&db).unwrap();
    let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(v, migrations_count());
    let (q, t): (String, String) = c.query_row("SELECT s.query, l.title FROM searches s JOIN listings l ON l.search_id=s.id", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((q.as_str(), t.as_str()), ("rower", "Stary rower"), "user data survived");
    let token: String = c.query_row("SELECT token FROM bots WHERE id=1", [], |r| r.get(0)).unwrap();
    assert_eq!(token, "1:SECRET");
    let domain: String = c.query_row("SELECT domain FROM listings WHERE listing_id=77", [], |r| r.get(0)).unwrap();
    assert_eq!(domain, "olx.pl", "new column backfilled for old rows");
    // one backup of the pre-upgrade state, private, and not overwritten by the second start
    let bak = home.join("olx-radars-qt.db.bak-v0");
    assert!(bak.exists(), "backup before upgrade");
    assert_eq!(mode(&bak), 0o600);
    assert!(!home.join("olx-radars-qt.db.bak-v6").exists() && !home.join(format!("olx-radars-qt.db.bak-v{v}")).exists(), "no pointless backup of an up-to-date database");
    assert_eq!(mode(&db), 0o600, "permissions of an existing database are tightened");
}
