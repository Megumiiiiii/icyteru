#!/usr/bin/env bash
# Writes the release notes (GitHub's "What changed"): the highlights of this
# version when packaging/release-intro-<version>.md has them, every commit
# grouped by kind, then every commit since the tag before.
set -euo pipefail
tag=$1
out=$2
version=${tag#v}
cd "$(dirname "$0")/.."

prev=$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || true)
range="${prev:+$prev..}$tag"

{
  echo "## What changed"
  echo
  if [ -f "packaging/release-intro-$version.md" ]; then
    cat "packaging/release-intro-$version.md"
    echo
  fi

  commits=$(git log --no-merges --pretty='%s%x09%h' "$range")
  features=$(printf '%s\n' "$commits" | grep -E '^(feat|perf|style|ux)[(:]' || true)
  fixes=$(printf '%s\n' "$commits" | grep -E '^fix[(:]' || true)
  other=$(printf '%s\n' "$commits" | grep -Ev '^(feat|perf|style|ux|fix)[(:]' || true)

  emit() {
    local title=$1 rows=$2
    [ -n "$rows" ] || return 0
    echo "### $title"
    echo
    printf '%s\n' "$rows" | while IFS=$'\t' read -r subject sha; do
      echo "- $subject (\`$sha\`)"
    done
    echo
  }
  emit "Features" "$features"
  emit "Fixes" "$fixes"
  emit "Other changes" "$other"

  echo "### Every commit since ${prev:-the beginning}"
  echo
  printf '%s\n' "$commits" | while IFS=$'\t' read -r subject sha; do
    echo "- $subject (\`$sha\`)"
  done
  echo
  if [ -n "$prev" ]; then
    echo "**Full Changelog**: https://github.com/${GITHUB_REPOSITORY:-Megumiiiiii/icyteru}/compare/$prev...$tag"
    echo
  fi
  cat <<'EOF'
## Install notes

- **Windows:** the installer is unsigned. SmartScreen may say "Windows protected your PC"; choose **More info → Run anyway**.
- **Android:** the APK keeps the same signing key and package, so it updates in place.
- **Updating:** builds up to 0.0.1.72 update themselves to this release once; after that the app follows the `latest` feed.
EOF
} > "$out"
