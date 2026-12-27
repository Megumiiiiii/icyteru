# Icyteru Native

Experiment: the Icyteru desktop client without a webview, drawn by
[Slint](https://slint.dev). The goal is an idle private working set below 100 MB
on Windows; the Tauri app sits around 240 to 260 MB.

It installs beside the main app: own installer id, folder, settings
(`%APPDATA%\IcyteruNative`) and vault entry. It never publishes a release.

- `src/gateway.rs` signs in and speaks JSON-RPC over the socket.
- `src/client.rs` owns all state; late answers are dropped by epoch.
- `src/ops.rs` holds one-shot gateway calls: submit, steer, compress, models.
- `src/composer.rs` runs the draft, attachments, queue and model menu.
- `src/media.rs` loads, previews and saves files.
- `src/select.rs` selects text across blocks; `src/platform.rs` catches copies for it.
- `src/player.rs` plays audio and video, `src/decode.rs` decodes them with Media Foundation (`ffmpeg` on other systems).
- `src/window.rs` remembers the window size and position.
- `src/agents.rs` reads background commands and subagents, `src/inspector.rs` shows the work of a subagent.
- `src/code.rs` colours code and output, `src/chart.rs` turns tables and chart blocks into charts.
- `src/connection.rs` is the connections card, `src/context.rs` the right-click menu and quoting.
- `src/transcript.rs` ports the event rules of `shared/protocol.ts`.
- `src/markdown.rs`, `src/rows.rs` turn replies into recyclable list rows.
- `ui/app.slint` is the interface.

```sh
cargo test                                   # unit tests
ICYTERU_MOCK=python3 cargo test --test client  # full session, needs aiohttp
cargo run --release                          # add --gpu to draw with OpenGL
```

The aim is parity with the main app. Still missing from the daily chat: quoting
a selection, the right-click menu, `@session` references, prompts pending in other
sessions and the connection card. After that come rich chat content, the session
panel, themes, Windows integration, the other screens, voice and pets, and the
workspace panes.
