# Icyteru Native

Experiment: the Icyteru desktop client without a webview, drawn by
[Slint](https://slint.dev). The goal is an idle private working set below 100 MB
on Windows; the Tauri app sits around 240 to 260 MB.

It installs beside the main app: own installer id, folder, settings
(`%APPDATA%\IcyteruNative`) and vault entry. It never publishes a release.

- `src/gateway.rs` signs in and speaks JSON-RPC over the socket.
- `src/client.rs` owns all state; late answers are dropped by epoch.
- `src/transcript.rs` ports the event rules of `shared/protocol.ts`.
- `src/markdown.rs`, `src/rows.rs` turn replies into recyclable list rows.
- `ui/app.slint` is the interface.

```sh
cargo test                                   # unit tests
ICYTERU_MOCK=python3 cargo test --test client  # full session, needs aiohttp
cargo run --release                          # add --gpu to draw with OpenGL
```

Not there yet: attachments, voice, model picker, vault and password prompts,
steering a running turn, and in-app artifacts (they open in the browser).
