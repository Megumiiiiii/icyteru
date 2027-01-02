//! Preferences on disk, credentials in the operating system's vault.
//!
//! Every name here differs from the main app's, so the two never share state.

use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{gateway::Credentials, hands::Relay};

const SERVICE: &str = "dev.megumii.icyteru.native";
const ACCOUNT: &str = "connection";
const RELAY: &str = "hands";
/// Isolated home for automated runs; also keeps them away from the OS vault.
const HOME: &str = "ICYTERU_HOME";

/// An alert as the Inbox keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: String,
    pub text: String,
    pub detail: String,
    pub level: i32,
    pub at: f64,
    pub read: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profile: String,
    pub dark: bool,
    /// Empty in settings from before there were themes; `dark` decides then.
    pub theme: String,
    pub custom: crate::theme::Custom,
    /// How filled the panels of the liquid themes are.
    pub tint: f32,
    /// How much of the background is covered with the colour of the theme.
    pub dim: f32,
    /// Of the chosen background, in pixels.
    pub blur: f32,
    pub font: String,
    pub zoom: f32,
    /// Hermes hands may only look, and starts with the app.
    pub hands_read_only: bool,
    pub hands_auto: bool,
    pub background: String,
    pub glass: f32,
    /// Sent prompts, newest first.
    pub history: Vec<String>,
    /// Favorite models as `provider:model`.
    pub favorites: Vec<String>,
    /// GPU drivers keep tens of megabytes per process, so the CPU is the default.
    pub software_renderer: bool,
    pub window: Option<crate::window::Place>,
    /// Closing the window leaves the app running in the tray.
    pub stay: bool,
    /// Notifications of the system for what happens while the user is elsewhere.
    pub toasts: bool,
    /// Show the model's reasoning between its calls.
    pub thoughts: bool,
    /// Chats that differ from that, by `View::key`.
    pub thoughts_of: HashMap<String, bool>,
    /// Say what Hermes learned after a turn.
    pub reviews: bool,
    pub sounds: crate::sound::Sounds,
    /// Replies sit in bubbles too.
    pub bubbles: bool,
    /// Replies without any formatting.
    pub plain: bool,
    /// What the user thought of a reply, by `reaction_key`.
    pub reactions: HashMap<String, String>,
    /// Cards for the pages a reply points to.
    pub links: bool,
    /// Split the chat list by where the chats come from.
    pub grouped: bool,
    /// Groups of the chat list that are closed.
    pub folded: Vec<String>,
    /// Pinned chats in the order they were dragged to.
    pub pins: Vec<String>,
    /// The chat each thread belongs to.
    pub threads: HashMap<String, String>,
    /// Where the pet stands, as parts of the room it has.
    pub pet_at: (f32, f32),
    /// It walks around while nothing happens.
    pub pet_roams: bool,
    /// Rounds a talk may take, for groups that go on past the limit of Hermes.
    pub rounds: HashMap<String, u64>,
    /// Folders picked in the panel, by chat.
    pub folders: HashMap<String, String>,
    /// The panel opens by itself for what a reply made.
    pub side_auto: bool,
    /// Width of the panel beside the chat.
    pub side: f32,
    /// Width of the chat list.
    pub sidebar: f32,
    /// Share of the chat area given to the left pane when a split is open (0.2..0.8).
    pub split: f32,
    /// Up to when a Telegram or Discord chat was read, by profile and chat.
    pub seen: HashMap<String, f64>,
    /// What the system said, newest first.
    pub notices: Vec<Notice>,
    /// Of the audio and video player, 0 to 1.
    pub volume: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile: String::new(),
            dark: true,
            theme: String::new(),
            custom: Default::default(),
            tint: 0.15,
            dim: 0.0,
            blur: 0.0,
            font: String::new(),
            zoom: 1.0,
            hands_read_only: false,
            hands_auto: false,
            background: String::new(),
            glass: 0.3,
            history: vec![],
            favorites: vec![],
            software_renderer: true,
            window: None,
            stay: false,
            toasts: true,
            thoughts: true,
            thoughts_of: HashMap::new(),
            reviews: true,
            sounds: Default::default(),
            bubbles: false,
            plain: false,
            reactions: HashMap::new(),
            links: true,
            grouped: false,
            folded: vec![],
            pins: vec![],
            threads: HashMap::new(),
            pet_at: (0.97, 0.76),
            pet_roams: true,
            rounds: HashMap::new(),
            folders: HashMap::new(),
            side_auto: true,
            side: 460.0,
            sidebar: 270.0,
            split: 0.5,
            seen: HashMap::new(),
            notices: vec![],
            volume: 1.0,
        }
    }
}

/// Whether this is an automated run with a home of its own.
pub fn is_isolated() -> bool {
    std::env::var_os(HOME).is_some()
}

pub fn home() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        crate::android::data_dir()
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(home) = std::env::var_os(HOME) {
            return Some(PathBuf::from(home));
        }
        let root = dirs::config_dir()?;
        let folder = root.join("Icyteru");
        // Settings from the time the app was called Icyteru Native come along.
        let old = root.join("IcyteruNative");
        if !folder.exists() && old.exists() {
            let _ = fs::rename(&old, &folder);
        }
        Some(folder)
    }
}

fn path() -> Option<PathBuf> {
    Some(home()?.join("settings.json"))
}

impl Settings {
    pub fn remember_prompt(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.history.retain(|old| old != text);
            self.history.insert(0, text.to_string());
            self.history.truncate(100);
        }
    }

    /// The settings, and what to tell the user when not all of them could be read.
    pub fn load() -> (Self, Option<String>) {
        path().map_or_else(Default::default, |path| Self::read(&path))
    }

    fn read(path: &Path) -> (Self, Option<String>) {
        let raw = match fs::read(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Default::default(),
            Err(error) => return (Self::default(), Some(format!("Could not read the settings: {error}"))),
        };
        if let Ok(settings) = serde_json::from_slice(&raw) {
            return (settings, None);
        }
        // The next save replaces the file, so what cannot be used stays in a copy.
        let copy = path.with_extension("broken.json");
        let kept = match fs::write(&copy, &raw) {
            Ok(()) => format!("The old file is kept as {}.", copy.display()),
            Err(error) => format!("The old file could not be copied: {error}"),
        };
        (
            Self::rescue(&raw),
            Some(format!("Some settings were damaged and went back to their defaults. {kept}")),
        )
    }

    /// Everything that can be read on its own, down to single entries of lists.
    fn rescue(raw: &[u8]) -> Self {
        let Ok(Value::Object(found)) = serde_json::from_slice(raw) else { return Self::default() };
        let fits = |key: &str, value: Value| {
            serde_json::from_value::<Self>(Value::Object(Map::from_iter([(key.to_string(), value)]))).is_ok()
        };
        let mut good = Map::new();
        for (key, mut value) in found {
            if !fits(&key, value.clone()) {
                match &mut value {
                    Value::Array(items) => items.retain(|item| fits(&key, Value::Array(vec![item.clone()]))),
                    Value::Object(items) => items.retain(|name, item| {
                        fits(&key, Value::Object(Map::from_iter([(name.clone(), item.clone())])))
                    }),
                    _ => continue,
                }
                if !fits(&key, value.clone()) {
                    continue;
                }
            }
            good.insert(key, value);
        }
        serde_json::from_value(Value::Object(good)).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = path().ok_or("No settings folder on this system.")?;
        let folder = path.parent().ok_or("No settings folder on this system.")?;
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let raw = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, raw).map_err(|e| e.to_string())?;
        fs::rename(temporary, path).map_err(|e| e.to_string())
    }
}

/// Secrets on Android: files encrypted with a key that never leaves the phone's keystore.
#[cfg(target_os = "android")]
mod sealed {
    use super::{PathBuf, fs, home};

    fn paths(name: &str) -> Option<(PathBuf, PathBuf)> {
        let dir = home()?;
        // The second is how the first builds kept it, readable for anyone with the files.
        Some((dir.join(format!("{name}.sealed")), dir.join(format!("{name}.json"))))
    }

    pub fn read(name: &str) -> Option<String> {
        let (path, plain) = paths(name)?;
        if let Ok(raw) = fs::read_to_string(&path) {
            return crate::android::unseal(&raw);
        }
        let raw = fs::read_to_string(&plain).ok()?;
        let _ = write(name, &raw);
        Some(raw)
    }

    pub fn write(name: &str, text: &str) -> Result<(), String> {
        let (path, plain) = paths(name).ok_or("No app data folder.")?;
        let raw = crate::android::seal(text)?;
        fs::write(path, raw).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(plain);
        Ok(())
    }

    pub fn remove(name: &str) {
        if let Some((path, plain)) = paths(name) {
            let _ = (fs::remove_file(path), fs::remove_file(plain));
        }
    }
}

#[cfg(not(target_os = "android"))]
fn vault(account: &str) -> Option<keyring::Entry> {
    if std::env::var_os(HOME).is_some() {
        return None;
    }
    keyring::Entry::new(SERVICE, account).ok()
}

#[cfg(not(target_os = "android"))]
fn entry() -> Option<keyring::Entry> {
    vault(ACCOUNT)
}

/// The relay of Hermes hands, whose token is a secret too.
pub fn load_relay() -> Relay {
    #[cfg(target_os = "android")]
    {
        return sealed::read(RELAY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(home) = std::env::var_os(HOME) {
            let raw = fs::read(PathBuf::from(home).join("relay.json")).unwrap_or_default();
            return serde_json::from_slice(&raw).unwrap_or_default();
        }
        let raw = vault(RELAY).and_then(|entry| entry.get_password().ok());
        raw.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
    }
}

pub fn save_relay(relay: &Relay) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return sealed::write(RELAY, &serde_json::to_string(relay).map_err(|e| e.to_string())?);
    }
    #[cfg(not(target_os = "android"))]
    {
        let Some(entry) = vault(RELAY) else { return Ok(()) };
        let raw = serde_json::to_string(relay).map_err(|e| e.to_string())?;
        entry.set_password(&raw).map_err(|e| format!("Windows could not save the relay token: {e}"))
    }
}

pub fn load_credentials() -> Option<Credentials> {
    #[cfg(target_os = "android")]
    {
        return serde_json::from_str(&sealed::read("credentials")?).ok();
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(home) = std::env::var_os(HOME) {
            let raw = fs::read(PathBuf::from(home).join("credentials.json")).ok()?;
            return serde_json::from_slice(&raw).ok();
        }
        serde_json::from_str(&entry()?.get_password().ok()?).ok()
    }
}

pub fn save_credentials(creds: &Credentials) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return sealed::write("credentials", &serde_json::to_string(creds).map_err(|e| e.to_string())?);
    }
    #[cfg(not(target_os = "android"))]
    {
        let Some(entry) = entry() else { return Ok(()) };
        let raw = serde_json::to_string(creds).map_err(|e| e.to_string())?;
        entry.set_password(&raw).map_err(|e| format!("Windows could not save the login: {e}"))
    }
}

pub fn clear_credentials() {
    #[cfg(target_os = "android")]
    {
        return sealed::remove("credentials");
    }
    #[cfg(not(target_os = "android"))]
    if let Some(entry) = entry() {
        let _ = entry.delete_credential();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_damaged_value_costs_only_itself() {
        let folder = std::env::temp_dir().join(format!("icyteru-settings-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        assert!(Settings::read(&path).1.is_none(), "a first start is no trouble");

        let raw = r#"{"theme": "sakura", "volume": null, "favorites": ["a:b", 5], "pins": ["x"],
            "threads": {"t": "p", "u": 1}, "custom": {"hue": "red", "dark": false}, "window": {"x": "?"}}"#;
        fs::write(&path, raw).unwrap();
        let (settings, trouble) = Settings::read(&path);
        assert_eq!((settings.theme.as_str(), settings.volume), ("sakura", 1.0));
        assert_eq!((settings.favorites, settings.pins), (vec!["a:b".to_string()], vec!["x".to_string()]));
        assert_eq!(settings.threads, HashMap::from([("t".to_string(), "p".to_string())]));
        assert!(!settings.custom.dark && settings.window.is_none());
        assert!(trouble.is_some());
        assert_eq!(fs::read_to_string(folder.join("settings.broken.json")).unwrap(), raw);

        fs::write(&path, "{\"theme\": \"sak").unwrap();
        let (settings, trouble) = Settings::read(&path);
        assert!(settings.theme.is_empty() && trouble.is_some());

        fs::write(&path, r#"{"theme": "paper"}"#).unwrap();
        assert!(Settings::read(&path).1.is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    /// Touches the real vault, so it runs only on CI (`--ignored`).
    #[test]
    #[ignore]
    fn the_vault_keeps_and_forgets_a_login() {
        let creds = Credentials { url: "https://x".into(), password: "p".into(), ..Default::default() };
        save_credentials(&creds).unwrap();
        assert_eq!(load_credentials().unwrap().password, "p");
        clear_credentials();
        assert!(load_credentials().is_none());
    }
}
