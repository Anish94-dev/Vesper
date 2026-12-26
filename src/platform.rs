use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use windows::core::HSTRING;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Start a new private browser process with its own profile folder.
pub fn spawn_private_window(private_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot find vesper.exe: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg("--private")
        .arg("--private-dir")
        .arg(private_dir)
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot open a private window: {e}"))
}

/// Open a file with the default Windows program.
pub fn open_path(path: &str) -> Result<(), String> {
    if !Path::new(path).exists() {
        return Err("The file is no longer in this folder.".to_string());
    }
    let verb = HSTRING::from("open");
    let file = HSTRING::from(path);
    let result = unsafe {
        ShellExecuteW(
            None,
            &verb,
            &file,
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("Windows could not open this file.".to_string())
    }
}

/// Show a folder in File Explorer. If `path` is a file, select it.
pub fn reveal_in_explorer(path: &str) {
    let p = Path::new(path);
    let mut cmd = Command::new("explorer");
    if p.is_file() {
        cmd.arg(format!("/select,{}", p.display()));
    } else if p.is_dir() {
        cmd.arg(p);
    } else if let Some(parent) = p.parent() {
        cmd.arg(parent);
    } else {
        cmd.arg(".");
    }
    let _ = cmd.spawn();
}

#[allow(dead_code)]
pub fn show_folder(path: &Path) {
    let _ = Command::new("explorer").arg(path).spawn();
}
