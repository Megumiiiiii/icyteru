Icyteru 0.0.120 is the first release of the new client: the app is rewritten in Rust and drawn by [Slint](https://slint.dev), with no webview on Windows or Android.

- Lighter and faster: idle private memory stays far below the old Tauri build; the UI is drawn directly, not in a browser engine.
- One codebase for Windows and Android (arm64), with signed in-place updates for both.
- Chat: rich markdown, code blocks, tables, charts, Mermaid diagrams, images and audio/video, live HTML artifacts, tables of contents, paging and search.
- Text tools: hold a message to pick a word with a floating Copy/Reply/Quote/Select-all bar and teardrop selection handles on phones; right-click menu and Ctrl+L quoting on the computer.
- Working screens: sessions, pinned chats and groups, agents panel (tasks and subagents), connections, Inbox, Memory Wiki, Diary and Hermes hands.
- Kanban: every board on the Hermes Kanban plugin with its own columns, cards, comments and priorities; switch boards, create boards, view the archive; mobile list grouped by column.
- Themes: light/dark, custom accents, glass tint, background pictures and sound; pet, tray and system notifications; crash reports.
- Login is sealed, the login token is kept in the OS vault, and updates are checked against the project's signing key.

The earlier Tauri app is kept on the `tauri-archive` branch and its old installers stay under their old tags. Installed builds of 0.0.1.72 update themselves to 0.0.120 in place; the old "Icyteru" (Tauri) app can simply be uninstalled.
