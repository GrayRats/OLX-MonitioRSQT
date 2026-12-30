//! The real window, drawn off screen: `Main.qml` is compiled only when the program starts, so a mistake in it
//! (a property name Qt reserves, a missing id) passes every other test and leaves the user without a window.
#![cfg(feature = "gui")]
use std::process::Command;
use std::time::{Duration, Instant};

/// What Qt prints when the interface is broken.
const BROKEN: &[&str] = &["failed to load component", "Cannot override", "is not a type", "ReferenceError", "TypeError", "Cannot assign", "Unable to assign", "panicked"];

#[test]
fn the_window_loads_without_qml_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("window.log");
    let out = std::fs::File::create(&log).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_olx-radars-qt"))
        .env("OLX_RADARS_QT_HOME", tmp.path().join("home"))
        .env("OLX_RADARS_QT_OFFLINE", "1") // never touch OLX or Telegram from tests
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .env("QT_FORCE_STDERR_LOGGING", "1")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .expect("start olx-radars-qt");
    let text = || std::fs::read_to_string(&log).unwrap_or_default();
    let broken = |t: &str| t.lines().filter(|l| BROKEN.iter().any(|b| l.contains(b))).map(str::to_string).collect::<Vec<_>>();
    let t = Instant::now();
    let mut ended = None;
    while t.elapsed() < Duration::from_secs(5) && ended.is_none() && broken(&text()).is_empty() {
        std::thread::sleep(Duration::from_millis(100));
        ended = child.try_wait().unwrap();
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(broken(&text()).is_empty(), "{:#?}", broken(&text()));
    assert!(ended.is_none(), "the window closed by itself: {ended:?}\n{}", text());
}
