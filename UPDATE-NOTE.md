# UPDATE NOTE — Icyteru client

Catatan rilis client. Berkas utama/riwayat gateway ada di `~/UPDATE-NOTE.md`.
Terakhir diperbarui: **18 Dec 2026 16:30 WIB**.

## Latest release — v0.0.117 (verified)

- **Tag / commit:** `v0.0.117` → `655c659` (`655c659fe231a50aaf75d40cfc1d4ef7b7b9918c`,
  `ci(release): drop macOS and Linux from release workflow, build Windows and Android only`).
- **Workflow run:** `50264484559` (workflow `Release`, event `push`, **attempt 1**, 4/4 jobs
  green, no rerun), `2026-12-18T09:15:57Z` → `2026-12-18T09:19:43Z` (3m46s).
  Jobs: `Check tag matches package.json` `155030973998`, `Build (windows)` `155031028629`,
  `Build (Android)` `155031028675`, `Publish GitHub Release` `155032847898`.
- **Published:** `2026-12-18T09:19:40Z` = **18 Dec 2026 16:19:40 WIB**, `isDraft: false`,
  `isPrerelease: false`, `targetCommitish: main`.
- **Platform:** Windows + Android only (macOS/Linux jobs removed from the workflow).
- **Assets (4/4 `state=uploaded`):**
  - `Icyteru-0.0.117.apk` — 7,729,959 B, versionCode **117** / versionName **0.0.117**,
    `dev.megumii.icyteru`, minSdk 23, targetSdk/compileSdk 35, signer
    `CN=Icyteru, OU=Mobile, O=Icyteru, L=Jakarta, ST=Jakarta, C=ID`
    (cert SHA-256 `f958052cf0433130271a789a27e628e39d82a8c4b123ddf8c82b16fc4ab317be`),
    sha256 `87c231dc5b3a945bf7c9367246578ac96689a52dec58acb6432ffd86e0b5a4ef`.
  - `Icyteru_0.0.117_x64-setup.exe` — 8,390,712 B (+ `.sig` 440 B).
  - `latest.json` — 725 B.
- **`latest.json`:** `version: "0.0.117"`, `pub_date` `2026-12-18T09:19:34.087Z`,
  `notes: "Icyteru 0.0.117"`, platforms **only `windows-x86_64`** →
  `https://github.com/Megumiiiiii/icyteru/releases/download/v0.0.117/Icyteru_0.0.117_x64-setup.exe`
  (signed). macOS/Linux tetap di v0.0.116 (tidak ada entry update untuk 0.0.117).
- **Diff v0.0.116 → v0.0.117:** 21 commits, 38 files, +5,537 / −268. Isi: companion pet Visi →
  Starlight Fairy (aurora WebGL SDF spirit), Groups/Phaeton rooms + multi-room switcher,
  Windows HKCU "Send to Icyteru" Explorer menu, Inbox filter Telegram/Discord, background-process
  notices, right-panel Preview tab, stream/session/compress fixes, dan perubahan CI di atas.
- **Lanes:** `main` == `origin/main` == `origin/beta` == `v0.0.117` == `655c659`.

## Previous releases

- **v0.0.116** — `v0.0.116` → `f264607`, run `49546107711` (attempt 2, 6/6 green), 10 assets,
  published 15 Dec 2026 20:25:22 WIB, APK versionCode 116.
- **v0.0.115** — `v0.0.115` → `cd95035`, run `49337485314` (attempt 3, 6/6 green), 10 assets,
  APK versionCode 115.
- **v0.0.114** — `v0.0.114` → `d831bf6`, run `49264577624` (attempt 1, 6/6 green), 10 assets,
  APK versionCode 114.

Detail lengkap tiap rilis ada di `~/icyteru/STATUS.md` dan `~/UPDATE-NOTE.md`.
