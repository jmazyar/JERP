#!/usr/bin/env python3
"""Takes the screenshots in docs/screenshots/ from the real web app.

    scripts/test.sh screenshots          (starts a demo server, runs this, stops it)

or by hand, against a company server started with JERP_MODE=development
JERP_START=demo, in the official Playwright image (nothing is installed):

    docker run --rm --network <compose network> -v "$PWD/server/tests:/tests:ro" \\
        -v "$PWD/docs/screenshots:/out" mcr.microsoft.com/playwright/python:v1.49.1-noble sh -c \\
        "pip install -q --break-system-packages playwright==1.49.1 && python3 /tests/screenshots.py http://app:8080 /out"

Run it again after changing the user interface, so the guides show the app as
it is. Each picture is listed in SHOTS: its file name, who signs in, the page,
and what to click first.
"""

import os
import sys

from playwright.sync_api import expect, sync_playwright

URL = (sys.argv[1] if len(sys.argv) > 1 else "http://localhost:8080").rstrip("/") + "/"
OUT = sys.argv[2] if len(sys.argv) > 2 else "docs/screenshots"
DESKTOP = {"width": 1280, "height": 800}
PHONE = {"width": 390, "height": 844}

# Toasts and the caret would make every run look a little different.
QUIET = ".toasts { display: none !important; } * { caret-color: transparent !important; }"


def open_first_row(page):
    page.locator("tr.clickable").first.click()
    expect(page.locator(".drawer")).to_be_visible()
    # The panel puts the cursor in its first field; a picture looks calmer without it.
    page.evaluate("document.activeElement && document.activeElement.blur()")


def open_row(text):
    def run(page):
        page.locator("tr.clickable", has_text=text).first.click()
        expect(page.locator(".drawer")).to_be_visible()
        page.evaluate("document.activeElement && document.activeElement.blur()")
    return run


def run_integrity(page):
    page.get_by_role("button", name="Run full check").click()
    expect(page.get_by_text("Last full check")).to_be_visible(timeout=30_000)


def wait_for_console(page):
    expect(page.get_by_text("Reachable").first).to_be_visible(timeout=15_000)
    # A backup, like on a server that has been running a while.
    page.get_by_role("button", name="Create backup now").click()
    expect(page.locator("table.backups tbody tr").first).to_be_visible(timeout=30_000)
    expect(page.get_by_text("None yet")).to_have_count(0, timeout=30_000)
    # The button scrolled the page; the picture starts at the top.
    page.get_by_role("heading", name="Server console").last.scroll_into_view_if_needed()
    page.evaluate("document.querySelectorAll('*').forEach(e => { if (e.scrollTop) e.scrollTop = 0 })")
    page.mouse.move(0, 0)


def show_approval_rules(page):
    page.get_by_role("heading", name="Approval rules").evaluate("e => e.scrollIntoView({ block: 'start' })")
    page.evaluate("document.scrollingElement.scrollBy(0, -90)")


def wait_for_payslips(page):
    # This month's preview: one payslip per employee, calculated in the browser.
    expect(page.locator("table tbody tr").first).to_be_visible(timeout=15_000)


# (file, user, page, before the picture, viewport, colour scheme)
SHOTS = [
    ("login", None, "", None, DESKTOP, "light"),
    ("dashboard", "admin", "dashboard", None, DESKTOP, "light"),
    ("dashboard-dark", "admin", "dashboard", None, DESKTOP, "dark"),
    ("opportunities", "admin", "opportunities", None, DESKTOP, "light"),
    ("account", "admin", "customers", open_first_row, DESKTOP, "light"),
    ("invoice", "admin", "invoices", open_first_row, DESKTOP, "light"),
    ("returns", "admin", "returns", open_row("Credited"), DESKTOP, "light"),
    ("contracts", "admin", "contracts", None, DESKTOP, "light"),
    ("planning", "admin", "planning", None, DESKTOP, "light"),
    ("bank", "admin", "bank", None, DESKTOP, "light"),
    ("reports", "admin", "reports", None, DESKTOP, "light"),
    ("pipeline", "admin", "pipeline", None, DESKTOP, "light"),
    ("recruiting-reports", "admin", "recruiting-reports", None, DESKTOP, "light"),
    ("calendar", "admin", "calendar", None, DESKTOP, "light"),
    ("report-builder", "admin", "report-builder", None, DESKTOP, "light"),
    ("data", "admin", "data", None, DESKTOP, "light"),
    ("integrity", "admin", "integrity", run_integrity, DESKTOP, "light"),
    ("server-console", "admin", "server", wait_for_console, DESKTOP, "light"),
    ("approvals", "hannah", "approvals", None, DESKTOP, "light"),
    ("payroll", "admin", "payroll", wait_for_payslips, DESKTOP, "light"),
    ("approval-rules", "admin", "settings", show_approval_rules, DESKTOP, "light"),
    ("stock", "admin", "stock", None, DESKTOP, "light"),
    ("careers", "admin", "careers", None, DESKTOP, "light"),
    ("mobile", "hannah", "approvals", None, PHONE, "light"),
]
PASSWORDS = {"admin": "admin"}


def sign_in(page, user):
    page.goto(URL)
    card = page.locator(".login-card")
    expect(card).to_be_visible(timeout=30_000)
    if user is None:
        return
    card.locator("input").first.fill(user)
    card.locator("input[type=password]").fill(PASSWORDS.get(user, "demo"))
    card.get_by_role("button", name="Sign in").click()
    expect(page.locator(".sidebar, .mobile-nav, .topbar").first).to_be_visible(timeout=15_000)


def main():
    failed = []
    with sync_playwright() as p:
        browser = p.chromium.launch(args=["--lang=en-GB"], env={**os.environ, "LANG": "en_GB.UTF-8", "LANGUAGE": "en_GB"})
        for name, user, route, before, viewport, scheme in SHOTS:
            context = browser.new_context(viewport=viewport, color_scheme=scheme, device_scale_factor=1, locale="en-GB")
            page = context.new_page()
            try:
                sign_in(page, user)
                if route:
                    page.goto(URL + "#" + route)
                page.wait_for_load_state("networkidle")
                if before:
                    before(page)
                page.add_style_tag(content=QUIET)
                page.wait_for_timeout(700)  # charts and transitions settle
                page.screenshot(path=f"{OUT}/{name}.png")
                print(f"  ok   {name}.png")
            except Exception as e:  # noqa: BLE001 - take the others, then report
                print(f"  FAIL {name}: {str(e).splitlines()[0][:200]}")
                failed.append(name)
            finally:
                context.close()
        browser.close()
    if failed:
        print(f"{len(failed)} screenshot(s) failed: {', '.join(failed)}")
        sys.exit(1)
    print("All screenshots taken")


if __name__ == "__main__":
    main()
