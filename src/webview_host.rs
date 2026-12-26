use crate::blocker::Blocker;
use crate::config::{host_of, is_web_url_allowed};
use crate::events::{Action, BrowserEvent};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PROCESS_FAILED_KIND,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, ICoreWebView2_2,
};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, DOMContentLoadedEventHandler,
    ProcessFailedEventHandler, WebResourceRequestedEventHandler,
};
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{NewWindowResponse, PageLoadEvent, Rect, Theme, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

type EventQueue = Arc<Mutex<Vec<BrowserEvent>>>;

/// Injected before page scripts run. It only hides common ad containers; it
/// exposes no native functions or data to the page.
const COSMETIC_SCRIPT: &str = r#"(function () {
  try {
    var css = '.adsbygoogle,.ads-ad,.ad-banner,.ad-container,.ad-slot,.ad-wrapper,.advertisement,.advertising,.sponsored-content,.sponsored-post,.taboola-container,.trc_rbox_container,.OUTBRAIN,.OUTBRAIN_wrapper,.adsbox,.ad-placeholder,.sidebar-ad,.banner-ad,.google-ad,.dfp-ad,[id^="google_ads_iframe"],[id^="ad-slot-"],[id^="div-gpt-ad"],[data-ad-slot],iframe[src*="doubleclick.net"],iframe[src*="googlesyndication.com"],ins.adsbygoogle{display:none!important;visibility:hidden!important;height:0!important;min-height:0!important;max-height:0!important;overflow:hidden!important;}';
    function add() {
      if (!document.documentElement) return;
      var s = document.createElement('style');
      s.setAttribute('data-vesper-shield', '1');
      s.textContent = css;
      (document.head || document.documentElement).appendChild(s);
    }
    if (document.documentElement) add();
    else document.addEventListener('DOMContentLoaded', add, { once: true });
  } catch (e) {}
})();"#;

fn unique_download_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "download".to_string());
    let ext = path.extension().map(|e| e.to_string_lossy().to_string());
    for n in 1..=9999 {
        let name = match &ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}

/// Create a WebView2 child for one tab and wire its events.
#[allow(clippy::too_many_arguments)]
pub fn create_webview(
    parent: &impl HasWindowHandle,
    web_context: &mut WebContext,
    egui_ctx: &egui::Context,
    events: EventQueue,
    blocker: &Blocker,
    tab_id: u64,
    url: &str,
    bounds: egui::Rect,
    visible: bool,
    dark: bool,
    private: bool,
) -> Result<WebView, String> {
    let css_active = {
        let shared = blocker.shared();
        let guard = shared.lock().map_err(|_| "Shield state is locked".to_string())?;
        let host = host_of(url);
        guard.enabled && (host.is_empty() || !guard.disabled_hosts.contains(&host))
    };

    let bounds = Rect {
        position: LogicalPosition::new(bounds.left() as f64, bounds.top() as f64).into(),
        size: LogicalSize::new(bounds.width().max(1.0) as f64, bounds.height().max(1.0) as f64).into(),
    };

    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_url(url)
        .with_bounds(bounds)
        .with_visible(visible)
        .with_focused(false)
        .with_incognito(private)
        .with_browser_accelerator_keys(false)
        .with_clipboard(true)
        .with_hotkeys_zoom(true)
        .with_devtools(cfg!(debug_assertions))
        .with_background_color(if dark { (15, 17, 30, 255) } else { (251, 249, 245, 255) })
        .with_theme(if dark { Theme::Dark } else { Theme::Light });

    if css_active {
        builder = builder.with_initialization_script(COSMETIC_SCRIPT);
    }

    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        builder = builder.with_navigation_handler(move |target| {
            if !is_web_url_allowed(&target) {
                return false;
            }
            if let Ok(mut queue) = events.lock() {
                queue.push(BrowserEvent::NavigationStarted { tab: tab_id, url: target });
            }
            ctx.request_repaint();
            true
        });
    }
    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        builder = builder.with_document_title_changed_handler(move |title| {
            if let Ok(mut queue) = events.lock() {
                queue.push(BrowserEvent::Title { tab: tab_id, title });
            }
            ctx.request_repaint();
        });
    }
    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        builder = builder.with_on_page_load_handler(move |event, target| {
            let item = match event {
                PageLoadEvent::Started => BrowserEvent::LoadStarted { tab: tab_id },
                PageLoadEvent::Finished => BrowserEvent::LoadFinished { tab: tab_id, url: target },
            };
            if let Ok(mut queue) = events.lock() {
                queue.push(item);
            }
            ctx.request_repaint();
        });
    }
    {
        // This handler runs on a helper thread on Windows.
        let events = events.clone();
        let ctx = egui_ctx.clone();
        builder = builder.with_new_window_req_handler(move |target, _features| {
            if let Ok(mut queue) = events.lock() {
                queue.push(BrowserEvent::OpenNewTab { from: tab_id, url: target });
            }
            ctx.request_repaint();
            NewWindowResponse::Deny
        });
    }
    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        let downloads_dir = crate::config::downloads_dir();
        builder = builder.with_download_started_handler(move |target, path| {
            if path.as_os_str().is_empty() {
                *path = downloads_dir.join("download");
            }
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            *path = unique_download_path(path);
            let saved = path.clone();
            if let Ok(mut queue) = events.lock() {
                queue.push(BrowserEvent::DownloadStarted { url: target, path: saved });
            }
            ctx.request_repaint();
            true
        });
    }
    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        builder = builder.with_download_completed_handler(move |target, path, success| {
            if let Ok(mut queue) = events.lock() {
                queue.push(BrowserEvent::DownloadFinished { url: target, path, success });
            }
            ctx.request_repaint();
        });
    }

    let webview = builder
        .build_as_child(parent)
        .map_err(|e| format!("WebView2 could not start: {e}"))?;

    unsafe {
        attach_handlers(&webview, tab_id, egui_ctx.clone(), events, blocker.shared())
            .map_err(|e| format!("WebView2 event setup failed: {e}"))?;
    }

    Ok(webview)
}

unsafe fn attach_handlers(
    webview: &WebView,
    tab_id: u64,
    egui_ctx: egui::Context,
    events: EventQueue,
    blocker: Arc<Mutex<crate::blocker::BlockerShared>>,
) -> windows::core::Result<()> {
    let controller = webview.controller();
    let core = webview.webview();
    let environment = webview.environment();

    // Keyboard shortcuts while a web page has focus.
    let mut key_token = 0i64;
    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let ctrl = GetKeyState(0x11) < 0;
                let shift = GetKeyState(0x10) < 0;
                let alt = GetKeyState(0x12) < 0;
                if let Some(action) = action_from_key(vk, ctrl, shift, alt) {
                    if let Ok(mut queue) = events.lock() {
                        queue.push(BrowserEvent::Shortcut(action));
                    }
                    ctx.request_repaint();
                    args.SetHandled(true)?;
                }
            }
            Ok(())
        }));
        controller.add_AcceleratorKeyPressed(&handler, &mut key_token)?;
    }

    // Process crashes and hangs. The interface shows a recovery card.
    let mut failed_token = 0i64;
    {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        let handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if args.ProcessFailedKind(&mut kind).is_ok() {
                let reason = if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
                    "This page stopped responding."
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    "The page engine closed unexpectedly."
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    "The page process closed unexpectedly."
                } else {
                    "A page helper process closed. The page can be reloaded."
                };
                if let Ok(mut queue) = events.lock() {
                    queue.push(BrowserEvent::Crashed { tab: tab_id, reason: reason.to_string() });
                }
                ctx.request_repaint();
            }
            Ok(())
        }));
        core.add_ProcessFailed(&handler, &mut failed_token)?;
    }

    // DOM parsed. Used as a real progress milestone for the loading bar.
    let mut dom_token = 0i64;
    if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
        let events = events.clone();
        let ctx = egui_ctx.clone();
        let handler = DOMContentLoadedEventHandler::create(Box::new(move |_sender, _args| {
            if let Ok(mut queue) = events.lock() {
                queue.push(BrowserEvent::DomContentLoaded { tab: tab_id });
            }
            ctx.request_repaint();
            Ok(())
        }));
        core2.add_DOMContentLoaded(&handler, &mut dom_token)?;
    }

    // Ad and tracker blocking for every request in this tab.
    core.AddWebResourceRequestedFilter(&HSTRING::from("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
    let mut request_token = 0i64;
    {
        let blocker = blocker.clone();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else { return Ok(()) };
            let request = args.Request()?;
            let mut raw_uri = PWSTR::null();
            request.Uri(&mut raw_uri)?;
            let uri = take_pwstr(raw_uri);
            let blocked = {
                let mut guard = match blocker.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                if guard.should_block(tab_id, &uri) {
                    guard.note_blocked(tab_id);
                    true
                } else {
                    false
                }
            };
            if blocked {
                let response = environment.CreateWebResourceResponse(
                    None,
                    403,
                    &HSTRING::from("Blocked by Vesper"),
                    &HSTRING::from("Content-Type: text/plain\r\nAccess-Control-Allow-Origin: *"),
                )?;
                args.SetResponse(&response)?;
            }
            Ok(())
        }));
        core.add_WebResourceRequested(&handler, &mut request_token)?;
    }

    let _ = environment;
    Ok(())
}

/// Map a Windows virtual-key code and modifiers to a browser action.
fn action_from_key(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
    if ctrl {
        let action = match vk {
            0x54 => {
                if shift {
                    Action::ReopenClosedTab
                } else {
                    Action::NewTab
                }
            }
            0x4E if shift => Action::NewPrivateWindow,
            0x57 | 0x73 => Action::CloseTab, // Ctrl+W, Ctrl+F4
            0x4C | 0x44 => Action::FocusAddress, // Ctrl+L, Ctrl+D? (Ctrl+D is bookmark below)
            0x52 => {
                if shift {
                    Action::HardReload
                } else {
                    Action::Reload
                }
            }
            0x4A => Action::OpenDownloads,
            0x48 => Action::OpenHistory,
            0x4F if shift => Action::OpenBookmarks,
            0xBC => Action::OpenSettings, // Ctrl+,
            0x50 => Action::Print,
            0xBB => Action::ZoomIn,   // Ctrl++
            0xBD => Action::ZoomOut,  // Ctrl+-
            0x30 => Action::ZoomReset,
            0x09 => {
                if shift {
                    Action::PrevTab
                } else {
                    Action::NextTab
                }
            }
            0x21 => Action::PrevTab, // Page Up
            0x22 => Action::NextTab, // Page Down
            0x2E if shift => Action::ClearData,
            0x31..=0x38 => Action::SelectTab((vk - 0x30) as usize),
            0x39 => Action::SelectTab(9),
            _ => return None,
        };
        // Ctrl+D opens the bookmark action, Ctrl+Shift+D is not used.
        if vk == 0x44 {
            return Some(Action::ToggleBookmark);
        }
        return Some(action);
    }
    if alt {
        return match vk {
            0x25 => Some(Action::Back),
            0x27 => Some(Action::Forward),
            0x24 => Some(Action::Home),
            0x44 => Some(Action::FocusAddress),
            _ => None,
        };
    }
    match vk {
        0x74 => Some(Action::Reload), // F5
        0x75 => Some(Action::FocusAddress), // F6
        0x7A => Some(Action::Fullscreen), // F11
        _ => None,
    }
}


/// Navigate the WebView2 history back or forward. Wry 0.53 does not expose
/// these commands directly, so they are sent through the WebView2 COM object.
pub fn go_back(webview: &WebView) -> Result<(), String> {
    unsafe { webview.webview().GoBack() }.map_err(|e| e.to_string())
}

pub fn go_forward(webview: &WebView) -> Result<(), String> {
    unsafe { webview.webview().GoForward() }.map_err(|e| e.to_string())
}
