fn main() {
    slint_build::compile("ui/app.slint").expect("compile the UI");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "Icyteru Native");
        resource.set("FileDescription", "Icyteru Native");
        resource.compile().expect("embed the Windows resources");
    }
}
