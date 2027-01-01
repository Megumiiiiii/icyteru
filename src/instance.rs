//! One running app per user: a second start hands over its arguments and leaves.

use std::{io, path::PathBuf};

use serde::{Deserialize, Serialize};

pub const SCHEME: &str = "icyteru-native";

/// What a start of the app asks for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Started with the system, so stay out of sight.
    pub hidden: bool,
    pub files: Vec<PathBuf>,
    /// The chat a notification pointed at, and its agent.
    pub session: String,
    pub profile: String,
}

impl Request {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut request = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--hidden" {
                request.hidden = true;
            } else if arg == "--send-file" {
                request.files.extend(args.next().filter(|path| !path.is_empty()).map(PathBuf::from));
            } else if let Some(link) = url::Url::parse(&arg).ok().filter(|link| link.scheme() == SCHEME) {
                for (key, value) in link.query_pairs() {
                    match key.as_ref() {
                        "session" => request.session = value.into_owned(),
                        "profile" => request.profile = value.into_owned(),
                        _ => {}
                    }
                }
            }
        }
        request
    }

    /// The link that makes a start of the app open this chat.
    pub fn link(session: &str, profile: &str) -> String {
        let mut link = url::Url::parse(&format!("{SCHEME}://open")).expect("a fixed address");
        link.query_pairs_mut().append_pair("session", session).append_pair("profile", profile);
        link.into()
    }
}

/// Longer messages do not come from this app.
const MOST: u64 = 1 << 20;

/// Automated runs have a home of their own, and so an instance of their own.
fn name() -> String {
    use sha2::{Digest, Sha256};
    let home = crate::settings::home().unwrap_or_default();
    let digest = Sha256::digest(home.to_string_lossy().as_bytes());
    digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(windows)]
mod system {
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    use super::*;

    pub struct Listener(NamedPipeServer);

    fn address() -> String {
        format!(r"\\.\pipe\icyteru-native-{}", name())
    }

    /// Fails when another instance has the name.
    pub fn claim() -> io::Result<Listener> {
        ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(address())
            .map(Listener)
    }

    pub fn connect() -> io::Result<impl io::Write> {
        // Only the app the user has just started may bring a window to the front.
        use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        std::fs::OpenOptions::new().write(true).open(address())
    }

    impl Listener {
        pub async fn next(&mut self) -> io::Result<NamedPipeServer> {
            self.0.connect().await?;
            let fresh = ServerOptions::new().reject_remote_clients(true).create(address())?;
            Ok(std::mem::replace(&mut self.0, fresh))
        }
    }
}

#[cfg(all(unix, not(target_os = "android")))]
mod system {
    use std::os::unix::net::UnixStream;

    use tokio::net::UnixListener;

    use super::*;

    pub struct Listener(UnixListener);

    fn address() -> PathBuf {
        std::env::temp_dir().join(format!("icyteru-native-{}.sock", name()))
    }

    pub fn claim() -> io::Result<Listener> {
        if connect().is_ok() {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        let _ = std::fs::remove_file(address());
        UnixListener::bind(address()).map(Listener)
    }

    pub fn connect() -> io::Result<impl io::Write> {
        UnixStream::connect(address())
    }

    impl Listener {
        pub async fn next(&mut self) -> io::Result<tokio::net::UnixStream> {
            Ok(self.0.accept().await?.0)
        }
    }
}

#[cfg(target_os = "android")]
mod system {
    use super::*;

    pub struct Listener;

    pub fn claim() -> io::Result<Listener> {
        Ok(Listener)
    }

    pub fn connect() -> io::Result<io::Sink> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }
}

pub use system::Listener;

/// `None` when another instance took the request, so this one can leave. Needs
/// a runtime. When neither works the app starts anyway, just without a listener.
pub fn claim(request: &Request) -> Option<Option<Listener>> {
    if let Ok(listener) = system::claim() {
        return Some(Some(listener));
    }
    let handed = system::connect().and_then(|mut other| {
        io::Write::write_all(&mut other, &serde_json::to_vec(request).unwrap_or_default())?;
        io::Write::flush(&mut other)
    });
    handed.is_err().then_some(None)
}

/// Passes on what later starts ask for.
#[cfg(not(target_os = "android"))]
pub async fn listen(mut listener: Listener, asked: impl Fn(Request)) {
    use tokio::io::AsyncReadExt;
    loop {
        let Ok(stream) = listener.next().await else {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            continue;
        };
        let mut raw = Vec::new();
        let read = async { stream.take(MOST).read_to_end(&mut raw).await };
        // Closing the pipe is how the other side ends, which Windows calls an error.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), read).await;
        // An empty one only asked whether this instance is there.
        if let Ok(request) = serde_json::from_slice(&raw) {
            asked(request);
        }
    }
}

#[cfg(target_os = "android")]
pub async fn listen(_listener: Listener, _asked: impl Fn(Request)) {
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_understood() {
        let ask = |args: &[&str]| Request::from_args(args.iter().map(|arg| arg.to_string()));
        assert_eq!(ask(&["app", "--gpu"]), Request::default());
        assert!(ask(&["app", "--hidden"]).hidden);
        assert_eq!(ask(&["app", "--send-file", r"C:\a b.png"]).files, [PathBuf::from(r"C:\a b.png")]);
        assert!(ask(&["app", "--send-file"]).files.is_empty());
        let link = Request::link("agent:main:x&y=1", "rin");
        let request = ask(&["app", &link]);
        assert_eq!((request.session.as_str(), request.profile.as_str()), ("agent:main:x&y=1", "rin"));
        assert_eq!(ask(&["app", "https://x/?session=a"]), Request::default());
    }
}
