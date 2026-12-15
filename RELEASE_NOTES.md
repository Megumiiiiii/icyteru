## v0.0.116

### Added

- **Irodori Japanese TTS engine (`Settings → Spoken Progress → Irodori (JP)`)**:
  - Dedicated 3rd TTS engine alongside Local / Gateway TTS with **Reply text** vs
    **Japanese** auto-translation toggle (`/api/plugins/icyteru-push/translate`).
  - Supports **Local Irodori URL** (e.g. `http://127.0.0.1:8795` running `speech.cpp` on
    your PC GPU via `/v1/models` voice discovery + `/v1/audio/speech` WAV synthesis, with
    automatic retry on busy) as well as **VPS Irodori CPU fallback** (`irodori-cpu`,
    dynamic `~/voices/*.voice.gguf` dropdown).
- **osu!lazer UI & keyboard sound effects (`src/uiSounds.ts`, `public/sfx/osu/*`)**:
  tactile Web Audio sound effects for clicks, typing (including inside Sakuga Shadow DOM
  inputs via `composedPath()`), hover, and notifications, with master volume and per-event
  toggles in Settings.
- **Frameless theme-aware Windows TitleBar (`src/TitleBar.tsx`)**: replaces the native
  Windows titlebar with a custom draggable titlebar matching the active Icyteru theme.

### Fixed

- **Non-default profile session history loading (`hotaru`, `rin`, etc.)**: history
  hydration and *Load earlier messages* now fetch `/api/sessions/{id}/messages?profile=<name>`
  instead of `/p/<profile>/api/...` (which returned the HTML shell), with a WebSocket
  `session.resume` safety fallback and per-session `key` on `<TranscriptMessages>` so
  switching profiles never leaks stale bubbles.
- **Model Picker live provider accuracy**: `refreshModelOptions()` now queries the
  session-scoped WebSocket RPC `model.options` (`session_id`) first, so shared model IDs
  like `google/gemini-4-neon` check the session's real provider (e.g. **Google Vertex AI**)
  instead of falling back to the first matching provider (`Nous Portal`).
- **Send / Regenerate socket reset resilience (`os error 10054`)**: `prompt.submit` now
  auto-reconnects and retries once on dropped idle WebSocket frames with the same
  `input_id`.
- **Remote TTS playback reliability**: `playAudioUrl()` converts `data:` audio into `Blob`
  URLs with cancelable `stop()` and safety timeouts so Test Voice never hangs on
  `Speaking…`.

### Docs

- Added `osu!lazer (osu-resources)` and `irodori-cpu` / Irodori-TTS v5 attributions to
  `THIRD_PARTY_NOTICES.md` and pointed `README.md#thanks` directly to it.

## v0.0.115

### Added

- **Custom theme builder (`Settings → Appearance → Custom`)**: centered **Custom** button
  below the theme grid that activates the `custom` theme and opens a dedicated modal with
  **Panel style** (`Liquid Glass` / `Solid`), **Background image** (`Dark` / `Light` /
  `None`), **Text colour** (`Light text` / `Dark text`), and a full Google-style **Colour
  picker** (live preview swatch, 2D saturation/brightness canvas, rainbow hue slider,
  editable HEX with Copy button, and live RGB / CMYK / HSV / HSL readouts) with keyboard
  arrow navigation, focus trap, and theme-aware surfaces.

### Changed

- **Cleaner Appearance settings**: removed the verbose multi-theme description paragraph
  under the theme grid.
- **Smaller initial bundle (`−140 kB` JS, `−30 kB` CSS)**: lazy-loaded `SettingsScreen`,
  `HomeScreen`, `InboxScreen`, `MemoryWikiScreen`, `InsightsReport`, `CustomThemeModal`,
  `GalaxyBackdrop`, `SeaBackdrop`, and dynamic `html-to-image` on demand.
- **Accessibility & UX polish (v0.0.114 UI audit sweep)**:
  - Fixed live contrast on `.chat-identity > .mark` badges, global `::placeholder` text,
    and WCAG 2.1 relative-luminance accent ink selection (`contrastInkForHex`).
  - Added `<main>` landmarks to `ChatScreen` and `SettingsScreen` and eliminated duplicate
    `<h1>` when Chat is hidden.
  - Added two-step confirmation (`Confirm clear` / `Keep`) to Home's `Clear all data`.
  - Honored `prefers-reduced-motion: reduce` in `GalaxyBackdrop` and `SeaBackdrop`.
  - Switched `.slash-item` activation to `onClick`, added `:focus-visible` rings across
    `home`/`wiki`/`subagents`, raised touch/slider hit targets, added `role="alert"` /
    `role="status"` live regions, replaced UI emoji (`🪙`/`🎮`) with inline SVGs, added
    `aria-label`s & explicit `type="button"` attributes, and refined `.haui-notice` borders.

### Fixed

- **Hermes hands popover on Liquid / Transparent / Galaxy / Sea themes**: `.hands-panel`
  now uses the same opaque solid surface as the header model and reasoning pickers.
- **Portaled `CustomThemeModal`**: wrapped in `createPortal(..., document.body)` so it
  always covers the full viewport on `backdrop-filter` themes.

## v0.0.114

### Added

- **Inbox view (`inbox.list` / `inbox.read`)**: dedicated Inbox button with unread count
  badge in the left sidebar (above the Hidden / Identity icons) showing automated routine
  and cron deliveries, with unread green dots, relative timestamps, mark read/unread, and
  one-tap session open. `Schedule` and `Jobs` groups are now hidden from the chat history
  list so history stays focused on conversations.
- **Bot Screen start, stop & Take over (`display.*` RPCs)**: the Screen pane now shows
  **Screen is off + Start screen** when the agent's desktop is stopped, and live
  **Agent is in control / You are in control**, **Take over / Hand back**, and **Stop (`■`)**
  controls beside Reload when running.
- **Rich Link Previews**: automatic rich embeds for **YouTube** (16:9 thumbnail + click-to-play
  `youtube-nocookie` player), **X / Twitter** (auto-resizing theme-synced tweet embed with no
  internal scrollbar), **Spotify** (152px player), and **Vimeo**, alongside clean favicon cards
  for general URLs.
- **Model Picker quotas & favorites**: added a **★ Favorite** tab, per-model star toggle
  (`★ / ☆` + `Shift+Click`), and live provider quota/reset progress bar (`% left · resets …`)
  from `/api/model/options`.
- **Clickable draft image previews**: tap any uploaded image chip above the composer to
  inspect it in a full-screen lightbox before sending.

### Changed

- **Fast session switching matching Hermes Webapp**: `session.resume` now passes
  `omit_messages: true, defer_history: true` while fetching the newest **120 rows** in
  parallel (`order=latest&tool_preview_chars=2048`), replacing the old eager 5,000-row
  backfill loop with an on-demand **Load earlier messages** button.
- **Solid opaque popups on Liquid themes**: model picker, reasoning picker, slash menu,
  queue popup, and session history Show/Hide reasoning menus now render with solid
  backgrounds (`#161d2f` / `#ffffff`) on `liquid-dark`, `liquid-light`, and `transparent`.
- **Archived unused legacy pixel-house files** (`PixelHouse.tsx`, `IcySprite.tsx`, and
  `public/home/*`, ~3.4 MB) out of the repo.

### Fixed

- **Home Berita refresh**: `mediaData()` now uses `cache: 'no-store'` + cache-busting on
  mutable `.json` feeds, and clicking **Perbarui** triggers the House news cron before
  re-reading the latest headlines.

## v0.0.113

### Added

- **Rebuilt Home → House screen**: replaces the old pixel house with a full-bleed anime
  bedroom stage that automatically shifts lighting across four times of day (**Pagi**,
  **Siang**, **Sore**, **Malam**, plus manual preview in Tampilan), complete with a live
  frosted clock + temperature pill, interactive speech bubble, and floating glass menus.
- **Custom character picker with zoom & pan**: tap the top-right character icon in House
  to upload your own character image (transparent PNG/WebP sprite standing over the
  matching empty-room time-of-day backdrop, or full-stage mode) with live zoom (`50%–200%`),
  horizontal/vertical pan sliders, and one-tap reset.
- **Live Hermes integration in House**:
  - **Sesi**: live list of Hermes sessions (green dot for running sessions, tap to open)
    and background processes.
  - **Jadwal**: automatically displays active Hermes cron jobs (`GET /api/cron/jobs`)
    alongside personal checklist items.
  - **Berita**: **AI · Hacker News · Crypto** headlines backed by a 6-hour gateway cron
    feed (zero browser CORS errors) with one-tap **Bahas** to discuss in Hermes.
  - **Kirim**: quick-send prompt directly to the active session or a new chat.
  - **Cuaca**: Open-Meteo real-time weather + 3-day forecast, synced with Sukamara iPhone
    location and searchable by city or device GPS.
  - **Hermes**: active profile, model, running count, and one-tap profile switcher.

### Changed

- **Home now follows Icyteru's theme & Liquid Glass**: removed hardcoded opaque navy
  surfaces so Home inherits theme CSS tokens and renders frosted glass (`backdrop-filter`)
  with visible **Aksen Kamar** tinting (`Sky`, `Rose`, `Lavender`, `Mint`, `Amber`).
- **Removed unused Wallet tab and coins badge** from the Home screen.

### Fixed

- **No duplicate messages or double Spoken Progress while streaming**: echoed preambles on
  `message.interim` / `message.delta` are ignored when they match the immediately preceding
  finalized assistant bubble verbatim.
- **Inline subagent card stays in sync with the Subagents tab**: background `delegate_task`
  cards now keep receiving `liveSubagents` progress (`Working…` + tool count) after the
  parent turn finishes, and no longer bleed onto unrelated live turns.

## v0.0.112

### Added

- **Spoken Progress** (from Rin, plus Gateway TTS controls): reads live progress lines and
  the first line/paragraph of the final reply out loud, using either Local/Edge Natural
  speech or **Gateway TTS** (`/api/plugins/icyteru-push/tts`) with a **TTS provider**
  picker (`Auto`, `Fish Audio`, `ElevenLabs`, `OpenAI`, `Edge TTS`, `xAI`, `MiniMax`) and a
  free-form **Voice ID** field in Settings.
- **Background session completion notifications on desktop**: when a non-active session's
  green running indicator turns off, Windows shows a toast (`<profile> · <title>`) that
  jumps straight to that session when clicked.

### Changed

- **Latest messages load first on session switch**: `hydrateSessionHistory` fetches the
  latest 200 rows (`order=latest`) first so the newest reply appears immediately, then
  backfills older pages in the background without hiding the tail. Finishing a background
  turn also evicts that session's stale transcript cache.
- **Spoken Progress speech cleanup**: stops cleanly at the first newline / Shift+Enter
  (skipping bullet lists, tables and config details below), and strips emoji, slashes,
  dashes, arrows, symbols and CLI `--flags` (such as `--json`).

### Fixed

- **Thought blocks, kaomoji spinner & tool card order**: `thinking.delta` kaomoji status
  (`(´_`) mulling…`) now rides in `transcript.thinkingStatus` on the live `WorkingPhase`
  bar instead of polluting or overwriting `reasoningSteps`; empty `Thought process` pills
  no longer render; trailing reasoning steps with `afterTools > tools.length` still flush;
  and pre-answer tool calls stay anchored above the final reply (`textOffset = 0`).
- **Spoken Progress no longer replays old replies** when switching sessions, returning to
  a session, or sending a new message after a DB re-sync.
- **Compression progress card** is scoped to the `sessionId` that started it, so it no
  longer bleeds onto other chats when switching sessions.

## v0.0.111

### Added

- **The Connections card**: when a turn needs an app connected — or an MCP installed — the
  chat now shows the card Hermes desktop has, built from the gateway's own snapshot
  (`connection.request` / `connection.update`, seq-gated so a stale frame moves nothing).
  Each row shows its state and detail, plus:
  - **Buka** — opens the authorization link (only while the row is pending);
  - **Lewati** — answers that row as skipped, so the agent knows not to route around it;
  - **Lanjut** — Continue: settles the operation now instead of waiting out the deadline.
  A settled or connected row offers nothing but its state, and a settled card closes with
  **Tutup** rather than vanishing.
- **MCP credentials can be typed in the card**: an install's `required_env` renders one
  (masked when secret) field per entry and sends the values through `connection.respond`.
  They never enter the transcript, and the browser-vault card for logins stays separate.

### Changed

- **The background-task card belongs to the turn**: the gateway keeps finished process
  records, so four dead servers from an earlier chat resurfaced on every new turn labelled
  "Working". A run now shows while it is running, and a finished one only if this turn
  started it.
- Connection work from Rin: compact card, crisper buttons, a 4-dot waiting spinner for
  todos, and the perf pass that stops stale Windows notifications on session load.

### Fixed

- A connection card no longer answers a dead operation: it polls the operation while a row
  waits, closes itself when the gateway has reaped it, and keeps its outcome on screen after
  Continue instead of disappearing mid-flow.

## v0.0.110

### Added

- **Background tasks panel**: failed / running / done states are read from the run itself
  (no more a finished run looking busy), titles ellipsise across the full width, and a task
  expands to its command and output.
- **New theme options**: Periwinkle Liquid Dark accent, a Frost liquid base, and context heat
  that steps in 5% increments up to `#fa6220`.

### Changed

- **A gateway reconnect no longer blanks the screen**: the visible transcript and the loaded
  screen caches survive a same-gateway reconnect, so a dropped socket repaints nothing.
- **The empty-chat subtitle** is now "Ready whenever you are.".
- **Chat scroller**: the thumb is 10px (was 6px) and still trackless, so it is easy to grab.

### Fixed

- **Wide tables and code blocks** hide their sideways scrollbar until the block is actually
  scrolled, then paint a 10px thumb and fade it back out — the row no longer carries a
  permanent grey strip.
- **Memory Wiki**: the stage scrollbars are quiet (transparent track, thumb only, no arrow
  buttons), matching the chat, and delegated child sessions no longer appear as subjects
  (`memwiki --include-subagents` keeps them opt-in, like cron).

## v0.0.109

### Added

- **Subagent Inspector**: the header's group icon opens a full screen listing every
  delegated run of the chat (live and stored), with each run's instructions and its whole
  work log — thought, tool calls, preamble and result — paged to 2,000 rows. A per-turn card
  in the chat lists the runs that turn spawned, live as they work.
- **Memory Wiki**: an open-book screen for the offline wiki JSON (`/memwiki`), with profile
  switching that follows the pick.
- **Session switching is immediate**: clicking a chat paints an animated skeleton while the
  transcript opens.

### Changed

- **A long chat opens the way the mobile client does**: `session.resume` asks for
  `defer_history`, shows `Loading history…`, and pages the transcript in 200 rows at a time
  as soon as the gateway reports the history ready.
- **Composer slash helper** lists only commands without a dedicated control; `/new`,
  `/skills` and `/memory` left it, `/goal` joined.

### Fixed

- **Subagent history is complete**: every task of a multi-task `delegate_task` is its own
  row (a 6k-char request used to collapse into one), the dispatch answer's `goals` are read
  even when the request is clipped, refused dispatches no longer mint phantom rows, child
  sessions are discovered through `icyteru-push/subagents` (the dashboard listing hides
  them), the goal-to-child pairing falls back to start order, and liveness comes from
  `subagent.list` so a finished background run stops showing "Working".
- **A steered message shows what was typed**, without the out-of-band wrapper.
- **Scheduled runs that stored no messages are hidden** from the sidebar, and the session
  list pages to 1,000 rows (the WebSocket listing refuses `limit > 200`).
- **`/goal` works from a desktop client**: it dispatches in-process instead of through the
  CLI worker, which refused a chat it did not own.
- Long goals no longer paint outside the subagent card.

## v0.0.108

### Added

- **The VRM Pet plays real animations**: Mixamo FBX clips are retargeted onto the
  VRM skeleton, with six bundled state clips (idle, run, jump, wave, review,
  failed) and per-state overrides from settings.

## v0.0.107

### Added

- **A 3D VRM Pet in the app**: a lazy-loaded overlay that reacts to the Hermes
  agent states, can be dragged anywhere in the window, and has its own settings
  section and store.

### Changed

- **The todo checklist card follows the minimal Antigravity step style.**
- **Consecutive activity groups merge** into one, and reasoning streams live
  instead of arriving at the end of a step.

### Fixed

- **A steered message shows what was typed**, without the out-of-band wrapper the
  gateway stores for the model (display only; stored text untouched).
- **Missing tool groups are reconciled** when the transcript is rebuilt.
- **Switching the pet's session is guarded**, and the full-body VRM is framed from
  head to toe without clipping the feet.

## v0.0.106

### Added

- **Hermes hands runs from Icyteru**: a hand button in the agents header opens a
  panel with the relay URL and token (both typed by the user, stored locally),
  Connect/Stop, a status dot and the node's live log. The node is a managed child
  process named `icyteru-hand`; the token travels in the environment, never in
  argv or the log.

### Changed

- **The desktop canary builds Windows only**: macOS runner minutes are the scarce
  ones and the canary exists for megumii's own PC; `release.yml` still builds
  every platform.
- **The hands node client follows `hermes-hands` `main`**: COM is initialised
  before UI Automation calls and the UI tree is walked with `GetChildren`.

### Fixed

- **Yesterday's todo card no longer reappears under a new turn.** The retained
  list is scoped to the last turn and dropped when that turn has none; per-turn
  cards still show as history when scrolling back.
- **The steer card always paints**: it reads the latest tool count after the
  await, stays at least three seconds, and a rejected steer shows a notice
  instead of silently sending the text as a new turn.
- **The hands panel says why it fails.** `invoke` rejects with a plain string, so
  the real reason (missing script, no Python) was swallowed into a generic line;
  the bundled script is also found at `<install>\resources\hands\`.
- **Closing Icyteru stops the hands node** instead of leaving an orphan Python.

## v0.0.105

### Added

- **One activity group per assistant message.** Thought and tool rows interleave
  between the reply bubbles instead of folding a whole turn into one card.
- **Tool rows say what ran**: the real command, `file:line`, search query or path,
  each with its own glyph (terminal, file, files, search, globe, eye, brain, clock,
  question, image, checklist, tools).
- **A file edit shows `+N −M`** line counts, read from its unified diff.
- **Prompt cache in Session Info**: an SVG thermometer whose mercury follows the
  time left in the tier, with the tier and tokens read from cache.
- **Inline media in the user bubble**: `@image:` / `@file:` refs (and a
  `<konteks>` wrapper) render as attachments instead of raw text.

### Fixed

- **A reopened chat names each tool call again.** The call's arguments live in the
  assistant row's `tool_calls`, not on the tool row, so history showed output only;
  they are indexed now (the stored JSON string form included). On real rows:
  93/93 tools carry their args.
- **The newest todo card no longer vanishes.** Its list is retained client-side
  and redrawn only when the message that carried it left the loaded page; older
  turns keep their own cards as history, and a live card still updates in place.
- **Send now from the queue shows the steer card** when the message was steered.
- The streaming fallback says **Typing**, not Replying.
- Session Info and the Link previews / Memory updates toggles use SVG glyphs
  instead of emoji.

## v0.0.104

### Added

- **The todo / plan checklist is part of the turn.** It is read from `todo_list` (its
  RESULT, so a merge call still shows the whole list), rendered right below that turn's
  activity group, and stays in the transcript as history instead of popping back on the
  next turn.
- **Background Task reads the gateway registry** (`process.list`) while a turn streams,
  so a process started by a script or daemon is listed with its real status; the tool-call
  scan remains only as the fallback for a gateway that does not serve it.
- The working phase marks are SVG icons now (sparkle, prompt arrow, pencil), and the
  fallback that shows while text already streams says **Replying** instead of Thinking.

### Fixed

- The todo detector only matched names like `todo`/`update_plan`; this gateway's
  `todo_list` produced nothing, so the checklist never appeared.
- A finished checklist no longer reappears on every following turn.
- The reasoning chip keeps its label width (Vivid had set 240px on the container, which
  pushed the model and history buttons away), and its popover stays under the button.
- The Sakuga textarea styles its own scrollbar inside its shadow root, so a long draft no
  longer draws a hard full-height bar beside the context ring.

## v0.0.103

### Added

- **Icy's Pixel House**: a home screen with a pixel house, animated chibi sprites
  inspired by Ineffa, a Life Log tab and a small Tetris minigame.
- **Sidebar live agent status** with date dividers, plus a live progress checklist card
  for the running turn.
- **Ctrl+Enter steers** the running turn from the composer.
- Bubble timestamps carry the date, and Appearance gained **Link previews** and
  **Memory updates** toggles.

### Fixed

- The tok/s readout moved below the composer with a crisp SVG bolt, so the textarea no
  longer shifts when it appears.
- The duplicate "working" indicator is hidden while the live progress card shows.
- Sidebar footer icons sit in a tight 2×2 grid, left-aligned, with hover labels that no
  longer clip.
- The reasoning icon follows the theme's ink colour and lines up with the pin icon.
- Copy and retry actions for a user bubble sit horizontally below it.
- Animations and GPU blur pause while the window is in the tray, and agent rows are
  cleaned up.

## v0.0.102

### Added

- **Vivid understands natural replies.** Besides `- **Label:** value`, it now reads
  `**Label:** value` and plain `Label: value` runs (two or more lines, so a single line
  stays prose), and a blockquote becomes a notice card toned warning / success / info.

### Fixed

- **The reasoning chip no longer pushes the header apart.** Vivid's stylesheet set
  `min-width: 240px` on `.reasoning-menu` itself, so the "Med" chip reserved 240px; the
  width now belongs to the popover list only (measured: 240px → 54px, both gaps 8px).
- **The reasoning picker stays under its button** on narrow screens instead of being
  pinned to the middle of the header.
- **The vertical bar beside the context ring is gone.** With Sakuga on, the composer's
  textarea lives in a shadow root where the app's scrollbar rules never applied, so a long
  draft showed the platform's hard full-height bar. The component now styles it itself (a
  thin themed thumb), and its right padding moved inside the shadow root so the scrollbar
  sits at the field's outer edge.

## v0.0.101

### Added

- **Vivid UI**: a new visual layer with the Nous theme, a chat layout of its own, a
  context ring in the composer, a font picker, code syntax highlighting, a slash menu,
  message retry, and a compact Settings screen.
- Telegram-style `HH:mm` timestamps on user and assistant messages.
- **A refused RPC now says which call failed**, on which session and which profile, with a
  plain-language hint for the known codes (`not_found`, `profile_mismatch`,
  `permission_denied`, …). The message text is never included.

### Fixed

- **Controls work on every profile.** `session.steer`, `approval.respond` and
  `clarify.respond` sent the profile the UI was showing instead of the one that owns the
  live session, so on another profile the gateway looked the session up in the wrong
  authority and answered `not_found`. A session-scoped call now names its own profile.
- **Approval and clarify answers that are already settled** (denied from Hermes mobile,
  say) are treated as done instead of raising `not_found`.
- **The transcript no longer jumps.** The row refresh updates the overlapping messages in
  place and appends only what is missing; a rebuilt list gave every bubble a new identity,
  React remounted the rows and the scrolled view landed on older messages.
- **The composer's scrollbar no longer splits the field**: the context ring is overlaid at
  the field's right edge with the textarea padded under it, and the scrollbar itself is a
  slim rounded thumb that follows the theme.

## v0.0.100

### Added

- **Reasoning shows up while the turn runs.** Each step is a `Thought` row inside the
  activity group, in the order it happened (`Thought → tool → Thought`); the step being
  generated is labelled **Thinking** and stays open, a finished one collapses to
  **Thought ›** with clamped text. The transcript re-reads the session's raw rows after
  every tool event, so it keeps up without waiting for provider deltas.
- **Reasoning visibility is per session.** Settings no longer carries a global toggle;
  each session row has a bulb whose popover offers *Show reasoning / Hide reasoning*. The
  choice is stored per session id and re-sent to the gateway when that session opens.
- Vault failures are reported: Tauri rejects `invoke()` with the Rust string, so the
  connect and settings screens now surface the real reason instead of a generic message.

### Fixed

- **A restored chat keeps its reasoning.** `historyFromRows` skipped every assistant row
  whose content was empty — exactly the reasoning-only steps (15 of 17 in a real turn) —
  so reasoning vanished on reload. Those rows are kept.
- **The live refresh no longer replaces the transcript.** The newest-200 page is merged
  into what is on screen (head kept, tail re-appended), so a long chat never jumps back to
  an earlier window or loses messages.
- **The refresh asks for the only order the route accepts** (`order=latest`); `newest`,
  `recent` and `desc` all answer 400, which is why live reasoning never loaded before.
- **A chat started on another profile is created on that profile** (`session.create` used
  to drop `profile` → `not_found` on the first message), and saving the model no longer
  reports `not_found` (reasoning is written only when it differs, with a `PUT /api/config`
  fallback).
- Session actions are a tidy 2×2 grid with the fifth icon centred underneath, and their
  popover resolves opaque colours so it is visible in the glass themes.

### Changed

- Security and reliability from the audit: the credential vault never falls back to
  plaintext, Android allows cleartext for LAN/Tailscale gateways, a failed send restores
  the draft and attachments, clarify/approval cards are keyed per request, and steer/queue
  reopen a stale session instead of losing the text.

## v0.0.99

### Fixed

- **A chat started on another profile is created on that profile.** `runtime.describe`
  advertises `CREATE_FIELDS` for `session.create` and `profile` is not in that set, so
  the request dropped the profile: the session was born on the gateway's home profile
  while every later call carried the selected one, and the first message died with
  `not_found`. The client now names the profile explicitly after the contract-shaped
  params (the gateway accepts it), so switching to a profile starts a chat there.
- **Saving the model no longer reports `not_found`.** The save wrote the model, then
  always ran `setGlobalReasoning`, whose `config.set` carried the live session id — one
  that belongs to another profile after a switch. The gateway refused it with
  `AuthorityRefusal('not_found')` and the raw code was rendered under the settings
  fields. The reasoning level is now written only when the dropdown differs from the
  loaded value, and a `not_found` falls back to `PUT /api/config` scoped to the profile
  (no session is minted, the active chat is left alone). Other refusals still surface.
- The reasoning dropdown re-syncs when the profile or gateway changes.

### Changed

- The reasoning write is skipped while the profile's level has not loaded yet, so a
  default of `medium` can no longer overwrite a level the user never touched.

## v0.0.98

### Added

- **Inline previews are interactive.** An `html-preview` (or `widget`) fenced block now
  runs its own scripts: theme variables are injected as resolved colours, the frame
  reports its height back and follows the content, and Preview/Code, expand and copy
  live in the header. The app CSP is off (`csp: null`) because Tauri's injected hashes
  made `'unsafe-inline'` a no-op for sandboxed frames; the iframe stays
  `sandbox="allow-scripts"` without `allow-same-origin`, so preview code cannot reach
  the app.
- Previews render **standalone** next to the message instead of inside a bubble, so a
  wide widget gets the chat column's width.
- A preview rebuilds when the theme changes and its header keeps Preview/Code on one
  line at narrow widths.

### Fixed

- **`/compress` works again.** `session.mutate` with `operation:'compress'` needs
  `expected_generation`; without it the gateway answered `invalid_params` and the app
  showed "Compression failed". The client now reads the live generation from
  `session.resume` (falling back to the cached one) and sends it.
- The session list no longer trips the gateway's `/api/sessions` cap: REST calls ask for
  `limit=100`, so the history list stops answering 422 and losing stored rows.
- The composer's context estimate works for a **stored** session: when `session.stats`
  has no live agent it falls back to the model's `effective_context_length`
  (`/api/model/info`), so the liquid fill shows on an old chat instead of staying hidden.

### Changed

- **Sakuga keeps only its typing dust.** The composer goes back to the app's own field
  (1px border, 16px radius, transparent textarea) with the Sakuga element mounted in
  `data-plain` mode for its particles, so the theme's own look wins.
- The context fill reads through the composer: `--liquid-strength` and
  `--sakuga-liquid-alpha` tune it per theme (glass themes 42%, others 18%/62%), and the
  Send button is a transparent accent outline instead of a solid block.

## v0.0.97

### Changed

- The right panel keeps four tabs: **History · Profile · Screen · Terminal**. The
  Browser tab duplicated what the bot screen already shows and could not display
  most sites anyway (they refuse to be framed), so it is gone along with its URL
  state; the switch now sizes to the tab count instead of leaving an empty cell.
- Screen and Terminal lost their URL fields and Connect buttons. Endpoints and the
  access token live in **Settings → Workspace**; each pane keeps only reload and
  close, and points there when it has no endpoint yet.
- The bot screen now relays the gateway's own Bot Desktop (`rfb.sock`), so the pane
  shows the desktop the agent actually uses instead of a private Xvfb, and it
  scales to the panel width (`resize=scale`).
- Workspace settings survive reinstalls: they are written to the app config
  directory through a new `workspace_load` / `workspace_save` bridge, not only to
  the WebView's localStorage.

### Added

- An **Open ↗** link next to each pane endpoint that hands the URL to the system
  browser, where the sign-in prompt and WebSocket both work.

## v0.0.96

### Added

- **Agent identity menu.** A shirt button beside the Hidden toggle opens a small
  panel to rename the active agent and change its picture. Renaming writes the
  display label only (`ui_meta.hermes-bots.title` + `display_name`) with a CAS
  revision, so the profile directory, memory and skills never move; a conflict
  with another client is reported instead of overwritten.
- **Crop and zoom before upload.** Picking a picture opens a square frame with a
  guide circle; drag to pan, slide to zoom (1–3x), and the 512x512 PNG that gets
  stored is exactly what the avatar shows. PNG/JPEG/WebP up to 2 MB.

### Changed

- The identity buttons stay transparent until hover or focus, matching the
  History/Profile switch instead of looking permanently pressed.
- The identity menu closes on any outside click or Escape, and drops itself when
  the active profile changes — before this it could keep showing the previous
  agent's values after switching chats, so a save could land on the wrong one.

## v0.0.95

### Added

- **Insights, in full.** The profile panel now renders the gateway's own
  `hermes insights` report: overview (sessions, messages, tool calls, tokens in
  and out, cache reads, active time), cost, per-model table and bars, tool usage
  with percentages, platforms, skills with loads/edits, daily activity with the
  streak, and the notable sessions. Without an insights route the panel falls back
  to the session summary it had before.
- **Uptime card** — days since the profile's oldest session, with its start date.
  It comes from the profile itself, so the 7/30/90-day window never shrinks it.
- **Share PNG** in the insights header: captures the whole panel (overview through
  notable sessions) at 2x and saves it to Downloads.

### Fixed

- Insights no longer fails with `422` on profiles with many sessions: the gateway
  validates `limit <= 100`, so the panel pages 100 rows at a time instead of 200.
- Skill loads and edits were always `0`. The engine only reads `arguments.name`
  while `skill_manage` sends an `operations` array, and the panel read
  `loads`/`edits` instead of `view_count`/`manage_count`; both sides are fixed.
- "Active time" no longer counts idle hours: it is measured from message
  timestamps with a 15-minute idle gap instead of `ended_at - started_at`, which
  reported weeks for a session left open overnight.

## v0.0.94

### Added

- **Five new themes.** Liquid Light and Liquid Dark bring a glass card treatment
  with Clear/Tinted and blur sliders, plus a Transparent window mode, an animated
  Galaxy backdrop and an animated Sea backdrop.
- **Session export.** The history actions grid writes a session as Markdown,
  including tool names and a header with session id, model and export time.

### Fixed

- The export's redaction only covered `?token=` query parameters and the session
  token header, so a provider key pasted into a chat was written to the file while
  the header still claimed `Redacted: true`. Redaction now covers private-key
  blocks, `sk-`/`rk-` provider keys, GitHub/Slack/Google tokens, JWTs, bearer
  headers and `password`/`secret`/`token` assignments, with tests asserting both
  that secrets disappear and that ordinary prose survives.

## v0.0.93

### Fixed

- A dropped socket no longer strands the app on "Connecting…". The reconnect
  scheduler skipped scheduling while the phase already read `connecting`, so one
  interrupted attempt stopped every retry until the user pressed Reconnect.
- Disconnects now say what happened in plain language — network reset, gateway
  restart, or a timeout — instead of the raw `IO error: … (os error 10054)`, and
  the Try again action stays available while the automatic retry continues.
- After a gateway-side compression the viewer reloads the compressed session, so
  the shortened transcript appears immediately instead of looking unchanged.

## v0.0.92

### Fixed

- **Media preview works again.** The image/video lightbox was rendered inside the
  transcript, which carries `contain: layout style`; that made the transcript the
  containing block for the fixed overlay, so the modal was confined to the chat
  box and clipped. Images could not be opened or zoomed and videos showed no
  player even though the gateway served the file. The preview now portals to
  `document.body`, covering the viewport with zoom, download and close controls.

## v0.0.91

### Fixed

- **Windows notifications open Icyteru again.** Toasts now use protocol activation
  (`icyteru://open?session=…`, registered per user) so a click from Notification
  Center focuses the window and opens the session, including after the app was
  closed to the tray. In-process activation never fired for unpackaged builds,
  which is why the old trade-off existed.
- The gateway socket no longer sits dead: a heartbeat that misses two pings
  closes the socket, and reconnects back off 2s→30s without retrying an auth
  failure forever.
- The transcript follows the keyboard on Android (`visualViewport` resize) while
  the reader is at the bottom.

### Added

- Settings remembers window size, position and maximised state, restoring them
  only when that monitor still exists.
- A background update check runs once shortly after launch and marks the Settings
  gear with a dot when a new version is out.
- Settings → **Background connection** toggles the Android foreground service.
- Android release builds enable R8 and resource shrinking (APK ~5.9 MB → 3.45 MB)
  with keep rules for Capacitor, the Java plugins and the app package.

## v0.0.90

### Added

- The Updates card shows a real download bar instead of a bare percentage:
  a theme-aware `.update-progress` track normally, and the Sakuga progress
  element when Sakuga mode is on.

### Changed

- Copy and react buttons on message bubbles lost their panel background and
  hover outline; only the icon colour changes, so the rail reads as part of the
  bubble edge.
- Every push to `beta` now builds the canary installers automatically, so a test
  build no longer needs a manual workflow dispatch (no effect on releases).

## v0.0.89

### Fixed

- Chat no longer stutters while typing in a long conversation: the composer is
  uncontrolled, growth is measured at most once per frame, and finished
  messages, panels and markdown are memoized.
- The native WebSocket bridge installs a single rustls provider at startup, so a
  `wss://` gateway can no longer panic the handshake now that both `ring` and
  `aws-lc-rs` are in the binary, and a stalled handshake gives up after 10s.

### Changed

- Backdrop layers (sky, petals) are cheaper to composite: capped device pixel
  ratio, `contain: strict`, and fills instead of full-canvas rectangles.

## v0.0.88

### Added

- **Auto-update.** The desktop app now checks the GitHub release manifest, shows
  the new version in Settings → Updates with download progress, installs it, and
  restarts itself. Update packages are signed with Icyteru's own key and the
  manifest only lists assets that carry a signature.
- Queue rows gained **Send now** (steers the message into the running turn),
  **Edit** (inline editor) and **Remove**.
- Message bubbles have copy and reaction controls on their outer edge; the
  assistant's sit on the right, the user's copy on the left.

### Fixed

- The sign-in card no longer disappears under the Sakura and Antartika theme
  decorations, and a short window scrolls instead of hiding the fields.
- Copy/react were unreachable when they only appeared on hover.
- The Sakuga composer textarea shrinks again after a message is sent.

## v0.0.87

### Added

- Notifications now leave an actionable entry in the tray menu: **Open: <title>**
  jumps to the session that sent it, and the taskbar button flashes. A Windows
  toast from an unpackaged app cannot report a click, so the tray is the honest
  place for that action.

### Fixed

- The sign-in card no longer starts above the window on a short window: it now
  scrolls inside its own box instead of relying on centring, so the fields are
  always reachable and the last button is never the only thing on screen.
- `version:check` no longer passes while `src-tauri/Cargo.lock` is stale on a
  Windows checkout (CRLF), which used to fail the release before it started.

## v0.0.86

### Changed

- The desktop app now runs on **Tauri 2** instead of Electron: a Rust host owns
  the gateway connection, the encrypted credential vault, file handling, and
  notifications, and the window uses the system WebView. The installer drops
  from about 124 MB to about 5 MB, and startup no longer spawns the Electron
  helper processes.
- Settings gained a **Window** card: the X button can quit the app or keep it
  running in the tray, with a tray menu to bring it back.
- On first launch the app offers what it can read from an older Icyteru install:
  the gateway URL, theme, and extra gateways. The saved token stays encrypted by
  the previous app's keychain entry, so you paste it once.

### Fixed

- Forgetting a gateway used to open the sign-in card with a stale connection
  error and its fields scrolled out of view.
- The Gateway URL field in Settings was stuck at 230px, and Enter on the
  composer skipped the send effect when Sakuga mode was on.

# Icyteru release notes

## v0.0.85

### Changed

- **Global model selection now matches the per-chat picker.** Settings uses the same searchable, theme-aware model list with provider tabs, provider labels, selected-provider marker, and a visible check on the selected model instead of the limited native dropdown.
- The closed global selector shows both the selected model and provider, including on Android.
- On Android the model search field no longer opens the keyboard by itself when a picker appears; tap the field to type. Desktop and web still focus it immediately.

### Fixed

- Global defaults now resolve duplicate model IDs using the authoritative global provider. If the same model is offered by several providers, Settings no longer silently selects the first inventory entry.
- The custom picker stays within the viewport: the list scrolls inside the popover and the panel opens upward when there is not enough room below, including at 390 px with no horizontal overflow.

## v0.0.84

### Added

- **Sakuga VFX, off by default.** An optional anime/manga effects layer adds impact bursts, smoke puffs, and SFX lettering on buttons, tabs, pins, and sliders, follows the active theme, and turns itself off when the system asks for reduced motion. It ships as a lazy-loaded module, so the base bundle is unchanged. Thanks to Justin Finkelman for Sakuga VFX (MIT).
- Subagent cards and the compress bar use the Sakuga progress component when the effects layer is enabled.

### Changed

- The Android build resolves Maven Central through Google's mirror first, avoiding CI throttling.

### Fixed

- **Image and video generation use the normal tool-call UI again.** The extra standalone progress card duplicated the existing tool state and got in the way of the conversation.
- The progress overlay canvas aligns to its bounding rect on Android edge-to-edge layouts and while the keyboard is open.

## v0.0.83

### Added

- **Rename sessions directly from History.** Session rows now have an inline Rename action with Save/Cancel controls, a 200-character limit, Android Back support, and conflict-safe writes that never overwrite a newer session state.
- **Native desktop context menus.** Electron now provides the expected text editing actions and opens external links only when they use HTTPS.
- **Return to the active chat from the phone Agents panel.** A dedicated mobile action makes it easy to leave the roster without changing agents.
- **Manual Android preview builds.** The beta workflow can produce a short-lived, production-signed APK only when explicitly dispatched; it validates the version, SDK, signing inputs, signer identity, and artifact before upload.

### Changed

- **Desktop runtime upgraded to Electron 45.5.0 and electron-builder 26.18.0.** Node typings now match Electron's Node 24 runtime, and production dependencies remain free of known npm vulnerabilities.
- Transparent PNG/WebP avatars keep their transparent background; a failed avatar image falls back to the agent initial instead of leaving a blank space.
- Desktop custom backgrounds accept only PNG, JPEG, or WebP images up to 8 MB and now surface validation errors in Settings.

### Fixed

- **Background subagents no longer lock the composer.** After the parent response finishes, delegated children remain visible while the primary action returns to Send; stale Tok/s and foreground working/steer controls stay hidden until a real foreground turn starts.
- **Underscores in identifiers stay visible and copyable.** Plain text such as `pesan_kalo_pake_ini`, `CONTOH_PESAN`, `snake_case`, and `__init__` is no longer paired across words and converted into accidental emphasis. Explicit `_italic_` and `**bold**` formatting still works; `__double_underscore__` text is now intentionally literal.
- Session rename handles stale revisions, missing sessions, double-submit, and Android Back/save races without closing the wrong editor or exposing raw gateway error codes.
- Notification reconnects no longer start overlapping desktop polling requests, and malformed avatar/background images fail safely.
- Markdown accepts both backtick and tilde fenced code blocks without freezing on malformed fences.

## v0.0.82

### Fixed

- **Session reasoning stays selected when switching models.** If a chat has an explicit reasoning level such as Medium, Icyteru now preserves and re-applies that session choice after a successful model switch instead of silently repainting the model's/global default such as High.
- Reasoning is restored before side data refreshes, so the chat header and the next turn stay consistent with the user's per-session selection.

## v0.0.81

### Added

- **Real Markdown tables in chat.** Assistant messages with a GFM-style header row and `|---|---|` delimiter now render as an actual table instead of raw pipe text. Cells keep inline formatting, alignment markers work, and the table uses theme-aware borders and header styling.
- On phones, long table cells wrap and the table fits the bubble width, so criteria text stays readable without clipping or horizontal page scroll.

## v0.0.80

### Fixed

- **Tool durations survive closing and reopening Icyteru.** History tool cards now reconstruct each tool's `startedAt`/`finishedAt` from the raw `session.resume` history: the assistant `tool_calls` row supplies the start timestamp and the matching tool-result row supplies the finish timestamp. Previously the display projection had no timing, so a reopened session fell back to `1 tool call` / `5 tool calls` instead of `Worked for 1m 25s · 5 tools`.

## v0.0.79

### Added

- **The “working” line now shows the real phase and elapsed time.** It reads `✍️ Writing... 12s` for `write_file`/`patch`, `⚔️ Running tools... 12s` for other tools, and `🔮 Thinking... 12s` while waiting for the first output. The three dots animate, and the timer runs in an isolated component so the transcript does not re-render every second.

### Changed

- **The Tok/s pill only appears when there is a real positive rate.** It stays hidden during thinking and tool phases, so there is no duplicate `🔮 Thinking` pill alongside the new working line.

## v0.0.78

### Fixed

- **The hidden-agent counter no longer overlaps Settings.** It now sits directly below the eye icon as a bare number, without a badge or background, so the eye and gear remain separate controls.

## v0.0.77

### Added

- **Notification taps open the session that sent them**, even when Icyteru is already open in another chat. Android emits a `sessionOpened` event from `onNewIntent` and the WebView consumes it; desktop notification-feed clicks carry the originating `session_id` into `client.openSession`. Tapping a reply/clarify/approval notification while the app is minimized now lands on the right conversation instead of only raising the app.
- **Tool activity cards sit above the assistant reply** and use the theme-aware `panel`/`surface` colors. The summary shows `Worked for N secs · N tools`, expands into a tree-connected list with tool icons, argument previews, and per-tool duration. Assistant text stays in its own bubble and is never folded into the tool card.
- **History source groups start collapsed**, so Telegram/Discord/Desktop/Jobs/Schedule lists stay compact. Searching opens the matching groups; clearing the search returns to the collapsed view.
- **Agents can be hidden from the left panel.** Hover an agent row and use the eye-off button; the eye button beside Settings lists hidden agents and restores them with Unhide. The last visible agent cannot be hidden.

### Fixed

- **Reconnect to the notification session is immediate** on Android warm starts and desktop when the window is already open; the old handler only focused the app.

## v0.0.76

### Added

- **History groups can be reordered by dragging** (carried from v0.0.74): drag the ⠿ handle beside Telegram, Discord, Schedule, Desktop, Jobs, Local, or any source group; order is saved per device.
- **Session Info shows a tap-to-copy session ID** (carried from v0.0.78): the full ID sits below the context estimate with a ✓ Copied confirmation.
- **`desktop_preview`/`preview_panel` render a real preview dock** (carried from v0.0.78/v0.0.80): embedded page, Open in browser, close, and a reopen chip. `preview_panel` works for Telegram/Discord/CLI sessions when the gateway exposes it.
- **Gateway-side preview `read`** (v0.0.80): `preview_panel action=read` fetches a public page and returns extracted visible text with pagination, instead of trying to read a cross-origin iframe.

### Fixed

- **Reconnect survives a WebView/app restart too.** The active session is now remembered in `localStorage` (gateway URL + session ID), not only in the in-memory live object. After a socket drop or Android WebView recreation, Icyteru reopens the last session instead of landing on New chat. Switching to a different gateway or starting a New chat clears the remembered ID.
- **Local sessions stay in the Local group** (v0.0.79): history also merges the profile REST list for rows the live/stored picker omits, and `local` is labelled `Local`.
- **The Tok/s pill sits above the upload button** on phone and desktop (v0.0.75), and **pinned/local session state no longer disappears** from history.

## v0.0.75

### Changed

- **The Tok/s pill now sits above the upload button** in the composer on both phone and desktop, instead of beside it. It keeps the same Thinking/tool states and a compact mobile size.

## v0.0.74

### Added

- **History groups can be reordered by dragging.** Drag the ⠿ handle beside Telegram, Discord, Schedule, Desktop, Jobs, Local, or any other source group to move it. The order is saved per device and survives restarts; touch dragging works on Android, and the handle has a 44px target.

## v0.0.73

### Fixed

- **Download buttons now work on Android.** Media attachments use a native `MediaStore` bridge instead of the HTML `download` attribute, which Android WebView ignores for `data:` URLs. Files are saved under **Downloads/Icyteru/**, with a ✓ confirmation.
- **The “Ineffa is working…” indicator no longer sticks on an idle history session.** The composer was treating a stale `SessionRow.running` flag as authoritative after a turn had already ended. It now follows the transcript/live subagent state, and reopening a session with `running: false` clears both the working indicator and the stale row.

## v0.0.72

### Fixed

- **Steer on an idle session no longer fails with `stale_generation`.** If a history session still looked like it was working but the gateway reported `running: false`, the client kept using an old execution generation. It now clears the stale working state and sends the text as a normal message instead of surfacing a gateway error.

## v0.0.71

### Added

- **Rich browser-vault cards.** Icyteru now renders `vault.unlock_prompt`, `vault.code`, and `vault.save_login` as dedicated cards: password-manager unlock, one-time code with the site/hint, and save-login with identifier + password fields. Secrets stay in the input and travel only in the answer frame; they never enter the transcript, logs, or model context.
- **Vault prompts can reach Icyteru from Telegram/Discord sessions.** When the same session is open in Icyteru, the gateway sends the vault request to that viewer instead of only local Desktop turns. If no viewer is attached, the prompt is skipped immediately rather than waiting.

### Fixed

- `vault.save_login` was previously not understood by the client, and unlock/code cards appeared as a generic “Hermes needs a secret” prompt. Each kind now has the correct title, body, fields, and reply payload.

## v0.0.70

### Fixed

- **Pinned sessions stay pinned.** Live session rows were merged without the picker fields, so their `pinned` value became false and overwrote the stored pin. History then showed only a subset of pins and a second pin attempt hit the gateway's 404 "no change" path. Live history now requests picker fields and keeps the authoritative pinned state; a regression test covers live and stored rows.

## v0.0.69

### Added

- **Code blocks are copyable and expandable.** Fenced code now has a `CODE` header with Copy and Expand actions, a Copied confirmation, and an Android/WebView clipboard fallback. Expanded code opens in a dismissible modal.
- **Subagent cards work for every session source.** Turns whose gateway route does not publish `subagent.*` events (for example a Telegram session opened in Icyteru) now poll `subagent.list` when `delegate_task` starts, so the live card still shows goals, status, and tool counts.

### Fixed

- **New Chat no longer makes the previous local session vanish.** History now merges the live feed with the stored picker; live local sessions were previously omitted from the sidebar, and New Chat now refreshes history immediately.
- **Presence dots are honest.** The selected agent always gets a live dot, and the History running dot also follows streaming, tool calls, and live subagents instead of only a gateway row flag. Stale running flags are cleared on refresh.

## v0.0.68

### Fixed

- **The Jobs history group now loads.** The gateway dashboard caps `/api/sessions` `limit` at 100, but Icyteru asked for 200, so every one-shot Jobs request returned 422 and the group silently disappeared. The client now requests the dashboard's 100-row cap, and a regression test covers the one-shot path.

## v0.0.67

### Fixed

- **Profiles no longer share history.** Switching agents clears the previous history immediately and ignores a late refresh from the profile that was just left, so an empty profile cannot show another agent's sessions.
- **Tool calls and messages stay in their own session.** Events from another session, profile, or a chat that is no longer live can no longer be painted into an empty "New chat". Approval and clarify cards remain global so they still reach you from any transport.
- **Dialpool job history is visible.** One-shot `hermes -z` sessions are hidden by the gateway's normal picker; Icyteru now fetches the active profile's jobs from the profile-prefixed REST endpoint and lists them under **Jobs**. Job sessions without a live subscription open read-only.
- **The working indicator stays honest.** A matching `session.info.running` is authoritative, with the session row and live subagents as fallbacks. After a tool-call preamble, **Ineffa is working…**, Stop, and Steer no longer disappear while the gateway is still thinking.

### Changed

- Session and side-panel refreshes are guarded by a profile epoch, preventing stale responses from repainting the newly selected agent.

## v0.0.66

### Changed

- **Abyss is now a dark-red chasm.** The teal palette is replaced with deep wine surfaces, crimson accents, and a static canyon backdrop: black/maroon cliff walls, a red rim glow, and a black bottom. No animation, so it stays calm behind long chats.
- **Antartika has falling snow.** A new `Snowflakes` layer drifts 28 SVG flakes with varied size, sway, spin, and negative delays, matching the Sakura petal treatment. The layer stays behind the chat and is hidden under `prefers-reduced-motion`.

## v0.0.65

### Fixed

- **Custom backgrounds no longer leak into signature themes.** A second, ungated `image` variable in `App.tsx` bypassed the GitHub-only check, so Sakura, Abyss, Antartika, and Kraft could render the custom GitHub image. A single gated source now drives both the backdrop and the photo layer. Only GitHub Light, GitHub Dark, and `System` when it resolves to them use a custom image.

### Changed

- **Stars got the portfolio night-sky treatment.** Three CSS depth layers, 18 individually twinkling star dots (9 bright), and 5 soft glow stars replace the old single canvas. The Stars chat surface is more transparent and unblurred so the layers read through; reduced-motion still disables every star animation.

## v0.0.64

### Changed

- **Custom background images now belong to GitHub Light/Dark only.** Paper, Stars, Sakura, Antartika, Kraft, and Abyss keep their signature backgrounds. GitHub Light uses the light image, GitHub Dark uses the dark image, and `System` follows whichever GitHub mode is active. Settings cards are labelled **GitHub Light background** / **GitHub Dark background** to match.

## v0.0.63

### Added

- **Nine themes.** Paper, Sakura, Antartika, Kraft, Stars, Abyss, GitHub Light, GitHub Dark, and System are available in Settings. Sakura now has falling petals and faint blossoms; Abyss has a deep teal-ocean backdrop; Antartika is icy blue; Kraft is warm cardboard; Stars keeps the purple night sky. GitHub themes stay deliberately plain.
- **System follows GitHub.** When the theme is `System`, light mode resolves to GitHub Light and dark mode to GitHub Dark. The pre-paint script and persisted theme validation understand the new ids.

### Changed

- Settings uses a compact 3×3 theme grid (2 columns on phones), and the theme labels now describe the palettes instead of only Light/Dark.

## v0.0.62

### Fixed

- **Session Info stays inside the viewport.** The card lived inside the resizable history panel, whose `overflow:hidden` and optional `backdrop-filter` clipped it when the panel got narrow. It now renders through a portal to `document.body`, centers in the viewport, and caps its height with scroll on short screens.

### Changed

- **Light mode has a paper background.** Default light mode now uses a warm paper color with faint ruled lines, a margin line, and subtle grain. The treatment is limited to the chat/settings surfaces so bubbles stay readable.
- **Dark-mode stars are smaller.** Canvas star sizes and CSS twinkles were reduced for a calmer night sky.

## v0.0.61

### Added

- **Thinking state in the composer.** While a turn is streaming with no output yet, the pill shows `🔮 Thinking...`; only the three dots animate and the crystal stays static. The first assistant delta switches to `⌨️ N Tok/s`; a running tool switches to `⚔️ N Tok/s`. The text check only considers assistant rows after the latest user message, so old history does not skip the thinking phase.

### Fixed

- **Tok/s no longer starts from the previous turn.** `send`, `newChat`, `openSession`, and `disconnect` now clear the rolling window, the previous `session.usage` average, and the displayed value. A new turn starts at `🔮 Thinking...` instead of showing an old `87 Tok/s`.
- **Tok/s pill follows light/dark theme.** Background, border, text, pending/tool states, and the spark use theme variables instead of hardcoded beige.

## v0.0.60

### Fixed

- **Model picker marks the real provider again.** The active marker used the first inventory row that contained the model id, so a no-override session could show a check next to Nous Portal while the header and global provider were `opencode-go`. The session/global provider is now authoritative; inventory inference is only a fallback.
- **Reasoning falls back to the current global level.** Icyteru now honors the gateway’s `explicit` flag: an inherited or frozen effort is not treated as a per-session override, so the header shows the global level when the user never chose one. `newChat()` clears the session value, and saving a global level no longer overwrites an explicit session override.

### Changed

- The reasoning fallback requires the gateway’s `config.get` response to include `explicit` and `global` (loaded by the gateway restart). Older gateways keep the previous effective-value behavior until restarted.

## v0.0.59

### Fixed

- **History no longer shrinks after a reconnect.** A forced reconnect used to land on the `default` profile even when another profile was active, and a transient `session.list` picker failure fell back to a live-only subset that overwrote the history list. Reconnect now preserves the active profile, merges fallback rows instead of dropping omitted sessions, and also merges the picker page for a same-gateway reconnect. Covered by new client-state tests.

## v0.0.58

### Added

- **Session Info in history.** Every session row now has a small bar-chart button next to the pin. It opens a `📊 Session Info` card with the session title, `Messages`, and `Estimated context` tokens. Live sessions read `session.stats`; history mounts fall back to a transcript estimate. Closes with `×`, outside click, Escape, or Android Back.

### Fixed

- **`/usage` works in Icyteru.** The gateway’s `slash.exec` authorizes only local sessions, so `/usage` in Telegram/history sessions returned `permission_denied`. Icyteru now answers `/usage` client-side from `session.stats` (model, input/output, total, API calls, context) with a transcript estimate as fallback; no gateway config change is needed.

## v0.0.57

### Fixed

- **Non-image attachments work in messaging and history sessions.** The gateway’s `file.attach` used to return `permission_denied` whenever a Telegram or history-mounted session had no local launch policy. It now stages under the profile’s attachments store and returns an absolute `@file:` ref. New chats are resumed/subscribed before staging, and a `permission_denied` upload re-subscribes once and retries. **Requires a gateway restart.**
- **A stale session open can no longer overwrite the active chat.** `openSession()` now carries an open epoch; after every async resume/history read it verifies the request is still the latest before changing the live session, transcript, model, or reasoning. The A→B race is covered by a deferred-response regression test.
- **Queued messages resume receipt polling after a reconnect.** Entries retained across `disconnect()` are checked again after the next successful connection instead of staying `queued` forever. A reconnect regression test verifies the receipt poll and terminal cleanup.
- **Sent files and images now appear in your own bubble.** `send()` keeps attachment metadata on the user transcript row; images render inline, files and small text/Markdown files render as chips with preview/download, and assistant media stays unchanged. No gateway media route is needed for the local preview.

## v0.0.56

### Fixed

- **Reasoning updates in the header immediately.** After choosing a session reasoning level, the top bar shows the chosen value right away; it no longer waits for the next chat message while the gateway’s cached agent still reports the old level. Global reasoning changes also repaint the header immediately.
- **Settings global defaults are profile-wide again.** The Default model and Default reasoning dropdowns read the profile defaults, not the currently open session. Opening a chat with a per-session model or reasoning no longer makes that session value look global.

## v0.0.55

### Changed

- **Agent roster is quieter.** The left panel no longer shows a last-active time (`4h`, `20d`, …) next to each profile; it keeps the avatar, name, presence dot, and pin.

### Fixed

- **Reasoning now follows the session and the global default correctly.** The top-bar level uses the session override, falls back to the profile’s global reasoning when the session has none, and only then falls back to `medium`. Saving a global default refreshes the active session’s value; a new empty chat shows the global default instead of a hardcoded `Med`.

## v0.0.54

### Fixed

- **The model header now survives session switches, profile switches, and an app restart.** The active model is taken from the session row’s stored `model` (`sessions.model`) instead of `/api/model/options` or `session.resume` info, which can report the profile default for messaging sessions. Changing a model updates that row immediately; returning to the chat later still shows the model chosen for that chat. Model-options refreshes preserve the active row value.

## v0.0.53

### Fixed

- **The model header now follows the open session.** `refreshSideData()` and `openSession()` request `/api/model/options?session_id=<session>`, so switching the model in one chat can no longer repaint another chat’s header with the profile default. Model options are refreshed again after a session resumes, and a regression test covers the session-scoped URL.
- **Phone touch targets.** The header back `‹` keeps its compact 28px visual but now has a 44px hit area, and the Settings link is 46×44. At 390px the header has no horizontal overflow and the title stays around 106px.

## v0.0.52

### Fixed

- **Forget gateway now also unregisters push notifications.** On Android, forgetting a gateway retrieves the current FCM token, calls the gateway’s `/api/plugins/icyteru-push/unregister`, stops the foreground service, and deletes the device token. A stale token can no longer keep sending notifications while the app is on the Connect screen. If the gateway is unreachable, deleting the device token still lets FCM prune it on the next send.

## v0.0.51

### Fixed

- **One assistant message no longer splits around a tool block.** When `message.complete` replaces a streamed preamble with a different final answer, every tool `textOffset` is moved to the end of the final text. The final bubble stays whole and the tool block appears after it. Normal turns with separate assistant messages still show each message’s tool block in event order.
- **Windows notification previews are cleaner and longer.** The renderer now uses a 280-character preview, strips bullets/code, preserves `~/` paths, fixes spacing before punctuation, and cuts at a sentence or word boundary. Long final answers no longer look like they stopped at the first heading.

## v0.0.50

### Fixed

- **Windows notifications now use the final reply.** The desktop renderer waits for 2 seconds of stable, non-streaming state with no running tool and no live subagent before notifying. A tool-call preamble such as “Aku siapin release…” no longer produces a toast; the final answer does. Clarify and approval questions still notify immediately.

## v0.0.49

### Added

- **Android hardware Back navigation.** Back now closes an open media preview, model/reasoning menu, send menu, or queue pill first; then Settings → chat, history panel → chat, chat → roster, and only exits the app from the roster. The header back arrow keeps working as before.
- **Subagent progress card.** Delegated work appears as a `N subagents` pill with queued/thinking/tool/completed/failed/timed-out/stopped states, the current goal, `2/3` progress, and an expandable task list.
- **Version single-source.** `package.json` is the only version input. `npm run version:set -- 0.0.49` updates Android `versionCode`/`versionName`, `src/version.ts`, `package-lock.json`, and README asset names. `npm run version:check` runs in CI before a release build.
- **Tok/s mode animations.** The composer pill uses a soft typing tap for `⌨️` chat output and a clash swing with a small `✦` spark for `⚔️` tool calls. Both respect `prefers-reduced-motion: reduce`.
- **Preview shots.** `?shot=tok-chat`, `?shot=question-multi`, and `?shot=remote-clarify-multi` for visual QA.

### Changed

- **Clarify multi-select is comma-safe.** Selected choices are stored as arrays, so labels containing commas keep their ✓ indicator. Multi-select answers are sent as 1-based choice indices (`"1, 3"`), which the gateway resolves back to the original labels.
- **Clarify submit guard.** `Send answers` is disabled until at least one question has a non-empty answer. A sending lock blocks double submits and shows `Sending…`; partial answers remain allowed.
- **Model menu resets on close.** Closing via toggle, outside click, Escape, Back, or a successful switch clears the search filter and returns the provider tab to **All**.
- **Agent selection from Settings.** Clicking an agent in the desktop sidebar while Settings is open now returns to chat with that agent instead of leaving the screen on Settings.
- **Touch targets.** On phones and coarse pointers, header actions, sidebar icons, pins, attach, jump-latest, media preview close/download/zoom, send menu, queue pill, and queue actions are at least 44px. The 390px header still fits with a readable title.
- **Electron packaging.** `@capacitor/*` and `@fontsource/inter` moved to devDependencies; `app.asar` now carries only the runtime `ws` dependency (1.4 MB) instead of bundling the Capacitor and font packages.
- **Notification stacking.** Each event keeps its own notification. The FCM collapse tag was removed, while `icyteru_session_id` still deep-links a background tap to the right session.
- **Unsigned desktop builds are documented.** Release notes and README explain the Windows SmartScreen and macOS Gatekeeper bypass. Real signing still requires Apple Developer ID/notarization and a Windows code-signing certificate in Actions secrets.
- **Android security hardening.** App backups are disabled, cleartext HTTP/WS is limited to `localhost`, `127.0.0.1`, and `10.0.2.2`, and data-extraction rules exclude shared preferences, files, and databases.
- **Markdown fences.** The parser now handles 3+ backticks/tildes, info strings with spaces, 4-backtick fences, and malformed blocks without freezing the renderer.
- **Composer and phone navigation.** The Stop/Steer/Queue menu closes on outside click and Escape. Phone New chat clears the search and returns to chat. Forget gateway requires a second **Forget gateway? / Keep** confirmation.
- **Android foreground service.** `IcyteruConnectionService` handles `onTimeout()` for Android 15 and stops when the connection leaves `ready`.
- **Release workflow.** The Android build derives `ANDROID_SDK_ROOT` from the installed SDK in the same shell, and the release job verifies the derived version files before building.
- **Pin controls and headers.** Pin buttons use one SVG icon with 44px phone targets. The mobile header keeps a 22px avatar and a readable title. Tablet history uses a right-side drawer, and the 981–1099px header compacts without overlapping.

### Fixed

- **Tool rows complete independently.** A `tool.generating` placeholder is adopted by the real `tool.start` call, so a finished tool row stops spinning instead of waiting for the last tool call in the turn.
- **Connection probe isolation.** Probing a gateway no longer mutates the live client’s token/cookie or attaches the probe socket to the live transcript; connection state is saved and restored around the probe.
- **Media plugin path safety.** `/media` only serves Hermes media/cache roots (plus `HERMES_MEDIA_ALLOW_DIRS`), sends `attachment` and `nosniff` headers, and cannot expose the Firebase service-account key.
- **Notification feed privacy.** The feed moved to `~/.hermes/state/icyteru-push/` with 700/600 permissions, 240-character previews, 24-hour/50-entry retention, and a file lock for concurrent writes.
