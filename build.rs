// Embed the Vesper icon and version details into vesper.exe so Windows
// Explorer, the taskbar, and Alt+Tab show the app's own icon.
fn main() {
    println!("cargo:rerun-if-changed=assets/vesper.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/vesper.ico");
    res.set("ProductName", "Vesper");
    res.set("FileDescription", "Vesper");
    res.set("OriginalFilename", "vesper.exe");
    res.set("FileVersion", env!("CARGO_PKG_VERSION"));
    res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
    if let Err(e) = res.compile() {
        panic!("could not embed the Windows icon and version resource: {e}");
    }
}
