//! Newer builds of this app, from a release of their own on GitHub.
//!
//! An installer runs only when it carries the signature of the project's key,
//! and the signed comment names its version, so an old one cannot pass as new.

use std::{path::PathBuf, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use slint::ComponentHandle;

use crate::ui::AppWindow;

/// Set by the build that makes the installer; others have nothing to update.
pub const VERSION: Option<&str> = option_env!("ICYTERU_VERSION");
#[cfg(not(target_os = "android"))]
const FEED: &str = "https://github.com/Megumiiiiii/icyteru/releases/download/latest/icyteru.json";
#[cfg(target_os = "android")]
const FEED: &str = "https://github.com/Megumiiiiii/icyteru/releases/download/latest/icyteru-android.json";
/// The same key signs the updates of the main app.
const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDg3NzhDMTY3NTdDN0FCNzUKUldSMXE4ZFhaOEY0aDFKVEZmOXNGbm1rZnZ5YlY1eGFLMWw0aUNsYzZzRy80eUlmNHpOOFlPN1cK";
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const MOST: usize = 200 << 20;

#[derive(Clone, Debug, Deserialize)]
pub struct Build {
    pub version: String,
    pub url: String,
    pub signature: String,
}

fn newer(offered: &str, own: &str) -> bool {
    let parts =
        |version: &str| version.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u64>>>();
    matches!((parts(offered), parts(own)), (Some(offered), Some(own)) if offered > own)
}

fn file_name(version: &str) -> String {
    if cfg!(target_os = "android") {
        return format!("icyteru-{version}.apk");
    }
    format!("icyteru-setup-{version}.exe")
}

/// The names builds before 0.0.120 used; their signature still passes.
fn legacy_name(version: &str) -> String {
    if cfg!(target_os = "android") {
        return format!("icyteru-native-{version}.apk");
    }
    format!("icyteru-native-setup-{version}.exe")
}

/// Whether the holder of the key signed exactly these bytes as this version.
fn check(installer: &[u8], build: &Build, key: &str) -> Result<(), String> {
    let text = |encoded: &str| {
        let raw = STANDARD.decode(encoded.trim()).ok()?;
        String::from_utf8(raw).ok()
    };
    let refused = || "The update is not signed by its maker, so it was not installed.".to_string();
    let key = text(key).and_then(|key| minisign_verify::PublicKey::decode(&key).ok()).ok_or_else(refused)?;
    let signature = text(&build.signature)
        .and_then(|signature| minisign_verify::Signature::decode(&signature).ok())
        .ok_or_else(refused)?;
    key.verify(installer, &signature, false).map_err(|_| refused())?;
    let names =
        [format!("file:{}", file_name(&build.version)), format!("file:{}", legacy_name(&build.version))];
    let same = signature
        .trusted_comment()
        .split_whitespace()
        .any(|word| names.iter().any(|name| word == name.as_str()));
    same.then_some(()).ok_or_else(refused)
}

fn client() -> Result<reqwest::Client, String> {
    let agent = concat!("Icyteru/", env!("CARGO_PKG_VERSION"));
    let built =
        crate::gateway::client_builder().user_agent(agent).connect_timeout(Duration::from_secs(15)).build();
    built.map_err(|error| error.to_string())
}

/// The newest build, when it is newer than this one.
async fn look(own: &str) -> Result<Option<Build>, String> {
    let request = client()?.get(FEED).timeout(Duration::from_secs(30));
    let answer = request.send().await.and_then(|answer| answer.error_for_status());
    let build: Build = answer.map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
    Ok(newer(&build.version, own).then_some(build))
}

async fn download(build: &Build, progress: impl Fn(f32)) -> Result<PathBuf, String> {
    let answer = client()?.get(&build.url).send().await.and_then(|answer| answer.error_for_status());
    let mut answer = answer.map_err(|e| e.to_string())?;
    let size = answer.content_length().unwrap_or(0);
    let mut installer = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|e| e.to_string())? {
        installer.extend_from_slice(&part);
        if installer.len() > MOST {
            return Err("The update is far too large.".into());
        }
        if size > 0 {
            progress(installer.len() as f32 / size as f32);
        }
    }
    check(&installer, build, KEY)?;
    let folder = std::env::temp_dir().join("icyteru");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(file_name(&build.version));
    std::fs::write(&path, installer).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(target_os = "android")]
fn start(path: &std::path::Path) -> Result<(), String> {
    crate::android::open_file(path, "application/vnd.android.package-archive")
}

#[cfg(not(target_os = "android"))]
fn start(path: &std::path::Path) -> Result<(), String> {
    let mut installer = std::process::Command::new(path);
    installer.args(["/SILENT", "/SP-", "/SUPPRESSMSGBOXES", "/NORESTART", "/relaunch=1"]);
    installer.spawn().map(drop).map_err(|error| error.to_string())
}

pub fn wire(window: &AppWindow, runtime: &tokio::runtime::Handle) {
    let Some(own) = VERSION else { return };
    window.set_updates(true);
    let (ask, mut asked) = tokio::sync::mpsc::unbounded_channel::<bool>();
    let look_now = ask.clone();
    window.on_check_update(move || {
        let _ = look_now.send(false);
    });
    window.on_install_update(move || {
        let _ = ask.send(true);
    });

    let weak = window.as_weak();
    let show = move |note: String, version: Option<String>, busy: bool| {
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_update_note(note.into());
            window.set_update_busy(busy);
            if let Some(version) = version {
                window.set_update_version(version.into());
            }
        });
    };
    runtime.spawn(async move {
        let mut found: Option<Build> = None;
        // Signing in comes first.
        let mut wait = Duration::from_secs(20);
        loop {
            let (install, asked) = match tokio::time::timeout(wait, asked.recv()).await {
                Ok(Some(install)) => (install, true),
                Ok(None) => return,
                Err(_) => (false, false),
            };
            wait = EVERY;
            if let (true, Some(build)) = (install, &found) {
                show("Downloading…".into(), None, true);
                let progress = |part: f32| show(format!("Downloading… {:.0}%", part * 100.0), None, true);
                let started = download(build, progress).await.and_then(|path| start(&path));
                match started {
                    // Android asks first, and ends the app by itself.
                    Ok(()) if cfg!(target_os = "android") => {
                        show("Android asks whether to install it.".into(), None, false);
                    }
                    // The installer needs the program file free.
                    Ok(()) => {
                        crate::report::note("quit", "for an update");
                        let _ = slint::quit_event_loop();
                    }
                    Err(error) => {
                        crate::report::note("update", &error);
                        show(format!("The update failed: {error}"), None, false);
                    }
                }
                continue;
            }
            if asked {
                show("Looking for updates…".into(), None, true);
            }
            match look(own).await {
                Ok(Some(build)) => {
                    show(String::new(), Some(build.version.clone()), false);
                    found = Some(build);
                }
                Ok(None) if asked => show("This is the newest version.".into(), None, false),
                Err(error) if asked => show(format!("Could not look for updates: {error}"), None, false),
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_versions_count() {
        assert!(newer("0.0.1.26", "0.0.1.9"));
        assert!(newer("0.1.0", "0.0.1.99"));
        assert!(!newer("0.0.1.26", "0.0.1.26"));
        assert!(!newer("0.0.1.25", "0.0.1.26"));
        assert!(!newer("latest", "0.0.1.26"));
    }

    #[test]
    fn only_signed_installers_pass() {
        let installer = include_bytes!("../tests/update/icyteru-native-setup-0.0.1.99.exe");
        let signature = include_str!("../tests/update/icyteru-native-setup-0.0.1.99.exe.sig").to_string();
        let key = include_str!("../tests/update/key.pub");
        let build = |version: &str| Build {
            version: version.into(),
            url: String::new(),
            signature: signature.clone(),
        };
        assert_eq!(check(installer, &build("0.0.1.99"), key), Ok(()));
        assert!(check(b"something else", &build("0.0.1.99"), key).is_err());
        // An old installer under a new number.
        assert!(check(installer, &build("0.0.2.0"), key).is_err());
        assert!(check(installer, &build("0.0.1.99"), KEY).is_err());
        let unsigned = Build { signature: String::new(), ..build("0.0.1.99") };
        assert!(check(installer, &unsigned, key).is_err());
    }
}
