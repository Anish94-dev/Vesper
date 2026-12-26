use std::path::PathBuf;

/// Commands that come from a keyboard shortcut, a menu, or a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    NewPrivateWindow,
    CloseTab,
    ReopenClosedTab,
    FocusAddress,
    Reload,
    HardReload,
    Back,
    Forward,
    Home,
    NextTab,
    PrevTab,
    SelectTab(usize),
    OpenDownloads,
    OpenHistory,
    OpenBookmarks,
    OpenSettings,
    ToggleBookmark,
    Print,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Fullscreen,
    ClearData,
}

/// Work sent from WebView2 callbacks (or a helper thread) to the interface.
#[derive(Debug)]
pub enum BrowserEvent {
    Shortcut(Action),
    Title { tab: u64, title: String },
    NavigationStarted { tab: u64, url: String },
    LoadStarted { tab: u64 },
    DomContentLoaded { tab: u64 },
    LoadFinished { tab: u64, url: String },
    OpenNewTab { from: u64, url: String },
    Crashed { tab: u64, reason: String },
    DownloadStarted { url: String, path: PathBuf },
    DownloadFinished { url: String, path: Option<PathBuf>, success: bool },
}
