#!/usr/bin/env python3
"""Mirror the documentation in docs/ (and the README) to the GitHub wiki.

The pages are written and reviewed in the repository; the wiki is a copy that
is easy to read and browse. Run from the repository root:

    python3 .github/scripts/wiki.py --check
        Check every link and #anchor in the docs; no output files.

    python3 .github/scripts/wiki.py OWNER/REPO BRANCH OUT_DIR
        Check, then write the wiki pages, _Sidebar.md, _Footer.md and the
        pictures they use into OUT_DIR (a clone of OWNER/REPO.wiki.git).

Links between pages become wiki links, pictures are copied into the wiki, and
links to other files in the repository point at them on GitHub.
"""
import os
import re
import shutil
import sys
from pathlib import Path

ROOT = Path.cwd()

# Repository file → wiki page. Pages in docs/guide/ are added in the order
# GUIDE.md lists them, named after their first heading.
FIXED = {
    "README.md": "Home",
    "docs/GUIDE.md": "User-guide",
    "docs/SERVER.md": "Server-guide",
    "docs/TESTING.md": "Testing",
    "docs/RELEASING.md": "Building-and-releasing",
    "docs/DEVELOPMENT.md": "Developing",
}

# Pages for developers: their links are checked too, but the wiki is only for
# using the app, so they stay in the repository and links to them point there.
REPO_ONLY = {"docs/TESTING.md", "docs/RELEASING.md", "docs/DEVELOPMENT.md"}

TITLES = {}  # guide pages: repository path → their heading, for the sidebar

FENCE = re.compile(r"^\s*(```|~~~)")
LINK = re.compile(r"(\]\()([^)\s]+)(\))|((?:href|src)=\")([^\"]+)(\")")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")


def outside_code(text):
    """Yield (line number, line) for lines that are not inside a fenced code block."""
    fenced = False
    for n, line in enumerate(text.split("\n"), 1):
        if FENCE.match(line):
            fenced = not fenced
            continue
        if not fenced:
            yield n, line


def slug(heading):
    """The #anchor GitHub gives a heading."""
    s = re.sub(r"<[^>]+>", "", heading)  # HTML such as icons
    s = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", s)  # links keep their text
    s = s.strip().lower()
    s = re.sub(r"[^\w\- ]", "", s)
    return s.replace(" ", "-")


def anchors_of(text):
    found, seen = set(), {}
    for _, line in outside_code(text):
        m = HEADING.match(line)
        if m:
            a = slug(m.group(2))
            if a in seen:
                seen[a] += 1
                a = f"{a}-{seen[a]}"
            else:
                seen[a] = 0
            found.add(a)
        for m in re.finditer(r"<(?:a|h\d)[^>]*\b(?:id|name)=\"([^\"]+)\"", line):
            found.add(m.group(1))
    return found


def wiki_name(title):
    title = re.sub(r"[^\w\- ]", "", title).strip()
    return re.sub(r"\s+", "-", title)


def pages():
    """Repository path → wiki page name, in sidebar order."""
    result = dict(FIXED)
    guide = (ROOT / "docs/GUIDE.md").read_text()
    for target in re.findall(r"\]\((guide/[\w-]+\.md)\)", guide):
        path = f"docs/{target}"
        if path in result:
            continue
        text = (ROOT / path).read_text()
        title = next((m.group(2) for _, l in outside_code(text) if (m := HEADING.match(l)) and m.group(1) == "#"), None)
        if not title:
            raise SystemExit(f"{path}: no '# Title' heading to name the wiki page")
        result[path] = wiki_name(title)
        TITLES[path] = title
    for p in sorted((ROOT / "docs/guide").glob("*.md")):
        rel = p.relative_to(ROOT).as_posix()
        if rel not in result:
            raise SystemExit(f"{rel} is not listed in docs/GUIDE.md")
    return result


def convert(path, text, names, anchors, repo, branch, problems, assets):
    """Check (and, with a repo, rewrite) the links of one page."""
    here = Path(path).parent
    out = []
    fenced = False
    for n, line in enumerate(text.split("\n"), 1):
        if FENCE.match(line):
            fenced = not fenced
        if fenced or FENCE.match(line):
            out.append(line)
            continue

        def fix(m):
            pre, target, post = (m.group(1), m.group(2), m.group(3)) if m.group(1) else (m.group(4), m.group(5), m.group(6))
            if re.match(r"^[a-z][a-z0-9+.-]*:", target, re.I):
                return m.group(0)  # https:, mailto: …
            file, _, frag = target.partition("#")
            if not file:
                if frag not in anchors[path]:
                    problems.append(f"{path}:{n}: no heading for #{frag}")
                return pre + (f"https://github.com/{repo}/wiki/{names[path]}#{frag}" if repo else target) + post
            dest = os.path.normpath(here / file).replace(os.sep, "/")
            if dest in names:
                if frag and frag not in anchors[dest]:
                    problems.append(f"{path}:{n}: {dest} has no heading for #{frag}")
                if dest in REPO_ONLY:
                    new = f"https://github.com/{repo}/blob/{branch}/{dest}" + (f"#{frag}" if frag else "")
                else:
                    new = f"https://github.com/{repo}/wiki/{names[dest]}" + (f"#{frag}" if frag else "")
            elif (ROOT / dest).exists():
                if dest.endswith(".md"):
                    problems.append(f"{path}:{n}: {dest} is not mirrored to the wiki")
                if dest.startswith("docs/") and (ROOT / dest).is_file() and not dest.endswith(".md"):
                    assets.add(dest)  # pictures are copied into the wiki
                    new = f"https://github.com/{repo}/wiki/{dest}"
                else:
                    kind = "tree" if (ROOT / dest).is_dir() else "blob"
                    new = f"https://github.com/{repo}/{kind}/{branch}/{dest}" + (f"#{frag}" if frag else "")
            else:
                problems.append(f"{path}:{n}: {target} does not exist")
                return m.group(0)
            return pre + (new if repo else target) + post

        out.append(LINK.sub(fix, line))
    return "\n".join(out)


def main(argv):
    check = argv[1:] == ["--check"]
    if not check and len(argv) != 4:
        raise SystemExit(__doc__)
    repo, branch, out_dir = (None, None, None) if check else argv[1:]
    names = pages()
    texts = {p: (ROOT / p).read_text() for p in names}
    anchors = {p: anchors_of(t) for p, t in texts.items()}
    problems, assets, converted = [], set(), {}
    for p, t in texts.items():
        converted[p] = convert(p, t, names, anchors, repo, branch, problems, assets)
    if problems:
        print("Broken links in the documentation:", *problems, sep="\n  ", file=sys.stderr)
        return 1
    if check:
        print(f"Documentation links OK: {len(names)} pages.")
        return 0

    out = Path(out_dir)
    for p, t in converted.items():
        if p not in REPO_ONLY:
            (out / f"{names[p]}.md").write_text(t)
    for a in sorted(assets):
        (out / a).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / a, out / a)

    def link(p):
        title = TITLES.get(p) or names[p].replace("-", " ")
        return f"[{title}](https://github.com/{repo}/wiki/{names[p]})"

    guide = [p for p in names if p.startswith("docs/guide/")]
    sidebar = [f"**{link('README.md')}**", "", f"**{link('docs/GUIDE.md')}**", ""]
    sidebar += [f"- {link(p)}" for p in guide]
    sidebar += ["", f"**{link('docs/SERVER.md')}**", ""]
    (out / "_Sidebar.md").write_text("\n".join(sidebar))
    (out / "_Footer.md").write_text(
        f"This wiki is copied from the [documentation in the repository](https://github.com/{repo}/tree/{branch}/docs) "
        "after every change. To correct a page, change it there.\n"
    )
    print(f"Wrote {len(set(names) - REPO_ONLY)} pages and {len(assets)} pictures to {out}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
