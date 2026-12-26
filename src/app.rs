use crate::blocker::{Blocker, BlockerShared};
use crate::config::*;
use crate::events::{Action, BrowserEvent};
use crate::platform;
use crate::storage::{Bookmark, Database, DownloadRecord, HistoryEntry};
use crate::theme::{self, cr, icon_button, paint_icon, paint_logo, paint_text_clipped, ui_font, Icon, Palette};
use egui::scroll_area::ScrollBarVisibility;
use crate::webview_host;
use egui::{
    Align, Align2, Color32, CursorIcon, Frame, Id, Layout, Margin, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, ViewportCommand,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wry::{MemoryUsageLevel, Theme, WebViewBuilderExtWindows, WebViewExtWindows};
use wry::{WebContext, WebView, WebViewBuilder};

pub struct LaunchOptions {
    pub private: bool,
    pub private_dir: Option<PathBuf>,
    pub start_url: Option<String>,
}

/// Stage of the active page load, used to size the loading bar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadStage {
    /// Waiting for the server to respond.
    Requesting,
    /// Response received; the document and its subresources are loading.
    Loading,
    /// DOM is parsed; scripts and remaining resources are finishing.
    Interactive,
    /// Navigation completed: fill to the end, then fade out.
    Done,
}

/// Most tab WebViews kept open at the same time (active tab included).
const MAX_LIVE_WEBVIEWS: usize = 4;

pub(crate) struct Tab {
    pub(crate) id: u64,
    pub(crate) url: String,
    pub(crate) title: String,
    /// URL whose document title is currently shown (None = generic title).
    pub(crate) title_url: Option<String>,
    pub(crate) loading: bool,
    pub(crate) crashed: Option<String>,
    pub(crate) webview: Option<WebView>,
    /// Whether this tab's WebView is currently shown, plus the bounds and
    /// zoom it was last given. Background tabs keep their WebView hidden so
    /// switching back is instant and does not reload the page.
    pub(crate) web_visible: bool,
    pub(crate) web_bounds: Option<Rect>,
    pub(crate) web_zoom: Option<f64>,
    pub(crate) pending_history_id: Option<i64>,
    /// When this tab was last active, used to close the oldest hidden WebViews.
    last_used: u64,
    /// True while this WebView is set to low memory use.
    web_low_mem: bool,
}

impl Tab {
    pub(crate) fn new(id: u64, url: &str) -> Self {
        let internal = InternalPage::from_url(url).is_some();
        Self {
            id,
            url: url.to_string(),
            title: default_title(url),
            title_url: None,
            loading: !internal && is_web_url_allowed(url),
            crashed: None,
            webview: None,
            web_visible: false,
            web_bounds: None,
            web_zoom: None,
            pending_history_id: None,
            last_used: 0,
            web_low_mem: false,
        }
    }

    pub(crate) fn internal(&self) -> Option<InternalPage> {
        InternalPage::from_url(&self.url)
    }

    pub(crate) fn is_external(&self) -> bool {
        self.internal().is_none()
    }

    /// Text shown in the address bar for this tab. The New Tab page leaves it
    /// empty so the bar shows its hint and is ready for typing.
    pub(crate) fn display_url(&self) -> String {
        if self.internal() == Some(InternalPage::NewTab) {
            return String::new();
        }
        compact_url(&self.url)
    }

    /// Hide the page while keeping its WebView alive, and hand native keyboard
    /// focus back to the browser window so typing and shortcuts go to egui
    /// instead of the hidden WebView.
    pub(crate) fn hide_webview(&mut self) {
        if let Some(wv) = &self.webview {
            if self.web_visible {
                let _ = wv.set_visible(false);
            }
            let _ = wv.focus_parent();
        }
        self.web_visible = false;
    }

    /// Close and drop this tab's WebView. Pass `true` when this was the page
    /// that owned keyboard focus so the window gets it back.
    pub(crate) fn release_webview(&mut self, return_focus: bool) {
        if let Some(wv) = self.webview.take() {
            let _ = wv.set_visible(false);
            if return_focus {
                let _ = wv.focus_parent();
            }
            drop(wv);
        }
        self.web_visible = false;
        self.web_bounds = None;
        self.web_zoom = None;
        self.web_low_mem = false;
    }
}

pub(crate) fn compact_url(raw: &str) -> String {
    if let Some(page) = InternalPage::from_url(raw) {
        return page.url().to_string();
    }
    if let Ok(u) = url::Url::parse(raw) {
        let rest = |prefix: &str| raw.strip_prefix(prefix).unwrap_or(raw).to_string();
        let strip_root = |s: String| -> String {
            if let Some(stripped) = s.strip_suffix('/') {
                if !stripped.contains('/') && !stripped.contains('?') && !stripped.contains('#') {
                    return stripped.to_string();
                }
            }
            s
        };
        match u.scheme() {
            "https" => {
                let s = rest("https://");
                let s = s.strip_prefix("www.").unwrap_or(&s).to_string();
                return strip_root(s);
            }
            "http" => {
                let s = rest("http://");
                let s = s.strip_prefix("www.").unwrap_or(&s).to_string();
                return strip_root(format!("http://{s}"));
            }
            _ => {}
        }
    }
    raw.to_string()
}

#[derive(Clone)]
pub(crate) struct Suggestion {
    pub(crate) icon: Icon,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) value: String,
    pub(crate) is_search: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Menu {
    Main,
    Site,
    Tab { index: usize, pos: Pos2 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfirmKind {
    ClearHistory,
    ClearDownloads,
}

#[derive(Clone, Debug)]
enum AppCommand {
    ClearWebData,
}

struct TabHit {
    clicked: bool,
    closed: bool,
    context: bool,
    middle: bool,
}

pub(crate) struct BrowserApp {
    pub(crate) paths: Paths,
    pub(crate) db: Database,
    pub(crate) settings: Settings,
    pub(crate) blocker: Blocker,
    pub(crate) blocker_shared: Arc<Mutex<BlockerShared>>,
    events: Arc<Mutex<Vec<BrowserEvent>>>,
    web_context: WebContext,
    pub(crate) private: bool,
    pub(crate) dark: bool,
    pub(crate) pal: Palette,

    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    next_tab_id: u64,
    tab_use_seq: u64,
    closed_tabs: Vec<(String, String)>,

    address_buf: String,
    address_tab: u64,
    address_id: Id,
    address_focused: bool,
    address_focus_requested: bool,
    focus_address_pending: bool,
    address_dirty: bool,
    select_address_all: bool,
    suggestions: Vec<Suggestion>,
    pub(crate) suggestions_key: String,
    pub(crate) suggestions_version: u64,
    selected_suggestion: usize,
    focus_page_next: bool,
    last_dark: Option<bool>,
    content_rect: Rect,
    chrome_bottom: f32,
    scroll_active_into_view: bool,
    load_bar_tab: Option<u64>,
    load_bar_progress: f32,
    load_bar_alpha: f32,
    load_bar_stage: LoadStage,

    pub(crate) menu: Option<Menu>,
    rect_main_btn: Rect,
    rect_shield_btn: Rect,
    popup_rect: Rect,

    pub(crate) history_search: String,
    pub(crate) bookmark_search: String,
    pub(crate) history_items: Vec<HistoryEntry>,
    pub(crate) bookmark_items: Vec<Bookmark>,
    pub(crate) download_items: Vec<DownloadRecord>,
    pub(crate) history_dirty: bool,
    pub(crate) bookmarks_dirty: bool,
    pub(crate) downloads_dirty: bool,

    pub(crate) newtab_query: String,
    pub(crate) home_custom: bool,
    pub(crate) editing_bookmark: Option<(i64, String)>,
    pub(crate) confirm: Option<ConfirmKind>,
    pub(crate) clear_dialog: bool,
    clear_history: bool,
    clear_cookies: bool,
    clear_downloads: bool,

    pub(crate) toast: Option<(String, f64)>,
    pub(crate) webview_version: String,
    pub(crate) rule_count: usize,
    pub(crate) user_lists: usize,

    settings_dirty: bool,
    last_settings_save: Option<Instant>,
    session_dirty: bool,
    last_session_save: Option<Instant>,
    zoom: f64,
    fullscreen: bool,
    commands: Vec<AppCommand>,
}

impl BrowserApp {
    pub fn new(cc: &eframe::CreationContext<'_>, options: LaunchOptions) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        let paths = Paths::new(options.private_dir.clone());
        let _ = paths.ensure();
        let private = paths.is_private();
        let settings = Settings::load(&paths.settings_path);
        let db = Database::open(&paths.db_path, private).unwrap_or_else(|_| {
            Database::open(Path::new(":memory:"), private).expect("in-memory database must open")
        });
        let home_custom = !settings.homepage.trim().is_empty() && InternalPage::from_input(&settings.homepage).is_none();
        let blocker = Blocker::load(&paths.filters_dir, settings.adblock_enabled, &settings.site_exceptions);
        let blocker_shared = blocker.shared();
        let rule_count = blocker.rule_count();
        let user_lists = blocker.user_lists;
        let webview_version = wry::webview_version()
            .unwrap_or_else(|_| "WebView2 Runtime not found".to_string());
        let web_context = WebContext::new(Some(paths.webview_dir.clone()));
        let events: Arc<Mutex<Vec<BrowserEvent>>> = Arc::new(Mutex::new(Vec::new()));

        let mut app = Self {
            paths,
            db,
            settings,
            blocker,
            blocker_shared,
            events,
            web_context,
            private,
            dark: true,
            pal: Palette::dark(),
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            tab_use_seq: 0,
            closed_tabs: Vec::new(),
            address_buf: String::new(),
            address_tab: 0,
            address_id: Id::new("vesper-address-input"),
            address_focused: false,
            address_focus_requested: false,
            focus_address_pending: false,
            address_dirty: false,
            select_address_all: false,
            suggestions: Vec::new(),
            suggestions_key: String::new(),
            suggestions_version: 0,
            selected_suggestion: 0,
            focus_page_next: false,
            last_dark: None,
            content_rect: Rect::NOTHING,
            chrome_bottom: 94.0,
            scroll_active_into_view: false,
            load_bar_tab: None,
            load_bar_progress: 0.0,
            load_bar_alpha: 0.0,
            load_bar_stage: LoadStage::Requesting,
            menu: None,
            rect_main_btn: Rect::NOTHING,
            rect_shield_btn: Rect::NOTHING,
            popup_rect: Rect::NOTHING,
            history_search: String::new(),
            bookmark_search: String::new(),
            history_items: Vec::new(),
            bookmark_items: Vec::new(),
            download_items: Vec::new(),
            history_dirty: false,
            bookmarks_dirty: true,
            downloads_dirty: false,
            newtab_query: String::new(),
            home_custom,
            editing_bookmark: None,
            confirm: None,
            clear_dialog: false,
            clear_history: true,
            clear_cookies: true,
            clear_downloads: false,
            toast: None,
            webview_version,
            rule_count,
            user_lists,
            settings_dirty: false,
            last_settings_save: None,
            session_dirty: false,
            last_session_save: None,
            zoom: 1.0,
            fullscreen: false,
            commands: Vec::new(),
        };
        app.initialize_tabs(&options);
        // Starting on a New Tab page puts the cursor in the address bar so you
        // can type a search or address right away.
        if app.tabs.get(app.active).and_then(|t| t.internal()) == Some(InternalPage::NewTab) {
            app.focus_address(&cc.egui_ctx);
        }
        app
    }

    fn initialize_tabs(&mut self, options: &LaunchOptions) {
        let mut initial: Vec<(String, String, bool)> = Vec::new();
        let mut active = 0usize;

        if !self.private && self.settings.restore_tabs {
            if let Some(session) = Session::load(&self.paths.session_path) {
                for saved in session.tabs {
                    let url = if let Some(page) = InternalPage::from_input(&saved.url) {
                        page.url().to_string()
                    } else if is_web_url_allowed(&saved.url) {
                        saved.url.clone()
                    } else {
                        continue;
                    };
                    let title = if saved.title.trim().is_empty() {
                        default_title(&url)
                    } else {
                        saved.title.clone()
                    };
                    initial.push((url, title, true));
                }
                active = session.active.min(initial.len().saturating_sub(1));
            }
        }

        if self.private {
            initial.clear();
            let target = options
                .start_url
                .as_deref()
                .map(|raw| interpret_input(raw, self.settings.search_engine))
                .unwrap_or_else(|| InternalPage::NewTab.url().to_string());
            initial.push((target.clone(), default_title(&target), false));
            active = 0;
        } else if initial.is_empty() {
            let target = options
                .start_url
                .as_deref()
                .map(|raw| interpret_input(raw, self.settings.search_engine))
                .unwrap_or_else(|| self.settings.homepage_url());
            initial.push((target.clone(), default_title(&target), false));
            active = 0;
        } else if let Some(raw) = options.start_url.as_deref() {
            let target = interpret_input(raw, self.settings.search_engine);
            initial.push((target.clone(), default_title(&target), false));
            active = initial.len().saturating_sub(1);
        }

        for (url, title, from_page) in initial {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            let mut tab = Tab::new(id, &url);
            tab.title = title;
            if from_page {
                tab.title_url = Some(url);
            }
            self.tabs.push(tab);
        }
        if self.tabs.is_empty() {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(Tab::new(id, InternalPage::NewTab.url()));
        }
        self.active = active.min(self.tabs.len() - 1);
        self.note_active_tab_used();
        match self.tabs.get(self.active).and_then(|t| t.internal()) {
            Some(InternalPage::History) => self.history_dirty = true,
            Some(InternalPage::Downloads) => self.downloads_dirty = true,
            _ => {}
        }
        self.sync_blocker_tab_url();
        self.zoom = 1.0;
        self.focus_page_next = true;
    }

    fn resolve_palette(&self, ctx: &egui::Context) -> Palette {
        let dark = match self.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => ctx
                .system_theme()
                .map(|t| t == egui::Theme::Dark)
                .unwrap_or(true),
        };
        if dark { Palette::dark() } else { Palette::light() }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        self.pal = self.resolve_palette(ctx);
        self.dark = self.pal.is_dark;
        if self.last_dark == Some(self.dark) {
            return;
        }
        self.last_dark = Some(self.dark);
        let pal = self.pal;
        let mut v = if pal.is_dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.override_text_color = Some(pal.text);
        v.panel_fill = pal.bg;
        v.window_fill = pal.raised;
        v.extreme_bg_color = pal.surface_alt;
        v.faint_bg_color = pal.hover;
        v.hyperlink_color = pal.accent;
        v.error_fg_color = pal.danger;
        v.warn_fg_color = pal.accent;
        v.selection.bg_fill = if pal.is_dark {
            Color32::from_rgb(112, 74, 58)
        } else {
            Color32::from_rgb(248, 189, 166)
        };
        v.selection.stroke = Stroke::new(1.0, pal.text);
        v.widgets.noninteractive.bg_fill = pal.surface;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
        v.widgets.inactive.bg_fill = pal.surface_alt;
        v.widgets.inactive.weak_bg_fill = pal.surface_alt;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
        v.widgets.hovered.bg_fill = pal.hover;
        v.widgets.hovered.weak_bg_fill = pal.hover;
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, pal.text);
        v.widgets.active.bg_fill = pal.active;
        v.widgets.active.weak_bg_fill = pal.active;
        v.widgets.active.fg_stroke = Stroke::new(1.5, pal.text);
        v.widgets.open.bg_fill = pal.hover;
        v.widgets.open.weak_bg_fill = pal.hover;
        v.window_stroke = Stroke::new(1.0, pal.border);
        ctx.set_visuals(v);
        let mut style = (*ctx.style()).clone();
        style.spacing.scroll.floating = true;
        style.spacing.scroll.foreground_color = true;
        style.spacing.scroll.floating_width = 4.0;
        style.spacing.scroll.bar_width = 7.0;
        style.spacing.scroll.bar_inner_margin = 4.0;
        style.spacing.scroll.bar_outer_margin = 2.0;
        style.spacing.scroll.floating_allocated_width = 0.0;
        ctx.set_style(style);
    }

    pub(crate) fn set_toast(&mut self, message: impl Into<String>, ctx: &egui::Context) {
        let until = ctx.input(|i| i.time) + 2.8;
        self.toast = Some((message.into(), until));
        ctx.request_repaint_after(Duration::from_millis(400));
    }

    pub(crate) fn mark_settings_dirty(&mut self) {
        self.settings_dirty = true;
    }

    fn sync_blocker_tab_url(&self) {
        if let Ok(mut guard) = self.blocker_shared.lock() {
            if let Some(tab) = self.tabs.get(self.active) {
                if tab.is_external() {
                    guard.set_tab_url(tab.id, Some(&tab.url));
                } else {
                    guard.set_tab_url(tab.id, None);
                }
            }
        }
    }

    pub(crate) fn ensure_data(&mut self) {
        if self.history_dirty {
            let items = self.db.history(&self.history_search, 500).unwrap_or_default();
            self.history_items = items;
            self.history_dirty = false;
            self.suggestions_version = self.suggestions_version.wrapping_add(1);
        }
        if self.bookmarks_dirty {
            let items = self.db.bookmarks().unwrap_or_default();
            self.bookmark_items = items;
            self.bookmarks_dirty = false;
            self.suggestions_version = self.suggestions_version.wrapping_add(1);
        }
        if self.downloads_dirty {
            self.download_items = self.db.downloads().unwrap_or_default();
            self.downloads_dirty = false;
        }
    }

    fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    // ------------------------------------------------------------------
    // Events and shortcuts
    // ------------------------------------------------------------------

    fn drain_events(&mut self, ctx: &egui::Context) {
        let queued: Vec<BrowserEvent> = {
            let mut guard = match self.events.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            std::mem::take(&mut *guard)
        };
        for event in queued {
            match event {
                BrowserEvent::Shortcut(action) => self.handle_action(action, ctx),
                BrowserEvent::NavigationStarted { tab, url } => {
                    if let Some(idx) = self.tab_index(tab) {
                        self.tabs[idx].url = url.clone();
                        self.tabs[idx].loading = true;
                        self.tabs[idx].crashed = None;
                        self.tabs[idx].pending_history_id = None;
                        if let Ok(mut guard) = self.blocker_shared.lock() {
                            guard.set_tab_url(tab, Some(&url));
                        }
                        if idx == self.active && !self.address_focused {
                            self.address_tab = 0;
                        }
                        if idx == self.active {
                            // Start a short bar for a new navigation. Redirects arrive
                            // while the bar is still in Requesting, so keep its progress.
                            let fresh = self.load_bar_tab != Some(tab)
                                || self.load_bar_stage != LoadStage::Requesting;
                            if fresh {
                                self.load_bar_tab = Some(tab);
                                self.load_bar_stage = LoadStage::Requesting;
                                self.load_bar_progress = 0.08;
                            }
                        }
                        self.session_dirty = true;
                    }
                }
                BrowserEvent::LoadStarted { tab } => {
                    if let Some(idx) = self.tab_index(tab) {
                        self.tabs[idx].loading = true;
                        // Response received (ContentLoading): the bar jumps forward.
                        if idx == self.active
                            && self.load_bar_tab == Some(tab)
                            && self.load_bar_stage == LoadStage::Requesting
                        {
                            self.load_bar_stage = LoadStage::Loading;
                            self.load_bar_progress = (self.load_bar_progress + 0.14).min(0.45);
                        }
                    }
                }
                BrowserEvent::DomContentLoaded { tab } => {
                    if let Some(idx) = self.tab_index(tab) {
                        // DOM parsed: another real milestone forward.
                        if idx == self.active
                            && self.load_bar_tab == Some(tab)
                            && matches!(self.load_bar_stage, LoadStage::Requesting | LoadStage::Loading)
                        {
                            self.load_bar_stage = LoadStage::Interactive;
                            self.load_bar_progress = (self.load_bar_progress + 0.20).min(0.84);
                        }
                    }
                }
                BrowserEvent::LoadFinished { tab, url } => {
                    if let Some(idx) = self.tab_index(tab) {
                        self.tabs[idx].loading = false;
                        if idx == self.active && self.load_bar_tab == Some(tab) {
                            self.load_bar_stage = LoadStage::Done;
                        }
                        if is_web_url_allowed(&url) && url != "about:blank" {
                            let title_matches = self.tabs[idx].title_url.as_deref() == Some(url.as_str())
                                && !self.tabs[idx].title.trim().is_empty();
                            let title = if title_matches {
                                self.tabs[idx].title.clone()
                            } else {
                                default_title(&url)
                            };
                            self.tabs[idx].url = url.clone();
                            self.tabs[idx].title = title.clone();
                            if !title_matches {
                                self.tabs[idx].title_url = None;
                            }
                            if let Ok(mut guard) = self.blocker_shared.lock() {
                                guard.set_tab_url(tab, Some(&url));
                            }
                            // Private windows write to temporary tables that vanish on exit.
                            if let Ok(id) = self.db.add_history(&url, &title) {
                                if id != 0 {
                                    self.tabs[idx].pending_history_id = Some(id);
                                    self.history_dirty = true;
                                    self.suggestions_version = self.suggestions_version.wrapping_add(1);
                                }
                            }
                            self.session_dirty = true;
                        }
                    }
                }
                BrowserEvent::Title { tab, title } => {
                    let title = title.trim().to_string();
                    if title.is_empty() {
                        continue;
                    }
                    if let Some(idx) = self.tab_index(tab) {
                        self.tabs[idx].title = title.clone();
                        let current_url = self.tabs[idx].url.clone();
                        self.tabs[idx].title_url = Some(current_url);
                        if let Some(id) = self.tabs[idx].pending_history_id.take() {
                            let _ = self.db.update_history_title(id, &title);
                            self.history_dirty = true;
                            self.suggestions_version = self.suggestions_version.wrapping_add(1);
                        }
                        self.session_dirty = true;
                    }
                }
                BrowserEvent::OpenNewTab { from: _, url } => {
                    let target = if url.trim().is_empty() || url == "about:blank" {
                        InternalPage::NewTab.url().to_string()
                    } else if let Some(page) = InternalPage::from_input(&url) {
                        page.url().to_string()
                    } else if is_web_url_allowed(&url) {
                        url
                    } else {
                        continue;
                    };
                    self.create_tab(&target, Some("New Tab"), true, Some(ctx));
                }
                BrowserEvent::Crashed { tab, reason } => {
                    if let Some(idx) = self.tab_index(tab) {
                        self.tabs[idx].release_webview(idx == self.active);
                        self.tabs[idx].loading = false;
                        self.tabs[idx].crashed = Some(reason);
                    }
                }
                BrowserEvent::DownloadStarted { url, path } => {
                    let filename = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "download".to_string());
                    match self.db.add_download(&url, &path) {
                        Ok(_) => {
                            self.downloads_dirty = true;
                            self.set_toast(format!("Download started: {filename}"), ctx);
                        }
                        Err(e) => self.set_toast(e, ctx),
                    }
                }
                BrowserEvent::DownloadFinished { url, path, success } => {
                    if let Err(e) = self.db.finish_download(&url, success) {
                        self.set_toast(e, ctx);
                    }
                    self.downloads_dirty = true;
                    let filename = path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Download".to_string());
                    if success {
                        self.set_toast(format!("Download finished: {filename}"), ctx);
                    } else {
                        self.set_toast(format!("Download failed: {filename}"), ctx);
                    }
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut actions: Vec<Action> = Vec::new();
        ctx.input_mut(|i| {
            let mut check = |mods: egui::Modifiers, key: egui::Key, action: Action| {
                if i.consume_key(mods, key) {
                    actions.push(action);
                }
            };
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::T, Action::ReopenClosedTab);
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::N, Action::NewPrivateWindow);
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::R, Action::HardReload);
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::O, Action::OpenBookmarks);
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Delete, Action::ClearData);
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Tab, Action::PrevTab);
            check(egui::Modifiers::CTRL, egui::Key::T, Action::NewTab);
            check(egui::Modifiers::CTRL, egui::Key::W, Action::CloseTab);
            check(egui::Modifiers::CTRL, egui::Key::F4, Action::CloseTab);
            check(egui::Modifiers::CTRL, egui::Key::L, Action::FocusAddress);
            check(egui::Modifiers::CTRL, egui::Key::R, Action::Reload);
            check(egui::Modifiers::CTRL, egui::Key::D, Action::ToggleBookmark);
            check(egui::Modifiers::CTRL, egui::Key::H, Action::OpenHistory);
            check(egui::Modifiers::CTRL, egui::Key::J, Action::OpenDownloads);
            check(egui::Modifiers::CTRL, egui::Key::P, Action::Print);
            check(egui::Modifiers::CTRL, egui::Key::Comma, Action::OpenSettings);
            check(egui::Modifiers::CTRL, egui::Key::Tab, Action::NextTab);
            check(egui::Modifiers::CTRL, egui::Key::PageDown, Action::NextTab);
            check(egui::Modifiers::CTRL, egui::Key::PageUp, Action::PrevTab);
            check(egui::Modifiers::CTRL, egui::Key::Plus, Action::ZoomIn);
            check(egui::Modifiers::CTRL, egui::Key::Equals, Action::ZoomIn);
            check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Equals, Action::ZoomIn);
            check(egui::Modifiers::CTRL, egui::Key::Minus, Action::ZoomOut);
            check(egui::Modifiers::CTRL, egui::Key::Num0, Action::ZoomReset);
            check(egui::Modifiers::ALT, egui::Key::D, Action::FocusAddress);
            check(egui::Modifiers::ALT, egui::Key::ArrowLeft, Action::Back);
            check(egui::Modifiers::ALT, egui::Key::ArrowRight, Action::Forward);
            check(egui::Modifiers::ALT, egui::Key::Home, Action::Home);
            check(egui::Modifiers::NONE, egui::Key::F5, Action::Reload);
            check(egui::Modifiers::NONE, egui::Key::F6, Action::FocusAddress);
            check(egui::Modifiers::NONE, egui::Key::F11, Action::Fullscreen);
            for (key, n) in [
                (egui::Key::Num1, 1usize),
                (egui::Key::Num2, 2),
                (egui::Key::Num3, 3),
                (egui::Key::Num4, 4),
                (egui::Key::Num5, 5),
                (egui::Key::Num6, 6),
                (egui::Key::Num7, 7),
                (egui::Key::Num8, 8),
            ] {
                check(egui::Modifiers::CTRL, key, Action::SelectTab(n));
            }
            check(egui::Modifiers::CTRL, egui::Key::Num9, Action::SelectTab(9));
        });
        for action in actions {
            self.handle_action(action, ctx);
        }
    }

    fn handle_address_keys(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() || self.clear_dialog {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.confirm = None;
                self.clear_dialog = false;
                self.focus_page_next = true;
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.menu.is_some() {
                self.menu = None;
                self.focus_page_next = true;
            } else if self.address_focused {
                ctx.memory_mut(|m| m.surrender_focus(self.address_id));
                self.address_focused = false;
                self.selected_suggestion = 0;
                self.focus_page_next = true;
            }
        }
        if !self.address_focused {
            return;
        }
        self.refresh_suggestions();
        let count = self.suggestions.len();
        let mut navigate_to: Option<String> = None;
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) && count > 0 {
                self.selected_suggestion = (self.selected_suggestion + 1) % count;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) && count > 0 {
                self.selected_suggestion = if self.selected_suggestion == 0 { count - 1 } else { self.selected_suggestion - 1 };
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                let typed = self.address_buf.trim().to_string();
                if let Some(s) = self.suggestions.get(self.selected_suggestion) {
                    navigate_to = Some(s.value.clone());
                } else if !typed.is_empty() {
                    navigate_to = Some(interpret_input(&typed, self.settings.search_engine));
                }
            }
        });
        if let Some(target) = navigate_to {
            self.navigate_active_to(&target, ctx);
        }
    }

    fn refresh_suggestions(&mut self) {
        let query = self.address_buf.trim().to_string();
        let key = format!("{}|{}|{}", query, self.suggestions_version, self.settings.search_engine as u8);
        if key == self.suggestions_key {
            if self.selected_suggestion >= self.suggestions.len() {
                self.selected_suggestion = 0;
            }
            return;
        }
        self.suggestions_key = key;
        self.selected_suggestion = 0;
        let mut out: Vec<Suggestion> = Vec::new();
        if query.is_empty() {
            self.suggestions = out;
            return;
        }

        let lower = query.to_ascii_lowercase();
        let engine = self.settings.search_engine;

        if let Some(page) = InternalPage::from_input(&query) {
            out.push(Suggestion {
                icon: page_icon(page),
                title: page.title().to_string(),
                detail: page.url().to_string(),
                value: page.url().to_string(),
                is_search: false,
            });
        } else {
            let target = interpret_input(&query, engine);
            // interpret_input falls back to the search URL, so compare against it
            // directly. This also recognizes searches that contain dots ("rust 1.80").
            let is_search = target == engine.search_url(&query);
            if is_search {
                out.push(Suggestion {
                    icon: Icon::Search,
                    title: format!("Search for “{}”", truncate_chars(&query, 48)),
                    detail: format!("Search with {}", engine.label()),
                    value: target.clone(),
                    is_search: true,
                });
            } else {
                out.push(Suggestion {
                    icon: Icon::Globe,
                    title: truncate_chars(&target, 72),
                    detail: "Open address".to_string(),
                    value: target.clone(),
                    is_search: false,
                });
            }
            for page in InternalPage::ALL {
                let title = page.title().to_ascii_lowercase();
                let url = page.url().to_string();
                if title.contains(&lower) || url.contains(&lower) {
                    out.push(Suggestion {
                        icon: page_icon(page),
                        title: page.title().to_string(),
                        detail: page.url().to_string(),
                        value: page.url().to_string(),
                        is_search: false,
                    });
                }
            }
        }

        let mut bookmark_hits = 0usize;
        for b in &self.bookmark_items {
            if bookmark_hits >= 3 {
                break;
            }
            if b.title.to_ascii_lowercase().contains(&lower) || b.url.to_ascii_lowercase().contains(&lower) {
                out.push(Suggestion {
                    icon: Icon::StarFilled,
                    title: truncate_chars(&b.title, 60),
                    detail: format!("Bookmark · {}", compact_url(&b.url)),
                    value: b.url.clone(),
                    is_search: false,
                });
                bookmark_hits += 1;
            }
        }

        let mut history_hits = 0usize;
        for h in self.db.history(&query, 5).unwrap_or_default() {
            if history_hits >= 4 {
                break;
            }
            if out.iter().any(|s| s.value == h.url) {
                continue;
            }
            if h.url == "about:blank" {
                continue;
            }
            let title = if h.title.trim().is_empty() || h.title == default_title(&h.url) {
                compact_url(&h.url)
            } else {
                h.title.clone()
            };
            out.push(Suggestion {
                icon: Icon::Clock,
                title: truncate_chars(&title, 60),
                detail: compact_url(&h.url),
                value: h.url.clone(),
                is_search: false,
            });
            history_hits += 1;
        }

        out.truncate(9);
        self.suggestions = out;
    }

    /// Run a browser command from a button, menu, or shortcut.
    pub(crate) fn handle_action(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NewTab => {
                self.create_tab(InternalPage::NewTab.url(), None, true, Some(ctx));
            }
            Action::NewPrivateWindow => {
                let result = new_private_dir(&self.paths.private_root()).and_then(|dir| {
                    platform::spawn_private_window(&dir).map_err(|e| {
                        let _ = std::fs::remove_dir_all(&dir);
                        e
                    })
                });
                match result {
                    Ok(()) => self.set_toast("Private window opened", ctx),
                    Err(e) => self.set_toast(e, ctx),
                }
            }
            Action::CloseTab => {
                if let Some(idx) = self.tabs.get(self.active).map(|_| self.active) {
                    self.close_tab(idx, ctx);
                }
            }
            Action::ReopenClosedTab => {
                if let Some((url, title)) = self.closed_tabs.pop() {
                    self.create_tab(&url, Some(&title), true, Some(ctx));
                } else {
                    self.set_toast("No closed tab to reopen", ctx);
                }
            }
            Action::FocusAddress => {
                self.focus_address(ctx);
            }
            Action::Reload => self.reload_active(false, ctx),
            Action::HardReload => self.reload_active(true, ctx),
            Action::Back => {
                if let Some(tab) = self.tabs.get(self.active) {
                    if let Some(wv) = &tab.webview {
                        // Loading state arrives with the navigation events. Setting it here
                        // could leave the toolbar stuck on "stop" when there is no history.
                        let _ = webview_host::go_back(wv);
                    }
                }
            }
            Action::Forward => {
                if let Some(tab) = self.tabs.get(self.active) {
                    if let Some(wv) = &tab.webview {
                        let _ = webview_host::go_forward(wv);
                    }
                }
            }
            Action::Home => {
                let home = self.settings.homepage_url();
                self.navigate_active_to(&home, ctx);
            }
            Action::NextTab => {
                if !self.tabs.is_empty() {
                    let next = (self.active + 1) % self.tabs.len();
                    self.activate_tab(next, ctx);
                }
            }
            Action::PrevTab => {
                if !self.tabs.is_empty() {
                    let prev = if self.active == 0 { self.tabs.len() - 1 } else { self.active - 1 };
                    self.activate_tab(prev, ctx);
                }
            }
            Action::SelectTab(n) => {
                if !self.tabs.is_empty() {
                    let idx = if n == 9 { self.tabs.len() - 1 } else { n.saturating_sub(1).min(self.tabs.len() - 1) };
                    self.activate_tab(idx, ctx);
                }
            }
            Action::OpenDownloads => self.navigate_active_to(InternalPage::Downloads.url(), ctx),
            Action::OpenHistory => self.navigate_active_to(InternalPage::History.url(), ctx),
            Action::OpenBookmarks => self.navigate_active_to(InternalPage::Bookmarks.url(), ctx),
            Action::OpenSettings => self.navigate_active_to(InternalPage::Settings.url(), ctx),
            Action::ToggleBookmark => self.toggle_bookmark_active(ctx),
            Action::Print => {
                if let Some(tab) = self.tabs.get(self.active) {
                    if let Some(wv) = &tab.webview {
                        match wv.print() {
                            Ok(()) => self.set_toast("Print dialog opened", ctx),
                            Err(e) => self.set_toast(format!("Could not print: {e}"), ctx),
                        }
                    }
                }
            }
            Action::ZoomIn => self.set_zoom((self.zoom + 0.1).min(2.0), ctx),
            Action::ZoomOut => self.set_zoom((self.zoom - 0.1).max(0.5), ctx),
            Action::ZoomReset => self.set_zoom(1.0, ctx),
            Action::Fullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Action::ClearData => {
                self.navigate_active_to(InternalPage::Settings.url(), ctx);
                self.confirm = None;
                self.clear_dialog = true;
                self.menu = None;
            }
        }
    }

    fn set_zoom(&mut self, zoom: f64, ctx: &egui::Context) {
        self.zoom = zoom;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if let Some(wv) = &tab.webview {
                let _ = wv.zoom(zoom);
                tab.web_zoom = Some(zoom);
            }
        }
        self.set_toast(format!("Zoom: {}%", (zoom * 100.0).round() as i32), ctx);
    }

    pub(crate) fn focus_address(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        self.address_buf = tab.display_url();
        self.address_tab = tab.id;
        self.address_dirty = false;
        self.select_address_all = true;
        self.address_focus_requested = true;
        self.address_focused = true;
        // Keep the page from grabbing keyboard focus while the user is typing.
        self.focus_page_next = false;
        self.menu = None;
        self.selected_suggestion = 0;
        self.suggestions_key.clear();
        ctx.memory_mut(|m| m.request_focus(self.address_id));
        self.refresh_suggestions();
    }

    fn toggle_bookmark_active(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        if tab.internal().is_some() {
            self.set_toast("Open a web page to bookmark it", ctx);
            return;
        }
        let url = tab.url.clone();
        let title = tab.title.clone();
        match self.db.toggle_bookmark(&url, &title) {
            Ok(added) => {
                self.bookmarks_dirty = true;
                self.suggestions_version = self.suggestions_version.wrapping_add(1);
                self.set_toast(if added { "Bookmark added" } else { "Bookmark removed" }, ctx);
            }
            Err(e) => self.set_toast(e, ctx),
        }
    }

    pub(crate) fn reload_active(&mut self, hard: bool, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if tab.internal().is_some() {
            // Refresh list data for internal pages.
            match tab.internal() {
                Some(InternalPage::History) => self.history_dirty = true,
                Some(InternalPage::Bookmarks) => self.bookmarks_dirty = true,
                Some(InternalPage::Downloads) => self.downloads_dirty = true,
                _ => {}
            }
            return;
        }
        if hard || tab.crashed.is_some() || tab.webview.is_none() {
            tab.release_webview(true);
            tab.crashed = None;
            tab.loading = true;
            tab.pending_history_id = None;
            self.focus_page_next = true;
        } else if let Some(wv) = &tab.webview {
            if let Err(e) = wv.reload() {
                self.set_toast(format!("Could not reload: {e}"), ctx);
            } else {
                tab.loading = true;
            }
        }
    }

    // ------------------------------------------------------------------
    // Tabs and navigation
    // ------------------------------------------------------------------

    /// Hide the active page, keeping its WebView alive so switching back is
    /// instant instead of reloading it.
    fn hide_active_webview(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.hide_webview();
        }
    }

    fn note_active_tab_used(&mut self) {
        self.tab_use_seq = self.tab_use_seq.wrapping_add(1);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.last_used = self.tab_use_seq;
        }
    }

    /// Keep at most MAX_LIVE_WEBVIEWS WebViews alive. The oldest hidden tabs
    /// are released and load their address again when you switch back.
    fn trim_live_webviews(&mut self) {
        let active = self.active;
        let active_will_use_view = self
            .tabs
            .get(active)
            .map(|t| t.is_external() && t.crashed.is_none() && t.webview.is_none())
            .unwrap_or(false);
        let mut live_total = self.tabs.iter().filter(|t| t.webview.is_some()).count()
            + usize::from(active_will_use_view);
        while live_total > MAX_LIVE_WEBVIEWS {
            let victim = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| *i != active && t.webview.is_some())
                .min_by_key(|(_, t)| t.last_used)
                .map(|(i, _)| i);
            let Some(idx) = victim else { break };
            self.tabs[idx].release_webview(false);
            self.tabs[idx].loading = false;
            live_total -= 1;
        }
    }

    fn on_active_changed(&mut self, ctx: Option<&egui::Context>) {
        self.address_tab = 0;
        self.address_focused = false;
        self.address_focus_requested = false;
        self.address_dirty = false;
        self.select_address_all = false;
        self.suggestions.clear();
        self.suggestions_key.clear();
        self.selected_suggestion = 0;
        self.menu = None;
        self.editing_bookmark = None;
        if let Some(ctx) = ctx {
            ctx.memory_mut(|m| m.surrender_focus(self.address_id));
        }
        self.focus_page_next = true;
        self.scroll_active_into_view = true;
        self.sync_blocker_tab_url();
        self.session_dirty = true;
        match self.tabs.get(self.active).and_then(|t| t.internal()) {
            Some(InternalPage::History) => self.history_dirty = true,
            Some(InternalPage::Bookmarks) => self.bookmarks_dirty = true,
            Some(InternalPage::Downloads) => self.downloads_dirty = true,
            _ => {}
        }
        self.note_active_tab_used();
        self.trim_live_webviews();
        // Whenever a New Tab page becomes active, put the cursor straight in
        // the address bar so you can type without clicking it first. Wait for
        // the next frame: when the tab was opened with a mouse click, egui
        // drops focus requests made during that click frame because the click
        // landed outside the text field.
        if self.tabs.get(self.active).and_then(|t| t.internal()) == Some(InternalPage::NewTab) {
            self.focus_address_pending = true;
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        }
    }

    pub(crate) fn create_tab(&mut self, target: &str, title: Option<&str>, activate: bool, ctx: Option<&egui::Context>) {
        let url = if let Some(page) = InternalPage::from_input(target) {
            page.url().to_string()
        } else if is_web_url_allowed(target) {
            target.to_string()
        } else {
            interpret_input(target, self.settings.search_engine)
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = Tab::new(id, &url);
        if let Some(title) = title {
            if !title.trim().is_empty() {
                tab.title = title.to_string();
            }
        }
        if activate {
            self.hide_active_webview();
            self.active = self.tabs.len();
        }
        self.tabs.push(tab);
        if activate {
            self.on_active_changed(ctx);
        } else {
            self.session_dirty = true;
        }
    }

    pub(crate) fn activate_tab(&mut self, index: usize, ctx: &egui::Context) {
        if index >= self.tabs.len() || index == self.active {
            return;
        }
        self.hide_active_webview();
        self.active = index;
        self.on_active_changed(Some(ctx));
        ctx.request_repaint();
    }

    pub(crate) fn close_tab(&mut self, index: usize, ctx: &egui::Context) {
        if index >= self.tabs.len() {
            return;
        }
        // Closing the last tab closes the window. Save first, while the tab is
        // still in the session, so "Continue where you left off" can reopen it.
        let last_tab = self.tabs.len() == 1;
        if last_tab {
            self.save_settings_now();
            self.save_session_now();
        }
        let old_active = self.active;
        let closing_active = index == old_active;
        let mut tab = self.tabs.remove(index);
        if tab.is_external() {
            if !self.private {
                self.closed_tabs.push((tab.url.clone(), tab.title.clone()));
                if self.closed_tabs.len() > 15 {
                    self.closed_tabs.remove(0);
                }
            }
        }
        if let Ok(mut guard) = self.blocker_shared.lock() {
            guard.set_tab_url(tab.id, None);
        }
        tab.release_webview(closing_active);
        drop(tab);

        if last_tab {
            self.active = 0;
            self.load_bar_tab = None;
            self.load_bar_progress = 0.0;
            self.load_bar_alpha = 0.0;
            self.load_bar_stage = LoadStage::Requesting;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if index < old_active {
            self.active = old_active - 1;
        } else if old_active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        if closing_active {
            // The closed tab's WebView was dropped with it. Any surviving
            // tab keeps its live WebView, which sync_active_webview shows.
            self.on_active_changed(Some(ctx));
        } else {
            self.session_dirty = true;
        }
    }

    pub(crate) fn open_new_tab(&mut self, url: &str, ctx: &egui::Context) {
        self.create_tab(url, None, true, Some(ctx));
    }

    pub(crate) fn navigate_active(&mut self, input: &str, ctx: &egui::Context) {
        let target = interpret_input(input, self.settings.search_engine);
        self.navigate_active_to(&target, ctx);
    }

    pub(crate) fn navigate_active_to(&mut self, target: &str, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let tab_id = tab.id;
        if let Some(page) = InternalPage::from_url(target) {
            tab.release_webview(true);
            tab.url = page.url().to_string();
            tab.title = page.title().to_string();
            tab.loading = false;
            tab.crashed = None;
            tab.pending_history_id = None;
            if let Ok(mut guard) = self.blocker_shared.lock() {
                guard.set_tab_url(tab_id, None);
            }
            match page {
                InternalPage::History => self.history_dirty = true,
                InternalPage::Bookmarks => self.bookmarks_dirty = true,
                InternalPage::Downloads => self.downloads_dirty = true,
                _ => {}
            }
            self.editing_bookmark = None;
        } else if is_web_url_allowed(target) {
            tab.url = target.to_string();
            tab.title = default_title(target);
            tab.loading = true;
            tab.crashed = None;
            tab.pending_history_id = None;
            let has_webview = tab.webview.is_some();
            let load_error = tab.webview.as_ref().and_then(|wv| wv.load_url(target).err());
            if let Ok(mut guard) = self.blocker_shared.lock() {
                guard.set_tab_url(tab_id, Some(target));
            }
            if !has_webview {
                tab.web_bounds = None;
                tab.web_visible = false;
                tab.web_zoom = None;
            }
            if let Some(e) = load_error {
                self.set_toast(format!("Could not open page: {e}"), ctx);
            }
        } else {
            self.set_toast("Vesper can only open web (http, https) and internal addresses", ctx);
            return;
        }
        self.address_tab = 0;
        self.address_focused = false;
        self.address_focus_requested = false;
        self.address_dirty = false;
        self.select_address_all = false;
        self.suggestions.clear();
        self.suggestions_key.clear();
        self.selected_suggestion = 0;
        self.menu = None;
        ctx.memory_mut(|m| m.surrender_focus(self.address_id));
        self.focus_page_next = true;
        self.session_dirty = true;
    }

    // ------------------------------------------------------------------
    // Update loop
    // ------------------------------------------------------------------

    fn sync_active_webview(&mut self, frame: &eframe::Frame, ctx: &egui::Context, overlay: bool) {
        // Only the active tab's page is on screen. Up to MAX_LIVE_WEBVIEWS tabs
        // keep their WebView alive (hidden) so switching back is instant.
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false))
            || self.content_rect.width() < 4.0
            || self.content_rect.height() < 4.0;
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            let active = idx == self.active;
            if !active && tab.web_visible {
                if let Some(wv) = &tab.webview {
                    let _ = wv.set_visible(false);
                }
                tab.web_visible = false;
            }
            // Hidden tabs and a minimized window drop to low memory so WebView2
            // can release what it can.
            let want_low = !active || minimized;
            if let Some(wv) = &tab.webview {
                if tab.web_low_mem != want_low {
                    let level = if want_low { MemoryUsageLevel::Low } else { MemoryUsageLevel::Normal };
                    let _ = wv.set_memory_usage_level(level);
                    tab.web_low_mem = want_low;
                }
            }
        }
        let Some(tab) = self.tabs.get(self.active) else { return };
        let external = tab.is_external();
        let crashed = tab.crashed.is_some();
        let content = self.content_rect;
        if !external || crashed {
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.release_webview(true);
            }
            return;
        }
        if content.width() < 4.0 || content.height() < 4.0 {
            // Too small to show (e.g. minimized): hide, but keep the page alive.
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.hide_webview();
            }
            return;
        }

        if self.tabs[self.active].webview.is_none() {
            let tab_id = self.tabs[self.active].id;
            let url = self.tabs[self.active].url.clone();
            self.tabs[self.active].loading = true;
            self.tabs[self.active].pending_history_id = None;
            if let Ok(mut guard) = self.blocker_shared.lock() {
                guard.set_tab_url(tab_id, Some(&url));
            }
            let visible = !overlay;
            let created = webview_host::create_webview(
                frame,
                &mut self.web_context,
                ctx,
                self.events.clone(),
                &self.blocker,
                tab_id,
                &url,
                content,
                visible,
                self.pal.is_dark,
                self.private,
            );
            match created {
                Ok(wv) => {
                    if (self.zoom - 1.0).abs() > 0.001 {
                        let _ = wv.zoom(self.zoom);
                    }
                    let tab = &mut self.tabs[self.active];
                    tab.webview = Some(wv);
                    tab.web_visible = visible;
                    tab.web_bounds = Some(content);
                    tab.web_zoom = Some(self.zoom);
                    tab.web_low_mem = false;
                    if visible && self.focus_page_next {
                        if let Some(wv) = &tab.webview {
                            let _ = wv.focus();
                        }
                        self.focus_page_next = false;
                    }
                }
                Err(e) => {
                    let tab = &mut self.tabs[self.active];
                    tab.crashed = Some(e);
                    tab.loading = false;
                    tab.web_visible = false;
                    tab.web_bounds = None;
                    tab.web_zoom = None;
                }
            }
        } else {
            let visible = !overlay;
            let need_focus = visible && self.focus_page_next;
            let zoom = self.zoom;
            let tab = &mut self.tabs[self.active];
            if let Some(wv) = tab.webview.as_ref() {
                if tab.web_bounds != Some(content) {
                    let _ = wv.set_bounds(webview_rect(content));
                }
                if tab.web_visible != visible {
                    let _ = wv.set_visible(visible);
                    if !visible {
                        // The page was just hidden (address bar, menu or dialog
                        // opened). Hand native keyboard focus to the window so
                        // typing lands in egui instead of the hidden WebView.
                        let _ = wv.focus_parent();
                    }
                }
                if tab.web_zoom != Some(zoom) {
                    let _ = wv.zoom(zoom);
                }
                if need_focus {
                    let _ = wv.focus();
                }
            }
            tab.web_bounds = Some(content);
            tab.web_visible = visible;
            tab.web_zoom = Some(zoom);
            if need_focus {
                self.focus_page_next = false;
            }
        }
    }

    fn run_commands(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        let commands = std::mem::take(&mut self.commands);
        for command in commands {
            match command {
                AppCommand::ClearWebData => self.clear_web_data(frame, ctx),
            }
        }
    }

    fn clear_web_data(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        let tiny = webview_rect(Rect::from_min_size(Pos2::ZERO, Vec2::new(1.0, 1.0)));
        let builder = WebViewBuilder::new_with_web_context(&mut self.web_context)
            .with_url("about:blank")
            .with_bounds(tiny)
            .with_visible(false)
            .with_focused(false)
            .with_incognito(self.private)
            .with_background_color(if self.pal.is_dark { (15, 17, 30, 255) } else { (251, 249, 245, 255) })
            .with_theme(if self.pal.is_dark { Theme::Dark } else { Theme::Light });
        match builder.build_as_child(frame) {
            Ok(wv) => {
                let result = wv.clear_all_browsing_data();
                drop(wv);
                match result {
                    Ok(()) => {
                        // Open WebViews still hold session data in memory, so
                        // drop them all. Pages reload fresh when shown again.
                        let active_id = self.tabs.get(self.active).map(|t| t.id);
                        for tab in &mut self.tabs {
                            tab.release_webview(Some(tab.id) == active_id);
                            if tab.is_external() {
                                tab.loading = true;
                                tab.crashed = None;
                                tab.pending_history_id = None;
                            }
                        }
                        self.focus_page_next = true;
                        self.set_toast("Cookies, site data and cache cleared", ctx);
                    }
                    Err(e) => self.set_toast(format!("Could not clear site data: {e}"), ctx),
                }
            }
            Err(e) => self.set_toast(format!("Could not clear site data: {e}"), ctx),
        }
    }

    fn save_session_now(&mut self) {
        if self.private {
            self.session_dirty = false;
            return;
        }
        if self.tabs.is_empty() {
            // The window is closing after its last tab was closed. Keep the
            // session saved just before that instead of overwriting it empty.
            self.session_dirty = false;
            return;
        }
        let session = Session {
            tabs: self
                .tabs
                .iter()
                .map(|t| SessionTab {
                    url: t.url.clone(),
                    title: t.title.clone(),
                })
                .collect(),
            active: self.active,
        };
        if session.save(&self.paths.session_path).is_ok() {
            self.session_dirty = false;
            self.last_session_save = Some(Instant::now());
        }
    }

    fn save_settings_now(&mut self) {
        if self.settings_dirty {
            if self.settings.save(&self.paths.settings_path).is_ok() {
                self.settings_dirty = false;
                self.last_settings_save = Some(Instant::now());
            }
        }
    }

    fn persist_if_due(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.settings_dirty
            && self
                .last_settings_save
                .map(|t| now.duration_since(t) >= Duration::from_millis(250))
                .unwrap_or(true)
        {
            self.save_settings_now();
        } else if self.settings_dirty {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if self.session_dirty && !self.private {
            if self
                .last_session_save
                .map(|t| now.duration_since(t) >= Duration::from_millis(350))
                .unwrap_or(true)
            {
                self.save_session_now();
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
    }

    fn update_plus_navigation(&mut self, ctx: &egui::Context) {
        if let Some((_, until)) = &self.toast {
            if ctx.input(|i| i.time) >= *until {
                self.toast = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
    }

    // ------------------------------------------------------------------
    // Chrome: tab strip, toolbar, bookmarks bar
    // ------------------------------------------------------------------

    fn draw_chrome(&mut self, ui: &mut Ui, ctx: &egui::Context, full: Rect) {
        let pal = self.pal;
        let top = full.top();
        let left = full.left();
        let right = full.right();
        let painter = ui.painter().clone();

        let tabbar_h = 50.0;
        let toolbar_h = 50.0;
        let bookmarks_h = if self.settings.show_bookmarks_bar && !self.bookmark_items.is_empty() { 30.0 } else { 0.0 };
        let chrome_h = tabbar_h + toolbar_h + bookmarks_h;
        let content_rect = Rect::from_min_max(Pos2::new(left, top + chrome_h), full.max);
        self.content_rect = content_rect;
        self.chrome_bottom = top + tabbar_h + toolbar_h;

        painter.rect_filled(full, 0.0, pal.bg);
        painter.rect_filled(Rect::from_min_max(full.min, Pos2::new(right, top + tabbar_h)), 0.0, pal.chrome);
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(left, top + tabbar_h), Pos2::new(right, top + tabbar_h + toolbar_h)),
            0.0,
            pal.chrome,
        );

        // --- Tab strip background interactions ---
        let controls_w = 132.0;
        let controls_left = right - controls_w;
        let drag_rect = Rect::from_min_max(full.min, Pos2::new(controls_left, top + tabbar_h));
        let drag_resp = ui.interact(drag_rect, ui.id().with("titlebar-drag"), Sense::click_and_drag());
        if drag_resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag_resp.double_clicked() {
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }

        // Window controls.
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let mut win_action: Option<&'static str> = None;
        for (i, kind) in ["min", "max", "close"].iter().enumerate() {
            let x = controls_left + i as f32 * 44.0;
            let rect = Rect::from_min_size(Pos2::new(x, top), Vec2::new(44.0, tabbar_h));
            let resp = ui.interact(rect, ui.id().with(("win-ctrl", kind)), Sense::click());
            let hovered = resp.hovered();
            if hovered {
                let fill = if *kind == "close" {
                    Color32::from_rgb(214, 48, 62)
                } else {
                    pal.hover
                };
                painter.rect_filled(rect, 0.0, fill);
            }
            let color = if hovered { Color32::WHITE } else { pal.muted };
            let icon = match *kind {
                "min" => Icon::Minimize,
                "max" if maximized => Icon::Restore,
                "max" => Icon::Maximize,
                _ => Icon::Close,
            };
            paint_icon(&painter, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, color, 1.6);
            if resp.clicked() {
                win_action = Some(kind);
            }
        }
        if let Some(kind) = win_action {
            match kind {
                "min" => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                "max" => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                "close" => {
                    self.save_settings_now();
                    self.save_session_now();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                _ => {}
            }
        }

        // Logo works as a "new tab" button.
        let logo_size = 28.0;
        let logo_rect = Rect::from_min_size(Pos2::new(left + 13.0, top + (tabbar_h - logo_size) / 2.0), Vec2::splat(logo_size));
        let logo_resp = ui.interact(logo_rect.expand(4.0), ui.id().with("logo-home"), Sense::click());
        paint_logo(&painter, logo_rect);
        if logo_resp.clicked() {
            self.create_tab(InternalPage::NewTab.url(), None, true, Some(ctx));
        }

        // Tabs. The new tab button sits right after the last tab. Only when the
        // strip overflows does it stay pinned to the right edge of the tabs.
        let tabs_start = left + 52.0;
        let strip_right = controls_left - 6.0;
        let plus_size = Vec2::new(34.0, 34.0);
        let plus_w = plus_size.x;
        let gap = 6.0;
        let tabs_avail = (strip_right - tabs_start - plus_w - gap).max(10.0);
        let n = self.tabs.len();
        let scroll_mode = (n as f32) * (188.0 + gap) > tabs_avail;
        let tab_w = if scroll_mode {
            192.0
        } else {
            ((tabs_avail - gap * (n.saturating_sub(1)) as f32) / n.max(1) as f32).clamp(124.0, 248.0)
        };
        let tabs_end = if scroll_mode { strip_right - plus_w - gap } else { strip_right };
        let tabs_area = Rect::from_min_max(Pos2::new(tabs_start, top), Pos2::new(tabs_end, top + tabbar_h));
        let newtab_rect = if scroll_mode {
            Rect::from_center_size(Pos2::new(strip_right - plus_w / 2.0, top + tabbar_h / 2.0), plus_size)
        } else {
            let last_tab_right = tabs_start + tab_w * n as f32 + gap * n.saturating_sub(1) as f32;
            let plus_x = (last_tab_right + gap + plus_w / 2.0).min(strip_right - plus_w / 2.0);
            Rect::from_center_size(Pos2::new(plus_x, top + tabbar_h / 2.0), plus_size)
        };

        let mut hits: Vec<(usize, TabHit)> = Vec::new();
        {
            let tabs = &self.tabs;
            let active = self.active;
            let pal_ref = &pal;
            let scroll_active = self.scroll_active_into_view;
            let private = self.private;
            let tabs_ui = UiBuilder::new().max_rect(tabs_area).layout(Layout::left_to_right(Align::Center));
            ui.scope_builder(tabs_ui, |ui| {
                ui.set_clip_rect(tabs_area);
                ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
                let mut draw_all = |ui: &mut Ui| {
                    for (idx, tab) in tabs.iter().enumerate() {
                        let (_, hit) = paint_tab(ui, tab, idx, idx == active, tab_w, pal_ref, scroll_active, private);
                        hits.push((idx, hit));
                    }
                };
                if scroll_mode {
                    ScrollArea::horizontal()
                        .id_salt("vesper-tab-scroll")
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Center the row in the strip; a plain horizontal row would
                            // be sized to interact_size and pushed below the strip centre.
                            ui.horizontal_centered(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
                                draw_all(ui);
                            });
                        });
                } else {
                    // The scope is already left-to-right and vertically centred, so the
                    // tabs line up with the new-tab button in the middle of the strip.
                    draw_all(ui);
                }
            });
        }
        self.scroll_active_into_view = false;
        let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
        for (idx, hit) in hits {
            if hit.closed {
                self.close_tab(idx, ctx);
                break;
            }
            if hit.middle {
                self.close_tab(idx, ctx);
                break;
            }
            if hit.clicked {
                self.activate_tab(idx, ctx);
                break;
            }
            if hit.context {
                if let Some(pos) = pointer_pos {
                    self.menu = Some(Menu::Tab { index: idx, pos });
                    self.address_focused = false;
                    self.focus_page_next = false;
                }
            }
        }

        // New tab button.
        let plus_resp = ui.interact(newtab_rect, ui.id().with("new-tab-plus"), Sense::click());
        if plus_resp.hovered() {
            painter.rect_filled(newtab_rect, cr(9.0), pal.hover);
        }
        paint_icon(
            &painter,
            Rect::from_center_size(newtab_rect.center(), Vec2::splat(18.0)),
            Icon::Plus,
            if plus_resp.hovered() { pal.text } else { pal.muted },
            1.9,
        );
        if plus_resp.clicked() {
            self.create_tab(InternalPage::NewTab.url(), None, true, Some(ctx));
        }

        // Small divider under the tab strip and toolbar.
        painter.line_segment(
            [Pos2::new(left, top + tabbar_h), Pos2::new(right, top + tabbar_h)],
            Stroke::new(1.0, pal.border_soft),
        );
        painter.line_segment(
            [Pos2::new(left, top + tabbar_h + toolbar_h), Pos2::new(right, top + tabbar_h + toolbar_h)],
            Stroke::new(1.0, pal.border_soft),
        );

        // --- Toolbar ---
        let ty = top + tabbar_h;
        let center_y = ty + toolbar_h / 2.0;
        let Some(active_tab) = self.tabs.get(self.active) else { return };
        let active_id = active_tab.id;
        let active_external = active_tab.is_external();
        let active_loading = active_tab.loading;
        let active_crashed = active_tab.crashed.is_some();
        let active_url = active_tab.url.clone();
        let active_internal = active_tab.internal();

        // Sync the address bar with the page unless the user is typing.
        if !self.address_focused {
            self.address_buf = active_tab.display_url();
            self.address_tab = active_id;
            self.address_dirty = false;
        }

        // Navigation buttons.
        let nav_enabled = active_external && !active_crashed;
        let btn_y = center_y - 16.0;
        let back_rect = Rect::from_min_size(Pos2::new(left + 10.0, btn_y), Vec2::splat(32.0));
        let fwd_rect = Rect::from_min_size(Pos2::new(left + 44.0, btn_y), Vec2::splat(32.0));
        let reload_rect = Rect::from_min_size(Pos2::new(left + 78.0, btn_y), Vec2::splat(32.0));
        let home_rect = Rect::from_min_size(Pos2::new(left + 112.0, btn_y), Vec2::splat(32.0));
        if icon_button(ui, back_rect, Icon::Back, &pal, nav_enabled, "nav-back")
            .on_hover_text("Back (Alt+Left)")
            .clicked()
            && nav_enabled
        {
            self.handle_action(Action::Back, ctx);
        }
        if icon_button(ui, fwd_rect, Icon::Forward, &pal, nav_enabled, "nav-forward")
            .on_hover_text("Forward (Alt+Right)")
            .clicked()
            && nav_enabled
        {
            self.handle_action(Action::Forward, ctx);
        }
        let reload_icon = if active_loading && !active_crashed { Icon::Stop } else { Icon::Reload };
        if icon_button(ui, reload_rect, reload_icon, &pal, active_external, "nav-reload")
            .on_hover_text(if active_loading { "Stop loading" } else { "Reload (Ctrl+R)" })
            .clicked()
        {
            if active_loading && !active_crashed {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    if let Some(wv) = &tab.webview {
                        let _ = wv.evaluate_script("window.stop();");
                    }
                    tab.loading = false;
                }
            } else {
                self.reload_active(false, ctx);
            }
        }
        if icon_button(ui, home_rect, Icon::Home, &pal, true, "nav-home")
            .on_hover_text("Home")
            .clicked()
        {
            self.handle_action(Action::Home, ctx);
        }

        // Right-side button geometry.
        let menu_rect = Rect::from_center_size(Pos2::new(right - 26.0, center_y), Vec2::splat(34.0));
        let downloads_rect = Rect::from_center_size(Pos2::new(menu_rect.left() - 19.0, center_y), Vec2::splat(34.0));
        let shield_rect = Rect::from_center_size(Pos2::new(downloads_rect.left() - 19.0, center_y), Vec2::splat(34.0));
        let private_rect = Rect::from_center_size(Pos2::new(shield_rect.left() - 42.0, center_y), Vec2::new(68.0, 26.0));
        let addr_right = if self.private { private_rect.left() - 8.0 } else { shield_rect.left() - 8.0 };
        let addr_rect = Rect::from_min_max(Pos2::new(left + 152.0, ty + 6.0), Pos2::new(addr_right, ty + 6.0 + 38.0));

        // Address bar background.
        let focus_color = pal.accent_or_private(self.private);
        painter.rect_filled(addr_rect, cr(10.0), pal.surface_alt);
        painter.rect_stroke(
            addr_rect,
            cr(10.0),
            Stroke::new(if self.address_focused { 1.6 } else { 1.0 }, if self.address_focused { focus_color } else { pal.border }),
            StrokeKind::Inside,
        );
        let bar_resp = ui.interact(addr_rect, ui.id().with("address-bar-hit"), Sense::click());
        if bar_resp.clicked() && !self.address_focused {
            self.select_address_all = true;
            ctx.memory_mut(|m| m.request_focus(self.address_id));
        }
        if bar_resp.hovered() && !self.address_focused {
            ctx.set_cursor_icon(CursorIcon::Text);
        }

        // Leading icon inside the address bar.
        let lead_icon = {
            let typed = self.address_buf.trim();
            let parsed = if typed.is_empty() {
                Some(Icon::Search)
            } else if let Some(page) = InternalPage::from_input(typed) {
                Some(page_icon(page))
            } else if !self.address_dirty {
                match active_internal {
                    Some(page) => Some(page_icon(page)),
                    None if active_url.starts_with("https://") => Some(Icon::Lock),
                    None => Some(Icon::Info),
                }
            } else if typed.starts_with("https://") {
                Some(Icon::Lock)
            } else if typed.starts_with("http://") {
                Some(Icon::Info)
            } else if !typed.is_empty() && !typed.chars().any(char::is_whitespace) && typed.contains('.') {
                Some(Icon::Lock)
            } else {
                Some(Icon::Search)
            };
            parsed.unwrap_or(Icon::Search)
        };
        paint_icon(
            &painter,
            Rect::from_center_size(Pos2::new(addr_rect.left() + 19.0, addr_rect.center().y), Vec2::splat(15.0)),
            lead_icon,
            pal.muted,
            1.7,
        );

        // Address text input.
        if self.address_focus_requested {
            ctx.memory_mut(|m| m.request_focus(self.address_id));
            self.address_focus_requested = false;
        }
        if self.select_address_all && ctx.memory(|m| m.has_focus(self.address_id)) {
            let mut state = egui::widgets::text_edit::TextEditState::load(ctx, self.address_id).unwrap_or_default();
            let len = self.address_buf.chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(len),
            )));
            state.store(ctx, self.address_id);
            self.select_address_all = false;
        }
        let text_rect = Rect::from_min_max(
            Pos2::new(addr_rect.left() + 36.0, addr_rect.top() + 4.0),
            Pos2::new(addr_rect.right() - 60.0, addr_rect.bottom() - 4.0),
        );
        let hint = if self.private {
            "Search privately or enter an address"
        } else {
            "Search or enter an address"
        };
        let text_resp = ui
            .scope_builder(
                UiBuilder::new().max_rect(text_rect).layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.address_buf)
                            .id(self.address_id)
                            .frame(false)
                            .font(ui_font(14.5))
                            .text_color(pal.text)
                            .hint_text(RichText::new(hint).color(pal.faint))
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(0, 2)),
                    )
                },
            )
            .inner;
        if text_resp.changed() {
            self.address_dirty = true;
            self.selected_suggestion = 0;
        }
        let focused_now = text_resp.has_focus() || ctx.memory(|m| m.has_focus(self.address_id));
        if focused_now {
            if !self.address_focused {
                self.address_dirty = false;
                self.address_focused = true;
                self.address_tab = active_id;
                self.select_address_all = true;
                ctx.memory_mut(|m| m.request_focus(self.address_id));
            }
            self.refresh_suggestions();
        } else if self.address_focused {
            self.address_focused = false;
            self.selected_suggestion = 0;
            self.focus_page_next = true;
        }

        // Bookmark star inside the address bar. The bookmark list is kept in
        // memory, so this avoids a database query on every frame.
        let bookmarked = active_external && self.bookmark_items.iter().any(|b| b.url == active_url);
        let star_rect = Rect::from_center_size(Pos2::new(addr_rect.right() - 24.0, addr_rect.center().y), Vec2::new(28.0, 28.0));
        let star_resp = ui.interact(star_rect, ui.id().with("addr-star"), Sense::click());
        if star_resp.hovered() && active_external {
            painter.rect_filled(star_rect, cr(7.0), pal.hover);
        }
        paint_icon(
            &painter,
            Rect::from_center_size(star_rect.center(), Vec2::splat(17.0)),
            if bookmarked { Icon::StarFilled } else { Icon::Star },
            if !active_external {
                pal.faint
            } else if bookmarked {
                pal.accent
            } else if star_resp.hovered() {
                pal.text
            } else {
                pal.muted
            },
            1.7,
        );
        if star_resp
            .on_hover_text(if bookmarked { "Remove bookmark (Ctrl+D)" } else { "Bookmark this page (Ctrl+D)" })
            .clicked()
            && active_external
        {
            self.handle_action(Action::ToggleBookmark, ctx);
        }

        // Shield button with blocked count.
        let shield_info = {
            let host = site_key(&active_url);
            let guard = self.blocker_shared.lock().ok();
            let (global, site_on, count) = match &guard {
                Some(g) => (
                    g.enabled,
                    g.enabled && active_external && !g.disabled_hosts.contains(&host),
                    if active_external { g.blocked_by_tab.get(&active_id).copied().unwrap_or(0) } else { 0 },
                ),
                None => (false, false, 0),
            };
            (global, site_on, count)
        };
        let shield_enabled = active_external;
        let shield_resp = ui.interact(shield_rect, ui.id().with("shield-btn"), Sense::click());
        let shield_hovered = shield_resp.hovered() && shield_enabled;
        let shield_open = self.menu == Some(Menu::Site);
        if shield_hovered || shield_open {
            painter.rect_filled(shield_rect, cr(8.0), pal.hover);
        }
        let shield_color = if !shield_enabled {
            pal.faint
        } else if shield_info.1 {
            focus_color
        } else {
            pal.muted
        };
        paint_icon(
            &painter,
            Rect::from_center_size(shield_rect.center(), Vec2::splat(19.0)),
            if shield_info.1 { Icon::ShieldCheck } else { Icon::ShieldOff },
            shield_color,
            1.8,
        );
        if shield_info.2 > 0 && shield_enabled {
            let label = if shield_info.2 > 99 { "99+".to_string() } else { shield_info.2.to_string() };
            let badge_w = 11.0 + label.len() as f32 * 5.6;
            let badge = Rect::from_center_size(Pos2::new(shield_rect.right() - 2.0 - badge_w / 2.0, shield_rect.top() + 5.0), Vec2::new(badge_w, 14.0));
            painter.rect_filled(badge, cr(7.0), focus_color);
            painter.text(badge.center(), Align2::CENTER_CENTER, label, ui_font(9.5), if self.private { Color32::WHITE } else { pal.on_accent });
        }
        if shield_resp
            .on_hover_text(if !shield_enabled {
                "Vesper Shield works on web pages".to_string()
            } else if shield_info.1 {
                format!("Vesper Shield: {} requests blocked on this tab", shield_info.2)
            } else if !shield_info.0 {
                "Vesper Shield is off. Click to manage this site.".to_string()
            } else {
                "Vesper Shield is off for this site. Click to manage.".to_string()
            })
            .clicked()
            && shield_enabled
        {
            self.menu = if self.menu == Some(Menu::Site) { None } else { Some(Menu::Site) };
            if self.menu.is_none() {
                self.focus_page_next = true;
            }
        }
        self.rect_shield_btn = shield_rect;

        if icon_button(ui, downloads_rect, Icon::Download, &pal, true, "toolbar-downloads")
            .on_hover_text("Downloads (Ctrl+J)")
            .clicked()
        {
            self.handle_action(Action::OpenDownloads, ctx);
        }

        let menu_open = self.menu == Some(Menu::Main);
        let menu_resp = ui.interact(menu_rect, ui.id().with("main-menu-btn"), Sense::click());
        if menu_resp.hovered() || menu_open {
            painter.rect_filled(menu_rect, cr(8.0), pal.hover);
        }
        paint_icon(
            &painter,
            Rect::from_center_size(menu_rect.center(), Vec2::splat(19.0)),
            Icon::More,
            if menu_resp.hovered() || menu_open { pal.text } else { pal.muted },
            1.9,
        );
        if menu_resp.on_hover_text("Menu").clicked() {
            self.menu = if menu_open { None } else { Some(Menu::Main) };
            if self.menu.is_none() {
                self.focus_page_next = true;
            }
        }
        self.rect_main_btn = menu_rect;

        if self.private {
            painter.rect_filled(private_rect, cr(13.0), pal.private_soft);
            paint_icon(
                &painter,
                Rect::from_center_size(Pos2::new(private_rect.left() + 17.0, private_rect.center().y), Vec2::splat(15.0)),
                Icon::Private,
                pal.private,
                1.7,
            );
            painter.text(
                Pos2::new(private_rect.left() + 29.0, private_rect.center().y),
                Align2::LEFT_CENTER,
                "Private",
                ui_font(12.0),
                pal.private,
            );
        }

        // --- Bookmarks bar ---
        if bookmarks_h > 0.0 {
            let bar_rect = Rect::from_min_max(Pos2::new(left, top + tabbar_h + toolbar_h), Pos2::new(right, top + chrome_h));
            painter.rect_filled(bar_rect, 0.0, pal.chrome);
            painter.line_segment(
                [Pos2::new(left, bar_rect.bottom()), Pos2::new(right, bar_rect.bottom())],
                Stroke::new(1.0, pal.border_soft),
            );
            let inner = Rect::from_min_max(Pos2::new(left + 10.0, bar_rect.top() + 3.0), Pos2::new(right - 10.0, bar_rect.bottom() - 3.0));
            let mut open_url: Option<String> = None;
            {
                let items = &self.bookmark_items;
                ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.set_clip_rect(inner);
                    ScrollArea::horizontal()
                        .id_salt("vesper-bookmarks-bar")
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for b in items {
                                    if let Some(url) = paint_bookmark_chip(ui, b, &pal) {
                                        open_url = Some(url);
                                    }
                                }
                            });
                        });
                });
            }
            if let Some(url) = open_url {
                self.navigate_active_to(&url, ctx);
            }
        }

        // --- Page loading bar ---
        // A glowing accent-colored bar under the toolbar whose length follows
        // real page load progress: it starts short, creeps forward while
        // waiting, jumps when the response arrives and when the DOM is parsed,
        // fills to the end when loading finishes, then fades out.
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);
        let active_state = self.tabs.get(self.active).map(|t| {
            let loading = t.loading && t.is_external() && t.crashed.is_none();
            let titled = t.title_url.as_deref() == Some(t.url.as_str());
            (t.id, loading, titled)
        });
        let active_id = active_state.map(|(id, _, _)| id);
        let loading = active_state.map(|(_, l, _)| l).unwrap_or(false);
        if loading {
            if self.load_bar_tab != active_id {
                // Switched to a tab that is already loading. If its title has
                // arrived, the DOM is ready, so start further along.
                let titled = active_state.map(|(_, _, t)| t).unwrap_or(false);
                self.load_bar_tab = active_id;
                if titled {
                    self.load_bar_stage = LoadStage::Interactive;
                    self.load_bar_progress = 0.62;
                } else {
                    self.load_bar_stage = LoadStage::Requesting;
                    self.load_bar_progress = 0.08;
                }
            } else if self.load_bar_stage == LoadStage::Done {
                // A new navigation began while the previous bar was finishing.
                self.load_bar_stage = LoadStage::Requesting;
                self.load_bar_progress = 0.08;
            }
        }
        let tracking = loading && self.load_bar_tab == active_id;
        if tracking {
            self.load_bar_alpha += (1.0 - self.load_bar_alpha) * (1.0 - (-18.0 * dt).exp());
            let (cap, rate) = match self.load_bar_stage {
                LoadStage::Requesting => (0.28, 1.1),
                LoadStage::Loading => (0.72, 1.6),
                LoadStage::Interactive => (0.94, 1.9),
                LoadStage::Done => (1.0, 14.0),
            };
            self.load_bar_progress += (cap - self.load_bar_progress) * (1.0 - (-rate * dt).exp());
        } else if self.load_bar_alpha > 0.0 {
            if self.load_bar_stage == LoadStage::Done {
                // Load finished: run to the end of the track, then fade out.
                self.load_bar_progress += (1.0 - self.load_bar_progress) * (1.0 - (-14.0 * dt).exp());
                if self.load_bar_progress >= 0.995 {
                    self.load_bar_progress = 1.0;
                    self.load_bar_alpha += (0.0 - self.load_bar_alpha) * (1.0 - (-9.0 * dt).exp());
                }
            } else {
                // Stopped, crashed, or the tab changed: fade from where it is.
                self.load_bar_alpha += (0.0 - self.load_bar_alpha) * (1.0 - (-10.0 * dt).exp());
            }
        }
        if !tracking && self.load_bar_alpha < 0.01 {
            self.load_bar_alpha = 0.0;
            self.load_bar_progress = 0.0;
            self.load_bar_tab = None;
            self.load_bar_stage = LoadStage::Requesting;
        }
        if self.load_bar_alpha > 0.001 {
            let line_y = top + tabbar_h + toolbar_h;
            let track = Rect::from_min_max(Pos2::new(left, line_y - 4.0), Pos2::new(right, line_y - 1.0));
            let time = ctx.input(|i| i.time) as f32;
            let accent = pal.accent_or_private(self.private);
            theme::paint_loading_bar(&painter, track, self.load_bar_progress, time, self.load_bar_alpha, accent);
        }
        if tracking || self.load_bar_alpha > 0.001 {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    // ------------------------------------------------------------------
    // Overlays: suggestions, menus, dialogs, toast
    // ------------------------------------------------------------------

    fn draw_suggestions_overlay(&mut self, ctx: &egui::Context, full: Rect) {
        if !self.address_focused {
            return;
        }
        let width = 720.0_f32.min((full.width() - 24.0).max(320.0));
        let x = (self.content_rect.left() + 152.0).min(full.right() - width - 12.0).max(full.left() + 12.0);
        let y = self.chrome_bottom + 6.0;
        if self.suggestions.is_empty() {
            if !self.address_buf.trim().is_empty() {
                return;
            }
            let pos = Pos2::new(x, y);
            egui::Area::new(Id::new("vesper-suggest-empty"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(self.pal.raised)
                        .stroke(Stroke::new(1.0, self.pal.border))
                        .corner_radius(cr(12.0))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(360.0);
                            ui.horizontal(|ui| {
                                paint_icon(ui.painter(), Rect::from_min_size(ui.cursor().min, Vec2::splat(16.0)), Icon::Search, self.pal.muted, 1.7);
                                ui.add_space(22.0);
                                ui.label(RichText::new("Type to search or enter a web address").font(ui_font(13.0)).color(self.pal.muted));
                            });
                        });
                });
            return;
        }

        // Move the list out instead of cloning it every frame while typing.
        let suggestions = std::mem::take(&mut self.suggestions);
        let mut clicked: Option<usize> = None;
        let mut hovered: Option<usize> = None;
        let row_h = 50.0;
        let height = 12.0 + row_h * suggestions.len() as f32;
        let max_height = (full.bottom() - y - 24.0).max(120.0);
        let visible_rows = ((max_height - 12.0) / row_h).floor().max(1.0) as usize;
        let pal = self.pal;
        let selected = self.selected_suggestion.min(suggestions.len() - 1);
        let area = egui::Area::new(Id::new("vesper-suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.raised)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(cr(12.0))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(width - 12.0);
                        ScrollArea::vertical()
                            .id_salt("vesper-suggest-scroll")
                            .max_height(height.min(max_height) - 12.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for (i, s) in suggestions.iter().enumerate() {
                                    if i >= visible_rows && i > selected {
                                        continue;
                                    }
                                    let row = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                                    let rect = row.0;
                                    let resp = row.1;
                                    if resp.hovered() {
                                        hovered = Some(i);
                                    }
                                    let active = i == selected || resp.hovered();
                                    if active {
                                        ui.painter().rect_filled(rect, cr(8.0), pal.hover);
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 10.0), Vec2::new(3.0, rect.height() - 20.0)),
                                            cr(1.5),
                                            pal.accent_or_private(self.private),
                                        );
                                    }
                                    let tile = Rect::from_center_size(Pos2::new(rect.left() + 30.0, rect.center().y), Vec2::new(30.0, 30.0));
                                    let tile_bg = if s.is_search {
                                        pal.accent_or_private(self.private)
                                    } else {
                                        pal.surface_alt
                                    };
                                    ui.painter().rect_filled(tile, cr(8.0), tile_bg);
                                    paint_icon(
                                        ui.painter(),
                                        Rect::from_center_size(tile.center(), Vec2::splat(16.0)),
                                        s.icon,
                                        if s.is_search { if self.private { Color32::WHITE } else { pal.on_accent } } else { pal.muted },
                                        1.8,
                                    );
                                    let text_left = rect.left() + 56.0;
                                    let text_w = rect.width() - 66.0;
                                    paint_text_clipped(
                                        ui.painter(),
                                        Rect::from_min_max(Pos2::new(text_left, rect.top() + 7.0), Pos2::new(text_left + text_w, rect.top() + 26.0)),
                                        &s.title,
                                        ui_font(14.0),
                                        pal.text,
                                        Align2::LEFT_CENTER,
                                    );
                                    paint_text_clipped(
                                        ui.painter(),
                                        Rect::from_min_max(Pos2::new(text_left, rect.top() + 26.0), Pos2::new(text_left + text_w, rect.top() + 44.0)),
                                        &s.detail,
                                        ui_font(12.0),
                                        pal.muted,
                                        Align2::LEFT_CENTER,
                                    );
                                    if resp.clicked() {
                                        clicked = Some(i);
                                    }
                                }
                            });
                    });
            });
        self.popup_rect = area.response.rect;
        self.suggestions = suggestions;
        if let Some(i) = hovered {
            self.selected_suggestion = i;
        }
        if let Some(i) = clicked {
            if let Some(s) = self.suggestions.get(i) {
                let value = s.value.clone();
                self.navigate_active_to(&value, ctx);
            }
        }
    }

    fn draw_menu(&mut self, ctx: &egui::Context, full: Rect) {
        let Some(menu) = self.menu.clone() else { return };
        let pal = self.pal;
        let mut action: Option<Action> = None;
        let mut close = false;
        let mut duplicate: Option<String> = None;
        let mut reload_index: Option<usize> = None;
        let mut toggle_site: Option<bool> = None;

        let (pos, width) = match &menu {
            Menu::Main => {
                let x = (self.rect_main_btn.right() - 276.0).max(full.left() + 8.0);
                (Pos2::new(x, self.rect_main_btn.bottom() + 6.0), 276.0)
            }
            Menu::Site => {
                let x = (self.rect_shield_btn.center().x - 165.0).clamp(full.left() + 8.0, full.right() - 338.0);
                (Pos2::new(x, self.rect_shield_btn.bottom() + 12.0), 330.0)
            }
            Menu::Tab { index, pos } => {
                let x = pos.x.clamp(full.left() + 8.0, full.right() - 230.0);
                let y = (pos.y + 8.0).min(full.bottom() - 260.0).max(self.chrome_bottom);
                let _ = index;
                (Pos2::new(x, y), 224.0)
            }
        };

        let area = egui::Area::new(Id::new("vesper-popup-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.raised)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(cr(12.0))
                    .inner_margin(Margin::same(7))
                    .show(ui, |ui| {
                        ui.set_width(width - 14.0);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        match &menu {
                            Menu::Main => {
                                ui.horizontal(|ui| {
                                    ui.add_space(6.0);
                                    paint_logo(ui.painter(), Rect::from_min_size(ui.cursor().min + Vec2::new(0.0, 3.0), Vec2::splat(22.0)));
                                    ui.add_space(24.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Vesper").font(theme::bold_font(15.0)).color(pal.text));
                                        ui.label(RichText::new(if self.private { "Private window" } else { "A calmer way to browse" }).font(ui_font(11.5)).color(pal.muted));
                                    });
                                    let _ = ui.allocate_exact_size(Vec2::new(1.0, 32.0), Sense::hover());
                                });
                                separator(ui, &pal);
                                if menu_item(ui, &pal, "New tab", "Ctrl+T", Icon::Plus, false) {
                                    action = Some(Action::NewTab);
                                    close = true;
                                }
                                if menu_item(ui, &pal, "New private window", "Ctrl+Shift+N", Icon::Private, false) {
                                    action = Some(Action::NewPrivateWindow);
                                    close = true;
                                }
                                separator(ui, &pal);
                                if menu_item(ui, &pal, "History", "Ctrl+H", Icon::Clock, false) {
                                    action = Some(Action::OpenHistory);
                                    close = true;
                                }
                                if menu_item(ui, &pal, "Bookmarks", "Ctrl+Shift+O", Icon::Bookmark, false) {
                                    action = Some(Action::OpenBookmarks);
                                    close = true;
                                }
                                if menu_item(ui, &pal, "Downloads", "Ctrl+J", Icon::Download, false) {
                                    action = Some(Action::OpenDownloads);
                                    close = true;
                                }
                                separator(ui, &pal);
                                if menu_item(ui, &pal, "Clear browsing data…", "Ctrl+Shift+Del", Icon::Trash, false) {
                                    action = Some(Action::ClearData);
                                    close = true;
                                }
                                if menu_item(ui, &pal, "Settings", "Ctrl+,", Icon::Sliders, false) {
                                    action = Some(Action::OpenSettings);
                                    close = true;
                                }
                                separator(ui, &pal);
                                if menu_item(ui, &pal, "Print…", "Ctrl+P", Icon::Print, false) {
                                    action = Some(Action::Print);
                                    close = true;
                                }
                            }
                            Menu::Site => {
                                ui.horizontal(|ui| {
                                    ui.add_space(6.0);
                                    paint_icon(ui.painter(), Rect::from_min_size(ui.cursor().min + Vec2::new(0.0, 2.0), Vec2::splat(20.0)), Icon::ShieldCheck, pal.accent_or_private(self.private), 1.9);
                                    ui.add_space(26.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Vesper Shield").font(theme::bold_font(15.0)).color(pal.text));
                                        let active_url = self.tabs.get(self.active).map(|t| t.url.clone()).unwrap_or_default();
                                        ui.label(RichText::new(pretty_host(&active_url)).font(ui_font(12.0)).color(pal.muted));
                                    });
                                });
                                separator(ui, &pal);
                                let active_tab = self.tabs.get(self.active);
                                let active_id = active_tab.map(|t| t.id).unwrap_or(0);
                                let active_url = active_tab.map(|t| t.url.clone()).unwrap_or_default();
                                let host = site_key(&active_url);
                                let (global_on, site_on, count) = {
                                    match self.blocker_shared.lock() {
                                        Ok(g) => (
                                            g.enabled,
                                            !g.disabled_hosts.contains(&host),
                                            g.blocked_by_tab.get(&active_id).copied().unwrap_or(0),
                                        ),
                                        Err(_) => (false, false, 0),
                                    }
                                };
                                let (_, toggle_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::hover());
                                ui.painter().rect_filled(toggle_resp.rect, cr(8.0), pal.surface_alt);
                                ui.painter().text(
                                    Pos2::new(toggle_resp.rect.left() + 12.0, toggle_resp.rect.center().y),
                                    Align2::LEFT_CENTER,
                                    "Block ads & trackers on this site",
                                    ui_font(13.0),
                                    if global_on { pal.text } else { pal.faint },
                                );
                                let sw = toggle_switch(ui, toggle_resp.rect, global_on && site_on, &pal, "site-shield-toggle", global_on, self.private);
                                if sw {
                                    toggle_site = Some(!site_on);
                                }
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(12.0);
                                    ui.label(RichText::new(format!("{count} requests blocked on this page")).font(ui_font(12.0)).color(pal.muted));
                                });
                                ui.horizontal(|ui| {
                                    ui.add_space(12.0);
                                    ui.label(RichText::new(if global_on { "Shield is active for this window." } else { "Shield is off in Settings." }).font(ui_font(11.5)).color(pal.faint));
                                });
                                separator(ui, &pal);
                                if menu_item(ui, &pal, "Shield settings", "", Icon::Sliders, false) {
                                    action = Some(Action::OpenSettings);
                                    close = true;
                                }
                            }
                            Menu::Tab { index, .. } => {
                                let tab = self.tabs.get(*index);
                                if menu_item(ui, &pal, "Reload", "", Icon::Reload, false) {
                                    reload_index = Some(*index);
                                    close = true;
                                }
                                if menu_item(ui, &pal, "Duplicate", "", Icon::External, false) {
                                    duplicate = tab.map(|t| t.url.clone());
                                    close = true;
                                }
                                separator(ui, &pal);
                                if menu_item(ui, &pal, "Close tab", "Ctrl+W", Icon::Close, false) {
                                    action = Some(Action::CloseTab);
                                    close = true;
                                }
                                if menu_item(ui, &pal, "New tab", "Ctrl+T", Icon::Plus, false) {
                                    action = Some(Action::NewTab);
                                    close = true;
                                }
                            }
                        }
                    });
            });
        self.popup_rect = area.response.rect;

        // Close when the pointer clicks outside the popup and its trigger.
        if let Some(pointer) = ctx.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None }) {
            let on_trigger = self.rect_main_btn.contains(pointer) || self.rect_shield_btn.contains(pointer);
            if !self.popup_rect.contains(pointer) && !on_trigger {
                close = true;
                self.focus_page_next = true;
            }
        }

        if let Some(enable) = toggle_site {
            self.set_site_exception(enable, ctx);
            // Keep the site panel open so the new state is visible.
            close = false;
        }
        if let Some(url) = duplicate {
            self.create_tab(&url, None, true, Some(ctx));
        }
        if let Some(index) = reload_index {
            self.activate_tab(index, ctx);
            self.reload_active(true, ctx);
        }
        if let Some(action) = action {
            match (action, &menu) {
                (Action::CloseTab, Menu::Tab { index, .. }) => {
                    let idx = *index;
                    self.menu = None;
                    self.close_tab(idx, ctx);
                }
                _ => {
                    self.menu = None;
                    self.handle_action(action, ctx);
                }
            }
        }
        if close {
            self.menu = None;
            if !self.address_focused {
                self.focus_page_next = true;
            }
        }
    }

    fn set_site_exception(&mut self, enable_blocking: bool, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        if !tab.is_external() {
            return;
        }
        let host = site_key(&tab.url);
        if host.is_empty() {
            return;
        }
        if enable_blocking {
            self.settings.site_exceptions.retain(|h| h != &host);
        } else if !self.settings.site_exceptions.contains(&host) {
            self.settings.site_exceptions.push(host.clone());
        }
        if let Ok(mut guard) = self.blocker_shared.lock() {
            guard.enabled = self.settings.adblock_enabled;
            guard.disabled_hosts.clear();
            for h in &self.settings.site_exceptions {
                guard.disabled_hosts.insert(h.clone());
            }
        }
        self.mark_settings_dirty();
        self.reload_active(true, ctx);
        self.set_toast(
            if enable_blocking {
                format!("Shield on for {host}")
            } else {
                format!("Shield off for {host}")
            },
            ctx,
        );
    }

    fn draw_clear_dialog(&mut self, ctx: &egui::Context, full: Rect) {
        if !self.clear_dialog {
            return;
        }
        let pal = self.pal;
        modal_backdrop(ctx, full, &pal);
        let mut cancel = false;
        let mut confirm = false;
        let mut toggles: [bool; 3] = [self.clear_history, self.clear_cookies, self.clear_downloads];
        egui::Window::new("clear-data")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(cr(16.0)).inner_margin(Margin::same(24)))
            .min_width(430.0).max_width(430.0)
            .show(ctx, |ui| {
                ui.set_width(430.0);
                ui.label(RichText::new("Clear browsing data").font(theme::bold_font(20.0)).color(pal.text));
                ui.add_space(4.0);
                ui.label(RichText::new(if self.private {
                    "This clears data for this private window. Your normal browsing data is not touched."
                } else {
                    "Choose what Vesper should remove from this computer. This cannot be undone."
                }).font(ui_font(13.0)).color(pal.muted));
                ui.add_space(14.0);
                let labels = [
                    ("Browsing history", "Sites you visited in normal windows"),
                    ("Cookies, site data and cache", "Sign-ins, saved site data and cached files"),
                    ("Downloads list", "Download records only. Files stay in Downloads."),
                ];
                for i in 0..3 {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::click());
                    let hovered = resp.hovered();
                    if hovered {
                        ui.painter().rect_filled(rect, cr(9.0), pal.hover);
                    }
                    let box_rect = Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(18.0));
                    ui.painter().rect_stroke(box_rect, cr(5.0), Stroke::new(1.5, if toggles[i] { pal.accent } else { pal.border }), StrokeKind::Inside);
                    if toggles[i] {
                        ui.painter().rect_filled(box_rect.shrink(1.5), cr(4.0), pal.accent);
                        paint_icon(ui.painter(), box_rect.shrink(3.0), Icon::Check, pal.on_accent, 2.1);
                    }
                    ui.painter().text(Pos2::new(rect.left() + 40.0, rect.center().y - 9.0), Align2::LEFT_CENTER, labels[i].0, ui_font(13.5), pal.text);
                    ui.painter().text(Pos2::new(rect.left() + 40.0, rect.center().y + 10.0), Align2::LEFT_CENTER, labels[i].1, ui_font(11.5), pal.muted);
                    if resp.clicked() {
                        toggles[i] = !toggles[i];
                    }
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 220.0).max(0.0));
                    let cancel_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(88.0, 36.0));
                    if theme::ghost_button(ui, cancel_rect, "Cancel", None, &pal, "clear-data-cancel") {
                        cancel = true;
                    }
                    ui.add_space(88.0 + 8.0);
                    let confirm_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(124.0, 36.0));
                    if theme::primary_button(ui, confirm_rect, "Clear data", None, &pal, "clear-data-confirm") {
                        confirm = true;
                    }
                    ui.add_space(124.0);
                });
            });
        self.clear_history = toggles[0];
        self.clear_cookies = toggles[1];
        self.clear_downloads = toggles[2];
        if cancel {
            self.clear_dialog = false;
            self.focus_page_next = true;
        }
        if confirm {
            self.clear_dialog = false;
            self.perform_clear_data(ctx);
        }
    }

    fn perform_clear_data(&mut self, ctx: &egui::Context) {
        let mut cleared_any = false;
        if self.clear_history {
            if let Err(e) = self.db.clear_history() {
                self.set_toast(e, ctx);
            } else {
                self.history_dirty = true;
                self.suggestions_version = self.suggestions_version.wrapping_add(1);
                cleared_any = true;
            }
        }
        if self.clear_downloads {
            if let Err(e) = self.db.clear_downloads() {
                self.set_toast(e, ctx);
            } else {
                self.downloads_dirty = true;
                cleared_any = true;
            }
        }
        if self.clear_cookies {
            self.commands.push(AppCommand::ClearWebData);
            cleared_any = true;
        }
        if cleared_any {
            self.set_toast("Browsing data cleared", ctx);
        }
        self.focus_page_next = true;
    }

    fn draw_confirm(&mut self, ctx: &egui::Context, full: Rect) {
        let Some(kind) = self.confirm else { return };
        let pal = self.pal;
        modal_backdrop(ctx, full, &pal);
        let (title, body, button) = match kind {
            ConfirmKind::ClearHistory => ("Clear all history?", "Every page in your history will be removed. Bookmarks and settings stay.", "Clear history"),
            ConfirmKind::ClearDownloads => ("Clear downloads list?", "Download records will be removed. The files stay in your Downloads folder.", "Clear list"),
        };
        let mut cancel = false;
        let mut confirm = false;
        egui::Window::new("vesper-confirm")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(cr(16.0)).inner_margin(Margin::same(24)))
            .min_width(400.0).max_width(400.0)
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(RichText::new(title).font(theme::bold_font(19.0)).color(pal.text));
                ui.add_space(6.0);
                ui.label(RichText::new(body).font(ui_font(13.0)).color(pal.muted));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    let cancel_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(88.0, 36.0));
                    if theme::ghost_button(ui, cancel_rect, "Cancel", None, &pal, "confirm-cancel") {
                        cancel = true;
                    }
                    ui.add_space(88.0 + 8.0);
                    let ok_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(132.0, 36.0));
                    if theme::primary_button(ui, ok_rect, button, None, &pal, "confirm-ok") {
                        confirm = true;
                    }
                    ui.add_space(132.0);
                });
            });
        if cancel {
            self.confirm = None;
            self.focus_page_next = true;
        }
        if confirm {
            match kind {
                ConfirmKind::ClearHistory => {
                    match self.db.clear_history() {
                        Ok(()) => {
                            self.history_dirty = true;
                            self.suggestions_version = self.suggestions_version.wrapping_add(1);
                            self.set_toast("History cleared", ctx);
                        }
                        Err(e) => self.set_toast(e, ctx),
                    }
                }
                ConfirmKind::ClearDownloads => {
                    match self.db.clear_downloads() {
                        Ok(()) => {
                            self.downloads_dirty = true;
                            self.set_toast("Downloads list cleared", ctx);
                        }
                        Err(e) => self.set_toast(e, ctx),
                    }
                }
            }
            self.confirm = None;
            self.focus_page_next = true;
        }
    }

    fn draw_toast(&mut self, ctx: &egui::Context, full: Rect) {
        let Some((message, until)) = self.toast.clone() else { return };
        if ctx.input(|i| i.time) >= until {
            self.toast = None;
            return;
        }
        let pal = self.pal;
        let galley = ctx.fonts_mut(|f| f.layout_no_wrap(message.clone(), ui_font(13.0), pal.text));
        let w = (galley.size().x + 44.0).min(full.width() - 40.0);
        let pos = Pos2::new(full.center().x - w / 2.0, full.bottom() - 52.0);
        egui::Area::new(Id::new("vesper-toast"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(if pal.is_dark { Color32::from_rgb(36, 41, 63) } else { Color32::from_rgb(35, 31, 44) })
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(cr(10.0))
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(message).font(ui_font(13.0)).color(if pal.is_dark { pal.text } else { Color32::from_rgb(250, 248, 244) }));
                    });
            });
    }

    fn handle_global_clicks(&mut self, ctx: &egui::Context) {
        // Clicking the empty page area must return keyboard focus to the page.
        if !self.address_focused && self.menu.is_none() && !self.clear_dialog && self.confirm.is_none() && self.suggestions.is_empty() {
            // Nothing to do; kept as a hook for future overlays.
            let _ = ctx;
        }
    }
}

impl eframe::App for BrowserApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.apply_theme(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_settings_now();
            self.save_session_now();
        }

        // Focus requested when a New Tab page became active last frame. Doing
        // this before anything else means the very next frame is already
        // focused and ready for typing.
        if self.focus_address_pending {
            self.focus_address_pending = false;
            if self.tabs.get(self.active).and_then(|t| t.internal()) == Some(InternalPage::NewTab) {
                self.focus_address(ctx);
            }
        }

        self.drain_events(ctx);
        self.handle_shortcuts(ctx);
        self.handle_address_keys(ctx);
        self.ensure_data();
        self.update_plus_navigation(ctx);

        let overlay_before = self.overlay_active();
        let mut submitted_modal = false;

        egui::CentralPanel::default()
            .frame(Frame::new().fill(self.pal.bg).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                self.draw_chrome(ui, ctx, full);
                let content = self.content_rect;
                let pal = self.pal;

                // Page area.
                let Some(tab) = self.tabs.get(self.active) else { return };
                if let Some(page) = tab.internal() {
                    match page {
                        InternalPage::NewTab => self.page_new_tab(ui, ctx, content, &pal),
                        InternalPage::History => self.page_history(ui, ctx, content, &pal),
                        InternalPage::Bookmarks => self.page_bookmarks(ui, ctx, content, &pal),
                        InternalPage::Downloads => self.page_downloads(ui, ctx, content, &pal),
                        InternalPage::Settings => self.page_settings(ui, ctx, content, &pal),
                    }
                } else {
                    let crashed = tab.crashed.clone();
                    let has_webview = tab.webview.is_some();
                    let loading = tab.loading;
                    let url = tab.url.clone();
                    let title = tab.title.clone();
                    if let Some(reason) = crashed {
                        self.page_crashed(ui, ctx, content, &pal, &reason, &url, &title);
                    } else if !overlay_before && !has_webview {
                        self.page_loading(ui, content, &pal, &title, &url, loading);
                    }
                }
            });

        // Overlays above the page.
        self.draw_suggestions_overlay(ctx, self.content_rect.expand2(Vec2::new(0.0, 600.0)));
        let full = ctx.content_rect();
        if self.menu.is_some() {
            self.draw_menu(ctx, full);
        }
        if self.clear_dialog {
            self.draw_clear_dialog(ctx, full);
            submitted_modal = true;
        }
        if self.confirm.is_some() {
            self.draw_confirm(ctx, full);
            submitted_modal = true;
        }
        self.draw_toast(ctx, full);

        let overlay = self.overlay_active();
        let _ = submitted_modal;
        self.run_commands(frame, ctx);
        self.sync_active_webview(frame, ctx, overlay);
        self.handle_global_clicks(ctx);
        self.persist_if_due(ctx);
    }
}

impl Drop for BrowserApp {
    fn drop(&mut self) {
        for tab in &mut self.tabs {
            tab.webview = None;
        }
        self.save_settings_now();
        if !self.private {
            self.save_session_now();
            let _ = self.db.checkpoint();
        }
        if let Some(dir) = self.paths.private_dir.clone() {
            // Page engine helper processes can keep profile files locked for a
            // short time after the window closes. Retry so the private
            // profile is removed instead of being left on disk.
            for attempt in 0..40 {
                if !dir.exists() {
                    break;
                }
                let _ = std::fs::remove_dir_all(&dir);
                if !dir.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(125 + attempt * 10));
            }
        }
    }
}

impl BrowserApp {
    pub(crate) fn overlay_active(&self) -> bool {
        self.address_focused || self.menu.is_some() || self.clear_dialog || self.confirm.is_some()
    }

    pub(crate) fn open_confirm(&mut self, kind: ConfirmKind) {
        self.confirm = Some(kind);
        self.menu = None;
    }
}

// ----------------------------------------------------------------------
// Shared helpers
// ----------------------------------------------------------------------

fn webview_rect(bounds: Rect) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(bounds.left() as f64, bounds.top() as f64).into(),
        size: wry::dpi::LogicalSize::new(bounds.width().max(1.0) as f64, bounds.height().max(1.0) as f64).into(),
    }
}

pub(crate) fn page_icon(page: InternalPage) -> Icon {
    match page {
        InternalPage::NewTab => Icon::Plus,
        InternalPage::History => Icon::Clock,
        InternalPage::Bookmarks => Icon::Bookmark,
        InternalPage::Downloads => Icon::Download,
        InternalPage::Settings => Icon::Sliders,
    }
}

fn paint_tab(ui: &mut Ui, tab: &Tab, idx: usize, is_active: bool, width: f32, pal: &Palette, scroll_into_view: bool, private: bool) -> (Rect, TabHit) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    if is_active && scroll_into_view {
        ui.scroll_to_rect(rect, Some(Align::Center));
    }
    let active_color = pal.accent_or_private(private);
    if is_active {
        ui.painter().rect_filled(rect, cr(10.0), pal.surface_alt);
        ui.painter().rect_stroke(rect, cr(10.0), Stroke::new(1.0, pal.border), StrokeKind::Inside);
        ui.painter().rect_filled(
            Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.bottom() - 2.5), Vec2::new((rect.width() - 28.0).max(4.0), 2.5)),
            cr(1.25),
            active_color,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, cr(10.0), pal.hover);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let tile_rect = Rect::from_center_size(Pos2::new(rect.left() + 22.0, rect.center().y), Vec2::new(18.0, 18.0));
    if let Some(page) = tab.internal() {
        if page == InternalPage::NewTab {
            // New Tab tabs carry the Vesper mark instead of the generic "+" icon.
            paint_logo(ui.painter(), Rect::from_center_size(tile_rect.center(), Vec2::splat(20.0)));
        } else {
            ui.painter().rect_filled(tile_rect, cr(5.0), active_color.gamma_multiply(0.22));
            paint_icon(ui.painter(), tile_rect.shrink(3.0), page_icon(page), pal.muted, 1.8);
        }
    } else {
        paint_site_tile_plain(ui.painter(), tile_rect, &tab.url, pal);
    }

    // contains_pointer (not hovered): once the close button is on top it takes
    // hover away from the tab body, which would make the button flicker away
    // on inactive tabs and drop clicks. Keep it visible while the pointer is
    // anywhere over the tab or its close button.
    let close_visible = is_active || resp.contains_pointer() || resp.is_pointer_button_down_on();
    let close_rect = Rect::from_center_size(Pos2::new(rect.right() - 19.0, rect.center().y), Vec2::new(22.0, 22.0));
    let title_right = if close_visible { close_rect.left() - 3.0 } else { rect.right() - 10.0 };
    let title_rect = Rect::from_min_max(Pos2::new(rect.left() + 37.0, rect.top() + 8.0), Pos2::new(title_right, rect.bottom() - 8.0));
    let title = if tab.title.trim().is_empty() { default_title(&tab.url) } else { tab.title.clone() };
    let title_color = if is_active { pal.text } else { pal.muted };
    paint_text_clipped(ui.painter(), title_rect, &title, ui_font(13.5), title_color, Align2::LEFT_CENTER);

    if tab.loading && !is_active {
        let dot = Pos2::new(rect.right() - 15.0, rect.top() + 12.0);
        ui.painter().circle_filled(dot, 2.6, pal.accent);
    }

    let mut closed = false;
    if close_visible {
        let c_resp = ui.interact(close_rect, ui.id().with(("tab-close", tab.id)), Sense::click());
        if c_resp.hovered() {
            ui.painter().rect_filled(close_rect, cr(7.0), pal.hover);
        }
        paint_icon(
            ui.painter(),
            Rect::from_center_size(close_rect.center(), Vec2::splat(13.0)),
            Icon::Close,
            if c_resp.hovered() { pal.text } else { pal.muted },
            1.7,
        );
        if c_resp.clicked() {
            closed = true;
        }
    }
    let _ = idx;
    let hit = TabHit {
        clicked: resp.clicked() && !closed,
        closed,
        context: resp.secondary_clicked(),
        middle: resp.middle_clicked(),
    };
    (rect, hit)
}

fn paint_site_tile_plain(painter: &egui::Painter, rect: Rect, url: &str, pal: &Palette) {
    theme::paint_site_tile(painter, rect, url, pal, false);
}

fn paint_bookmark_chip(ui: &mut Ui, b: &Bookmark, pal: &Palette) -> Option<String> {
    let font = ui_font(12.3);
    let galley = ui.painter().layout_no_wrap(b.title.clone(), font.clone(), pal.text);
    let text_w = galley.size().x.min(150.0);
    let w = text_w + 34.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, cr(6.0), pal.hover);
    }
    let tile = Rect::from_center_size(Pos2::new(rect.left() + 13.0, rect.center().y), Vec2::splat(14.0));
    theme::paint_site_tile(ui.painter(), tile, &b.url, pal, false);
    let text_rect = Rect::from_min_max(Pos2::new(rect.left() + 25.0, rect.top()), Pos2::new(rect.right() - 6.0, rect.bottom()));
    paint_text_clipped(ui.painter(), text_rect, &b.title, font, if resp.hovered() { pal.text } else { pal.muted }, Align2::LEFT_CENTER);
    if resp.clicked() {
        Some(b.url.clone())
    } else {
        None
    }
}

fn separator(ui: &mut Ui, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(rect.left() + 6.0, rect.center().y), Pos2::new(rect.right() - 6.0, rect.center().y)],
        Stroke::new(1.0, pal.border_soft),
    );
}

fn menu_item(ui: &mut Ui, pal: &Palette, label: &str, shortcut: &str, icon: Icon, danger: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter().rect_filled(rect, cr(7.0), if danger { pal.danger_soft } else { pal.hover });
    }
    let color = if danger && hovered { pal.danger } else if hovered { pal.text } else { pal.muted };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0)),
        icon,
        color,
        1.8,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        ui_font(13.3),
        if hovered { pal.text } else { color },
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            Pos2::new(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            ui_font(11.0),
            pal.faint,
        );
    }
    resp.clicked()
}

pub(crate) fn toggle_switch(ui: &Ui, rect: Rect, on: bool, pal: &Palette, id_salt: &str, enabled: bool, private: bool) -> bool {
    let sw = Rect::from_center_size(Pos2::new(rect.right() - 26.0, rect.center().y), Vec2::new(36.0, 20.0));
    let resp = ui.interact(sw, ui.id().with(id_salt), Sense::click());
    let fill = if !enabled {
        pal.border
    } else if on {
        pal.accent_or_private(private)
    } else {
        pal.border
    };
    ui.painter().rect_filled(sw, cr(10.0), fill);
    let knob_x = if on { sw.right() - 10.0 } else { sw.left() + 10.0 };
    ui.painter().circle_filled(Pos2::new(knob_x, sw.center().y), 7.0, if enabled { Color32::from_rgb(250, 248, 245) } else { pal.faint });
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.clicked() && enabled
}

fn modal_backdrop(ctx: &egui::Context, full: Rect, pal: &Palette) {
    egui::Area::new(Id::new("vesper-modal-backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(full.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(full.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(4, 5, 12, if pal.is_dark { 170 } else { 110 }));
        });
}

/// A rounded search box used on internal pages.
pub(crate) fn search_field(ui: &mut Ui, pal: &Palette, buf: &mut String, hint: &str, id_salt: &str) -> Response {
    let width = ui.available_width();
    let (rect, outer) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    ui.painter().rect_filled(rect, cr(9.0), pal.surface_alt);
    ui.painter().rect_stroke(rect, cr(9.0), Stroke::new(1.0, pal.border), StrokeKind::Inside);
    paint_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(15.0)),
        Icon::Search,
        pal.muted,
        1.7,
    );
    let text_rect = Rect::from_min_max(Pos2::new(rect.left() + 34.0, rect.top() + 4.0), Pos2::new(rect.right() - 10.0, rect.bottom() - 4.0));
    let input_id = Id::new(("vesper-search", id_salt));
    let resp = ui
        .scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add(
                TextEdit::singleline(buf)
                    .id(input_id)
                    .frame(false)
                    .font(ui_font(13.5))
                    .text_color(pal.text)
                    .hint_text(RichText::new(hint).color(pal.faint))
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(0, 2)),
            )
        })
        .inner;
    // Clicking the padding or the magnifier should focus the input too.
    if outer.clicked() {
        ui.memory_mut(|m| m.request_focus(input_id));
    }
    if outer.hovered() || resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }
    resp
}
