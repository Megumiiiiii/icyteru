#![cfg_attr(windows, windows_subsystem = "windows")]

const HELP: &str = concat!(
    "Icyteru Native ",
    env!("CARGO_PKG_VERSION"),
    "

Usage: icyteru-native [options] [icyteru-native link]

  --hidden            start in the tray
  --send-file <path>  attach a file to a message
  --gpu               draw with the GPU, whatever the settings say
  -h, --help          show this and end
"
);

fn main() {
    // Anything else unknown is left alone: a start must not fail over it.
    if std::env::args().skip(1).any(|arg| arg == "--help" || arg == "-h") {
        return println!("{HELP}");
    }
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
