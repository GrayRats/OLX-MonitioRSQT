//! Interface icons. The single source of truth is `assets/icons/*.svg` (24×24 grid, one `<path>`);
//! the files are embedded at build time and QML draws their path data as vectors (`SvgIcon`), in the
//! colour of the current theme and sharp at any size.
use serde::Serialize;

macro_rules! icons {
    ($($n:literal),* $(,)?) => {
        const ICONS: &[(&str, &str)] = &[$(($n, include_str!(concat!("../assets/icons/", $n, ".svg")))),*];
    };
}

icons![
    "plus", "x", "check", "refresh", "play", "pause", "edit", "trash", "search", "list", "sparkle", "send", "sliders", "external", "download", "columns", "star", "star-fill", "copy",
    "image", "filter", "save", "chevron-down", "chevron-up", "chevron-left", "chevron-right", "chevrons-left", "chevrons-right", "arrow-down", "clock", "undo", "chat", "zoom-in", "alert", "info", "pin", "chart",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Icon {
    /// SVG path data (`d` attribute).
    pub d: String,
    /// Solid shape (`fill="currentColor"`) instead of an outline.
    pub fill: bool,
}

/// Parse one icon file. Strict on purpose: icons are data, never code.
pub fn parse(svg: &str) -> Result<Icon, String> {
    for bad in ["<script", "href", "style=", "onload", "onclick", "javascript", "<image", "<use", "<foreignObject", "xlink", "url(", "<!ENTITY", "<?"] {
        if svg.contains(bad) {
            return Err(format!("forbidden content «{bad}»"));
        }
    }
    if !svg.contains("viewBox=\"0 0 24 24\"") {
        return Err("viewBox must be \"0 0 24 24\"".into());
    }
    if svg.matches("<path").count() != 1 {
        return Err("exactly one <path> is required".into());
    }
    let start = svg.find("<path").unwrap_or(0);
    let tag = &svg[start..start + svg[start..].find('>').ok_or("unterminated <path>")?];
    let d = attr(tag, "d").ok_or("path has no d attribute")?;
    check_path(&d)?;
    Ok(Icon { d, fill: attr(tag, "fill").is_some_and(|f| f == "currentColor") })
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let j = tag[i..].find('"')?;
    Some(tag[i..i + j].to_string())
}

/// Tokenise path data into (command, numbers).
fn tokens(d: &str) -> Result<Vec<(char, Vec<f64>)>, String> {
    let mut out: Vec<(char, Vec<f64>)> = vec![];
    let b: Vec<char> = d.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() {
            if !"MmLlHhVvCcSsQqTtAaZz".contains(c) {
                return Err(format!("unknown path command «{c}»"));
            }
            out.push((c, vec![]));
            i += 1;
        } else if c == ' ' || c == ',' {
            i += 1;
        } else if c.is_ascii_digit() || c == '-' || c == '.' || c == '+' {
            let s = i;
            i += 1;
            let mut seen_dot = c == '.';
            while i < b.len() && (b[i].is_ascii_digit() || (b[i] == '.' && !seen_dot)) {
                seen_dot |= b[i] == '.';
                i += 1;
            }
            let n: f64 = b[s..i].iter().collect::<String>().parse().map_err(|_| format!("bad number at {s}"))?;
            out.last_mut().ok_or("path data must start with a command")?.1.push(n);
        } else {
            return Err(format!("unexpected character «{c}»"));
        }
    }
    Ok(out)
}

/// Every command has the right number of arguments, and all end points stay inside the 24×24 grid.
fn check_path(d: &str) -> Result<(), String> {
    let (mut x, mut y, mut sx, mut sy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let first = tokens(d)?;
    if first.first().map(|t| t.0) != Some('M') && first.first().map(|t| t.0) != Some('m') {
        return Err("path must start with M".into());
    }
    for (cmd, args) in first {
        let need = match cmd.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'A' => 7,
            _ => 0,
        };
        if need == 0 {
            if !args.is_empty() {
                return Err("Z takes no arguments".into());
            }
            (x, y) = (sx, sy);
            continue;
        }
        if args.is_empty() || args.len() % need != 0 {
            return Err(format!("command {cmd} needs a multiple of {need} numbers, got {}", args.len()));
        }
        let rel = cmd.is_ascii_lowercase();
        for (k, a) in args.chunks(need).enumerate() {
            let (nx, ny) = match cmd.to_ascii_uppercase() {
                'H' => (if rel { x + a[0] } else { a[0] }, y),
                'V' => (x, if rel { y + a[0] } else { a[0] }),
                _ => {
                    let (ex, ey) = (a[need - 2], a[need - 1]);
                    if rel { (x + ex, y + ey) } else { (ex, ey) }
                }
            };
            if cmd.eq_ignore_ascii_case(&'A') && (a[3] != 0.0 && a[3] != 1.0 || a[4] != 0.0 && a[4] != 1.0) {
                return Err("arc flags must be 0 or 1".into());
            }
            if !(-0.5..=24.5).contains(&nx) || !(-0.5..=24.5).contains(&ny) {
                return Err(format!("point ({nx:.1}, {ny:.1}) is outside the 24×24 grid"));
            }
            (x, y) = (nx, ny);
            if cmd.eq_ignore_ascii_case(&'M') && k == 0 {
                (sx, sy) = (x, y);
            }
        }
    }
    Ok(())
}

pub fn names() -> Vec<&'static str> {
    ICONS.iter().map(|i| i.0).collect()
}

pub fn get(name: &str) -> Option<Icon> {
    ICONS.iter().find(|i| i.0 == name).and_then(|i| parse(i.1).ok())
}

/// JSON for QML (`{"d": "...", "fill": bool}`), empty string for an unknown name.
pub fn json(name: &str) -> String {
    get(name).and_then(|i| serde_json::to_string(&i).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_icon_is_valid_unique_and_kebab_case() {
        let mut seen = std::collections::HashSet::new();
        for (name, svg) in ICONS {
            assert!(seen.insert(*name), "duplicate icon {name}");
            assert!(name.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{name}");
            let icon = parse(svg).unwrap_or_else(|e| panic!("{name}.svg: {e}"));
            assert_eq!(icon.fill, svg.contains("fill=\"currentColor\" d="), "{name}");
        }
        assert!(ICONS.len() >= 30);
        assert!(get("star-fill").unwrap().fill && !get("star").unwrap().fill && get("play").unwrap().fill);
    }

    #[test]
    fn every_svg_file_on_disk_is_registered() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
        let mut on_disk: Vec<String> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).filter_map(|e| e.path().file_stem().map(|s| (e.path(), s.to_string_lossy().to_string()))).filter(|(p, _)| p.extension().is_some_and(|x| x == "svg")).map(|(_, n)| n).collect();
        on_disk.sort();
        let mut reg: Vec<String> = names().iter().map(|s| s.to_string()).collect();
        reg.sort();
        assert_eq!(on_disk, reg, "a file without an entry in the ICONS table (or the other way round)");
    }

    #[test]
    fn malformed_or_hostile_svgs_are_rejected() {
        let ok = |d: &str| format!("<svg viewBox=\"0 0 24 24\"><path d=\"{d}\"/></svg>");
        assert!(parse(&ok("M4 4h16v16H4z")).is_ok());
        for bad in [
            "<svg viewBox=\"0 0 24 24\"><script>alert(1)</script><path d=\"M1 1h2\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><image href=\"http://x/y.png\"/><path d=\"M1 1h2\"/></svg>",
            "<svg viewBox=\"0 0 24 24\" onload=\"x()\"><path d=\"M1 1h2\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"M1 1h2\"/><path d=\"M3 3h2\"/></svg>",
            "<svg viewBox=\"0 0 32 32\"><path d=\"M1 1h2\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"L1 1\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"M1 1x\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"M1 1h\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"M1 1l5\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"M1 1a2 2 0 2 1 4 4\"/></svg>",
            "<svg viewBox=\"0 0 24 24\"><path d=\"M1 1h99\"/></svg>",
        ] {
            assert!(parse(bad).is_err(), "must reject: {bad}");
        }
        assert_eq!(json("no-such-icon"), "");
        assert!(json("plus").contains("\"d\":\"M12 5v14M5 12h14\"") && json("plus").contains("\"fill\":false"));
    }

    #[test]
    fn qml_only_uses_icons_that_exist() {
        let qml = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/Main.qml")).unwrap();
        let known = names();
        let mut used = 0;
        for line in qml.lines() {
            let Some(i) = line.find("glyph:") else { continue };
            let expr = &line[i + 6..];
            let expr = expr.split(';').next().unwrap_or(expr);
            let mut rest = expr;
            while let Some(a) = rest.find('"') {
                let Some(b) = rest[a + 1..].find('"') else { break };
                let lit = &rest[a + 1..a + 1 + b];
                if !lit.is_empty() && lit.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
                    assert!(known.contains(&lit), "Main.qml uses an unknown icon «{lit}»: {line}");
                    used += 1;
                }
                rest = &rest[a + b + 2..];
            }
        }
        // (this guard becomes meaningful once buttons carry icons)
        eprintln!("icon references checked in QML: {used}");
    }
}
