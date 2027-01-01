fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "android" {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
        slint_build::compile("ui/tray.slint").expect("compile the tray");
        let generated = std::env::var("SLINT_INCLUDE_GENERATED")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| out.join("tray.rs"));
        let _ = std::fs::copy(&generated, out.join("tray_ui.rs"));
    }
    slint_build::compile("ui/app.slint").expect("compile the UI");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    if target_os == "windows" {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "Icyteru Native");
        resource.set("FileDescription", "Icyteru Native");
        resource.compile().expect("embed the Windows resources");
    }
}
