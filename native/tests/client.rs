//! Drives the real client against `mock_gateway.py`. Needs Python with aiohttp,
//! so it only runs when ICYTERU_MOCK names the interpreter.

use std::{
    process::{Child, Command as Process},
    time::Duration,
};

use icyteru_native::{
    client::{self, Command, Phase, View},
    gateway::Credentials,
    transcript::Role,
};
use tokio::sync::{mpsc, watch};

struct Mock(Child);

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Harness {
    commands: mpsc::UnboundedSender<Command>,
    views: watch::Receiver<View>,
}

impl Harness {
    fn send(&self, command: Command) {
        self.commands.send(command).unwrap();
    }

    async fn until(&mut self, what: &str, check: impl Fn(&View) -> bool) -> View {
        let wait = async { self.views.wait_for(|view| check(view)).await.unwrap().clone() };
        let found = tokio::time::timeout(Duration::from_secs(15), wait).await;
        found.unwrap_or_else(|_| {
            let view = self.views.borrow();
            let (phase, notice, tail) = (view.phase, &view.notice, view.messages.last());
            panic!("never saw: {what} (phase {phase:?}, notice {notice:?}, {tail:#?})")
        })
    }
}

fn last(view: &View) -> &str {
    view.messages.last().map(|m| m.text.as_str()).unwrap_or("")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_session_works() {
    let Ok(python) = std::env::var("ICYTERU_MOCK") else {
        eprintln!("skipped: set ICYTERU_MOCK to a Python with aiohttp");
        return;
    };
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mock_gateway.py");
    let _mock = Mock(Process::new(python).arg(script).arg(port.to_string()).spawn().unwrap());
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let (commands, receiver) = mpsc::unbounded_channel();
    let (view_tx, views) = watch::channel(View::default());
    tokio::spawn(client::run(receiver, move |view| {
        let _ = view_tx.send(view);
    }));
    let mut app = Harness { commands, views };
    let creds = |password: &str| Credentials {
        url: format!("http://127.0.0.1:{port}"),
        username: "demo".into(),
        password: password.into(),
        token: String::new(),
    };

    app.send(Command::Connect { creds: creds("wrong"), profile: String::new() });
    app.until("refused login", |v| v.phase == Phase::SignedOut && v.notice.contains("refused")).await;

    app.send(Command::Connect { creds: creds("smoke"), profile: String::new() });
    let view = app.until("session list", |v| v.phase == Phase::Ready && v.sessions.len() == 82).await;
    assert_eq!(view.profile, "default");
    assert_eq!(view.profiles[0].label, "Ineffa");

    app.send(Command::Open("long".into()));
    let view = app.until("history", |v| v.active == "long" && !v.messages.is_empty()).await;
    assert!(view.has_more && !view.streaming);
    let shown = view.messages.len();
    app.send(Command::LoadEarlier);
    let view = app.until("earlier page", |v| v.messages.len() > shown).await;
    assert!(last(&view).starts_with("Jawaban 149"));

    app.send(Command::NewChat);
    app.until("empty chat", |v| v.active.is_empty() && v.messages.is_empty()).await;
    app.send(Command::Send("halo".into()));
    app.until("running tool", |v| v.messages.last().is_some_and(|m| m.tools.iter().any(|t| t.running))).await;
    app.until("partial text", |v| v.streaming && last(v).starts_with("## Hasil")).await;
    let view = app.until("finished reply", |v| !v.streaming && last(v).contains("Kartu demo")).await;
    assert_eq!(view.messages.len(), 2, "{:#?}", view.messages);
    assert!(
        last(&view).contains("(づ￣ ³￣)づ♡ ini `kode` dan [tautan](https://example.com) 💖\n\n| Bagian")
    );

    app.send(Command::Send("approve".into()));
    let view = app.until("approval", |v| v.prompt.is_some()).await;
    assert_eq!(view.prompt.unwrap().choices, ["once", "session", "deny"]);
    app.send(Command::Answer(vec!["session".into()]));
    app.until("approved", |v| !v.streaming && v.prompt.is_none() && last(v) == "Pilihan: session").await;

    app.send(Command::Send("clarify".into()));
    app.until("question", |v| v.prompt.as_ref().is_some_and(|p| p.questions[0].choices.len() == 2)).await;
    app.send(Command::Answer(vec!["Melati".into()]));
    app.until("answered", |v| !v.streaming && last(v).contains(r#""q1": "Melati""#)).await;

    app.send(Command::Send("drop".into()));
    app.until("lost connection", |v| v.phase == Phase::Reconnecting).await;
    let view =
        app.until("recovered reply", |v| v.phase == Phase::Ready && last(v).contains("Kartu demo")).await;
    let asked = view.messages.iter().filter(|m| m.role == Role::User && m.text == "drop").count();
    assert_eq!(asked, 1, "a reconnect must not repeat the prompt");

    app.send(Command::SelectProfile("rin".into()));
    app.until("other profile", |v| v.profile == "rin" && v.active.is_empty() && v.sessions.is_empty()).await;
    app.send(Command::Disconnect);
    app.until("signed out", |v| v.phase == Phase::SignedOut && v.profiles.is_empty()).await;
}
