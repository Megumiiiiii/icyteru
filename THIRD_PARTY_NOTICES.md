# Third-party notices

## Hermes Agent

Copyright (c) 2025 Nous Research

Icyteru speaks the Hermes gateway protocol used by Hermes Desktop and the
dashboard (`GET /api/status`, WebSocket `/api/ws`, JSON-RPC methods such as
`prompt.submit`, and `message.delta` events).

`shared/protocol.ts` adapts the WebSocket URL construction from
`apps/shared/src/websocket-url.ts` and the desktop helper `buildGatewayWsUrl`
(`ws://` or `wss://` plus `/api/ws?token=` or `?ticket=`).

The JSON-RPC framing in `electron/socket.ts` follows
`apps/shared/src/json-rpc-channel.ts`: one JSON-RPC 2.0 object per text frame,
events as `{ "method": "event" }` notifications, and approval or clarify
questions as server requests answered with the same id. That file is a smaller
client written for Icyteru, not a copy of the Desktop client's reconnect code.

Hermes Agent is MIT licensed:

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

Source: https://github.com/NousResearch/hermes-agent

## Inter

The interface uses the Inter typeface via `@fontsource/inter`.
Inter is licensed under the SIL Open Font License 1.1.
https://github.com/rsms/inter

## Akeru Bot

The layout is inspired by Akeru Bot (https://github.com/opencoredev/akeru-bot),
which is MIT licensed. Icyteru does not copy Akeru source code or assets.

## Sakuga VFX

Copyright (c) 2026 Justin Finkelman

`src/sakuga-core.js` is adapted from Sakuga VFX (`core.js`), which provides the
optional canvas-based anime/manga UI visual effects layer. Sakuga VFX is MIT
licensed.

The optional UI components under `src/sakuga-button.js`, `src/sakuga-input.js`,
`src/sakuga-toast.js` and `src/sakuga-textarea.js` come from the same project
(`button/`, `input/`, `toast/`). The embedded copy of `core.js` in each file is
removed so they reuse `src/sakuga-core.js`; `sakuga-textarea.js` is a local fork
of `input.js` with a multiline `<textarea>` instead of a single-line `<input>`.

Source: https://github.com/finktheartist/sakuga-vfx

## osu!lazer (`osu-resources`)

Copyright (c) ppy Pty Ltd

The optional tactile UI and keyboard sound effect samples under `public/sfx/osu/`
(played by `src/uiSounds.ts`) are sourced from `ppy/osu-resources` for osu!lazer.
`ppy/osu-resources` assets are licensed under Creative Commons Attribution-NonCommercial
4.0 International (CC BY-NC 4.0); osu!lazer code is MIT licensed.

Sources:
- https://github.com/ppy/osu-resources
- https://github.com/ppy/osu

## irodori-cpu & Irodori-TTS v5

Icyteru's optional `Irodori (JP)` Spoken Progress engine integrates with
`irodori-cpu` (Apache License 2.0) running on the user's Hermes gateway host
(neither the binary nor model weights are bundled in Icyteru builds).

`irodori-cpu` runs Aratako's Irodori-TTS v5-Small / v5-Small-MF and
Semantic-DACVAE-Japanese-32dim models (MIT License), converted to GGUF via
`speech.cpp`.

Sources:
- https://github.com/nyosegawa/irodori-cpu
- https://github.com/Aratako/Irodori-TTS
- https://github.com/nyosegawa/speech.cpp
