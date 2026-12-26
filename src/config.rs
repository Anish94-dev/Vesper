use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_NAME: &str = "Vesper";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SearchEngine {
    #[default]
    Brave,
    Google,
    DuckDuckGo,
    Bing,
    Startpage,
    Ecosia,
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 6] = [
        Self::Brave,
        Self::Google,
        Self::DuckDuckGo,
        Self::Bing,
        Self::Startpage,
        Self::Ecosia,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Brave => "Brave Search",
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Startpage => "Startpage",
            Self::Ecosia => "Ecosia",
        }
    }

    pub fn search_url(self, query: &str) -> String {
        let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        match self {
            Self::Brave => format!("https://search.brave.com/search?q={q}"),
            Self::Google => format!("https://www.google.com/search?q={q}"),
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={q}"),
            Self::Bing => format!("https://www.bing.com/search?q={q}"),
            Self::Startpage => format!("https://www.startpage.com/sp/search?query={q}"),
            Self::Ecosia => format!("https://www.ecosia.org/search?q={q}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [Self::Dark, Self::Light, Self::System];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::System => "System",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `vesper://newtab` or a web address.
    pub homepage: String,
    pub search_engine: SearchEngine,
    pub theme: ThemeMode,
    pub adblock_enabled: bool,
    /// Host names where blocking is turned off.
    pub site_exceptions: Vec<String>,
    pub restore_tabs: bool,
    pub show_bookmarks_bar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            homepage: InternalPage::NewTab.url().to_string(),
            search_engine: SearchEngine::Brave,
            theme: ThemeMode::Dark,
            adblock_enabled: true,
            site_exceptions: Vec::new(),
            restore_tabs: true,
            show_bookmarks_bar: true,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings: Settings = serde_json::from_str(&text).unwrap_or_default();
        if settings.homepage.trim().is_empty() {
            settings.homepage = InternalPage::NewTab.url().to_string();
        }
        settings.site_exceptions = settings
            .site_exceptions
            .into_iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        settings
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        atomic_write(path, json.as_bytes())
    }

    pub fn homepage_url(&self) -> String {
        let home = self.homepage.trim();
        if let Some(page) = InternalPage::from_input(home) {
            page.url().to_string()
        } else {
            interpret_input(home, self.search_engine)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub active: usize,
}

impl Session {
    pub fn load(path: &Path) -> Option<Self> {
        let text = fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        atomic_write(path, json.as_bytes())
    }

}

fn atomic_write(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, data).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalPage {
    NewTab,
    History,
    Bookmarks,
    Downloads,
    Settings,
}

impl InternalPage {
    pub const ALL: [InternalPage; 5] = [
        Self::NewTab,
        Self::History,
        Self::Bookmarks,
        Self::Downloads,
        Self::Settings,
    ];

    pub fn url(self) -> &'static str {
        match self {
            Self::NewTab => "vesper://newtab",
            Self::History => "vesper://history",
            Self::Bookmarks => "vesper://bookmarks",
            Self::Downloads => "vesper://downloads",
            Self::Settings => "vesper://settings",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::NewTab => "New Tab",
            Self::History => "History",
            Self::Bookmarks => "Bookmarks",
            Self::Downloads => "Downloads",
            Self::Settings => "Settings",
        }
    }

    /// Pages shown in the main menu and on the new tab page.
    pub fn from_url(url: &str) -> Option<Self> {
        let u = url.trim().to_ascii_lowercase();
        let u = u.trim_end_matches('/');
        match u {
            "vesper://newtab" | "vesper://new-tab" | "vesper://home" | "about:newtab"
            | "about:home" | "vesper://" => Some(Self::NewTab),
            "vesper://history" | "about:history" => Some(Self::History),
            "vesper://bookmarks" | "about:bookmarks" => Some(Self::Bookmarks),
            "vesper://downloads" | "about:downloads" => Some(Self::Downloads),
            "vesper://settings" | "about:settings" => Some(Self::Settings),
            _ => None,
        }
    }

    /// Also accepts short names such as `settings` or `history`.
    pub fn from_input(input: &str) -> Option<Self> {
        if let Some(page) = Self::from_url(input) {
            return Some(page);
        }
        match input.trim().to_ascii_lowercase().as_str() {
            "newtab" | "new tab" => Some(Self::NewTab),
            "history" => Some(Self::History),
            "bookmarks" => Some(Self::Bookmarks),
            "downloads" => Some(Self::Downloads),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::NewTab => "Start something new",
            Self::History => "Pages you visited recently",
            Self::Bookmarks => "Pages you saved for later",
            Self::Downloads => "Files saved to this computer",
            Self::Settings => "Make Vesper work your way",
        }
    }
}

/// The data folders used by one browser process.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data_root: PathBuf,
    pub db_path: PathBuf,
    pub settings_path: PathBuf,
    pub session_path: PathBuf,
    pub filters_dir: PathBuf,
    pub webview_dir: PathBuf,
    pub downloads_dir: PathBuf,
    /// Present only in a private window process. Removed on exit.
    pub private_dir: Option<PathBuf>,
}

impl Paths {
    pub fn new(private_dir: Option<PathBuf>) -> Self {
        let data_root = app_data_root();
        let private_dir = private_dir.map(|p| {
            if p.is_absolute() {
                p
            } else {
                data_root.join("private").join(p)
            }
        });
        let webview_dir = private_dir
            .clone()
            .unwrap_or_else(|| data_root.join("webview"));
        Self {
            db_path: data_root.join("vesper.sqlite3"),
            settings_path: data_root.join("settings.json"),
            session_path: data_root.join("session.json"),
            filters_dir: data_root.join("filters"),
            webview_dir,
            downloads_dir: downloads_dir(),
            private_dir,
            data_root,
        }
    }

    pub fn is_private(&self) -> bool {
        self.private_dir.is_some()
    }

    pub fn private_root(&self) -> PathBuf {
        self.data_root.join("private")
    }

    pub fn ensure(&self) -> Result<(), String> {
        fs::create_dir_all(&self.data_root).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.webview_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.filters_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.downloads_dir).map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub fn app_data_root() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join(APP_NAME);
    }
    if let Some(app) = std::env::var_os("APPDATA") {
        return PathBuf::from(app).join(APP_NAME);
    }
    std::env::temp_dir().join(APP_NAME)
}

pub fn downloads_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile).join("Downloads");
    }
    app_data_root().join("Downloads")
}

/// Remove private profile folders that are old and were left behind by a crash.
pub fn cleanup_stale_private(private_root: &Path) {
    let Ok(entries) = fs::read_dir(private_root) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d.as_secs() > 24 * 60 * 60)
            .unwrap_or(false);
        if old {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Create a new folder for a private window profile.
pub fn new_private_dir(private_root: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(private_root).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = private_root.join(format!("private-{}-{}", std::process::id(), stamp));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Turn typed text into an internal address, a web address, or a search address.
pub fn interpret_input(input: &str, engine: SearchEngine) -> String {
    let text = input.trim();
    if text.is_empty() {
        return InternalPage::NewTab.url().to_string();
    }
    if let Some(page) = InternalPage::from_input(text) {
        return page.url().to_string();
    }

    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if let Ok(url) = url::Url::parse(text) {
            if url.host_str().is_some() {
                return url.to_string();
            }
        }
        return engine.search_url(text);
    }

    // Never run script or local-file schemes from the address bar.
    if lower.contains("://") || lower.starts_with("javascript:") || lower.starts_with("data:") {
        return engine.search_url(text);
    }

    if !text.chars().any(char::is_whitespace) {
        let scheme = if is_local_host(&lower) {
            Some("http")
        } else if looks_like_host(&lower) {
            Some("https")
        } else {
            None
        };
        if let Some(scheme) = scheme {
            let candidate = format!("{scheme}://{text}");
            if let Ok(url) = url::Url::parse(&candidate) {
                if url.host_str().is_some() {
                    return url.to_string();
                }
            }
        }
    }

    engine.search_url(text)
}

fn is_local_host(token: &str) -> bool {
    let host = token.split('/').next().unwrap_or(token);
    let host_only = host.split(':').next().unwrap_or(host);
    host_only == "localhost" || is_ipv4(host_only) || host_only.starts_with("127.")
}

fn looks_like_host(token: &str) -> bool {
    let host_port = token.split('/').next().unwrap_or(token);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (host_port, None),
    };
    if let Some(p) = port {
        if p.is_empty() || p.len() > 5 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    if host.is_empty() || !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || !c.is_ascii())
    {
        return false;
    }
    if let Some(tld) = host.rsplit('.').next() {
        if tld.len() < 2 || tld.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    true
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u16>().map(|n| n <= 255).unwrap_or(false))
}

/// WebView2 may load these schemes. Everything else is denied.
pub fn is_web_url_allowed(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "about:blank" {
        return true;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return url::Url::parse(raw)
            .map(|u| u.host_str().is_some())
            .unwrap_or(false);
    }
    false
}

pub fn host_of(raw: &str) -> String {
    url::Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default()
}

/// Host name without a leading `www.`, used for labels.
pub fn pretty_host(raw: &str) -> String {
    let host = host_of(raw);
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

pub fn site_key(raw: &str) -> String {
    host_of(raw).to_ascii_lowercase()
}

pub fn default_title(url: &str) -> String {
    if let Some(page) = InternalPage::from_url(url) {
        return page.title().to_string();
    }
    let host = pretty_host(url);
    if host.is_empty() {
        "New Tab".to_string()
    } else {
        host
    }
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn friendly_time(unix: i64) -> String {
    use std::time::Duration;
    let now = now_unix();
    let diff = (now - unix).max(0) as u64;
    if diff < 60 {
        "Just now".to_string()
    } else if diff < 3600 {
        format!("{} min ago", diff / 60)
    } else if diff < 24 * 3600 {
        let hours = diff / 3600;
        if hours == 1 { "1 hour ago".to_string() } else { format!("{hours} hours ago") }
    } else if diff < 48 * 3600 {
        "Yesterday".to_string()
    } else {
        let days = diff / (24 * 3600);
        if days < 30 {
            format!("{days} days ago")
        } else {
            let _ = Duration::from_secs(diff);
            let date = civil_from_unix(unix);
            format!("{} {}, {}", month_name(date.1), date.2, date.0)
        }
    }
}

fn month_name(month: u32) -> &'static str {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    NAMES[(month.saturating_sub(1) as usize).min(11)]
}

/// Convert a Unix timestamp to a UTC date (year, month, day).
fn civil_from_unix(unix: i64) -> (i64, u32, u32) {
    let days = unix.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_bar_inputs() {
        let e = SearchEngine::DuckDuckGo;
        assert_eq!(interpret_input("example.com", e), "https://example.com/");
        assert_eq!(interpret_input("localhost:3000", e), "http://localhost:3000/");
        assert_eq!(interpret_input("127.0.0.1:8080/a", e), "http://127.0.0.1:8080/a");
        assert_eq!(interpret_input("settings", e), "vesper://settings");
        assert!(interpret_input("rust browser", e).starts_with("https://duckduckgo.com/?q=rust+browser"));
        assert!(interpret_input("javascript:alert(1)", e).starts_with("https://duckduckgo.com/"));
        assert!(interpret_input("file:///C:/Windows/win.ini", e).starts_with("https://duckduckgo.com/"));
        assert!(!is_web_url_allowed("file:///C:/secret.txt"));
        assert!(is_web_url_allowed("https://example.com"));
    }

    #[test]
    fn settings_round_trip() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("vesper-settings-test-{}.json", std::process::id()));
        let _ = fs::remove_file(&path);

        let mut saved = Settings::default();
        saved.homepage = "https://example.com/start".to_string();
        saved.search_engine = SearchEngine::Google;
        saved.theme = ThemeMode::Light;
        saved.restore_tabs = false;
        saved.show_bookmarks_bar = false;
        saved.adblock_enabled = false;
        saved.site_exceptions = vec!["example.org".to_string()];
        saved.save(&path).unwrap();

        let loaded = Settings::load(&path);
        assert_eq!(loaded.homepage, "https://example.com/start");
        assert_eq!(loaded.homepage_url(), "https://example.com/start");
        assert_eq!(loaded.search_engine, SearchEngine::Google);
        assert_eq!(loaded.theme, ThemeMode::Light);
        assert!(!loaded.restore_tabs);
        assert!(!loaded.show_bookmarks_bar);
        assert!(!loaded.adblock_enabled);
        assert_eq!(loaded.site_exceptions, vec!["example.org".to_string()]);
        let _ = fs::remove_file(&path);

        // Settings files written by an older version keep their values and
        // fill in any newly added fields with defaults.
        let partial = dir.join(format!("vesper-settings-partial-{}.json", std::process::id()));
        fs::write(&partial, r#"{"search_engine":"DuckDuckGo","theme":"Light","homepage":"example.com"}"#).unwrap();
        let loaded = Settings::load(&partial);
        assert_eq!(loaded.search_engine, SearchEngine::DuckDuckGo);
        assert_eq!(loaded.theme, ThemeMode::Light);
        assert_eq!(loaded.homepage_url(), "https://example.com/");
        assert!(loaded.restore_tabs);
        assert!(loaded.adblock_enabled);
        let _ = fs::remove_file(&partial);
    }

    #[test]
    fn hosts_and_dates() {
        assert_eq!(pretty_host("https://www.example.com/a"), "example.com");
        assert_eq!(site_key("https://WWW.Example.com/"), "www.example.com");
        assert_eq!(civil_from_unix(0), (1970, 1, 1));
    }
}
