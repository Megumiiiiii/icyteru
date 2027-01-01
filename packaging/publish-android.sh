#!/usr/bin/env bash
# Sign the APK for the updater and put it where the app looks for updates (src/update.rs).
set -euo pipefail
cd "$(dirname "$0")/.."
version=$ICYTERU_NATIVE_VERSION
release=native
name=icyteru-native-$version.apk

npx --yes '@tauri-apps/cli@2' signer sign "dist/$name" >/dev/null
gh release upload "$release" "dist/$name" --clobber

# Last, so it never points to something that is not there yet.
jq -n --arg version "$version" --arg signature "$(tr -d '\r\n' < "dist/$name.sig")" \
  --arg url "https://github.com/$GITHUB_REPOSITORY/releases/download/$release/$name" \
  '{version: $version, url: $url, signature: $signature}' > native-android.json
gh release upload "$release" native-android.json --clobber

# The one before stays for whoever is downloading it right now.
gh release view "$release" --json assets --jq '.assets[].name' |
  { grep -E '^icyteru-native-[0-9.]+\.apk$' || true; } | sort -rV | tail -n +3 |
  while read -r old; do gh release delete-asset "$release" "$old" --yes; done
