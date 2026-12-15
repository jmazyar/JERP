#!/usr/bin/env bash
# Tidies GitHub's generated release notes, read from stdin: drops the "New Contributors"
# section and the "by @user" credit on each change, keeping the changes and the
# Full Changelog link.
set -euo pipefail

awk '
  /^## New Contributors/ { skip = 1; next }
  skip && /^(## |\*\*)/ { skip = 0 }
  !skip
' | sed -E 's/ by @[A-Za-z0-9-]+(\[bot\])? in / in /' | cat -s
