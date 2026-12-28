#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    if icyteru_native::artifact::helped() || icyteru_native::live::hosted() {
        return;
    }
    if let Err(error) = icyteru_native::app::run() {
        // There is no console on Windows, so a startup failure needs a window.
        eprintln!("{error}");
        icyteru_native::report::note("start", &error);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Icyteru Native")
            .set_description(error)
            .show();
        std::process::exit(1);
    }
}
