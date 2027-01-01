# hermes-hands node (vendored)

These are the desktop node client of the `hermes-hands` plugin (MIT, from
`~/.hermes/plugins/hermes-hands/client/` on the gateway): it dials the relay and
runs the automation scripts the gateway sends. Synced from `origin/main` (`0f91554`: set-of-marks perception `see()` / `click_mark()`, plus CDP browser control, direct file ops, `--read-only` guard, and audit log).

Icyteru only manages the process (start / stop / log); see `src-tauri/src/hands.rs`.
The relay lives in the Hermes gateway, so nothing listens on this PC.

Prerequisites on the PC: Python 3 and

    pip install -r requirements.txt
