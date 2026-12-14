#!/usr/bin/env bash
# Writes a version (e.g. 1.2.0 or v1.2.0) into Cargo.toml and tauri.conf.json.
set -euo pipefail
V="${1#v}"
if ! [[ "$V" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.+][0-9A-Za-z.-]+)?$ ]]; then
  echo "Invalid version: '$1' (expected e.g. 1.2.0)" >&2
  exit 1
fi
# perl behaves the same on Linux, macOS and Windows (Git Bash) runners.
# Cargo.toml: only the first `version = "..."` line ([workspace.package]).
perl -0pi -e "s/^version = \"[^\"]*\"/version = \"$V\"/m" Cargo.toml
perl -pi -e "s/\"version\": \"[^\"]*\"/\"version\": \"$V\"/" src-tauri/tauri.conf.json
echo "Version set to $V"
grep -m1 '^version' Cargo.toml
grep '"version"' src-tauri/tauri.conf.json
