#!/usr/bin/env bash
# Writes the text of the one release, "latest": the build date, an
# introduction and a downloads table. There are no version numbers.
# Usage: release-notes.sh <build date, YYYY-MM-DD> <repository> <dist-folder>
# SERVER=true adds the company server image to the table.
set -euo pipefail

build=$1
repository=$2
dist=$3
base="https://github.com/$repository/releases/download/latest"
image="ghcr.io/${repository%%/*}/jerp-server:latest"
image="${image,,}"

size() {
  awk -v bytes="$(wc -c < "$1")" 'BEGIN { printf "%.1f MB", bytes / 1048576 }'
}

# row <platform> <notes> <file pattern>...: one row per matching file.
row() {
  local platform=$1 notes=$2 pattern file
  shift 2
  for pattern in "$@"; do
    for file in "$dist"/$pattern; do
      [[ -f "$file" ]] || continue
      file=$(basename "$file")
      echo "| $platform | [$file]($base/$file) | $(size "$dist/$file") | $notes |"
    done
  done
}

cat <<INTRO
Built on $(date -u -d "$build" '+%-d %B %Y'). The app shows this date at the bottom of its menu.

JERP is all-in-one business software: ERP, CRM and HR (with payroll and recruiting) in one app, for desktop, mobile, the web and a company server.

## Downloads

| Platform | File | Size | Notes |
| --- | --- | --- | --- |
INTRO
row "Windows 10 and 11" "Installer. Most people want this one." '*.msi'
row "Windows 10 and 11" "Alternative installer." '*-setup.exe'
row "macOS" "Apple silicon and Intel Macs." '*.dmg'
row "Linux" "Runs on any distribution: make it executable, then open it." '*.AppImage'
row "Linux (Debian, Ubuntu)" "" '*.deb'
row "Linux (Fedora, openSUSE)" "" '*.rpm'
row "Android" "Allow installing from this source when asked." '*.apk'
row "iOS" "For TestFlight and the App Store." '*.ipa'
row "Web" "Static site: unzip onto any web server." 'JERP-web.zip'
if [[ "${SERVER:-false}" == true ]]; then
  echo "| Company server | \`docker pull $image\` | | Run it with docker compose: see the README. |"
fi

cat <<OUTRO

[SHA256SUMS.txt]($base/SHA256SUMS.txt) lists a checksum for each file.

## Getting started

1. Install the app for your system, or open the web app.
2. Sign in as **admin** with the password **admin**, then change it under **Users & roles → Set password**.
3. Try the demo company first, or start fresh under **Data & backup**.

For a team, run the company server: see the [server guide](https://github.com/$repository/blob/main/docs/SERVER.md).
OUTRO
