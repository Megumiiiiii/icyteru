#!/usr/bin/env bash
# Publish a versioned release: installers on the tag's release (Latest, with the
# notes as What changed), the update feed the app reads on `latest`, and the old
# `native` feed so builds before 0.0.120 update in place once.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${ICYTERU_VERSION:?ICYTERU_VERSION is required}
tag="v$version"
repo=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}
notes=${NOTES_FILE:-dist/notes.md}
apk="dist/icyteru-$version.apk"
exe="dist/icyteru-setup-$version.exe"
for file in "$apk" "$exe" "$notes"; do
  [ -s "$file" ] || { echo "::error::missing $file"; exit 1; }
done

sign() { npx --yes '@tauri-apps/cli@2' signer sign "$1" >/dev/null; }
sig_of() { tr -d '\r\n' < "$1.sig"; }
feed() {
  jq -n --arg version "$1" --arg url "$2" --arg signature "$3" '{version: $version, url: $url, signature: $signature}'
}

sign "$apk"
sign "$exe"
sig_apk=$(sig_of "$apk")
sig_exe=$(sig_of "$exe")

# The versioned release: the installers and the full notes.
if ! gh release view "$tag" >/dev/null 2>&1; then
  gh release create "$tag" --title "Icyteru $version" --notes-file "$notes" --latest
fi
gh release upload "$tag" "$apk" "$exe" --clobber

base="https://github.com/$repo/releases/download/$tag"
feed "$version" "$base/icyteru-setup-$version.exe" "$sig_exe" > icyteru.json
feed "$version" "$base/icyteru-$version.apk" "$sig_apk" > icyteru-android.json

# The feed the app reads (a small pre-release tag that only holds the two JSON files).
gh release view latest >/dev/null 2>&1 || gh release create latest --prerelease --latest=false \
  --title "Icyteru updates" --notes "Automatic update feed for the Icyteru app. Installers live in the versioned releases."
gh release upload latest icyteru.json icyteru-android.json --clobber

# The bridge for builds up to 0.0.1.72, which still read `native` and expect
# their old file names in the signature. Signing a copy under the old name is
# enough; the URL points at the real asset.
mkdir -p dist/legacy
legacy_apk="dist/legacy/icyteru-native-$version.apk"
legacy_exe="dist/legacy/icyteru-native-setup-$version.exe"
cp "$apk" "$legacy_apk"
cp "$exe" "$legacy_exe"
sign "$legacy_apk"
sign "$legacy_exe"
feed "$version" "$base/icyteru-setup-$version.exe" "$(sig_of "$legacy_exe")" > native.json
feed "$version" "$base/icyteru-$version.apk" "$(sig_of "$legacy_apk")" > native-android.json
gh release view native >/dev/null 2>&1 || gh release create native --prerelease --latest=false \
  --title "Icyteru Native (old builds)" --notes "Old update feed for builds before the Icyteru 0.0.120 rename. Kept only so those builds update once."
gh release upload native native.json native-android.json --clobber
gh release edit native --title "Icyteru (old builds, up to 0.0.1.72)" --prerelease=true >/dev/null 2>&1 || true
