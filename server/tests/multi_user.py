#!/usr/bin/env python3
"""Multi-user tests of a running JERP company server (Python standard library only).

    python3 server/tests/multi_user.py http://localhost:8080

The server must run with JERP_MODE=development JERP_START=demo on an empty
database. Optional shell commands enable more tests:

    RESTART_CMD        restarts the server (revisions and sessions survive);
                       when it hands its environment to the server, and the
                       server reaches 127.0.0.1 of this machine, single
                       sign-on is tested against a stand-in OpenID Connect
                       provider (otherwise skipped)
    DB_STOP_CMD and DB_START_CMD
                       stop and start PostgreSQL (no unsaved data is shown,
                       the server recovers by itself)
    SECOND_SERVER_CMD  starts a second server on the same database (must fail)
    IDLE_SECONDS       the server's JERP_SESSION_MINUTES in seconds (idle sign-out)
    PSQL_CMD           runs psql on the company database, SQL on stdin (another
                       writer while the server's connection is lost: the server
                       reads the data again instead of writing over it)

The server's backup folder (JERP_BACKUP_DIR) must be writable.
"""

import base64
import hashlib
import hmac
import http.client
import http.cookiejar
import http.server
import json
import os
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

SCREEN = object()  # "the revision of the data on this screen", like the web app sends
NEW_ID = object()  # a new request id for each command, like the web app sends
BASE = (sys.argv[1] if len(sys.argv) > 1 else "http://localhost:8080").rstrip("/") + "/api/"
FAILURES = []


def check(ok, what):
    print(("  ok   " if ok else "  FAIL ") + what)
    if not ok:
        FAILURES.append(what)
        # Shown on the run's summary page, readable without signing in.
        print("::error title=Server check failed::" + what.replace("%", "%25").replace("\n", "%0A"), flush=True)


class Client:
    """One browser: its own cookies (session)."""

    def __init__(self):
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))
        self.rev = 0  # revision of the data this "screen" shows
        self.audit = 0  # newest audit entry on this screen

    def call(self, cmd, content_type="application/json", **args):
        req = urllib.request.Request(
            BASE + cmd, data=json.dumps(args).encode(), headers={"content-type": content_type}, method="POST"
        )
        try:
            r = self.opener.open(req, timeout=30)
            status, headers, body = r.status, r.headers, r.read().decode()
        except urllib.error.HTTPError as e:
            status, headers, body = e.code, e.headers, e.read().decode()
        return status, int(headers.get("x-jerp-rev") or 0), body

    def login(self, user, password):
        status, rev, body = self.call("login", username=user, password=password)
        assert status == 200, f"login {user}: {status} {body}"
        self.rev = rev
        db = json.loads(body)["db"]
        self.audit = max([a["id"] for a in db["audit_log"]], default=0)
        return db

    def apply(self, cmd, files=()):
        """Send a job application with its documents, like the careers page."""
        args = {"req": json.dumps({"user": "", "now": "", "cmd": cmd}), "request_id": str(uuid.uuid4())}
        if files:
            args["files"] = sent_files(files)
        return self.call("apply", **args)

    def file(self, attachment_id):
        """GET /files/<id>: (status, headers, contents)."""
        req = urllib.request.Request(BASE.replace("/api/", f"/files/{attachment_id}"))
        try:
            r = self.opener.open(req, timeout=30)
            return r.status, r.headers, r.read()
        except urllib.error.HTTPError as e:
            return e.code, e.headers, e.read()

    def load(self):
        status, rev, body = self.call("load")
        self.rev = rev
        return json.loads(body)

    def changes(self):
        """What changed since the data on this screen, as the web app asks."""
        status, rev, body = self.call("changes", background="1", since=str(self.rev), audit_after=str(self.audit))
        if status == 200:
            self.seen(rev, json.loads(body))
        return status

    def seen(self, rev, delta):
        self.rev = max(self.rev, rev)
        self.audit = max([self.audit] + [a["id"] for a in delta["db"]["audit_log"]])

    def run(self, cmd, base=SCREEN, request_id=NEW_ID, sync=False, files=None):
        """Run a command; `base` is the revision the screen was opened at
        (None: send none). `request_id`: a new one by default (None: send
        none). `sync`: ask for the changes only, like the web app. `files`:
        the contents of the documents the command names, in its order."""
        if request_id is NEW_ID:
            request_id = str(uuid.uuid4())
        args = {"req": json.dumps({"user": "", "now": "", "cmd": cmd})}
        if files:
            args["files"] = sent_files(files)
        if base is SCREEN:
            base = self.rev
        if base is not None:
            args["rev"] = str(base)
        if request_id:
            args["request_id"] = request_id
        if sync:
            args.update(since=str(self.rev), audit_after=str(self.audit))
        status, rev, body = self.call("execute", **args)
        if status == 200:
            body = json.loads(body)
            if sync:
                self.seen(rev, body["delta"])
            self.rev = rev
        return status, body


def sent_files(contents):
    """File contents as the web app sends them: a JSON list of base64 texts."""
    return json.dumps([base64.b64encode(c).decode() for c in contents])


def tiny_pdf(text):
    """A small but real PDF (one empty page and a comment)."""
    return (
        b"%PDF-1.4\n% " + text.encode() + b"\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n"
        b"2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n"
        b"3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >> endobj\n"
        b"trailer << /Root 1 0 R >>\n%%EOF\n"
    )


TINY_PNG = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="
)


def answers_for(job):
    """Answers that pass a job's screening questions."""
    out = []
    for q in job.get("questions") or []:
        if not q.get("question", "").strip():
            continue
        a = {"YesNo": q.get("must_be") or "Yes", "Number": "99"}.get(q.get("kind"), "Because")
        out.append({"question": q["question"], "answer": a, "passed": False})
    return out


def application(job, email, documents):
    return {"type": "Apply", "job_id": job["id"], "first_name": "Ada", "last_name": "Applicant", "email": email,
            "phone": "", "linkedin": "", "notes": "", "cover_letter": "Typed letter", "answers": answers_for(job),
            "consent": True, "documents": documents}


def documents(admin, hannah, paul, public):
    """Applications with documents, and who may open them."""
    anon = Client()
    job = next(j for j in public["jobs"] if not j.get("resume_optional"))
    cv = tiny_pdf("CV of Ada Applicant")
    status, _, body = anon.apply(application(job, "ada-nocv@example.com", []))
    check(status != 200 and "CV" in body, f"an application without the CV the job asks for is refused ({status})")
    status, _, body = anon.apply(application(job, "ada-fake@example.com", [{"name": "cv.pdf", "category": "Resume"}]), [b"MZ\x90\x00 not a pdf"])
    check(status == 422 and "PDF" in body, f"a file that is not what its name says is refused ({status})")
    status, _, body = anon.apply(application(job, "ada-svg@example.com", [{"name": "cv.svg", "category": "Resume"}]), [b"<svg onload='alert(1)'/>"])
    check(status == 422, f"other file types (SVG, HTML) are refused ({status})")
    big = b"%PDF-1.4\n" + b"0" * (11 * 1024 * 1024)
    status, _, body = anon.apply(application(job, "ada-big@example.com", [{"name": "cv.pdf", "category": "Resume"}]), [big])
    check(status in (413, 422) and "MB" in body, f"a file larger than the limit is refused ({status})")
    status, _, body = anon.apply(application(job, "ada-count@example.com", [{"name": "cv.pdf", "category": "Resume"}]), [cv, cv])
    check(status == 422, f"the files must match the documents the application names ({status})")
    status, _, body = anon.call("apply", req=json.dumps({"user": "", "now": "", "cmd": {"type": "Delete", "kind": "Customer", "id": 1}}))
    check(status == 400, f"only applications are accepted at /api/apply ({status})")

    docs = [{"name": "../../Ada CV.pdf", "category": "Resume"}, {"name": "certificate.png", "category": "Certificate"}]
    status, _, body = anon.apply(application(job, "ada@example.com", docs), [cv, TINY_PNG])
    check(status == 200, f"an application with a CV and a certificate goes through ({status} {body[:200]})")
    data = admin.load()
    cand = next(c for c in data["candidates"] if c["email"] == "ada@example.com")
    files = [a for a in data["attachments"] if a["record_kind"] == "Candidate" and a["record_id"] == cand["id"]]
    names = sorted(a["name"] for a in files)
    check(names == ["Ada CV.pdf", "certificate.png"], f"recruiters see the documents under safe names ({names})")
    pdf = next(a for a in files if a["name"].endswith(".pdf"))
    check(pdf["mime"] == "application/pdf" and pdf["size"] == len(cv), "type and size come from the contents")

    status, headers, got = admin.file(pdf["id"])
    check(status == 200 and got == cv, f"recruiters download the CV as it was sent ({status})")
    check((headers.get("content-disposition") or "").startswith("attachment"), "documents are always downloaded, never shown in the browser")
    check(headers.get("x-content-type-options") == "nosniff", "browsers may not guess another type")
    check(paul.file(pdf["id"])[0] == 403, "an employee cannot download a candidate's CV")
    check(not any(a["record_kind"] == "Candidate" for a in paul.load()["attachments"]), "nor see that it exists")
    check(Client().file(pdf["id"])[0] == 401, "signed-out visitors cannot download documents")
    check(admin.file(999999)[0] == 404, "a document that does not exist is a 404")

    customer = data["customers"][0]
    contract = b"Signed framework agreement\n"
    attach = {"type": "Attach", "kind": "Customer", "id": customer["id"], "file": {"name": "agreement.txt", "category": "Contract"}}
    status, _ = Client().run(attach, files=[contract])
    check(status != 200, f"signed-out visitors cannot attach documents ({status})")
    status, out = admin.run(attach, files=[contract])
    check(status == 200, f"staff attach a document to a customer ({status})")
    doc_id = out["outcome"]["id"] if status == 200 else 0
    check(admin.file(doc_id)[2] == contract, "and download it again")
    status, _ = paul.run({"type": "Delete", "kind": "Attachment", "id": doc_id})
    check(status != 200, f"a role that cannot see the customer cannot delete its document ({status})")
    status, _ = admin.run({"type": "Delete", "kind": "Attachment", "id": doc_id})
    check(status == 200 and admin.file(doc_id)[0] == 404, "deleting a document removes it")

    status, _ = admin.run({"type": "AnonymizeCandidate", "id": cand["id"]})
    left = [a for a in admin.load()["attachments"] if a["record_kind"] == "Candidate" and a["record_id"] == cand["id"]]
    check(status == 200 and not left and admin.file(pdf["id"])[0] == 404, "anonymizing a candidate deletes the documents")


def ready():
    try:
        return urllib.request.urlopen(BASE.replace("/api/", "/health/ready"), timeout=5).status == 200
    except Exception:
        return False


def metrics():
    """/metrics as {name{labels}: value}."""
    text = urllib.request.urlopen(BASE.replace("/api/", "/metrics"), timeout=5).read().decode()
    return {k: float(v) for k, v in (l.rsplit(" ", 1) for l in text.splitlines() if l and not l.startswith("#"))}


def hold_records(psql, seconds):
    """Lock the records table for `seconds` in another session (saves wait),
    returning once the lock is held: starting psql can take a while."""
    holder = subprocess.Popen(psql, shell=True, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True)
    holder.stdin.write(f"BEGIN; LOCK TABLE records IN EXCLUSIVE MODE; SELECT pg_sleep({seconds}); COMMIT;\n")
    holder.stdin.close()
    held = "COPY (SELECT count(*) FROM pg_locks WHERE relation = 'records'::regclass AND mode = 'ExclusiveLock' AND granted) TO STDOUT;\n"
    deadline = time.time() + 30
    while time.time() < deadline:
        if subprocess.run(psql, shell=True, input=held, text=True, capture_output=True).stdout.strip() not in ("", "0"):
            return holder
        time.sleep(0.1)
    sys.exit("The records table could not be locked for the test")


def bearer(token, path, payload=None):
    """A request of another system with an API token: GET without payload."""
    data = None if payload is None else json.dumps(payload).encode()
    req = urllib.request.Request(BASE + path, data=data, method="GET" if data is None else "POST",
                                 headers={"authorization": f"Bearer {token}", "content-type": "application/json"})
    try:
        r = urllib.request.urlopen(req, timeout=30)
        return r.status, int(r.headers.get("x-jerp-rev") or 0), r.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, 0, e.read().decode()


def bearer_run(token, cmd, rev):
    """Run a command with an API token, like another system would."""
    args = {"req": json.dumps({"user": "", "now": "", "cmd": cmd}), "rev": str(rev), "request_id": str(uuid.uuid4())}
    return bearer(token, "execute", args)


def totp(secret, steps_ahead=0):
    """The code of an authenticator app (RFC 6238: SHA-1, 6 digits, 30 seconds)."""
    key = base64.b32decode(secret + "=" * (-len(secret) % 8))
    mac = hmac.new(key, struct.pack(">Q", int(time.time()) // 30 + steps_ahead), hashlib.sha1).digest()
    at = mac[-1] & 15
    return f"{(struct.unpack('>I', mac[at:at + 4])[0] & 0x7FFFFFFF) % 1_000_000:06d}"


def automation(admin, paul):
    """API tokens, webhooks, two-factor sign-in, e-mail (without a mail
    server), the daily jobs and the history of a record."""
    print("API tokens")
    db = admin.load()
    admin_id = next(u["id"] for u in db["users"] if u["username"] == "admin")
    status, _, body = admin.call("admin_token_create", name="Reporting", user_id=str(admin_id), read_only="1")
    check(status == 200, f"an administrator creates a read-only API token ({status} {body[:200]})")
    reader = json.loads(body)["token"] if status == 200 else ""
    status, _, body = admin.call("admin_token_create", name="Shop", user_id=str(admin_id), read_only="0")
    writer = json.loads(body)["token"] if status == 200 else ""
    check(reader.startswith("jerp_") and writer.startswith("jerp_") and reader != writer, "each token is shown once")
    status, _, body = admin.call("admin_tokens")
    listed = json.loads(body) if status == 200 else []
    check(any(t["name"] == "Reporting" and reader.startswith(t["prefix"]) for t in listed) and reader not in body and "hash" not in body,
          "the list shows the start of a token, never the token")
    status, _, body = bearer(reader, "v1/Customer")
    check(status == 200 and json.loads(body)["total"] == len(db["customers"]), f"GET /api/v1/Customer with a token ({status})")
    first = db["customers"][0]
    status, _, body = bearer(reader, f"v1/customer/{first['id']}")
    check(status == 200 and json.loads(body)["name"] == first["name"], f"GET /api/v1/customer/<id> ({status})")
    status, rev, body = bearer(reader, "load", {})
    check(status == 200 and rev > 0, "a token reads all the data it may see (/api/load)")
    status, _, body = bearer_run(reader, {"type": "Save", "kind": "Customer", "record": dict(first, notes="By a reader")}, rev)
    check(status == 403, f"a read-only token cannot change anything ({status})")
    status, _, body = bearer_run(writer, {"type": "Save", "kind": "Customer", "record": dict(first, notes="By the shop")}, rev)
    check(status == 200, f"a token with write access runs commands ({status} {body[:200]})")
    check(bearer(writer, "admin_status", {})[0] == 403, "a token cannot manage the server")
    check(bearer("jerp_" + "0" * 48, "v1/Customer")[0] == 401, "an unknown token is refused")
    status, _, body = admin.call("admin_tokens")
    reader_id = next((t["id"] for t in json.loads(body) if t["name"] == "Reporting"), 0)
    check(admin.call("admin_token_revoke", id=str(reader_id))[0] == 200, "a token is revoked")
    check(bearer(reader, "v1/Customer")[0] == 401, "a revoked token stops working at once")

    print("History of a record")
    status, _, body = admin.call("history", kind="Customer", id=str(first["id"]))
    entries = json.loads(body) if status == 200 else []
    check(any(c["field"] == "notes" and c["new"] == "By the shop" for e in entries[:1] for c in e.get("changes", [])),
          f"the history shows the changed field, old and new ({status})")
    check(paul.call("history", kind="Customer", id=str(first["id"]))[0] == 403, "only for those who see the record")
    # Self-service: one's own records, whatever the role.
    lukas = Client()
    lukas.login("lukas", "demo")
    me = next(u.get("employee_id") for u in db["users"] if u["username"] == "lukas")
    status, out = lukas.run({"type": "Save", "kind": "LeaveRequest", "record": {
        "id": 0, "employee_id": me, "kind": "Vacation", "start_date": "2031-03-03", "end_date": "2031-03-03"}})
    own = out["outcome"]["id"] if status == 200 else 0
    check(own, f"a salesperson requests time off ({status})")
    status, _, body = lukas.call("history", kind="LeaveRequest", id=str(own))
    check(status == 200 and len(json.loads(body)) > 0, f"and sees the history of their own request ({status})")
    other = next((l for l in db["leave_requests"] if l.get("employee_id") not in (None, me)), None)
    if other:
        check(lukas.call("history", kind="LeaveRequest", id=str(other["id"]))[0] == 403, "not of a colleague's")
    # Colleagues' time off is on everyone's calendar as "Absent": its history
    # may be read, but never says why (type and reason are hidden).
    paul_me = next(u.get("employee_id") for u in db["users"] if u["username"] == "paul")
    theirs = next((l for l in db["leave_requests"] if l.get("employee_id") not in (None, paul_me)
                   and l.get("kind") != "Vacation"), None)
    if theirs:
        status, _, body = paul.call("history", kind="LeaveRequest", id=str(theirs["id"]))
        changes = [c for e in (json.loads(body) if status == 200 else []) for c in e.get("changes", [])]
        check(status in (200, 403) and all(c["old"] == c["new"] == "(hidden)" for c in changes if c["field"] in ("kind", "reason")),
              f"the history of a colleague's time off does not say why they are away ({status})")

    print("Webhooks")
    status, _, body = admin.call("admin_webhook_save", url="http://127.0.0.1:9/jerp-hook", events="customer.*,invoice.posted", secret="", active="1")
    saved = json.loads(body) if status == 200 else {}
    check(len(saved.get("secret", "")) >= 32, f"a new webhook gets a signing secret, shown once ({status} {body[:200]})")
    status, _, body = admin.call("admin_webhooks")
    check(status == 200 and "127.0.0.1:9/jerp-hook" in body and saved.get("secret", "-") not in body, "the list never shows the secret")
    admin.load()
    status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(first, notes="Tell the webhook")})
    check(admin.call("admin_webhook_test", id=str(saved.get("id", 0)))[0] == 200, "a test event is queued")
    deliveries = []
    for _ in range(20):
        time.sleep(0.5)
        deliveries = json.loads(admin.call("admin_webhooks")[2])["deliveries"]
        if {"customer.updated", "ping"} <= {d["event"] for d in deliveries if d["attempts"] > 0}:
            break
    tried = [d for d in deliveries if d["event"] in ("customer.updated", "ping")]
    check(len(tried) >= 2 and all(d["attempts"] > 0 and d["last_error"] for d in tried),
          f"changes are sent to the webhook, and failed calls are logged to be tried again ({tried[:2]})")
    check(admin.call("admin_webhook_delete", id=str(saved.get("id", 0)))[0] == 200, "a webhook is deleted")

    print("E-mail without a mail server")
    status, _, body = admin.call("admin_mail")
    check(status == 200 and json.loads(body)["configured"] is False, "the console says e-mail is not set up")
    invoice = next(i for i in admin.load()["invoices"] if i["status"] not in ("Draft", "Cancelled"))
    status, body = admin.run({"type": "SendDocument", "doc": "Invoice", "id": invoice["id"], "to": "billing@customer.example",
                              "subject": "Invoice", "body": "Attached", "attachment": "<html></html>"})
    check(status == 422 and "JERP_SMTP_HOST" in str(body), f"sending a document says what to set up ({status})")
    check(admin.call("admin_mail_test", to="me@example.com")[0] == 503, "a test e-mail is refused too")
    status, _, body = Client().call("auth_options")
    check(status == 200 and json.loads(body)["password_reset"] is False, "no password links without e-mail")
    check(Client().call("password_reset_request", username="paul")[0] == 403, "and none can be asked for")

    print("Daily jobs and notifications")
    status, _, body = admin.call("admin_jobs")
    jobs = json.loads(body) if status == 200 else {}
    check(len(jobs.get("jobs", [])) >= 7 and jobs.get("run_time") == "06:00" and jobs.get("next_run"), f"the console lists the daily jobs ({status})")
    status, _, body = admin.call("admin_job_run", job="dunning_proposals")
    check(status == 200 and json.loads(body)["ok"] is True, f"a job is started by hand ({body[:200]})")
    status, _, body = admin.call("admin_job_run", job="digests")
    check(status == 200 and json.loads(body)["ok"] is False and "JERP_SMTP_HOST" in body, "e-mails cannot go out without a mail server")
    status, _, body = admin.call("admin_jobs")
    last = next((j["last_run"] for j in json.loads(body)["jobs"] if j["job"] == "dunning_proposals"), None)
    check(bool(last) and last["ok"], "the console shows the last run")
    check(paul.call("admin_jobs")[0] == 403, "only administrators see the jobs")
    status, _ = paul.run({"type": "SetNotifyPrefs", "prefs": {"overdue": "Off", "approval": "Digest"}})
    check(status == 200, f"everybody chooses their own notifications ({status})")

    print("Two-factor sign-in")
    lukas = Client()
    lukas.login("lukas", "demo")
    status, _, body = lukas.call("mfa_setup")
    secret = json.loads(body)["secret"] if status == 200 else "A" * 32
    check(status == 200 and "otpauth://totp/" in body and "<svg" in body, f"setting up shows the secret, the app link and a QR code ({status})")
    check(lukas.call("mfa_enable", code="000000" if totp(secret) != "000000" else "111111")[0] == 422, "a wrong code does not switch it on")
    status, _, body = lukas.call("mfa_enable", code=totp(secret))
    codes = json.loads(body).get("recovery_codes", []) if status == 200 else []
    check(status == 200 and len(codes) == 10, f"the right code switches it on and gives 10 recovery codes ({status})")
    status, _, body = Client().call("login", username="lukas", password="demo")
    check(status == 401 and "TWO_FACTOR:" in body, "the password alone no longer signs in")
    check(Client().call("login", username="lukas", password="demo", code=totp(secret, 1))[0] == 200, "password and code sign in")
    if codes:
        check(Client().call("login", username="lukas", password="demo", code=codes[0])[0] == 200, "a recovery code signs in")
        check(Client().call("login", username="lukas", password="demo", code=codes[0])[0] == 401, "but only once")
    status, _, body = lukas.call("mfa_status")
    check(status == 200 and json.loads(body)["enabled"] is True and json.loads(body)["recovery_left"] == 9, "the status counts the recovery codes left")
    lukas_id = next(u["id"] for u in db["users"] if u["username"] == "lukas")
    status, _, body = admin.call("admin_mfa_users")
    check(status == 200 and lukas_id in json.loads(body), "administrators see who uses it")
    check(admin.call("admin_mfa_reset", user_id=str(lukas_id))[0] == 200, "and reset it after a lost phone")
    check(Client().call("login", username="lukas", password="demo")[0] == 200, "then the password signs in again")


def customer_portal():
    """A contact of a customer is invited, chooses a password with the link
    and sees only their company's documents; staff requests are refused."""
    print("Customer portal")
    lukas = Client()
    db = lukas.login("lukas", "demo")
    customer, other = db["customers"][0], db["customers"][1]
    email = f"portal-{uuid.uuid4().hex[:8]}@example.com"
    invite = {"op": "Invite", "customer_id": customer["id"], "contact_id": None, "name": "Pat Buyer", "email": email}
    status, out = lukas.run({"type": "Portal", "action": invite})
    check(status == 200, f"sales staff invite a contact of a customer ({status} {out})")
    if status != 200:
        return
    account = out["outcome"]["id"]
    paul = Client()
    paul.login("paul", "demo")
    check(paul.call("portal_link", user_id=str(account))[0] == 403, "only sales staff ask for an invitation link")
    check(lukas.call("portal_link", user_id=str(db["users"][0]["id"]))[0] in (403, 404), "no link for a colleague's account")
    status, _, body = lukas.call("portal_link", user_id=str(account))
    link = json.loads(body) if status == 200 else {}
    check(status == 200 and (link.get("mailed") or "#reset=" in (link.get("link") or "")),
          f"the invitation link is e-mailed or shown to pass on ({status} {body[:200]})")
    if link.get("mailed") or "#reset=" not in (link.get("link") or ""):
        return
    token = link["link"].split("#reset=", 1)[1]
    password = "Portal-Pass-2026-long!"
    anon = Client()
    check(anon.call("login", username=email, password="")[0] == 401, "before the link is used the account cannot sign in")
    status, _, body = anon.call("password_reset_confirm", token=token, password=password)
    check(status == 200, f"the customer chooses a password with the link ({status} {body})")
    check(anon.call("password_reset_confirm", token=token, password=password)[0] == 400, "the link works once")
    portal = Client()
    seen = portal.login(email, password)
    check([c["id"] for c in seen["customers"]] == [customer["id"]], "the portal shows only the own customer")
    check(all(o["customer_id"] == customer["id"] for o in seen["sales_orders"])
          and all(i["customer_id"] == customer["id"] and i["status"] != "Draft" for i in seen["invoices"]),
          "only the own orders and posted invoices")
    check(not any(seen.get(k) for k in ("employees", "journal_entries", "leads", "audit_log")),
          "nothing of the company's own records")
    check(other["name"] not in json.dumps(seen, ensure_ascii=False), "nothing of other customers")
    check(all(not u.get("password_hash") and (u["username"] == email or u.get("role") != "Customer") for u in seen["users"]),
          "no other portal accounts and no password hashes")
    status, _ = portal.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes="From the portal")})
    check(status != 200, "the portal cannot save records")
    status, _ = portal.run({"type": "UpdateSettings", "settings": db["settings"]})
    check(status != 200, "the portal cannot change settings")
    status, _ = portal.run({"type": "Portal", "action": dict(invite, email="friend@example.com")})
    check(status != 200, "the portal cannot invite")
    check(portal.call("export_backup")[0] == 403 and portal.call("admin_events")[0] in (401, 403)
          and portal.call("portal_link", user_id=str(account))[0] == 403, "the portal reaches no staff endpoints")
    status, out = portal.run({"type": "Portal", "action": {"op": "OpenCase", "subject": "Manual missing", "description": "Please send it"}})
    check(status == 200, f"the customer opens a request ({status} {out})")
    check(any(c["subject"] == "Manual missing" for c in portal.load()["cases"]), "and sees it")
    lukas.load()  # choosing the password changed the account since lukas's screen
    status, _ = lukas.run({"type": "Portal", "action": {"op": "SetAccess", "user_id": account, "active": False}})
    check(status == 200, "staff switch the access off")
    status, _ = portal.run({"type": "Portal", "action": {"op": "OpenCase", "subject": "Again", "description": ""}})
    check(status != 200, "a switched-off account does nothing more")
    check(anon.call("login", username=email, password=password)[0] != 200, "nor signs in")


def own_preferences():
    """Everybody keeps their own theme, date format and start page with their
    account, on every device; colleagues do not get them."""
    print("Own preferences")
    paul = Client()
    paul.login("paul", "demo")
    prefs = {"theme": "Dark", "compact": True, "date_format": "DayMonthYear", "start": "MyDay"}
    status, out = paul.run({"type": "SetPrefs", "prefs": prefs})
    check(status == 200, f"a person saves their own preferences ({status} {out})")
    elsewhere = Client().login("paul", "demo")
    me = next((u for u in elsewhere["users"] if u["username"] == "paul"), {})
    check(me.get("prefs") == dict(prefs, saved=True), f"and gets them back when signing in elsewhere ({me.get('prefs')})")
    colleague = Client().login("emma", "demo")
    other = next((u for u in colleague["users"] if u["username"] == "paul"), {})
    check(not other.get("prefs"), "colleagues do not get them")
    status, _ = paul.run({"type": "SetPrefs", "prefs": {}})
    check(status == 200, "back to the standard ones")
    me = next((u for u in Client().login("paul", "demo")["users"] if u["username"] == "paul"), {})
    check(me.get("prefs", {}).get("saved") is True and me["prefs"].get("theme", "Device") == "Device",
          f"the standard ones, saved, still win over what a browser remembers ({me.get('prefs')})")


def portal_link_limits():
    """Invitation links to the portal are limited per customer and staff
    member an hour, with a clear message."""
    print("Customer portal: invitation limits")
    lukas = Client()
    db = lukas.login("lukas", "demo")
    customer = db["customers"][-1]
    email = f"portal-limit-{uuid.uuid4().hex[:8]}@example.com"
    invite = {"op": "Invite", "customer_id": customer["id"], "contact_id": None, "name": "Max Limit", "email": email}
    status, out = lukas.run({"type": "Portal", "action": invite})
    if status != 200:
        check(False, f"an account to send invitations to ({status} {out})")
        return
    account = out["outcome"]["id"]
    statuses, body = [], ""
    for _ in range(12):
        status, _, body = lukas.call("portal_link", user_id=str(account))
        statuses.append(status)
        if status != 200:
            break
    check(statuses[-1] == 429 and all(s == 200 for s in statuses[:-1]) and "minutes" in body,
          f"after a number of links the next one is refused with a clear message ({statuses} {body[:200]})")


def portal_account_limits():
    """Portal accounts are made (invited) a limited number of times an hour,
    per customer and vendor and per staff member, with a clear message."""
    print("Portal accounts: invitations an hour")
    lukas = Client()
    db = lukas.login("lukas", "demo")
    customer = db["customers"][-2]
    statuses, body = [], ""
    for n in range(12):
        email = f"many-{n}-{uuid.uuid4().hex[:6]}@example.com"
        invite = {"op": "Invite", "customer_id": customer["id"], "contact_id": None, "name": "Ina Many", "email": email}
        status, body = lukas.run({"type": "Portal", "action": invite})
        statuses.append(status)
        if status != 200:
            break
    check(statuses[-1] == 429 and all(s == 200 for s in statuses[:-1]) and "This customer" in str(body) and "minutes" in str(body),
          f"after a number of accounts for one customer the next one is refused with a clear message ({statuses} {str(body)[:200]})")
    lea = Client()
    db = lea.login("lea", "demo")
    vendor = db["vendors"][-1]["id"]
    statuses, body = [], ""
    for n in range(12):
        invite = {"op": "Invite", "vendor_id": vendor, "name": "Vic Many", "email": f"many-{n}-{uuid.uuid4().hex[:6]}@vendor.example"}
        status, body = lea.run({"type": "SupplierPortal", "action": invite})
        statuses.append(status)
        if status != 200:
            break
    check(statuses[-1] == 429 and all(s == 200 for s in statuses[:-1]) and "This vendor" in str(body),
          f"and for one vendor in the supplier portal ({statuses} {str(body)[:200]})")


def portal_client(staff, customer, name):
    """A customer portal account that chose its password: (its Client, its
    id). The Client is None when the link goes by e-mail."""
    email = f"{name}-{uuid.uuid4().hex[:8]}@example.com"
    invite = {"op": "Invite", "customer_id": customer["id"], "contact_id": None, "name": "Dana Daily", "email": email}
    status, out = staff.run({"type": "Portal", "action": invite})
    if status != 200:
        check(False, f"a portal account to test with ({status} {out})")
        return None, None
    account = out["outcome"]["id"]
    status, _, body = staff.call("portal_link", user_id=str(account))
    link = (json.loads(body) if status == 200 else {}).get("link") or ""
    if "#reset=" not in link:
        return None, account
    password = "Portal-Daily-2026-long!"
    Client().call("password_reset_confirm", token=link.split("#reset=", 1)[1], password=password)
    portal = Client()
    portal.login(email, password)
    return portal, account


def portal_daily_count():
    """The daily limit of a portal account is counted on the account by the
    portal itself: staff editing the requests do not give it more."""
    print("Customer portal: the daily count of requests")
    lukas = Client()
    db = lukas.login("lukas", "demo")
    portal, _ = portal_client(lukas, db["customers"][1], "daily")
    if portal is None:
        print("  skip the daily count: the link goes by e-mail")
        return
    most = db["settings"].get("sales", {}).get("portal_requests_per_day", 10)
    case = lambda subject: {"type": "Portal", "action": {"op": "OpenCase", "subject": subject, "description": ""}}
    statuses = [portal.run(case(f"Daily {n}"))[0] for n in range(most)]
    check(all(s == 200 for s in statuses), f"a portal account sends its requests of the day ({statuses})")
    status, body = portal.run(case("One too many"))
    check(status != 200 and "tomorrow" in str(body), f"one more is refused ({status} {str(body)[:200]})")
    first = next((c for c in lukas.load()["cases"] if c["subject"] == "Daily 0"), None)
    if first is None:
        check(False, "staff see the requests")
        return
    status, out = lukas.run({"type": "Save", "kind": "Case", "record": dict(first, origin="Phone", contact_id=None)})
    check(status == 200, f"staff change where a request came from ({status} {str(out)[:200]})")
    status, body = portal.run(case("After the edit"))
    check(status != 200 and "tomorrow" in str(body), f"and the account still has sent as many today ({status} {str(body)[:200]})")


def supplier_portal():
    """A person at a vendor is invited by purchasing staff, chooses a password
    with the link and sees only that vendor's documents; they confirm an
    order and ask for a change of details, staff requests are refused."""
    print("Supplier portal")
    lea = Client()  # warehouse: purchasing
    db = lea.login("lea", "demo")
    ordered = [o for o in db["purchase_orders"] if o["status"] == "Ordered" and o.get("vendor_id")]
    vendor = ordered[0]["vendor_id"] if ordered else db["vendors"][0]["id"]
    email = f"supplier-{uuid.uuid4().hex[:8]}@example.com"
    invite = {"op": "Invite", "vendor_id": vendor, "name": "Sam Seller", "email": email}
    lukas = Client()
    lukas.login("lukas", "demo")
    status, _ = lukas.run({"type": "SupplierPortal", "action": invite})
    check(status != 200, "staff without purchasing do not invite vendors")
    status, out = lea.run({"type": "SupplierPortal", "action": invite})
    check(status == 200, f"purchasing staff invite a person at a vendor ({status} {out})")
    if status != 200:
        return
    account = out["outcome"]["id"]
    check(lukas.call("supplier_portal_link", user_id=str(account))[0] == 403, "only purchasing staff ask for its link")
    check(lea.call("supplier_portal_link", user_id=str(db["users"][0]["id"]))[0] in (403, 404), "no link for a colleague's account")
    status, _, body = lea.call("supplier_portal_link", user_id=str(account))
    link = json.loads(body) if status == 200 else {}
    check(status == 200 and (link.get("mailed") or "#reset=" in (link.get("link") or "")),
          f"the invitation link is e-mailed or shown to pass on ({status} {body[:200]})")
    if link.get("mailed") or "#reset=" not in (link.get("link") or ""):
        return
    password = "Supplier-Pass-2026-long!"
    anon = Client()
    status, _, body = anon.call("password_reset_confirm", token=link["link"].split("#reset=", 1)[1], password=password)
    check(status == 200, f"the person chooses a password with the link ({status} {body})")
    portal = Client()
    seen = portal.login(email, password)
    check([v["id"] for v in seen["vendors"]] == [vendor], "the portal shows only the own vendor")
    check(all(o.get("vendor_id") == vendor and o["status"] != "Draft" and not o.get("notes") for o in seen["purchase_orders"]),
          "only the own orders sent, without the company's notes")
    check(all(b.get("vendor_id") == vendor for b in seen["bills"]) and all(q.get("vendor_id") == vendor for q in seen["vendor_quotes"]),
          "only the own bills and quotes")
    check(all(len(r["vendors"]) == 1 and r["vendors"][0].get("vendor_id") == vendor for r in seen["rfqs"]),
          "of a request for quotation only the own entry, not the other vendors asked")
    check(not any(seen.get(k) for k in ("customers", "employees", "journal_entries", "leads", "audit_log", "comments")),
          "nothing of the company's own records")
    check([u["username"] for u in seen["users"]] == [email] and not seen["users"][0].get("password_hash"),
          "no other accounts and no password hash")
    status, _ = portal.run({"type": "Save", "kind": "Vendor", "record": dict(seen["vendors"][0], iban="DE00123")})
    check(status != 200, "the portal cannot save records")
    status, _ = portal.run({"type": "UpdateSettings", "settings": db["settings"]})
    check(status != 200, "the portal cannot change settings")
    status, _ = portal.run({"type": "SupplierPortal", "action": dict(invite, email="friend@example.com")})
    check(status != 200, "the portal cannot invite")
    check(portal.call("export_backup")[0] == 403 and portal.call("supplier_portal_link", user_id=str(account))[0] == 403
          and portal.call("portal_link", user_id=str(account))[0] == 403, "the portal reaches no staff endpoints")
    status, out = portal.run({"type": "SupplierPortal", "action": {"op": "ChangeDetails", "phone": "+49 30 555 0100"}})
    check(status == 200, f"the vendor asks for a change of its details ({status} {out})")
    mine = [o for o in seen["purchase_orders"] if o["status"] == "Ordered"]
    if mine:
        order = mine[0]["id"]
        status, out = portal.run({"type": "SupplierPortal", "action": {"op": "AcknowledgeOrder", "id": order}})
        check(status == 200, f"the vendor confirms an order ({status} {out})")
        staff_view = next((o for o in lea.load()["purchase_orders"] if o["id"] == order), {})
        check(bool(staff_view.get("supplier", {}).get("acknowledged_at")), "and staff see the confirmation on the order")
    lea.load()  # choosing the password changed the account since lea's screen
    status, _ = lea.run({"type": "SupplierPortal", "action": {"op": "SetAccess", "user_id": account, "active": False}})
    check(status == 200, "staff switch the access off")
    status, _ = portal.run({"type": "SupplierPortal", "action": {"op": "ChangeDetails", "note": "Again"}})
    check(status != 200, "a switched-off account does nothing more")
    check(anon.call("login", username=email, password=password)[0] != 200, "nor signs in")

ROOT = BASE[: -len("/api/")]


def scim(token, method, path, payload=None):
    """A request of an identity provider to /scim/v2: (status, JSON or None)."""
    data = None if payload is None else json.dumps(payload).encode()
    headers = {"content-type": "application/scim+json"}
    if token:
        headers["authorization"] = f"Bearer {token}"
    req = urllib.request.Request(ROOT + "/scim/v2/" + path, data=data, method=method, headers=headers)
    try:
        r = urllib.request.urlopen(req, timeout=30)
        status, body = r.status, r.read().decode()
    except urllib.error.HTTPError as e:
        status, body = e.code, e.read().decode()
    return status, (json.loads(body) if body.strip() else None)


def scim_provisioning(admin):
    """SCIM 2.0: an identity provider makes, changes and switches off accounts."""
    print("Provisioning (SCIM)")
    status, _, body = admin.call("admin_scim_token_create", name="Directory")
    check(status == 200, f"an administrator creates a SCIM token ({status} {body[:200]})")
    token = json.loads(body)["token"] if status == 200 else ""
    check(token.startswith("jerp_scim_"), "the SCIM token is shown once, with its own prefix")
    check(scim("", "GET", "Users")[0] == 401, "without a token nothing is shown")
    db = admin.load()
    admin_id = next(u["id"] for u in db["users"] if u["username"] == "admin")
    status, _, body = admin.call("admin_token_create", name="Not for SCIM", user_id=str(admin_id), read_only="1")
    api_token = json.loads(body)["token"] if status == 200 else "jerp_x"
    check(scim(api_token, "GET", "Users")[0] == 401, "an API token is not a SCIM token")
    status, config = scim(token, "GET", "ServiceProviderConfig")
    check(status == 200 and config["patch"]["supported"] and not config["bulk"]["supported"], "the provider learns what JERP supports")

    new = {
        "schemas": ["urn:ietf:params:scim:schemas:core:2.0:User"],
        "userName": "rosa.scim",
        "name": {"givenName": "Rosa", "familyName": "Lange"},
        "emails": [{"value": "rosa.lange@aurora-lighting.example", "type": "work", "primary": True}],
        "active": True,
    }
    status, made = scim(token, "POST", "Users", new)
    check(status == 201 and made["userName"] == "rosa.scim" and made["active"], f"a new person gets an account ({status} {made})")
    rosa = made["id"] if status == 201 else "0"
    check(scim(token, "POST", "Users", new)[0] == 409, "the same name twice is refused")
    found = scim(token, "GET", "Users?filter=" + urllib.parse.quote('userName eq "rosa.scim"'))[1] or {}
    check(found.get("totalResults") == 1 and found["Resources"][0]["id"] == rosa, "accounts are found by name")
    db = admin.load()
    account = next((u for u in db["users"] if u["username"] == "rosa.scim"), {})
    check(account.get("role") == "Employee" and account.get("full_name") == "Rosa Lange", "with the default role and the name sent")

    status, groups = scim(token, "GET", "Groups")
    names = [g["id"] for g in (groups or {}).get("Resources", [])]
    check(status == 200 and "Accountant" in names and "Customer" not in names, "groups are the roles of staff")
    patch = {"schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
             "Operations": [{"op": "add", "path": "members", "value": [{"value": rosa}]}]}
    status, group = scim(token, "PATCH", "Groups/Accountant", patch)
    check(status == 200 and any(m["value"] == rosa for m in group["members"]), "adding to a group gives its role")
    roles = (scim(token, "GET", f"Users/{rosa}")[1] or {}).get("roles") or [{}]
    check(roles[0].get("value") == "Accountant", "the account has the role now")
    to_admin = {"schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
                "Operations": [{"op": "replace", "path": "roles", "value": [{"value": "Admin"}]}]}
    check(scim(token, "PATCH", f"Users/{rosa}", to_admin)[0] == 403, "provisioning makes no administrators")
    status, _ = scim(token, "PATCH", f"Users/{admin_id}", {"Operations": [{"op": "replace", "value": {"active": "False"}}]})
    check(status == 403, "nor switches administrators off")

    # The provider and the app change the account at the same time: neither
    # change is lost. Each one is kept, or refused so that it is sent again
    # (409 in the app, 412 for the provider).
    lost, seen = [], set()
    for n in range(6):
        record = next((u for u in admin.load()["users"] if str(u["id"]) == str(rosa)), None)
        if record is None:
            break
        results = {}
        email, display = f"rosa.{n}@aurora-lighting.example", f"Rosa Lange {n}"

        def in_the_app(record=record, email=email):
            results["app"] = admin.run({"type": "Save", "kind": "User", "record": dict(record, email=email)})[0]

        def by_the_provider(display=display):
            patch = {"Operations": [{"op": "replace", "path": "displayName", "value": display}]}
            results["scim"] = scim(token, "PATCH", f"Users/{rosa}", patch)[0]

        threads = [threading.Thread(target=in_the_app), threading.Thread(target=by_the_provider)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        final = next(u for u in admin.load()["users"] if str(u["id"]) == str(rosa))
        seen.add((results.get("app"), results.get("scim")))
        if (results.get("app") == 200 and final["email"] != email) or (results.get("scim") == 200 and final["full_name"] != display):
            lost.append(n)
    check(not lost and all(a in (200, 409) and p in (200, 412) for a, p in seen),
          f"changes made at the same time in the app and by provisioning are never lost ({sorted(seen, key=str)}, lost {lost})")

    off = {"schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
           "Operations": [{"op": "replace", "path": "active", "value": "False"}]}
    status, changed = scim(token, "PATCH", f"Users/{rosa}", off)
    check(status == 200 and changed["active"] is False, "a person who left is switched off")
    rosa_client = Client()
    check(rosa_client.call("login", username="rosa.scim", password="anything")[0] != 200, "and cannot sign in")
    check(scim(token, "DELETE", f"Users/{rosa}")[0] == 204, "deleting answers like it should")
    db = admin.load()
    check(any(u["username"] == "rosa.scim" and not u["active"] for u in db["users"]), "but only switches the account off: its history stays")
    entries = [a for a in db["audit_log"] if a.get("user") == "scim"]
    check(bool(entries), "the changes are in the audit log, made by scim")

    status, _, body = admin.call("admin_sso")
    tokens = json.loads(body)["scim"]["tokens"] if status == 200 else []
    check(any(t["name"] == "Directory" for t in tokens), "the Server console lists the token")
    token_id = next((t["id"] for t in tokens if t["name"] == "Directory"), 0)
    check(admin.call("admin_scim_token_revoke", id=str(token_id))[0] == 200, "an administrator revokes it")
    check(scim(token, "GET", "Users")[0] == 401, "a revoked token works no more")


# ── a stand-in OpenID Connect provider ──

def _probable_prime(n):
    if n % 2 == 0:
        return n == 2
    d, s = n - 1, 0
    while d % 2 == 0:
        d, s = d // 2, s + 1
    for _ in range(24):
        x = pow(int.from_bytes(os.urandom(64), "big") % (n - 3) + 2, d, n)
        if x in (1, n - 1):
            continue
        for _ in range(s - 1):
            x = pow(x, 2, n)
            if x == n - 1:
                break
        else:
            return False
    return True


def _prime(bits, e):
    small = [p for p in range(3, 2000, 2) if all(p % q for q in range(3, int(p ** 0.5) + 1, 2))]
    while True:
        c = int.from_bytes(os.urandom(bits // 8), "big") | (3 << (bits - 2)) | 1
        if all(c % p for p in small) and (c - 1) % e and _probable_prime(c):
            return c


def b64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


class Provider:
    """An OpenID Connect provider for the test: discovery, keys, and a token
    endpoint that checks the client secret, the redirect URI and PKCE like a
    real one. The test plays the person signing in (`authorize`)."""

    def __init__(self, client_id, secret):
        e = 65537
        p, q = _prime(1024, e), _prime(1024, e)
        self.n, self.e, self.d = p * q, e, pow(e, -1, (p - 1) * (q - 1))
        self.client_id, self.secret = client_id, secret
        self.codes = {}  # code -> what was asked and who signs in
        self.problems = []  # what the server did wrong at the token endpoint
        provider = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def send(self, status, doc):
                body = json.dumps(doc).encode()
                self.send_response(status)
                self.send_header("content-type", "application/json")
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                if self.path == "/.well-known/openid-configuration":
                    i = provider.issuer
                    self.send(200, {"issuer": i, "authorization_endpoint": i + "/authorize", "token_endpoint": i + "/token",
                                    "jwks_uri": i + "/jwks", "token_endpoint_auth_methods_supported": ["client_secret_basic"],
                                    "id_token_signing_alg_values_supported": ["RS256"]})
                elif self.path == "/jwks":
                    n = provider.n.to_bytes(256, "big")
                    self.send(200, {"keys": [{"kty": "RSA", "kid": "test-1", "use": "sig", "alg": "RS256",
                                              "n": b64url(n), "e": b64url(provider.e.to_bytes(3, "big"))}]})
                else:
                    self.send(404, {"error": "not_found"})

            def do_POST(self):
                form = urllib.parse.parse_qs(self.rfile.read(int(self.headers.get("content-length") or 0)).decode())
                field = lambda k: (form.get(k) or [""])[0]  # noqa: E731
                expected = "Basic " + base64.b64encode(f"{provider.client_id}:{provider.secret}".encode()).decode()
                asked = provider.codes.pop(field("code"), None)
                problem = None
                if self.path != "/token":
                    problem = "unknown endpoint"
                elif self.headers.get("authorization") != expected:
                    problem = "the client did not authenticate with its secret"
                elif field("grant_type") != "authorization_code" or asked is None:
                    problem = "an unknown or used code"
                elif field("redirect_uri") != asked["redirect_uri"]:
                    problem = "another redirect URI"
                elif b64url(hashlib.sha256(field("code_verifier").encode()).digest()) != asked["challenge"]:
                    problem = "the PKCE verifier does not fit"
                if problem:
                    provider.problems.append(problem)
                    return self.send(400, {"error": "invalid_grant", "error_description": problem})
                self.send(200, {"access_token": "at-" + uuid.uuid4().hex, "token_type": "Bearer", "expires_in": 300,
                                "id_token": provider.id_token(asked)})

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.issuer = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def stop(self):
        self.server.shutdown()
        self.server.server_close()

    def sign(self, data):
        digest_info = bytes.fromhex("3031300d060960864801650304020105000420") + hashlib.sha256(data).digest()
        block = b"\x00\x01" + b"\xff" * (256 - 3 - len(digest_info)) + b"\x00" + digest_info
        return pow(int.from_bytes(block, "big"), self.d, self.n).to_bytes(256, "big")

    def id_token(self, asked):
        now = int(time.time())
        claims = {"iss": self.issuer, "aud": self.client_id, "iat": now, "exp": now + 300, "nonce": asked["nonce"]}
        claims.update(asked["claims"])
        head = b64url(json.dumps({"alg": "RS256", "typ": "JWT", "kid": "test-1"}).encode())
        body = b64url(json.dumps(claims).encode())
        signature = bytearray(self.sign(f"{head}.{body}".encode()))
        if asked["tamper"]:
            signature[-1] ^= 1
        return f"{head}.{body}.{b64url(bytes(signature))}"

    def authorize(self, url, claims, tamper=False):
        """The person signs in at the provider: the code it sends back."""
        q = {k: v[0] for k, v in urllib.parse.parse_qs(urllib.parse.urlsplit(url).query).items()}
        code = uuid.uuid4().hex
        self.codes[code] = {"redirect_uri": q.get("redirect_uri", ""), "challenge": q.get("code_challenge", ""),
                            "nonce": q.get("nonce", ""), "claims": claims, "tamper": tamper}
        return q, code


class Browser:
    """A browser that keeps its cookies and does not follow redirects."""

    def __init__(self):
        self.cookies = {}

    def request(self, method, path, body=None, headers=None):
        u = urllib.parse.urlsplit(ROOT)
        conn = http.client.HTTPConnection(u.hostname, u.port or 80, timeout=30)
        headers = dict(headers or {})
        if self.cookies:
            headers["cookie"] = "; ".join(f"{k}={v}" for k, v in self.cookies.items())
        conn.request(method, u.path + path, body=body, headers=headers)
        r = conn.getresponse()
        text = r.read().decode(errors="replace")
        for c in r.headers.get_all("set-cookie") or []:
            name, _, rest = c.partition("=")
            value = rest.split(";")[0]
            if not value or "max-age=0" in c.lower():
                self.cookies.pop(name.strip(), None)
            else:
                self.cookies[name.strip()] = value
        conn.close()
        return r.status, r.headers.get("location") or "", text

    def api(self, cmd, **args):
        status, _, text = self.request("POST", "/api/" + cmd, json.dumps(args), {"content-type": "application/json"})
        return status, text


def sso_attempt(browser, idp, claims, tamper=False, other_browser=None):
    """Start at JERP, sign in at the provider, come back: where JERP sends the browser."""
    status, to, _ = browser.request("GET", "/sso/start")
    if status != 303 or not to.startswith(idp.issuer + "/authorize"):
        return f"start answered {status} {to}", {}, ""
    q, code = idp.authorize(to, claims, tamper)
    back = urllib.parse.urlencode({"code": code, "state": q.get("state", "")})
    _, landed, _ = (other_browser or browser).request("GET", "/sso/callback?" + back)
    return landed, q, back


def refused(landed):
    return landed.startswith("/#sso_error=")


def single_sign_on(restart):
    """OpenID Connect sign-in against a stand-in provider; the server is
    restarted with its settings, and without them at the end."""
    print("Single sign-on (OpenID Connect)")
    idp = Provider("jerp-test", "s3cret")
    env = dict(os.environ, JERP_OIDC_ISSUER=idp.issuer, JERP_OIDC_CLIENT_ID="jerp-test", JERP_OIDC_CLIENT_SECRET="s3cret",
               JERP_OIDC_NAME="Test ID", JERP_OIDC_REDIRECT_URL=ROOT + "/sso/callback", JERP_OIDC_DOMAINS="aurora-lighting.example",
               JERP_OIDC_CREATE_USERS="1", JERP_SSO_GROUP_ROLES="erp-finance=Accountant", JERP_OIDC_PASSWORD_SIGN_IN="admins")
    try:
        subprocess.run(restart, shell=True, check=True, env=env)
        wait_until_up()
        status, text = Browser().api("sso_options")
        options = json.loads(text) if status == 200 else {}
        if status == 200 and options.get("enabled") is False:
            admin = Client()
            admin.login("admin", "admin")
            console = json.loads(admin.call("admin_sso")[2])
            check(not console.get("error"), f"the settings of single sign-on are accepted ({console.get('error')})")
            # A restart command that does not hand its environment to the
            # server (e.g. `docker compose restart`): nothing to test here.
            print("  skip single sign-on: RESTART_CMD does not pass JERP_OIDC_* to the server")
            return
        check(options.get("enabled") is True and options.get("name") == "Test ID" and options.get("password") == "admins",
              f"the sign-in page offers 'Sign in with Test ID' ({status} {text[:200]})")
        check(Client().call("login", username="paul", password="demo")[0] == 403, "staff no longer sign in with a password")
        admin = Client()
        admin.login("admin", "admin")
        check(True, "administrators still do (a way in when the provider is down)")

        hannah = {"sub": "sub-hannah", "email": "hannah@aurora-lighting.example", "email_verified": True,
                  "name": "Hannah Koch", "amr": ["pwd", "otp"]}
        browser = Browser()
        landed, q, back = sso_attempt(browser, idp, hannah)
        check(q.get("client_id") == "jerp-test" and q.get("code_challenge_method") == "S256" and "openid" in q.get("scope", "")
              and q.get("redirect_uri") == ROOT + "/sso/callback", "JERP asks for a code with PKCE, at its fixed address")
        check(landed.startswith("/#sso="), f"the provider's answer brings Hannah back to the app ({urllib.parse.unquote(landed)})")
        ticket = landed.partition("=")[2]
        status, text = browser.api("sso_finish", ticket=ticket)
        check(status == 200 and json.loads(text)["user"]["username"] == "hannah", f"the app finishes the sign-in ({status} {text[:200]})")
        status, text = browser.api("session")
        check(status == 200 and text != "null" and json.loads(text)["username"] == "hannah", "Hannah has an ordinary session")
        status, text = browser.api("sso_finish", ticket=ticket)
        check(status == 401 and "Sign-in expired, please start again" in text, f"a ticket works once ({status} {text[:200]})")
        _, again, _ = browser.request("GET", "/sso/callback?" + back)
        check(refused(again) and "Sign-in expired, please start again" in urllib.parse.unquote(again),
              f"the provider's answer cannot be replayed, and the page says to start again ({urllib.parse.unquote(again)[:200]})")
        check(not idp.problems, f"the code was exchanged with the client secret, redirect URI and PKCE ({idp.problems})")

        thief = Browser()
        landed, _, _ = sso_attempt(Browser(), idp, hannah, other_browser=thief)
        check(refused(landed), "an answer is refused in a browser that did not start the sign-in")
        stolen_ticket = Browser()
        landed, _, _ = sso_attempt(stolen_ticket, idp, hannah)
        check(thief.api("sso_finish", ticket=landed.partition("=")[2])[0] == 401, "and a ticket too")
        check(refused(sso_attempt(Browser(), idp, dict(hannah, nonce="another"))[0]), "an ID token of another sign-in (nonce) is refused")
        check(refused(sso_attempt(Browser(), idp, hannah, tamper=True)[0]), "a forged signature is refused")
        check(refused(sso_attempt(Browser(), idp, dict(hannah, aud="someone-else"))[0]), "an ID token for another application is refused")
        check(refused(sso_attempt(Browser(), idp, dict(hannah, exp=int(time.time()) - 600))[0]), "an expired ID token is refused")
        check(refused(sso_attempt(Browser(), idp, dict(hannah, iss="http://127.0.0.1:1"))[0]), "an ID token of another issuer is refused")
        outsider = {"sub": "sub-out", "email": "eve@elsewhere.example", "email_verified": True, "groups": ["erp-finance"]}
        check(refused(sso_attempt(Browser(), idp, outsider)[0]), "addresses outside the company's domains are refused")
        unconfirmed = dict(outsider, sub="sub-unconfirmed", email="ines@aurora-lighting.example", email_verified=False)
        check(refused(sso_attempt(Browser(), idp, unconfirmed)[0]), "addresses the provider has not confirmed are refused")

        newcomer = {"sub": "sub-ines", "email": "ines.wolf@aurora-lighting.example", "email_verified": True,
                    "preferred_username": "ines.wolf", "name": "Ines Wolf", "groups": ["erp-finance"], "amr": ["pwd"]}
        browser = Browser()
        landed, _, _ = sso_attempt(browser, idp, newcomer)
        status, text = browser.api("sso_finish", ticket=landed.partition("=")[2]) if landed.startswith("/#sso=") else (0, "")
        check(status == 200 and json.loads(text)["user"]["role"] == "Accountant",
              f"a newcomer gets an account with the role of their group ({urllib.parse.unquote(landed)[:200]})")
        nobody = {"sub": "sub-nogroup", "email": "no.group@aurora-lighting.example", "email_verified": True, "groups": ["other"]}
        check(refused(sso_attempt(Browser(), idp, nobody)[0]), "without a mapped group, no account is made")
        db = admin.load()
        check(not any(u["email"] == "no.group@aurora-lighting.example" for u in db["users"]), "and none was")

        moved = dict(hannah, email="h.koch@aurora-lighting.example")
        browser = Browser()
        landed, _, _ = sso_attempt(browser, idp, moved)
        status, text = browser.api("sso_finish", ticket=landed.partition("=")[2]) if landed.startswith("/#sso=") else (0, "")
        check(status == 200 and json.loads(text)["user"]["username"] == "hannah", "a linked person is found by their subject, whatever their address")
        impostor = dict(hannah, sub="sub-impostor")
        check(refused(sso_attempt(Browser(), idp, impostor)[0]), "another identity with Hannah's address does not take her account")

        status, _, body = admin.call("admin_scim_token_create", name="SSO test")
        scim_token = json.loads(body)["token"] if status == 200 else ""
        ines = next((u["id"] for u in db["users"] if u["username"] == "ines.wolf"), 0)
        check(scim(scim_token, "DELETE", f"Users/{ines}")[0] == 204, "provisioning switches the newcomer off")
        check(refused(sso_attempt(Browser(), idp, newcomer)[0]), "a switched-off account cannot sign in with single sign-on")

        status, _, body = admin.call("admin_sso")
        console = json.loads(body) if status == 200 else {}
        kinds = {e["kind"] for e in console.get("log", [])}
        check(console.get("configured") is True and console.get("issuer") == idp.issuer and console.get("last_error")
              and {"sign-in", "sign-in refused", "account created"} <= kinds,
              f"the Server console shows the settings, the last error and the log ({sorted(kinds)})")
        check(Client().call("admin_sso")[0] in (401, 403), "only administrators see it")
    finally:
        subprocess.run(restart, shell=True, check=True)
        wait_until_up()
        idp.stop()
    check(Browser().api("sso_options")[1].find('"enabled":false') >= 0, "without the settings single sign-on is off again")
    check(Browser().request("GET", "/sso/start")[0] == 404, "and its address finds nothing")


def wait_until_up(seconds=90):
    for _ in range(seconds):
        if ready():
            return
        time.sleep(1)
    sys.exit("The server did not become ready")


def main():
    wait_until_up()

    print("Sign-in and what each role sees")
    anon = Client()
    public = anon.load()
    check(not public["users"] and not public["customers"], "signed-out visitors see no users or customers")
    check(any(j for j in public["jobs"]), "signed-out visitors see published jobs (careers page)")
    check(anon.call("load", content_type="text/plain")[0] == 415, "non-JSON requests are refused")
    check(anon.call("login", username="admin", password="wrong")[0] == 401, "a wrong password is refused")
    tries = [anon.call("login", username="amira", password="wrong")[0] for _ in range(11)]
    check(tries == [401] * 10 + [429], f"after ten wrong passwords that name has to wait ({tries[-2:]})")
    check(anon.call("execute", req="x" * 2_000_000)[0] == 413, "strangers cannot send large requests")
    admin, hannah, paul = Client(), Client(), Client()
    db = admin.login("admin", "admin")
    hannah_db = hannah.login("hannah", "demo")
    paul_db = paul.login("paul", "demo")
    check(all(not u["password_hash"] for u in db["users"]), "password hashes never leave the server")
    paul_emp = next(u["employee_id"] for u in paul_db["users"] if u["username"] == "paul")
    interviewees = {i["candidate_id"] for i in paul_db["interviews"]}
    check(all(p["employee_id"] == paul_emp for p in paul_db["payslips"]) and not paul_db["payroll_rules"]
          and all(i["interviewer_id"] == paul_emp for i in paul_db["interviews"]),
          "an employee sees only their own payslips, and only the interviews they hold")
    check(all(c["id"] in interviewees and not c["email"] and not c["phone"] for c in paul_db["candidates"]),
          "of candidates, only the name and job of those they interview")
    hannah_emp = next(u["employee_id"] for u in hannah_db["users"] if u["username"] == "hannah")
    check(all(p["employee_id"] == hannah_emp for p in hannah_db["payslips"]) and all(not e["salary"] and not e["iban"] for e in hannah_db["employees"]),
          "managers see no salaries, bank details or payslips but their own")
    check(all(c["employee_id"] == paul_emp for c in paul_db["expense_claims"]), "employees see only their own expense claims")
    check(all(l["kind"] in ("Vacation", "Absent") for l in paul_db["leave_requests"] if l["employee_id"] != paul_emp)
          and any(l["kind"] == "Absent" for l in paul_db["leave_requests"]), "colleagues' sick leave shows as Absent")
    check(any(l["kind"] == "Sick" for l in db["leave_requests"]), "HR and administrators see the type")
    check(paul.call("export_backup")[0] == 403, "only administrators export backups")
    status, _, backup = admin.call("export_backup")
    check(status == 200 and all(u["password_hash"] for u in json.loads(backup)["users"]), "the admin backup keeps passwords")

    print("Two people edit the same record")
    customer = db["customers"][0]
    opened_admin, opened_hannah = admin.rev, hannah.rev
    status, _ = hannah.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes="Hannah: call first")}, opened_hannah)
    check(status == 200, "the first save goes through")
    status, body = admin.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes="Admin: e-mail only")}, opened_admin)
    check(status == 409 and "Someone else changed" in body, "saving an older copy is refused (409)")
    fresh = next(c for c in admin.load()["customers"] if c["id"] == customer["id"])
    check(fresh["notes"] == "Hannah: call first", "the colleague's change was kept")
    status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(fresh, notes="Admin: e-mail only")}, admin.rev)
    check(status == 200, "after reopening, the save goes through")
    other = db["customers"][1]
    status, _ = hannah.run({"type": "Save", "kind": "Customer", "record": dict(other, notes="Different record")}, opened_hannah)
    check(status == 200, "an older screen can still save a record nobody else changed")

    print("Workflow actions on a changed record")
    # Time off of someone in hannah's team: managers decide only their team's.
    hannah_emp = next(u["employee_id"] for u in db["users"] if u["username"] == "hannah")
    team = {e["id"] for e in db["employees"] if e["manager_id"] == hannah_emp}
    leave = next((l for l in admin.load()["leave_requests"] if l["status"] == "Pending" and l["employee_id"] in team), None)
    if leave is None:
        status, out = admin.run({"type": "Save", "kind": "LeaveRequest", "record": {
            "id": 0, "employee_id": min(team), "kind": "Sick",
            "start_date": "2027-02-01", "end_date": "2027-02-01", "days": 1}}, admin.rev)
        leave = next(l for l in admin.load()["leave_requests"] if l["id"] == out["outcome"]["id"])
    opened = hannah.load() and hannah.rev
    status, _ = admin.run({"type": "Save", "kind": "LeaveRequest", "record": dict(leave, reason="Changed by admin")}, admin.rev)
    check(status == 200, "a colleague edits the pending leave request")
    status, body = hannah.run({"type": "DecideLeave", "id": leave["id"], "approve": True}, opened)
    check(status == 409, "approving the older version is refused (409)")
    hannah.load()
    status, out = hannah.run({"type": "DecideLeave", "id": leave["id"], "approve": True}, hannah.rev)
    check(status == 200, "after reloading, approving works")

    print("Noticing colleagues' changes")
    before = paul.rev
    status, latest, _ = paul.call("rev")
    check(latest > before, "the server revision moved on after colleagues' changes")
    check(paul.rev == before, "asking for the revision does not change the screen's revision")
    settings = admin.load()["settings"]
    rev_before = admin.rev
    status, _ = admin.run({"type": "UpdateSettings", "settings": dict(settings, company_name=settings["company_name"] + " AG")})
    check(status == 200 and admin.rev > rev_before, "a settings-only change raises the revision")

    print("Signed-out commands and missing revisions")
    status, body = Client().run({"type": "Save", "kind": "Customer", "record": fresh})
    check(status == 401 and "sign in" in body, "commands without a session are refused (401)")
    status, body = admin.run({"type": "Save", "kind": "Customer", "record": fresh}, base=None)
    check(status == 428, "changing a record without saying which version the screen showed is refused (428)")
    other_admin = Client()
    other_admin.login("admin", "admin")
    old = admin.rev
    settings = admin.load()["settings"]
    admin.run({"type": "UpdateSettings", "settings": dict(settings, payment_terms_days=21)})
    status, _ = other_admin.run({"type": "UpdateSettings", "settings": dict(settings, payment_terms_days=45)}, old)
    check(status == 409, "company settings changed by someone else are not overwritten (409)")

    print("A payment sent twice (the first reply was lost)")
    db = admin.load()
    invoice = next(i for i in db["invoices"] if i["status"] in ("Posted", "Partial"))
    payments = len(db["payments"])
    rid = str(uuid.uuid4())
    pay = {"type": "RegisterPayment", "direction": "Incoming", "doc_id": invoice["id"], "amount": 1.0,
           "method": "Bank transfer", "date": invoice["date"], "reference": "retry test"}
    first = admin.run(pay, request_id=rid)
    second = admin.run(pay, request_id=rid)
    db = admin.load()
    check(first[0] == 200 and second[0] == 200, "both tries get an answer")
    check(len(db["payments"]) == payments + 1, "exactly one payment was recorded")
    check(hannah.run(pay, request_id=rid)[0] == 409, "another user cannot reuse the request id")
    admin.load()
    status, body = admin.run(dict(pay, amount=2.0), request_id=rid)
    check(status == 409 and "different command" in body, "the same request id with another command is refused (409)")
    status, body = admin.run(pay, request_id=None)
    check(status == 428 and "request id" in body, "a payment without a request id is refused (428)")
    status, body = admin.run(pay, request_id="x" * 101)
    check(status == 400, "an over-long request id is refused (400)")
    check(len(admin.load()["payments"]) == payments + 1, "neither refused try recorded a payment")

    print("Two managers approve the same expense")
    claim = next((c for c in db["expense_claims"] if c["status"] == "Pending"), None)
    if claim is None:
        # An employee enters expenses for themselves only.
        me = next(u["employee_id"] for u in db["users"] if u["username"] == "paul")
        status, out = paul.run({"type": "Save", "kind": "ExpenseClaim", "record": {
            "id": 0, "employee_id": me, "date": invoice["date"],
            "category": "Travel", "amount": 42.0, "description": "Taxi"}})
        claim = {"id": out["outcome"]["id"]}
    a, b = Client(), Client()
    a.login("admin", "admin")
    b.login("hannah", "demo")
    results = [c.run({"type": "DecideExpense", "id": claim["id"], "approve": True}) for c in (a, b)]
    check(sorted(r[0] for r in results) == [200, 409], "exactly one approval succeeds")

    print("Sending only what changed")
    watcher = Client()
    wdb = watcher.login("admin", "admin")
    target = wdb["customers"][1]
    hannah.load()
    hannah.run({"type": "Save", "kind": "Customer", "record": dict(target, notes="Seen as a change")})
    status, rev, body = watcher.call("changes", background="1", since=str(watcher.rev), audit_after=str(watcher.audit))
    delta = json.loads(body)
    check(status == 200 and not delta["full"] and [c["id"] for c in delta["db"]["customers"]] == [target["id"]]
          and delta["db"]["customers"][0]["notes"] == "Seen as a change" and not delta["db"]["invoices"],
          "a refresh gets only the changed record")
    status, _, body = paul.call("changes", background="1", since=str(watcher.rev), audit_after="0")
    check(all(p["employee_id"] == paul_emp for p in json.loads(body)["db"]["payslips"]) and not json.loads(body)["db"]["audit_log"],
          "changes are filtered by role like a full download")
    status, body = watcher.run({"type": "Save", "kind": "Customer", "record": {"name": "Sync Test Customer"}}, None, sync=True)
    new_ids = [c["id"] for c in body["delta"]["db"]["customers"]] if status == 200 else []
    check(status == 200 and not body["delta"]["full"] and len(new_ids) >= 1 and not body["delta"]["db"]["invoices"],
          "a save replies with the changes only")
    status, _ = watcher.run({"type": "Delete", "kind": "Customer", "id": max(new_ids)}, sync=True) if new_ids else (0, None)
    status, _, body = paul.call("changes", background="1", since=str(watcher.rev - 1), audit_after="0")
    check(["Customer", max(new_ids or [0])] in json.loads(body)["deleted"], "deleted records are reported as deleted")
    status, _, body = watcher.call("changes", background="1", since="1", audit_after="0")
    check(json.loads(body)["full"], "a screen older than the server's memory gets everything")
    paul.load()
    me = next(u for u in watcher.load()["users"] if u["username"] == "paul")
    status, _ = watcher.run({"type": "Save", "kind": "User", "record": dict(me, role="Accountant")})
    status2, _, body = paul.call("changes", background="1", since=str(paul.rev), audit_after="0")
    d = json.loads(body)
    check(status == 200 and d["full"] and d["db"]["journal_entries"], "after a role change, the screen gets everything the new role may see")
    watcher.load()
    watcher.run({"type": "Save", "kind": "User", "record": dict(me, role="Employee")})

    print("Documents and job applications")
    documents(admin, hannah, paul, public)

    print("Files of the web app")
    site = BASE.replace("/api/", "/")
    page = urllib.request.urlopen(site, timeout=5)
    check(page.headers["cache-control"] == "no-cache", "browsers check for an updated web app before using an old one")
    check(page.headers["x-frame-options"] == "DENY", "other sites cannot show JERP in a frame")
    try:
        status = urllib.request.urlopen(site + "jerp-ui-old.js", timeout=5).status
    except urllib.error.HTTPError as e:
        status = e.code
    check(status == 404, f"a file that is gone is a 404, not the start page ({status})")

    print("Monitoring")
    m = metrics()
    check(m.get("jerp_up") == 1 and m.get("jerp_database_reachable") == 1, "/metrics reports the server up")
    check(m.get('jerp_commands_total{result="ok"}', 0) >= 5 and m.get('jerp_commands_total{result="conflict"}', 0) >= 3,
          "/metrics counts saved and conflicting commands")
    check(m.get("jerp_failed_sign_ins_total", 0) >= 1 and m.get("jerp_replayed_requests_total", 0) >= 1 and m.get("jerp_sessions", 0) >= 2,
          "/metrics counts failed sign-ins, repeated requests and sessions")

    idle = float(os.environ.get("IDLE_SECONDS") or 0)
    if idle:
        print("Unattended screens")
        quiet = Client()
        quiet.login("emma", "demo")
        console = Client()  # an administrator's open Server console
        console.login("admin", "admin")
        deadline = time.time() + idle + 3
        while time.time() < deadline:
            quiet.call("rev")  # the background check of an open screen
            console.call("admin_status", background="1")  # the console's own refresh
            time.sleep(2)
        status, _, body = quiet.call("rev")
        check(body.endswith(":0"), "a session ends after the idle time, even while the screen checks for news")
        check(quiet.call("session")[2] == "null", "the server no longer knows the session")
        check(console.call("admin_status", background="1")[0] == 401,
              "an unattended Server console signs out too: its refresh does not count as activity")

    print("Server administration")
    # The idle test above may have outlasted these sessions: sign in again.
    for client, name, password in ((admin, "admin", "admin"), (paul, "paul", "demo"), (hannah, "hannah", "demo")):
        client.login(name, password)
    check(Client().call("admin_status")[0] == 401, "signed out: no server status (401)")
    check(paul.call("admin_status")[0] == 403 and hannah.call("admin_backups")[0] == 403, "only administrators manage the server (403)")
    status, _, body = admin.call("admin_status")
    st = json.loads(body) if status == 200 else {}
    check(status == 200 and st["records"] > 0 and st["database"]["reachable"] and st["database"]["maintenance"] is None
          and st["commands"]["ok"] >= 5 and st["sessions"] >= 2 and st["schema_version"] >= 1, "the status reports data, database, sessions and commands")
    names = [x["name"] for x in st.get("settings", [])]
    # A password setting is listed only as "set" or "not set", never its value.
    secrets = [x for x in st.get("settings", []) if "PASSWORD" in x["name"]]
    check("JERP_SESSION_MINUTES" in names and not any("DATABASE_URL" in n for n in names)
          and all(x["value"] in ("set", "not set") for x in secrets)
          and "postgres://" not in body, "the status shows settings but never passwords or the database address")
    paul.login("paul", "demo")
    status, _, body = admin.call("admin_sessions")
    sessions = json.loads(body) if status == 200 else []
    check(status == 200 and sum(1 for x in sessions if x["current"]) == 1 and all(len(x["id"]) == 8 for x in sessions)
          and not any(len(x["id"]) > 8 for x in sessions), "sessions are listed by a short fingerprint, the own one marked")
    pauls = [x["id"] for x in sessions if x["username"] == "paul"]
    check(bool(pauls) and all(admin.call("admin_end_session", id=i)[2] == "1" for i in pauls), "an administrator ends a session")
    check(paul.call("session")[2] == "null", "the ended session is signed out")
    check(admin.call("admin_end_session", id="00000000")[0] == 404, "ending an unknown session: 404")
    paul.login("paul", "demo")
    status, _, body = Client().call("integrity")
    check(status == 401, "signed out: no integrity check (401)")
    check(paul.call("integrity")[0] == 403, "an employee cannot run the integrity check (403)")
    emma = Client()
    emma.login("emma", "demo")
    status, _, body = emma.call("integrity")
    check(status == 200 and "areas" in json.loads(body) and "checked_at" in json.loads(body), "finance can run the integrity check")
    status, _, body = admin.call("admin_backup_create", note="Manual")
    made = json.loads(body) if status == 200 else {}
    check(status == 200 and made.get("kind") == "export" and made["name"].endswith(".json.gz") and made["size"] > 0,
          f"an administrator writes a backup ({status} {body[:200] if status != 200 else ''})")
    status, _, body = admin.call("admin_backups")
    listed = json.loads(body) if status == 200 else []
    check(any(b["name"] == made.get("name") and b["note"] == "Manual" for b in listed), "the backup is listed")
    status, _, body = admin.call("admin_backup_verify", name=made.get("name", ""))
    verified = json.loads(body) if status == 200 else {}
    check(status == 200 and verified.get("ok") and verified.get("records") == st.get("records"), "the backup is verified in isolation")
    status, _, body = admin.call("admin_backups")
    check(any(b["name"] == made.get("name") and (b["verified"] or {}).get("ok") for b in json.loads(body)), "the verification is remembered")
    status, _, body = admin.call("admin_backup_download", name=made.get("name", ""))
    check(status == 200 and json.loads(body)["customers"] and all(u["password_hash"] for u in json.loads(body)["users"]),
          "the backup downloads as JERP data")
    check(admin.call("admin_backup_download", name="../../etc/passwd")[0] == 404, "only backups in the backup folder can be read")
    check(admin.call("admin_backup_verify", name="missing.json.gz")[0] == 404, "verifying an unknown backup: 404")
    m = metrics()
    check("jerp_last_backup_age_seconds" in m and 'jerp_integrity_findings{severity="critical"}' in m,
          "/metrics reports the backup age and integrity findings")
    # Changed after the backup: the restore takes it back.
    db = admin.load()
    changed = db["customers"][4]
    admin.run({"type": "Save", "kind": "Customer", "record": dict(changed, notes="After the backup")})
    status, _, body = admin.call("admin_backup_restore", name=made.get("name", ""))
    restored = json.loads(body) if status == 200 else {}
    check(status == 200 and restored.get("checkpoint", "").endswith(".json.gz"), "a backup is restored after a safety backup")
    check(admin.call("session")[2] == "null" and hannah.call("session")[2] == "null", "everybody has to sign in again after the restore")
    admin.login("admin", "admin")
    back = next(c for c in admin.load()["customers"] if c["id"] == changed["id"])
    check(back["notes"] == changed["notes"], "the restored data is served")
    status, _, body = admin.call("admin_backups")
    check(any(b["name"] == restored.get("checkpoint") and b["note"] == "Before restore" for b in json.loads(body)),
          "the safety backup is listed")
    status, _, body = admin.call("admin_events")
    events = json.loads(body) if status == 200 else []
    texts = " ".join(e["message"] for e in events)
    check(status == 200 and "restored" in texts and "sign-in failed" in texts and "ended a session" in texts
          and "Admin:" not in texts, "events record restores, failed sign-ins and ended sessions (no business data)")
    check(all(e["level"] in ("INFO", "WARN", "ERROR") for e in events), "events have a level")
    hannah.login("hannah", "demo")

    print("Restoring a backup")
    watcher = Client()
    watcher.login("hannah", "demo")
    restorer = Client()
    restorer.login("admin", "admin")
    status, _, backup = restorer.call("export_backup")
    def safety_backups():
        status, _, body = restorer.call("admin_backups")
        return [b["name"] for b in json.loads(body) if b["note"] == "Before import"] if status == 200 else []
    before_import = safety_backups()
    status, body = watcher.run({"type": "Import", "data": json.loads(backup)})
    check(status == 400 and safety_backups() == before_import, f"only an administrator can import, and no safety backup is written ({status})")
    # The books hold posted entries: replacing them needs the company name typed.
    status, body = restorer.run({"type": "Import", "data": json.loads(backup)})
    check(status != 200 and "type" in str(body), f"restoring over posted books without the company name is refused ({status})")
    before_import = safety_backups()
    company = json.loads(backup)["settings"]["company_name"] or "DELETE"
    status, body = restorer.run({"type": "Import", "data": json.loads(backup), "confirm": company})
    check(status == 200, "the backup is restored")
    check(watcher.call("session")[2] == "null" and restorer.call("session")[2] == "null", "everybody has to sign in again")
    restorer.login("admin", "admin")
    made_now = [n for n in safety_backups() if n not in before_import]
    message = body.get("outcome", {}).get("message", "") if status == 200 else ""
    check(len(made_now) == 1 and made_now[0] in message,
          f"importing in the app first writes a safety backup, named in the reply ({made_now} / {message!r})")
    admin.login("admin", "admin")
    hannah.login("hannah", "demo")
    paul.login("paul", "demo")
    automation(admin, paul)
    customer_portal()
    supplier_portal()
    portal_link_limits()
    portal_account_limits()
    portal_daily_count()
    own_preferences()
    scim_provisioning(admin)

    second = os.environ.get("SECOND_SERVER_CMD")
    if second:
        print("A second server on the same database")
        p = subprocess.run(second, shell=True, capture_output=True, text=True, timeout=120)
        check(p.returncode != 0 and "Another JERP server" in (p.stdout + p.stderr), "the second server refuses to start")

    stop, start = os.environ.get("DB_STOP_CMD"), os.environ.get("DB_START_CMD")
    if stop and start:
        print("The database stops during a save")
        db = admin.load()
        target = db["customers"][2]
        subprocess.run(stop, shell=True, check=True)
        # With a request id the server cannot even look the id up: it refuses
        # before writing anything, so nothing is uncertain and it keeps serving.
        status, body = admin.run({"type": "Save", "kind": "Customer", "record": dict(target, notes="Never saved")})
        check(status == 503 and "Nothing was changed" in body, f"a command whose request id cannot be checked is refused unwritten ({status})")
        # Without one (a plain customer save needs none) the write itself
        # fails: whether it was saved is unknown, so the server pauses.
        status, body = admin.run({"type": "Save", "kind": "Customer", "record": dict(target, notes="Never saved")}, request_id=None)
        check(status in (500, 503), f"the save is refused ({status})")
        status, _, body = Client().call("load")
        check(status == 503, "no data is served while it is unknown what was saved")
        check(not ready(), "the server reports itself not ready")
        check(metrics().get("jerp_up") == 0, "/metrics reports the pause")
        subprocess.run(start, shell=True, check=True)
        wait_until_up()
        after = next(c for c in admin.load()["customers"] if c["id"] == target["id"])
        check(after["notes"] != "Never saved", "the unsaved change is not shown")
        status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(after, notes="Saved after recovery")})
        check(status == 200, "after recovery, saving works again (and the session survived)")

    psql = os.environ.get("PSQL_CMD")
    if psql:
        print("The browser leaves while a change is being saved")
        db = admin.load()
        target = db["customers"][1]
        # Hold the records table so the save waits in the middle of writing.
        holder = hold_records(psql, 4)
        # Send the save, then close the connection while it waits.
        host, port = BASE.split("//", 1)[1].split("/", 1)[0].split(":")
        args = {"req": json.dumps({"user": "", "now": "", "cmd": {"type": "Save", "kind": "Customer", "record": dict(target, notes="Saved after the browser left")}}),
                "rev": str(admin.rev), "request_id": str(uuid.uuid4())}
        cookies = "; ".join(f"{c.name}={c.value}" for c in admin.jar)
        conn = http.client.HTTPConnection(host, int(port), timeout=5)
        conn.request("POST", "/api/execute", body=json.dumps(args), headers={"content-type": "application/json", "cookie": cookies})
        time.sleep(0.5)
        conn.close()
        holder.wait(timeout=30)
        time.sleep(1)
        shown = next(c for c in admin.load()["customers"] if c["id"] == target["id"])["notes"]
        stored = subprocess.run(psql, shell=True, text=True, capture_output=True,
                                input=f"COPY (SELECT data::jsonb->>'notes' FROM records WHERE kind = 'Customer' AND id = {target['id']}) TO STDOUT;\n").stdout.strip()
        check(shown == stored == "Saved after the browser left",
              f"the change is saved to its end, and the server shows what the database holds ({shown!r} / {stored!r})")

        print("The database stops answering for longer than the server waits")
        target = admin.load()["customers"][2]
        # Longer than the server waits for an answer (20 s).
        holder = hold_records(psql, 23)
        status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(target, notes="During the stall")})
        check(status == 503, f"the save is given up ({status})")
        holder.wait(timeout=60)
        wait_until_up()
        admin.login("admin", "admin")  # the wait may have been longer than a session
        shown = next(c for c in admin.load()["customers"] if c["id"] == target["id"])
        check(shown["notes"] != "During the stall", "the server connects again by itself and shows what the database holds")
        status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(shown, notes="After the stall")})
        check(status == 200, "saving works again")

        print("Another writer while the connection was lost")
        db = admin.load()
        target, opened = db["customers"][3], admin.rev
        # Drop the server's connection and write while holding its lock, like
        # another server would; the server can only connect again afterwards.
        sql = f"""
            SELECT pg_terminate_backend(pid) FROM pg_stat_activity
             WHERE datname = current_database() AND pid <> pg_backend_pid();
            SELECT pg_advisory_lock({0x4A455250});
            UPDATE records SET data = jsonb_set(data::jsonb, '{{notes}}', '"Written elsewhere"')::text,
                   rev = (SELECT value::bigint + 1000 FROM meta WHERE key = 'rev')
             WHERE kind = 'Customer' AND id = {target["id"]};
            UPDATE meta SET value = (value::bigint + 1000)::text WHERE key = 'rev';
            SELECT pg_sleep(2);
        """
        subprocess.run(psql, shell=True, input=sql, text=True, check=True, capture_output=True)
        time.sleep(1)
        wait_until_up()
        after = next(c for c in admin.load()["customers"] if c["id"] == target["id"])
        check(after["notes"] == "Written elsewhere", "the server read the newer data instead of keeping its older copy")
        status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(target, notes="Older copy")}, opened)
        check(status == 409, "a screen opened before the other writer cannot overwrite its change (409)")
        status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(after, notes="Saved after reading again")})
        check(status == 200, "saving works again (and the session survived)")
        status, _, body = admin.call("admin_events")
        check("Maintenance" in body, "the reload is recorded as an event")

    restart = os.environ.get("RESTART_CMD")
    if restart:
        print("After a restart")
        stale = hannah.rev
        admin.run({"type": "Save", "kind": "Customer", "record": dict(fresh, notes="Before restart")})
        signed_in = Client()
        signed_in.login("paul", "demo")
        time.sleep(1)  # the session is stored in the database meanwhile
        subprocess.run(restart, shell=True, check=True)
        wait_until_up()
        admin2 = Client()
        db2 = admin2.login("admin", "admin")
        kept = next(c for c in db2["customers"] if c["id"] == fresh["id"])
        check(kept["notes"] == "Before restart", "changes are still there")
        hannah2 = Client()
        hannah2.login("hannah", "demo")
        status, _ = hannah2.run({"type": "Save", "kind": "Customer", "record": dict(kept, notes="Stale")}, stale)
        check(status == 409, "an older copy is still refused after the restart")
        status, _, body = signed_in.call("session")
        check(status == 200 and body != "null" and json.loads(body)["username"] == "paul", "sessions survive a restart")
        single_sign_on(restart)

    print()
    if FAILURES:
        sys.exit(f"{len(FAILURES)} check(s) failed")
    print("All multi-user checks passed")


if __name__ == "__main__":
    main()
