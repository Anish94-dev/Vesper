use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

/// Filter list bundled with the browser. Users can add more `.txt` lists
/// to `<data folder>/filters`.
pub const BUILTIN_FILTERS: &str = include_str!("../assets/filters.txt");

/// State shared between the interface and the WebView2 request callbacks.
pub struct BlockerShared {
    /// Built on the first request check, so Shield rules do not cost startup time.
    engine: OnceLock<Engine>,
    rules: Option<String>,
    pub enabled: bool,
    /// Lower-case host names where blocking is off.
    pub disabled_hosts: HashSet<String>,
    /// Current document URL for each tab.
    pub tab_urls: HashMap<u64, String>,
    /// Blocked request count for each tab.
    pub blocked_by_tab: HashMap<u64, u64>,
    pub blocked_total: u64,
}

impl BlockerShared {
    pub fn set_tab_url(&mut self, tab: u64, url: Option<&str>) {
        match url {
            Some(url) => {
                self.tab_urls.insert(tab, url.to_string());
            }
            None => {
                self.tab_urls.remove(&tab);
                self.blocked_by_tab.remove(&tab);
            }
        }
    }

    pub fn is_site_enabled(&self, host: &str) -> bool {
        self.enabled && !self.disabled_hosts.contains(&host.to_ascii_lowercase())
    }

    /// Decide if a request from `tab` should be blocked. Counts blocked items.
    pub fn should_block(&mut self, tab: u64, uri: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let Ok(parsed) = url::Url::parse(uri) else {
            return false;
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return false;
        }
        let page_url = self.tab_urls.get(&tab).map(String::as_str).unwrap_or("");
        let page_host = url::Url::parse(page_url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .unwrap_or_default();
        if !page_host.is_empty() && self.disabled_hosts.contains(&page_host) {
            return false;
        }
        let source = if page_url.starts_with("http://") || page_url.starts_with("https://") {
            page_url
        } else {
            "https://vesper.invalid/"
        };

        let path_lower = parsed.path().to_ascii_lowercase();
        let hint = if path_lower.ends_with(".js") || path_lower.ends_with(".mjs") {
            "script"
        } else if path_lower.ends_with(".css") {
            "stylesheet"
        } else if path_lower.ends_with(".png")
            || path_lower.ends_with(".jpg")
            || path_lower.ends_with(".jpeg")
            || path_lower.ends_with(".gif")
            || path_lower.ends_with(".webp")
            || path_lower.ends_with(".svg")
        {
            "image"
        } else {
            "other"
        };

        if self.engine.get().is_none() {
            let rules = self.rules.take().unwrap_or_default();
            let mut filter_set = FilterSet::new(false);
            filter_set.add_filter_list(rules, ParseOptions::default());
            let _ = self.engine.set(Engine::new_with_filter_set(filter_set));
        }
        let Some(engine) = self.engine.get() else {
            return false;
        };

        // WebView2 does not give the resource type in this event. Try the
        // likely type first, then the common types so type-limited rules work.
        let matches = |kind: &str| -> bool {
            Request::new(uri, source, kind, "GET")
                .map(|request| engine.check_network_request(&request).should_block())
                .unwrap_or(false)
        };
        if matches(hint) {
            return true;
        }
        for kind in ["other", "script", "image", "xmlhttprequest", "subdocument", "stylesheet", "font", "media"] {
            if kind != hint && matches(kind) {
                return true;
            }
        }
        false
    }

    pub fn note_blocked(&mut self, tab: u64) {
        *self.blocked_by_tab.entry(tab).or_insert(0) += 1;
        self.blocked_total = self.blocked_total.saturating_add(1);
    }
}

#[derive(Clone)]
pub struct Blocker {
    shared: Arc<Mutex<BlockerShared>>,
    rule_count: usize,
    pub user_lists: usize,
}

impl Blocker {
    pub fn load(filters_dir: &Path, enabled: bool, exceptions: &[String]) -> Self {
        let mut combined = String::from(BUILTIN_FILTERS);
        combined.push('\n');
        let mut user_lists = 0usize;
        if let Ok(entries) = fs::read_dir(filters_dir) {
            let mut files: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .map(|x| x.eq_ignore_ascii_case("txt"))
                            .unwrap_or(false)
                })
                .collect();
            files.sort();
            for file in files {
                if let Ok(text) = fs::read_to_string(&file) {
                    combined.push_str(&text);
                    combined.push('\n');
                    user_lists += 1;
                }
            }
        }

        let rule_count = combined
            .lines()
            .filter(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with('!') && !t.starts_with('[')
            })
            .count();

        let disabled_hosts = exceptions
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();

        let shared = BlockerShared {
            engine: OnceLock::new(),
            rules: Some(combined),
            enabled,
            disabled_hosts,
            tab_urls: HashMap::new(),
            blocked_by_tab: HashMap::new(),
            blocked_total: 0,
        };

        Self {
            shared: Arc::new(Mutex::new(shared)),
            rule_count,
            user_lists,
        }
    }

    pub fn shared(&self) -> Arc<Mutex<BlockerShared>> {
        self.shared.clone()
    }

    pub fn rule_count(&self) -> usize {
        self.rule_count
    }

    /// Block a request and count it. Used by the WebView2 request callback.
    pub fn block_if_needed(&self, tab: u64, uri: &str) -> bool {
        let mut guard = match self.shared.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.should_block(tab, uri) {
            guard.note_blocked(tab);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_known_ad_hosts_and_keeps_normal_pages() {
        let blocker = Blocker::load(Path::new("__no_such_dir__"), true, &[]);
        {
            let mut g = blocker.shared.lock().unwrap();
            g.set_tab_url(7, Some("https://news.example.com/article"));
        }
        assert!(blocker.block_if_needed(7, "https://securepubads.g.doubleclick.net/tag/js/gpt.js"));
        assert!(blocker.block_if_needed(7, "https://www.google-analytics.com/analytics.js"));
        assert!(!blocker.block_if_needed(7, "https://news.example.com/app.js"));
        let g = blocker.shared.lock().unwrap();
        assert_eq!(g.blocked_by_tab.get(&7).copied(), Some(2));
    }

    #[test]
    fn site_exception_disables_blocking_for_that_site() {
        let blocker = Blocker::load(
            Path::new("__no_such_dir__"),
            true,
            &["news.example.com".to_string()],
        );
        {
            let mut g = blocker.shared.lock().unwrap();
            g.set_tab_url(1, Some("https://news.example.com/"));
            g.set_tab_url(2, Some("https://other.example.com/"));
        }
        assert!(!blocker.block_if_needed(1, "https://www.google-analytics.com/analytics.js"));
        assert!(blocker.block_if_needed(2, "https://www.google-analytics.com/analytics.js"));
    }
}
