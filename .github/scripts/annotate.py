#!/usr/bin/env python3
"""Pass cargo's output through unchanged and turn its errors into annotations.

    cargo clippy ... 2>&1 | python3 .github/scripts/annotate.py

Compiler and lint errors, and failed tests, then appear on the run's summary
page, which can be read without signing in, instead of only in the log.
"""
import re
import sys

ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
ERROR = re.compile(r"^error(\[\w+\])?: (.+)$")
WHERE = re.compile(r"^\s*--> (.+?):(\d+):(\d+)$")
PANIC = re.compile(r"^thread '([^']*)'(?: \(\d+\))? panicked at (.+?):(\d+):(\d+):$")
FAILED = re.compile(r"^test (\S+) \.\.\. FAILED$")
LIMIT = 10  # GitHub shows ten error annotations a step


def escape(text, prop=False):
    text = text.replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    return text.replace(":", "%3A").replace(",", "%2C") if prop else text


def main():
    found, seen, failed = [], set(), []
    error = None
    panic = None
    for raw in sys.stdin:
        sys.stdout.write(raw)
        line = ANSI.sub("", raw.rstrip("\n"))
        if panic is not None:
            # The panic message is the lines after "panicked at", up to the backtrace note.
            if line.startswith("note:") or line.startswith("----") or not line.strip():
                found.append(panic)
                panic = None
            elif len(panic["message"]) < 1500:
                panic["message"] += ("\n" if panic["message"] else "") + line
            continue
        m = ERROR.match(line)
        if m and not m.group(2).startswith(("could not compile", "aborting due to", "test failed")):
            error = m.group(2)
            continue
        m = WHERE.match(line)
        if m and error:
            found.append({"file": m.group(1), "line": m.group(2), "col": m.group(3),
                          "title": "Rust error", "message": error})
            error = None
            continue
        m = FAILED.match(line)
        if m:
            failed.append(m.group(1))
            continue
        m = PANIC.match(line)
        if m:
            panic = {"file": m.group(2), "line": m.group(3), "col": m.group(4),
                     "title": "Test failed: " + m.group(1), "message": ""}
    if panic is not None:
        found.append(panic)
    sys.stdout.flush()
    # A failed test whose panic was not recognised is still named.
    named = {f["title"] for f in found}
    for test in failed:
        if not any(t.endswith(test) or t.endswith(test.rsplit("::", 1)[-1]) for t in named):
            found.append({"file": "", "line": "", "col": "", "title": "Test failed: " + test, "message": ""})
    for f in found:
        key = (f["file"], f["line"], f["title"], f["message"])
        if key in seen:
            continue
        seen.add(key)
        if len(seen) > 3 * LIMIT:
            break
        # GitHub shows ten of each level a step: further errors go out as warnings, then notices.
        level = ("error", "warning", "notice")[(len(seen) - 1) // LIMIT]
        where = f"file={escape(f['file'], True)},line={f['line']},col={f['col']}," if f["file"] else ""
        print(f"::{level} {where}title={escape(f['title'], True)}::{escape(f['message'] or f['title'])}")


if __name__ == "__main__":
    main()
