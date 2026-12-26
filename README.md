# Vesper
[![Listed on Rustyard]
(https://rustyard.store/badge.svg)](https://rustyard.store/apps/vesper-browser/)

Vesper is a desktop web browser for Windows 10 and 11. The interface is written in Rust with `egui` / `eframe`. Web pages render with Microsoft Edge WebView2 through `wry`.

## What is in version 1.0

- **Tabs** — open, close, and switch tabs. Closing the last tab closes the window. Tabs show the page title, and New Tab tabs carry the Vesper mark. Links with `target="_blank"` open in a new tab. Up to four tabs keep their WebView2 instance alive but hidden, so switching back to recent tabs is instant and keeps page state and back/forward history. Older hidden tabs close their page and load the address again when you switch back.
- **Address bar** — type a web address or search words. It suggests open addresses and past searches from local history. It accepts `vesper://` pages. On the New Tab page the bar stays empty (showing its search hint) instead of displaying `vesper://newtab`, and the cursor is placed in it automatically when a New Tab opens so you can type right away.
- **Navigation** — back, forward, reload, stop, and home. Failed or crashed pages show a recovery card. A page crash does not close the browser. While a page loads, a glowing loading bar in the browser accent color (orange) under the toolbar grows with the page's load progress.
- **Bookmarks** — press `Ctrl+D` on a page, or use the star button. Manage bookmarks at `vesper://bookmarks` (search, edit, delete). The bookmarks bar appears when you have bookmarks and can be turned off in Settings.
- **History** — local visit history at `vesper://history`, with search and single-item delete. The latest 10,000 visits are kept.
- **Downloads** — WebView2 downloads are saved to your normal Downloads folder and recorded at `vesper://downloads`. Open the file or its folder, or remove records. Removing a record does not delete the file. The latest 1,000 records are kept.
- **Shield** — ad and tracker blocking with a bundled rule list (202 rules), network blocking and cosmetic CSS hiding. The toolbar shield shows the blocked count for the active tab. Click it to turn blocking on or off for that site. Paused sites are listed in Settings.
- **Custom filter lists** — put EasyList-style `.txt` files in the filters folder shown in Settings. They load at the next start and take effect on the first page request.
- **Private window** — `Ctrl+Shift+N` or the menu opens a separate window with its own temporary WebView2 profile and in-memory history and download records. Its folder is removed when the window closes. Normal history and sessions are not changed.
- **Settings** — dark, light, or system theme; startup with the New Tab page, a custom address, or the tabs from your last window; six search engines; bookmarks bar toggle; Shield toggle; clear browsing data.
- **Data clearing** — clear history, downloads records, and WebView2 cookies, site data, and cache. Downloaded files stay on disk.
- **Session restore** — normal windows reopen their tabs after a restart when startup is set to "Continue where you left off" in Settings.
- **New tab page** — a centered layout with a time-of-day greeting (or a private-browsing note in private windows), a pill-shaped search field with a clickable search-engine chip, quick links to History, Bookmarks, Downloads, and Settings, up to six favorite bookmarks, and a compact Shield status pill. The Favorites section only appears once you have bookmarks; until then the page stays clean and the bookmarks bar stays hidden too.

## Recent changes

- **Smaller file size.** The release executable is about 5.4 MB instead of 10.7 MB. This comes from the release build settings (size optimization, full link-time optimization, one codegen unit, abort on panic) and from not bundling egui's default fonts.
- **Lower memory use.** The interface uses only Segoe UI instead of loading extra non-Latin fonts at startup, which saved about 150 MB. Up to four recent tabs keep their WebView2 instance alive; older hidden tabs release theirs, and hidden tabs and a minimized window use WebView2 low-memory mode. Shield rules and the history and downloads lists load only when first needed.
- **Smaller data on disk.** History keeps the latest 10,000 visits and the downloads list keeps the latest 1,000 records. A normal window closes the SQLite write-ahead log into the main database file.
- **Switching tabs no longer reloads recent pages.** Each tab among the four most recently used keeps its WebView2 instance alive while hidden, so switching back is instant and keeps page state and back/forward history. A hidden tab outside that limit reloads its address when you switch back. Closing a tab, navigating to a `vesper://` page, or recovering from a crash still releases its WebView.
- **New Tab address bar.** The address bar stays empty on the New Tab page instead of showing `vesper://newtab`, and opening or switching to a New Tab page focuses the bar automatically so you can type immediately without clicking it.
- **Address bar typing is reliable.** After the address suggestions or a menu closes, or after a WebView is hidden, keyboard focus returns to the browser window so typing continues without clicking the address bar again.
- **Redesigned New Tab page** with a softer backdrop, a larger hero logo, a greeting, a pill-shaped search field with an inline engine switcher, minimal icon quick links, compact favorite tiles, and a subtle Shield pill.
- **Updated logo.** The new Vesper mark is bundled as a pre-rendered RGBA texture (`assets/logo.rgba`) and used in the toolbar, tab icons, window icon, New Tab page, and Settings → About. The same mark is embedded into `vesper.exe` as a multi-size Windows icon (`assets/vesper.ico`, 16–256 px) with file version details, so Explorer, shortcuts, the taskbar, and Alt+Tab show the Vesper icon instead of the default executable icon.
- **Tab strip polish.** Tabs are larger, New Tab tabs show the Vesper mark instead of a `+` badge, and the new-tab `+` button lines up with the middle of the tabs.
- **Loading bar.** A glowing bar in the browser accent color (orange for normal windows, purple in private windows) under the toolbar grows with real page load progress: it starts short, creeps forward while waiting for the server, jumps when the response arrives and when the DOM is parsed, fills to the end when loading finishes, then fades out.
- **Startup options now work.** Settings has three startup choices: New Tab page, Custom address, and Continue where you left off. Choosing New Tab page or Custom address turns off tab restore so the chosen start page actually opens next time, and the choice (with the custom address) is saved across restarts.
- **Tab close buttons are reliable.** The close button on inactive tabs no longer flickers away or drops clicks, so the first or background tabs can always be closed. Closing the last remaining tab now closes the window (with startup set to "Continue where you left off", that tab is restored next launch).

## Requirements for building

- Windows 10 or 11, 64-bit.
- Rust stable with the MSVC toolchain: `rustup target add x86_64-pc-windows-msvc` (or use the default `stable-x86_64-pc-windows-msvc` toolchain).
- Visual Studio Build Tools 2022 with the "Desktop development with C++" workload, plus a Windows 10/11 SDK.
- Microsoft Edge WebView2 Runtime. It is already present on current Windows 10 and 11 systems. If it is missing, install the Evergreen Runtime from Microsoft.

## Build and run

```powershell
cargo build --release
target\release\vesper.exe
```

Or run `.\build-windows.ps1` to build and copy the executable to `dist\vesper-windows-x64.exe`. The built executable is about 5.4 MB. The `target` and `dist` folders are build output and are ignored by Git.

For development:

```powershell
cargo run
cargo test
```

Command-line options:

```
vesper [OPTIONS] [ADDRESS]

--private              Open a private window with a temporary profile
--private-dir <PATH>   Use this profile folder (internal, used by private windows)
--url <ADDRESS>        Open an address or search on startup
-V, --version          Print the version
-h, --help             Print help
```

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+T` | New tab |
| `Ctrl+W` / `Ctrl+F4` | Close current tab |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `Ctrl+L` / `Alt+D` | Focus the address bar (selects all text) |
| `Ctrl+Tab` / `Ctrl+PageDown` | Next tab |
| `Ctrl+Shift+Tab` / `Ctrl+PageUp` | Previous tab |
| `Ctrl+1` … `Ctrl+8`, `Ctrl+9` | Switch to a tab; `Ctrl+9` goes to the last tab |
| `F5` / `Ctrl+R` | Reload |
| `Ctrl+Shift+R` | Reload and skip the cache |
| `Alt+Left` / `Alt+Right` | Back / forward |
| `Alt+Home` | Home page |
| `Ctrl+D` | Bookmark or unbookmark the current page |
| `Ctrl+H` | History |
| `Ctrl+Shift+O` | Bookmarks |
| `Ctrl+J` | Downloads |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+Del` | Clear browsing data |
| `Ctrl+Shift+N` | New private window |
| `Ctrl+P` | Print the current page |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom page in / out / reset |
| `F6` | Focus the address bar |
| `F11` | Toggle full screen |

These shortcuts also work while a web page has focus. The browser catches them through WebView2.

## Where Vesper keeps data

Normal data is in `%LOCALAPPDATA%\Vesper\`:

| Path | Contents |
| --- | --- |
| `vesper.sqlite3` | History, bookmarks, and download records |
| `settings.json` | Theme, home page, search engine, Shield settings, site exceptions |
| `session.json` | Open tabs for session restore |
| `filters\` | Your custom `.txt` filter lists |
| `webview\` | Normal WebView2 profile (cookies, cache, site data) |
| `private\` | Temporary private profiles; deleted on normal exit |

A fresh install starts with no history and no bookmarks. Files you download stay in your Windows Downloads folder. Vesper sends no browsing data to any server. Ad blocking uses a bundled list and runs locally.

## How it works

- The window is drawn by `egui` with a frameless custom tab strip and toolbar.
- Each web page is a WebView2 child window from `wry`, attached to the egui window. Only the active tab's WebView is shown; up to three other recent tabs stay alive but hidden, so switching tabs usually does not reload them. A child WebView always covers egui content, so the active page is hidden while an address suggestion list, menu, or dialog is open.
- A tab's WebView is created the first time the tab is shown and kept while the tab is among the four most recently used. It closes when the tab closes, navigates to an internal `vesper://` page, crashes, or a fifth tab becomes active; then it loads its address again when you switch back. Hidden tabs and a minimized window use WebView2 low-memory mode.
- Ad blocking runs inside WebView2's request callback. Rules are prepared on the first request instead of at startup. Blocked requests receive a local 403 response; no network request is made. A small injected stylesheet hides common ad containers. Pages cannot call into the interface.
- Private windows are separate processes with `--private` and their own temporary data folder. They share the installed program but not cookies, history, or session.
- Settings and session are saved as JSON in the local data folder. SQLite uses WAL mode for history, bookmarks, and downloads, and folds the log into the main file when a normal window closes.

## Limits

- Windows 10/11 64-bit only. There are no builds for other systems.
- The interface uses Segoe UI only. Titles in non-Latin scripts can show empty boxes in tabs and menus; web pages still show their own text normally.
- Page zoom is one level for the whole window, not per tab. It is re-applied when a page loads and when you switch tabs.
- Back/forward page history is kept while the tab stays open, including across tab switches. A hidden tab that falls outside the four most recent tabs reloads its address when shown again, which starts a fresh page history. Reloading, navigating to an internal page, or restoring a tab from a previous session also starts a fresh page history.
- Only the bundled rule list and your local `.txt` lists are used. The bundled list is a compact curated list, not a full EasyList replacement. Adding EasyList or other lists is a matter of dropping their `.txt` files into the filters folder.
- Private windows use the same Shield rules. Their blocked-request count shows in the toolbar while the window is open.
- The window uses a custom frame. Drag the tab strip to move it.
- Session restore keeps the tab list and the active tab, not form input or scroll position inside pages.
- The print dialog is provided by WebView2 and depends on the WebView2 Runtime version.
- History keeps the latest 10,000 visits and the downloads list keeps the latest 1,000 records; older rows are removed.
