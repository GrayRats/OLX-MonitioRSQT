//! A small `robots.txt` reader. The Kaspi Объявления adapter asks it before every request and refuses what the
//! site forbids for automated clients (`/api/*`, `/gateway/*`, URLs with a query string…).
//! Rules: the group for `User-agent: *` (or for a more specific agent name that matches ours); patterns may use
//! `*` and a trailing `$`; the longest matching pattern wins, `Allow` wins a tie; no rule means allowed.

#[derive(Debug, Clone, Default)]
pub struct Robots {
    rules: Vec<(bool, String)>, // (allow, pattern)
}

/// (allow, pattern)
type Rule = (bool, String);

impl Robots {
    /// Parse the file for the given agent name (case-insensitive substring match); falls back to the `*` group.
    pub fn parse(text: &str, agent: &str) -> Self {
        let agent = agent.to_ascii_lowercase();
        let (mut specific, mut star): (Vec<Rule>, Vec<Rule>) = (vec![], vec![]);
        let mut group_agents: Vec<String> = vec![];
        let mut in_rules = false;
        // a group that names our agent wins even when it has no rules (an empty `Disallow:` allows everything)
        let mut named = false;
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "user-agent" => {
                    if in_rules {
                        group_agents.clear();
                        in_rules = false;
                    }
                    group_agents.push(v.to_ascii_lowercase());
                    if !v.is_empty() && v != "*" && agent.contains(&v.to_ascii_lowercase()) {
                        named = true;
                    }
                }
                "allow" | "disallow" => {
                    in_rules = true;
                    if v.is_empty() {
                        continue; // an empty Disallow allows everything
                    }
                    let rule = (k == "allow", v.to_string());
                    if group_agents.iter().any(|a| a == "*") {
                        star.push(rule.clone());
                    }
                    if group_agents.iter().any(|a| a != "*" && !a.is_empty() && agent.contains(a.as_str())) {
                        specific.push(rule);
                    }
                }
                _ => {}
            }
        }
        Self { rules: if named { specific } else { star } }
    }

    /// May a client fetch this path (with its query string)?
    pub fn allowed(&self, path_and_query: &str) -> bool {
        let mut best: Option<(usize, bool)> = None;
        for (allow, pat) in &self.rules {
            if matches(pat, path_and_query) {
                let len = pat.len();
                best = match best {
                    Some((l, a)) if l > len || (l == len && a) => Some((l, a)),
                    _ => Some((len, *allow)),
                };
            }
        }
        best.is_none_or(|b| b.1)
    }
}

/// Does `pattern` (prefix match; `*` = any run, trailing `$` = end) match `s`?
fn matches(pattern: &str, s: &str) -> bool {
    let (pat, anchored) = match pattern.strip_suffix('$') {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    let parts: Vec<&str> = pat.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !s.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else {
            match s[pos..].find(part) {
                Some(f) => pos += f + part.len(),
                None => return false,
            }
        }
    }
    if anchored {
        let last = parts.last().copied().unwrap_or("");
        return if last.is_empty() && parts.len() > 1 { true } else { pos == s.len() || (parts.len() > 1 && s.ends_with(last)) };
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real file of obyavleniya.kaspi.kz (Dec 2026), the groups for `*`.
    const KASPI: &str = "Sitemap: https://obyavleniya.kaspi.kz/sitemap.xml\n\nUser-agent: *\nAllow: /*.js\nAllow: /*.css\nDisallow: /app/*\nDisallow: /api/*\nDisallow: /gateway/*\nDisallow: /msg/*\nDisallow: /oauth/*\nDisallow: /*?query\nDisallow: /*sortBy\nDisallow: /*view=\nDisallow: /*&\nDisallow: /?=\nDisallow: /?page=*\n\nUser-agent: Yandex\nDisallow: /manage-notifications/*\n";

    #[test]
    fn the_real_kaspi_rules_allow_category_pages_and_forbid_api_and_queries() {
        let r = Robots::parse(KASPI, "olx-radars-qt");
        for ok in ["/", "/elektronika/computery/noutbuki/", "/a/123785051", "/_nuxt/abc.js", "/static/site.css"] {
            assert!(r.allowed(ok), "{ok}");
        }
        for no in ["/api/v1/messages/getAllThreads.json", "/gateway/x", "/app/a", "/elektronika/?query=x", "/elektronika/?a=1&b=2", "/x?sortBy[date]=desc", "/?page=2", "/msg/1"] {
            assert!(!r.allowed(no), "{no}");
        }
    }

    #[test]
    fn a_group_naming_our_agent_wins_even_without_rules() {
        let f = |t: &str| Robots::parse(t, "mybot").allowed("/x");
        assert!(f("User-agent: mybot\nDisallow:\n\nUser-agent: *\nDisallow: /x\n"), "empty Disallow allows everything");
        // consecutive User-agent lines (blank lines between them included) share one group, as in RFC 9309
        assert!(!f("User-agent: mybot\n\nUser-agent: *\nDisallow: /x\n"));
        assert!(!f("User-agent: other\nDisallow:\n\nUser-agent: *\nDisallow: /x\n"), "another agent's group does not apply");
    }

    #[test]
    fn longest_match_wins_allow_wins_ties_and_empty_files_allow_everything() {
        let r = Robots::parse("User-agent: *\nDisallow: /private/\nAllow: /private/public/\nDisallow: /x$\n", "a");
        assert!(!r.allowed("/private/a") && r.allowed("/private/public/a") && !r.allowed("/x") && r.allowed("/x/y"));
        assert!(Robots::parse("", "a").allowed("/anything?x=1"));
        assert!(Robots::parse("User-agent: *\nDisallow:\n", "a").allowed("/anything"));
        // a group that names us beats `*`
        let r = Robots::parse("User-agent: *\nDisallow: /\n\nUser-agent: olx-radars-qt\nAllow: /\n", "olx-radars-qt/0.6");
        assert!(r.allowed("/page"));
        // comments and blank lines are ignored
        assert!(!Robots::parse("# c\nUser-agent: *\nDisallow: /a # note\n", "z").allowed("/a/b"));
    }
}
