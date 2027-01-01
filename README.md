# Icyteru

The Icyteru client for a Hermes Agent gateway, written in Rust and drawn by
[Slint](https://slint.dev) — no webview, on Windows and Android (arm64-v8a).
The earlier Tauri/Capacitor app lives on the `tauri-archive` branch.

- `src/gateway.rs` signs in and speaks JSON-RPC over the socket.
- `src/client.rs` owns all state; late answers are dropped by epoch.
- `src/ops.rs` holds one-shot gateway calls: submit, steer, compress, models.
- `src/composer.rs` runs the draft, attachments, queue and model menu.
- `src/media.rs` loads, previews and saves files.
- `src/select.rs` selects text across blocks and on phones; `src/platform.rs` catches copies for it.
- `src/player.rs` plays audio and video, `src/decode.rs` decodes them with Media Foundation (`ffmpeg` on other systems).
- `src/window.rs` remembers the window size and position.
- `src/agents.rs` reads background commands and subagents, `src/inspector.rs` shows the work of a subagent.
- `src/code.rs` colours code and output, `src/chart.rs` turns tables and chart blocks into charts.
- `src/kanban.rs` reads and moves tasks of the Hermes Kanban plugin, board by board.
- `src/connection.rs` is the connections card, `src/context.rs` the right-click menu and quoting.
- `src/transcript.rs` turns gateway events into rows.
- `src/markdown.rs`, `src/rows.rs` turn replies into recyclable list rows.
- `ui/app.slint` is the interface.
- `android/` is the Android project around the same library; `packaging/` builds
  installers and publishes updates; `tests/` holds the gateway mock.

```sh
cargo test                                     # unit tests
ICYTERU_MOCK=python3 cargo test --test client  # full session, needs aiohttp
cargo run --release                            # add --gpu to draw with OpenGL
```

Windows and Android builds run in GitHub Actions on every push to `main` and
offer themselves as updates from the pre-release tag `native`. The app keeps its
own settings (`%APPDATA%\Icyteru`, moved over from `IcyteruNative` on first start) and vault entry.
