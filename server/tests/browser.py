#!/usr/bin/env python3
"""Browser tests of the web app on a running JERP company server (Playwright).

    python3 server/tests/browser.py http://localhost:8080

Runs in the official Playwright image, so nothing has to be installed:

    docker run --rm --network <compose network> -v "$PWD/server/tests:/tests:ro" \\
        mcr.microsoft.com/playwright/python:v1.49.1-noble sh -c \\
        "pip install -q --break-system-packages playwright==1.49.1 && python3 /tests/browser.py http://app:8080"

The server must run with JERP_MODE=development JERP_START=demo.
"""

import csv
import re
import socket
import struct
import sys
import time
import zlib
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright

URL = (sys.argv[1] if len(sys.argv) > 1 else "http://localhost:8080").rstrip("/") + "/"
FAILURES = []
PANICS = []


def watch(page, who):
    """Collect app crashes (Rust panics) printed to the browser console."""
    # The panic's place is on the first line and its message on the next ones.
    def panic(text):
        return " ".join(x.strip() for x in text.splitlines()[:3])[:400]
    page.on("console", lambda m: m.type == "error" and "panicked" in m.text
            and PANICS.append(f"{who}, during '{STEP[0]}': {panic(m.text)}"))
    page.on("pageerror", lambda e: PANICS.append(f"{who}, during '{STEP[0]}': {panic(str(e))}"))
    return page


STEP = ["starting"]  # the step running, to say when the app crashed


def step(what, fn):
    STEP[0] = what
    try:
        fn()
        print("  ok   " + what)
    except Exception as e:  # noqa: BLE001 - report every failure and go on
        lines = str(e).splitlines() or [repr(e)]
        print(f"  FAIL {what}: {lines[0][:200]}")
        # Playwright's call log says why it waited: covered, disabled, moving, or never there.
        for line in [x for x in lines[1:] if x.strip()][:20]:
            print(f"         {line.strip()[:200]}")
        FAILURES.append(what)
        annotate("Browser check failed", what, lines[:21] + seen())
        # A question left open would block every later step: leave the failed form.
        for page in WATCHED:
            try:
                ask = page.locator(".modal", has_text="Discard changes?")
                if ask.count():
                    ask.get_by_role("button", name="Discard").click(timeout=2000)
            except Exception:  # noqa: BLE001 - only tidying up
                pass


WATCHED = []  # pages whose screen a failure report describes


def seen():
    """What the watched pages showed when a step failed: title, buttons, dialogs, notes."""
    out = []
    for page in WATCHED:
        try:
            head = page.locator(".page-header, .page h1").first.inner_text(timeout=1000).replace("\n", " | ")
            buttons = page.locator(".page button:visible").all_inner_texts()[:15]
            dialogs = page.locator(".modal").all_inner_texts()
            notes = page.locator(".notice, .toast").all_inner_texts()[:5]
            out.append(f"screen at {page.url}: {head[:200]}")
            out.append("buttons: " + ", ".join(b.strip().replace("\n", " ") for b in buttons if b.strip())[:300])
            if dialogs:
                out.append("dialog open: " + dialogs[0].replace("\n", " ")[:200])
            if notes:
                out.append("notes: " + " / ".join(n.replace("\n", " ") for n in notes)[:300])
        except Exception as e:  # noqa: BLE001 - only a description
            out.append(f"screen not readable: {e!s:.100}")
    return out


def annotate(title, what, lines=()):
    """A failure shown on the run's summary page, readable without signing in."""
    text = "\n".join([what] + [x.strip()[:400] for x in lines if x.strip()])
    text = text.replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    print(f"::error title={title}::{text}", flush=True)


def login(page, user, password, url=URL):
    page.goto(url)
    card = page.locator(".login-card")
    expect(card).to_be_visible(timeout=30_000)
    expect(page.get_by_text("Company server")).to_be_visible()
    card.locator("input").first.fill(user)
    card.locator("input[type=password]").fill(password)
    card.get_by_role("button", name="Sign in").click()
    expect(page.locator(".sidebar")).to_be_visible(timeout=15_000)


def open_first_customer(page):
    """Both users see the list in the same order, so this is the same record."""
    page.goto(URL + "#customers")
    page.locator("tr.clickable").first.click()
    expect(page.locator(".drawer")).to_be_visible()


def notes(page):
    return page.locator(".drawer .field", has=page.locator(".label", has_text="Notes")).locator("textarea")


def save(page):
    page.locator(".drawer").get_by_role("button", name="Save").click()


def toast(page, text, timeout=10_000):
    expect(page.locator(".toast", has_text=text).first).to_be_visible(timeout=timeout)


def save_settings(page):
    """Save the settings page and wait for this save's answer, not an earlier one."""
    done = page.locator(".toast", has_text="Settings saved")
    expect(done).to_have_count(0, timeout=10_000)
    page.get_by_role("button", name="Save settings").click()
    expect(done.or_(page.locator(".toast.err")).first).to_be_visible(timeout=10_000)
    errors = page.locator(".toast.err").all_inner_texts()
    assert not errors, f"saving the settings was refused: {errors}"


def advance_until(page, selector, seconds):
    """Move the page's fake clock a second at a time until selector shows
    (toasts close by themselves after a few seconds, so don't overshoot)."""
    for _ in range(seconds):
        page.clock.run_for(1000)
        if page.locator(selector).count():
            return
    expect(page.locator(selector)).to_be_visible(timeout=1)


def main():
    with sync_playwright() as p:
        browser = p.chromium.launch()
        admin = watch(browser.new_context().new_page(), "admin")
        WATCHED.append(admin)
        hannah = watch(browser.new_context().new_page(), "hannah")

        print("Signing in")
        step("the login page offers no demo shortcuts on a company server",
             lambda: (admin.goto(URL), expect(admin.locator(".demo-users")).to_have_count(0, timeout=30_000)))
        step("a wrong password shows an error", lambda: (
            admin.locator(".login-card input").first.fill("admin"),
            admin.locator(".login-card input[type=password]").fill("wrong"),
            admin.get_by_role("button", name="Sign in").click(),
            expect(admin.locator(".form-error")).to_contain_text("Wrong username or password", timeout=10_000)))
        step("admin signs in", lambda: login(admin, "admin", "admin"))
        step("hannah signs in", lambda: login(hannah, "hannah", "demo"))

        print("Editing and conflicts")
        changed = f"Changed by admin in the browser at {time.time()}"
        step("hannah opens a customer", lambda: (open_first_customer(hannah), expect(notes(hannah)).to_be_visible()))
        step("admin changes and saves the same customer", lambda: (
            open_first_customer(admin), notes(admin).fill(changed), save(admin), toast(admin, "saved")))
        step("hannah's older copy is refused with a clear message", lambda: (
            notes(hannah).fill("Changed by hannah"), save(hannah), toast(hannah, "Someone else changed")))
        step("after reopening, hannah sees admin's change", lambda: (
            hannah.keyboard.press("Escape"), hannah.get_by_role("button", name="Discard", exact=True).click(),
            open_first_customer(hannah),
            expect(notes(hannah)).to_have_value(changed)))
        hannah.keyboard.press("Escape")

        print("Colleagues' changes appear by themselves")
        new_name = f"Browser Test {int(time.time())}"
        step("admin creates a customer", lambda: (
            admin.keyboard.press("Escape"), admin.goto(URL + "#customers"),
            admin.get_by_role("button", name=re.compile("^New")).first.click(),
            admin.locator(".drawer .field", has=admin.locator(".label", has_text="Name")).locator("input").first.fill(new_name),
            admin.locator(".drawer").get_by_role("button", name="Create").click(), toast(admin, "created")))
        step("hannah's open list shows it within 20 seconds", lambda: (
            hannah.goto(URL + "#customers"),
            expect(hannah.locator("tr.clickable", has_text=new_name)).to_be_visible(timeout=25_000)))

        print("Period closing")
        step("admin closes the books up to the end of last month", lambda: (
            admin.goto(URL + "#reports"), admin.get_by_role("button", name="Close books up to this date").click(),
            toast(admin, re.compile("Books closed up to|already closed up to"))))

        print("Server console")
        console = admin.locator(".page", has=admin.locator("h1", has_text="Server console"))
        step("admin opens the server console and sees the database reachable", lambda: (
            admin.keyboard.press("Escape"), admin.goto(URL + "#server"),
            expect(console.locator(".health-item", has_text="Database").locator(".badge")).to_have_text("Reachable", timeout=15_000)))
        step("the signed-in users table lists hannah", lambda: expect(
            console.locator("table.sessions tbody tr", has_text="hannah")).to_be_visible(timeout=15_000))
        backups_before = []
        step("admin creates a backup and it appears in the list", lambda: (
            expect(console.locator("table.backups tbody")).not_to_contain_text("Loading", timeout=15_000),
            backups_before.append(console.locator("table.backups tbody tr", has_text="Manual", has_not_text="Manual restore").count()),
            console.get_by_role("button", name="Create backup now").click(),
            toast(admin, "Backup created", timeout=30_000),
            expect(console.locator("table.backups tbody tr", has_text="Manual", has_not_text="Manual restore")).to_have_count(backups_before[0] + 1, timeout=15_000)))

        print("Data integrity")
        step("admin runs a full integrity check and sees the areas", lambda: (
            admin.goto(URL + "#integrity"),
            admin.get_by_role("button", name="Run full check").click(),
            expect(admin.get_by_text(re.compile("Last full check"))).to_be_visible(timeout=30_000),
            expect(admin.locator(".area-grid .area-card").first).to_be_visible(timeout=30_000)))

        print("Cash forecast")
        forecast = admin.locator(".page", has=admin.locator("h1", has_text="Cash forecast"))
        step("admin sees 13 weeks of cash in each scenario and opens an invoice from a week", lambda: (
            admin.keyboard.press("Escape"), admin.goto(URL + "#cash-forecast"),
            # Week of, 13 weeks, Total
            expect(forecast.locator(".cf-table thead th")).to_have_count(15, timeout=15_000),
            expect(forecast.locator(".chart svg")).to_be_visible(),
            forecast.locator("select").first.select_option("Pessimistic"),
            expect(forecast.locator(".cf-week")).to_have_count(13),
            forecast.locator("select").first.select_option("Expected"),
            forecast.locator(".cf-week", has=admin.locator("tr.clickable")).first.locator("summary").click(),
            forecast.locator(".cf-week[open] tr.clickable").first.click(),
            expect(admin.locator(".drawer")).to_be_visible(timeout=10_000),
            admin.keyboard.press("Escape")))

        print("Production planning")
        production = admin.locator(".page", has=admin.locator("h1", has_text="Production planning"))
        step("admin sees the load of the work centers by day and by week", lambda: (
            admin.goto(URL + "#production"),
            expect(production.locator(".capacity-board tbody tr").first).to_be_visible(timeout=15_000),
            production.get_by_role("button", name="By week").click(),
            expect(production.locator(".capacity-board thead th", has_text="Week of").first).to_be_visible(),
            production.get_by_role("button", name="By day").click()))

        print("Warehouse mode")
        floor = admin.locator(".wh-mode")
        step("admin opens warehouse mode, and an unknown code is refused in large", lambda: (
            admin.goto(URL + "#warehouse-mode"),
            expect(floor.locator(".wh-tile")).to_have_count(8, timeout=15_000),
            floor.get_by_role("button", name=re.compile("^Put away")).click(),
            admin.locator("#wh-scan").fill("NO-SUCH-CODE-42"),
            admin.locator("#wh-scan").press("Enter"),
            expect(floor.locator(".wh-note.err")).to_be_visible(timeout=10_000),
            floor.get_by_role("button", name="Back").click(),
            expect(floor.locator(".wh-tile").first).to_be_visible()))

        print("Approving hours")
        line = hannah.locator(".approval", has_text=re.compile("hours? ·")).first
        step("hannah approves a project's hours", lambda: (
            hannah.goto(URL + "#approvals"), expect(line).to_be_visible(timeout=15_000),
            line.get_by_role("button", name="Approve").click(), toast(hannah, "approved")))

        print("Approval limits")
        # Approval limits only: the leave policies use the same row style.
        limit = admin.locator(".limit-row:not(.policy-row)")
        step("admin adds a limit, and it is still there after a reload", lambda: (
            admin.goto(URL + "#settings"), admin.get_by_role("button", name="Add limit").click(),
            limit.locator("select").first.select_option(label="Purchase requests"),
            limit.locator("select").nth(1).select_option(label="Accountant"),
            limit.locator("input[type=number]").fill("2500"), limit.locator("input[type=checkbox]").check(),
            save_settings(admin),
            admin.reload(), expect(limit).to_have_count(1, timeout=30_000),
            expect(limit.locator("input[type=number]")).to_have_value("2500"), expect(limit.locator("input[type=checkbox]")).to_be_checked(),
            expect(limit.locator("select").nth(1)).to_have_value("Accountant"),
            admin.screenshot(path="/tmp/limits.png", full_page=True)))

        print("Company look")

        def tiny_png():
            # An 8 × 8 red picture, written by hand.
            raw = b"".join(b"\x00" + b"\xff\x00\x00" * 8 for _ in range(8))

            def chunk(kind, data):
                return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
            return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 8, 8, 8, 2, 0, 0, 0))
                    + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))

        def brand(color):
            # The look is applied once the saved settings arrive: wait for it.
            try:
                admin.wait_for_function("c => getComputedStyle(document.documentElement).getPropertyValue('--brand').trim() === c",
                                        arg=color, timeout=10_000)
            except Exception:  # noqa: BLE001 - say which color was shown instead
                shown = admin.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--brand').trim()")
                raise AssertionError(f"the brand color is {shown!r}, not {color}") from None

        def look():
            admin.goto(URL + "#settings")
            admin.get_by_label("Choose logo").set_input_files(files=[{"name": "logo.png", "mimeType": "image/png", "buffer": tiny_png()}])
            expect(admin.locator(".look-logo img")).to_be_visible(timeout=10_000)
            admin.get_by_role("button", name="Teal", exact=True).click()
            save_settings(admin)
            expect(admin.locator(".sidebar .company-logo")).to_be_visible()
            brand("#0d9488")
            # Back to JERP's look, for the steps and screenshots after this one.
            admin.get_by_role("button", name="Remove logo").click()
            admin.get_by_role("button", name="JERP purple", exact=True).click()
            save_settings(admin)
            expect(admin.locator(".sidebar .company-logo")).to_have_count(0)
            brand("#6d5dfc")
        step("admin sets a logo and a brand color, and the app shows them", look)

        def new_contract():
            admin.goto(URL + "#contracts")
            admin.get_by_role("button", name="New contract").first.click()
            expect(admin.locator(".drawer")).to_be_visible()
            admin.locator(".drawer").get_by_role("button", name="Close").first.click()
            expect(admin.locator(".drawer")).to_have_count(0)
        step("a form opens on the page that is already shown", new_contract)

        print("Payroll from a provider")

        def export():
            with admin.expect_download() as d:
                admin.get_by_role("button", name="Export for the provider").click()
            # The demo company writes spreadsheet files with semicolons and decimal commas.
            rows = list(csv.DictReader(open(d.value.path(), encoding="utf-8-sig"), delimiter=";"))
            assert rows and gross(rows[0]) > 0, rows[:1]
            return rows

        def gross(r):
            return float(r["Gross"].replace(",", "."))

        def results(rows, wrong=0):
            lines = [f"{r['Employee no.']};{gross(r):.2f};{gross(r) * .3:.2f};"
                     f"{gross(r) - round(gross(r) * .3, 2) + wrong:.2f};100,00" for r in rows]
            return "Employee no;Gross;Income tax;Net;Employer contributions\n" + "\n".join(lines)

        rows = []
        book = admin.get_by_role("button", name="Book payroll")
        table = admin.get_by_label("Payroll results")

        def switch(name):
            # The checkbox itself is hidden behind the switch that is drawn.
            box = admin.get_by_label(name)
            on = box.is_checked()
            box.locator("xpath=..").click()
            expect(box).to_be_checked(checked=not on)

        step("admin chooses a payroll provider", lambda: (
            admin.goto(URL + "#settings"), switch("A payroll provider calculates the payroll"),
            save_settings(admin)))
        step("the month's data is exported", lambda: (
            admin.goto(URL + "#payroll"), expect(admin.get_by_role("button", name="Run payroll")).to_have_count(0), rows.extend(export())))
        step("results that do not add up cannot be booked", lambda: (
            admin.get_by_role("button", name="Import results").click(), table.fill(results(rows, wrong=5)),
            expect(admin.locator(".import-box .notice", has_text="is not the net pay")).to_be_visible(), expect(book).to_be_disabled()))
        step("correct results are shown, then booked", lambda: (
            table.fill(results(rows)), expect(admin.locator(".payroll-preview tbody tr")).to_have_count(len(rows)),
            admin.screenshot(path="/tmp/payroll.png", full_page=True), book.click(), toast(admin, f"{len(rows)} payslips"),
            expect(admin.locator(".import-box")).to_have_count(0)))

        print("Payroll by the rules of a country")
        period = f"{time.gmtime().tm_year}-{time.gmtime().tm_mon:02}"
        table = admin.locator(".table-card")
        step("the provider is switched off again", lambda: (
            admin.goto(URL + "#settings"), switch("A payroll provider calculates the payroll"),
            save_settings(admin)))
        step("an unpaid payroll is undone and shown as a preview", lambda: (
            admin.goto(URL + "#payroll"), admin.get_by_role("button", name="Undo").click(),
            admin.locator(".modal").get_by_role("button", name="Undo payroll").click(), toast(admin, "undone"),
            expect(table.get_by_role("heading", name="Preview")).to_be_visible()))

        def rules():
            admin.goto(URL + "#payroll-rules")
            template = admin.get_by_label("Template")
            named = [o for o in template.locator("option").all_inner_texts() if o.startswith("United States (single)") and period[:4] in o]
            template.select_option(label=named[0])
            create = admin.locator(".drawer").get_by_role("button", name="Create")
            expect(create).to_be_visible()
            admin.screenshot(path="/tmp/rules-form.png")
            create.click()
            toast(admin, "Payroll rules created")
        step("payroll rules are added from a template", rules)
        step("payroll is run by these rules", lambda: (
            admin.goto(URL + "#payroll"), expect(table.get_by_role("heading", name="Preview")).to_be_visible(),
            admin.screenshot(path="/tmp/payroll-rules.png", full_page=True),
            admin.get_by_role("button", name="Run payroll").click(),
            admin.locator(".modal").get_by_role("button", name="Run payroll").click(), toast(admin, "payslips"),
            table.locator("tbody tr").first.click(),
            expect(admin.locator(".print-doc", has_text="Medicare").first).to_be_visible(),
            admin.screenshot(path="/tmp/payslip.png"),
            admin.locator(".modal").get_by_role("button", name="Close", exact=True).last.click()))

        print("Unattended screen")
        idle = browser.new_context()
        page = watch(idle.new_page(), "emma")
        page.clock.install()
        step("an idle screen signs itself out after 30 minutes and hides the data", lambda: (
            login(page, "emma", "demo"),
            page.clock.fast_forward("31:00"),
            advance_until(page, ".login-card", 20),
            expect(page.locator(".toast", has_text="30 minutes")).to_be_visible()))
        step("the signed-out screen shows no company data",
             lambda: expect(page.locator(".sidebar")).to_have_count(0))

        print("On an iPhone (Safari's engine)")
        # By its IP address: ".app" is a real internet ending, and Safari keeps
        # no cookies for a server called just "app" (its name in the test).
        host = urlsplit(URL).hostname
        phone_url = URL.replace(host, socket.gethostbyname(host), 1)
        safari = p.webkit.launch()
        context = safari.new_context(**p.devices["iPhone 14"])
        phone = watch(context.new_page(), "phone")

        def fits():
            width = phone.evaluate("[document.documentElement.scrollWidth, window.innerWidth]")
            assert width[0] <= width[1], f"the page is wider than the screen: {width}"

        step("the app can be put on the home screen", lambda: (
            phone.goto(phone_url), expect(phone.locator(".login-card")).to_be_visible(timeout=30_000),
            [(_ for _ in ()).throw(AssertionError(f"{path}: {r.status} {r.headers.get('content-type')}"))
             for path, kind in (("manifest.webmanifest", "json"), ("icon-180.png", "image/png"), ("icon-512.png", "image/png"))
             for r in [phone.request.get(phone_url.rstrip("/") + "/" + path)] if r.status != 200 or kind not in r.headers.get("content-type", "")]))
        step("paul signs in", lambda: login(phone, "paul", "demo", phone_url))
        for page_name in ("dashboard", "my-day", "me", "leave", "expenses", "timesheets", "tasks", "calendar", "approvals", "projects"):
            step(f"{page_name} fits the screen", lambda: (
                phone.goto(phone_url + "#" + page_name), expect(phone.locator(".page").first).to_be_visible(), phone.wait_for_timeout(300), fits()))
        step("paul logs time, in fields Safari does not zoom into", lambda: (
            phone.goto(phone_url + "#timesheets"), phone.get_by_role("button", name=re.compile("^New")).first.tap(),
            expect(phone.locator(".drawer")).to_be_visible(), fits(),
            expect(phone.locator(".drawer input").first).to_have_css("font-size", "16px"),
            phone.locator(".drawer .field", has=phone.locator(".label", has_text="Project")).locator("select").first.select_option(index=1),
            phone.locator(".drawer").get_by_role("button", name="Create").tap(), toast(phone, "created")))
        step("his session survives closing and reopening the app", lambda: (
            phone.reload(), expect(phone.locator(".sidebar")).to_have_count(1, timeout=30_000)))
        safari.close()

        print("Applying with documents")
        applicant = watch(browser.new_context().new_page(), "applicant")
        stamp = int(time.time())
        cv_name = f"Brigitte Bauer CV {stamp}.pdf"
        cv = (b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n"
              b"2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n")
        form = applicant.locator("form.apply")

        def field(label):
            return form.locator(".field", has=applicant.locator(".label", has_text=label)).locator("input").first

        def apply():
            applicant.goto(URL + "#careers")
            applicant.locator(".job-card").first.click()
            expect(form).to_be_visible(timeout=30_000)
            field("First name").fill("Brigitte")
            field("Last name").fill(f"Bauer {stamp}")
            field("E-mail").fill(f"brigitte.{stamp}@example.com")
            for select in form.locator("select[required]").all():
                select.select_option("Yes")
            for box in form.locator("input[type=number][required]").all():
                box.fill("5")
            for box in form.locator("input[type=text][required]").all():
                if not box.input_value():
                    box.fill("Yes")
            form.get_by_label("CV (résumé)", exact=True).set_input_files(
                files=[{"name": cv_name, "mimeType": "application/pdf", "buffer": cv}])
            expect(form.locator(".file-list", has_text=cv_name)).to_be_visible(timeout=10_000)
            form.locator(".consent input[type=checkbox]").check()
            form.get_by_role("button", name="Send application").click()
            expect(applicant.locator(".success-card")).to_be_visible(timeout=15_000)
        step("a signed-out applicant applies with a CV", apply)

        def a_fake_file_is_refused():
            # After sending, the page thanks the applicant; they go back to the positions from there.
            applicant.get_by_role("button", name="See other positions").click()
            applicant.locator(".job-card").first.click()
            expect(form).to_be_visible(timeout=30_000)
            form.get_by_label("CV (résumé)", exact=True).set_input_files(
                files=[{"name": "cv.pdf", "mimeType": "application/pdf", "buffer": b"MZ\x90\x00 a program"}])
            expect(form.locator(".field-error")).to_contain_text("PDF", timeout=10_000)
        step("a file that is not what its name says is refused before sending", a_fake_file_is_refused)

        def staff_download():
            admin.keyboard.press("Escape")
            admin.goto(URL + "#candidates")
            admin.get_by_placeholder(re.compile("^Search")).first.fill(f"Bauer {stamp}")
            # A colleague's new record shows up by itself within 20 seconds.
            found = admin.locator("tr.clickable", has_text=f"Bauer {stamp}").first
            expect(found).to_be_visible(timeout=25_000)
            found.click()
            row = admin.locator(".drawer .documents .doc-row", has_text=cv_name)
            expect(row).to_be_visible(timeout=15_000)
            with admin.expect_download() as d:
                row.get_by_role("button", name=f"Download {cv_name}").last.click()
            assert d.value.suggested_filename == cv_name, d.value.suggested_filename
            assert open(d.value.path(), "rb").read() == cv
            admin.keyboard.press("Escape")
        step("recruiters see the CV with the candidate and download it", staff_download)

        print("Sign out")
        step("signing out shows the login page again", lambda: (
            admin.goto(URL), admin.locator(".user-chip").click(), admin.get_by_role("button", name="Sign out").click(),
            expect(admin.locator(".login-card")).to_be_visible()))
        step("the app did not crash in any browser", lambda: (_ for _ in ()).throw(AssertionError("\n".join(["the app crashed:"] + PANICS))) if PANICS else None)
        browser.close()

    print()
    if FAILURES:
        sys.exit(f"{len(FAILURES)} browser check(s) failed")
    print("All browser checks passed")


if __name__ == "__main__":
    main()
