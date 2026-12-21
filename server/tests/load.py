#!/usr/bin/env python3
"""Load test of a running JERP company server (Python standard library only).

    python3 server/tests/load.py http://localhost:8080 [--users 50] [--seconds 60] [--ramp 10]
        [--invoices 0] [--employees 0] [--stock-moves 0] [--audit 0]

Each simulated person signs in and then, like an open browser tab: checks for
news every few seconds, now and then fetches colleagues' changes, opens and saves their
own records, and sometimes saves a record a colleague is editing too (an
expected conflict). People sign in one after another over --ramp seconds;
then everybody works for --seconds. At the end it prints how long each kind
of request took once everybody was signed in (sign-ins separately) and fails
if any request failed or took too long.

--invoices, --employees, --stock-moves N first restore a backup grown by N
copies of the demo records (a large company), so the same test shows how the
server copes with a lot of data. --audit N adds N older audit entries: straight
into the database when PSQL_CMD is set (the server keeps only the newest 5000
in memory, all of them in the database), else in the backup.

Optional commands, run in a shell, for a benchmark (scripts/test.sh bench):
  PSQL_CMD     psql on the server's database (reads SQL from its input)
  STARTUP_CMD  restarts the server: measures the time until /health/ready
  MEMORY_CMD   prints the server's memory (bytes, or "1.2GiB / 15GiB" as
               docker stats does): measured before and after growing, after
               the restart and at the end

The server must run with JERP_MODE=development JERP_START=demo. The test
changes the data: use a test database.
"""

import argparse
import json
import os
import random
import re
import statistics
import subprocess
import sys
import threading
import time
import urllib.request

import multi_user as mu

EDITORS = {"Admin", "Accountant", "Sales", "Manager", "Support"}  # roles that may edit customers
# 95th percentile. A sign-in downloads the whole company: in the benchmark
# (10,000 employees, 50 people signing in within 10 s on 4 processors) that
# takes about 4-8 s (9-11 s before sign-in replies were compressed apart from
# the other requests), so its limit leaves room above that.
LIMITS_MS = {"rev": 500, "save": 2000, "refresh": 2000, "login": 15000}


class Client(mu.Client):
    """A browser that waits longer than multi_user's 30 s: a large company
    takes a while to download."""

    def call(self, cmd, content_type="application/json", timeout=600, **args):
        req = urllib.request.Request(
            mu.BASE + cmd, data=json.dumps(args).encode(), headers={"content-type": content_type}, method="POST"
        )
        try:
            r = self.opener.open(req, timeout=timeout)
            status, headers, body = r.status, r.headers, r.read().decode()
        except urllib.error.HTTPError as e:
            status, headers, body = e.code, e.headers, e.read().decode()
        return status, int(headers.get("x-jerp-rev") or 0), body

    def sign_in(self, user, password):
        """Sign in like a browser, reading the company data but not keeping it:
        50 copies of a large company would fill this machine's memory."""
        req = urllib.request.Request(
            mu.BASE + "login", data=json.dumps({"username": user, "password": password}).encode(),
            headers={"content-type": "application/json"}, method="POST")
        try:
            r = self.opener.open(req, timeout=600)
            while r.read(1 << 20):
                pass
            return r.status, int(r.headers.get("x-jerp-rev") or 0)
        except urllib.error.HTTPError as e:
            return e.code, 0


def copies(db, coll, kind, extra, change):
    """Append `extra` copies of the records in `coll` with new ids;
    `change(record, id)` gives the fields that must differ."""
    if not extra:
        return
    templates = list(db[coll])
    assert templates, f"the demo data has no {coll}"
    next_id = max([db["next_ids"].get(kind, 0)] + [r["id"] for r in templates])
    for _ in range(extra):
        next_id += 1
        t = random.choice(templates)
        db[coll].append(dict(t, id=next_id, **change(t, next_id)))
    db["next_ids"][kind] = next_id


def grow(admin, a, report):
    """Restore a backup with more invoices, employees, stock movements and
    audit entries (copies of the demo ones)."""
    status, _, text = admin.call("export_backup")
    assert status == 200, text
    db = json.loads(text)
    copies(db, "invoices", "Invoice", a.invoices, lambda t, n: dict(
        number=f"INV-L{n:07d}", journal_id=None, notes="Load test", status="Draft", paid=0.0))
    copies(db, "employees", "Employee", a.employees, lambda t, n: dict(
        employee_no=f"EL{n:07d}", last_name=f"Load {n}", email=f"load{n}@example.com", notes="Load test"))
    # Stock received (positive adjustments): never more taken out than is in stock.
    moves = [m for m in db["stock_moves"] if m["quantity"] > 0]
    db["stock_moves"], rest = moves, [m for m in db["stock_moves"] if m["quantity"] <= 0]
    copies(db, "stock_moves", "StockMove", a.stock_moves, lambda t, n: dict(kind="Adjustment", reference=f"LOAD-{n}"))
    db["stock_moves"] = rest + db["stock_moves"]
    db["stock_moves"].sort(key=lambda m: m["id"])
    # Older audit history: the demo entries move up to make room below them.
    if a.audit:
        for e in db["audit_log"]:
            e["id"] += a.audit
        if not os.environ.get("PSQL_CMD"):
            db["audit_log"][:0] = [
                {"id": n, "at": "2020-01-01T00:00:00", "user": "admin", "action": "Save Customer",
                 "entity": "Customer", "entity_id": 1, "details": "Load test history"}
                for n in range(1, a.audit + 1)]
    body = json.dumps({"req": json.dumps({"user": "", "now": "", "cmd": {"type": "Import", "data": db, "confirm": db["settings"]["company_name"] or "DELETE"}}),
                       "request_id": f"load-import-{time.time()}"})
    report["backup MB"] = len(body) / 1e6
    counts = {k: len(db[k]) for k in ("invoices", "employees", "stock_moves", "audit_log")}
    del db, text
    print(f"Restoring a backup of {report['backup MB']:.0f} MB: {counts} …", flush=True)
    req = urllib.request.Request(mu.BASE + "execute", data=body.encode(), headers={"content-type": "application/json"}, method="POST")
    started = time.time()
    try:
        r = admin.opener.open(req, timeout=3600)
        status, reply = r.status, r.read()[:300]
    except urllib.error.HTTPError as e:
        status, reply = e.code, e.read()[:300]
    report["import s"] = time.time() - started
    assert status == 200, f"restoring the grown backup: {status} {reply}"
    print(f"Restored in {report['import s']:.1f} s")
    if a.audit and os.environ.get("PSQL_CMD"):
        sql = (f"INSERT INTO audit (id, data) SELECT g, json_build_object('id', g, 'at', '2020-01-01T00:00:00', "
               f"'user', 'admin', 'action', 'Save Customer', 'entity', 'Customer', 'entity_id', 1, "
               f"'details', 'Load test history')::text FROM generate_series(1, {a.audit}) g ON CONFLICT (id) DO NOTHING;\n"
               "SELECT count(*) AS audit_entries, pg_size_pretty(pg_database_size(current_database())) AS database_size FROM audit;\n")
        started = time.time()
        out = subprocess.run(os.environ["PSQL_CMD"], shell=True, input=sql, capture_output=True, text=True, timeout=1800)
        assert out.returncode == 0, f"adding the audit history: {out.stderr}"
        print(f"Added {a.audit} older audit entries to the database in {time.time() - started:.1f} s:\n{out.stdout.strip()}")


def memory(report, when):
    """The server's memory (MEMORY_CMD), in MB."""
    cmd = os.environ.get("MEMORY_CMD")
    if not cmd:
        return
    out = subprocess.run(cmd, shell=True, capture_output=True, text=True).stdout.strip()
    m = re.match(r"\s*([\d.]+)\s*([KMGT]?i?B)?", out)
    if not m:
        print(f"Memory {when}: cannot read {out!r}")
        return
    units = {"": 1, "B": 1, "KB": 1e3, "MB": 1e6, "GB": 1e9, "TB": 1e12, "KiB": 1024, "MiB": 1024**2, "GiB": 1024**3, "TiB": 1024**4}
    mb = float(m.group(1)) * units.get(m.group(2) or "", 1) / 1e6
    report[f"memory {when} MB"] = mb
    print(f"Server memory {when}: {mb:.0f} MB")


def restart(report):
    """Restart the server (STARTUP_CMD) and wait until it is ready."""
    cmd = os.environ.get("STARTUP_CMD")
    if not cmd:
        return
    print("Restarting the server …", flush=True)
    started = time.time()
    subprocess.run(cmd, shell=True, check=True, capture_output=True)
    while not mu.ready():
        if time.time() - started > 1800:
            sys.exit("The server was not ready 30 minutes after the restart")
        time.sleep(0.2)
    report["startup s"] = time.time() - started
    print(f"Ready {report['startup s']:.1f} s after the restart began")


class Person(threading.Thread):
    def __init__(self, n, login, editor, shared_customer, stop, results):
        super().__init__(daemon=True)
        self.n, self.login_as, self.editor, self.shared, self.stop, self.results = n, login, editor, shared_customer, stop, results
        self.client = Client()

    def timed(self, kind, fn):
        started = time.perf_counter()
        try:
            status = fn()
        except Exception as e:  # noqa: BLE001  (a refused connection or timeout is a failure)
            status = f"error: {e}"
        self.results.append((kind, (time.perf_counter() - started) * 1000, status, started))
        return status

    def run(self):
        c = self.client
        user, password = self.login_as
        holder = {}

        def login():
            status, rev = c.sign_in(user, password)
            if status == 200:
                c.rev = rev
            return status

        if self.timed("login", login) != 200:
            return
        # People who may not edit customers (HR, warehouse …) read only.
        if not self.editor:
            while not self.stop.is_set():
                if random.random() < 0.85:
                    self.timed("rev", lambda: c.call("rev")[0])
                else:
                    self.timed("refresh", c.changes)
                time.sleep(random.uniform(0.2, 1.0))
            return
        # A record of one's own to work on.
        name = f"Load {self.n} {time.time()}"

        def create():
            status, body = c.run({"type": "Save", "kind": "Customer", "record": {"name": name}}, None, sync=True)
            if status == 200:
                holder["mine"] = next((x for x in body["delta"]["db"]["customers"] if x["name"] == name), None)
            return status

        self.timed("save", create)
        while not self.stop.is_set():
            r = random.random()
            if r < 0.70:
                self.timed("rev", lambda: c.call("rev")[0])
            elif r < 0.80:
                self.timed("refresh", c.changes)
            elif r < 0.95 and holder.get("mine"):
                def save_mine():
                    status, _ = c.run({"type": "Save", "kind": "Customer", "record": dict(holder["mine"], notes=f"note {time.time()}")}, sync=True)
                    if status == 409:  # someone moved on: catch up first
                        c.changes()
                    return status
                self.timed("save", save_mine)
            else:
                # Everybody also edits one shared customer: a save from a screen
                # older than the last change is refused.
                self.timed("save (shared)", lambda: c.run(
                    {"type": "Save", "kind": "Customer", "record": dict(self.shared, notes=f"shared {self.n}")}, sync=True)[0])
            time.sleep(random.uniform(0.2, 1.0))


def pct(values, p):
    values = sorted(values)
    return values[min(len(values) - 1, int(len(values) * p))]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("url", nargs="?", default="http://localhost:8080")
    ap.add_argument("--users", type=int, default=50)
    ap.add_argument("--seconds", type=int, default=60)
    ap.add_argument("--invoices", type=int, default=0)
    ap.add_argument("--employees", type=int, default=0)
    ap.add_argument("--stock-moves", type=int, default=0)
    ap.add_argument("--audit", type=int, default=0)
    ap.add_argument("--ramp", type=float, default=10.0)
    a = ap.parse_args()
    mu.BASE = a.url.rstrip("/") + "/api/"

    mu.wait_until_up()
    report = {}
    admin = Client()
    db = admin.login("admin", "admin")
    memory(report, "before")
    if a.invoices or a.employees or a.stock_moves or a.audit:
        grow(admin, a, report)
        del db
        memory(report, "after growing")
        restart(report)
        memory(report, "after restart")
        started = time.time()
        db = admin.login("admin", "admin")
        report["admin sign-in s"] = time.time() - started
    # One person alone first: how long a save and a check take without waiting.
    for kind, fn in (("save", lambda n: admin.run({"type": "Save", "kind": "Customer", "record": {"name": f"Quiet {n} {time.time()}"}}, sync=True)[0]),
                     ("rev", lambda n: admin.call("rev")[0])):
        ms = []
        for n in range(5):
            started = time.perf_counter()
            assert fn(n) == 200, f"{kind} alone failed"
            ms.append((time.perf_counter() - started) * 1000)
        report[f"{kind} alone median ms"] = statistics.median(ms)
    logins = [((u["username"], "admin" if u["username"] == "admin" else "demo"), u["role"] in EDITORS) for u in db["users"]]
    shared = db["customers"][0]

    stop, results = threading.Event(), []
    people = [Person(n, *logins[n % len(logins)], shared, stop, results) for n in range(a.users)]
    print(f"{a.users} people sign in over {a.ramp:.0f} s, then work for {a.seconds} s …")
    for p in people:
        p.start()
        time.sleep(a.ramp / a.users)
    ramp_end = time.perf_counter()
    time.sleep(a.seconds)
    stop.set()
    for p in people:
        p.join(timeout=60)
    # Sign-ins over the whole run; everything else once everybody was in.
    logins_done = max((t + ms / 1000 for k, ms, _, t in results if k == "login"), default=ramp_end)
    steady = [r for r in results if r[0] == "login" or r[3] >= logins_done]
    elapsed = time.perf_counter() - logins_done
    work = [r for r in steady if r[0] != "login"]

    print(f"\nOnce everybody was signed in: {len(work)} requests in {elapsed:.0f} s ({len(work) / elapsed:.0f} per second)\n")
    print(f"{'request':<15}{'count':>7}{'median ms':>11}{'p95 ms':>9}{'max ms':>9}  results")
    failed = [f"{k}: {s}" for k, _, s, _ in results if s not in (200, 409)][:5]
    for kind in sorted({r[0] for r in steady}):
        rows = [(ms, s) for k, ms, s, _ in steady if k == kind]
        ms = [m for m, _ in rows]
        statuses = {}
        for _, s in rows:
            statuses[s] = statuses.get(s, 0) + 1
        print(f"{kind:<15}{len(rows):>7}{statistics.median(ms):>11.0f}{pct(ms, 0.95):>9.0f}{max(ms):>9.0f}  {statuses}")
        limit = LIMITS_MS.get(kind.split()[0])
        if limit and pct(ms, 0.95) > limit:
            failed.append(f"{kind}: 95% took up to {pct(ms, 0.95):.0f} ms (limit {limit} ms)")
    shared_ok = sum(1 for k, _, s, _ in results if k == "save (shared)" and s == 200)
    print(f"\nThe shared customer was saved {shared_ok} time(s); the other tries came from older screens and were refused.")

    m = mu.metrics()
    print(f"/metrics: {m.get('jerp_commands_total{result=\"ok\"}', 0):.0f} saved, "
          f"{m.get('jerp_commands_total{result=\"conflict\"}', 0):.0f} conflicts, {m.get('jerp_sessions', 0):.0f} sessions")
    for lock in ("write", "read"):
        report[f"lock wait {lock} p95 ms"] = m.get(f'jerp_lock_wait_p95_seconds{{lock="{lock}"}}', 0) * 1000
        report[f"lock wait {lock} max ms"] = m.get(f'jerp_lock_wait_max_seconds{{lock="{lock}"}}', 0) * 1000
        n = m.get(f'jerp_lock_wait_seconds_count{{lock="{lock}"}}', 0)
        report[f"lock wait {lock} mean ms"] = m.get(f'jerp_lock_wait_seconds_sum{{lock="{lock}"}}', 0) * 1000 / max(n, 1)
    report["lock held write p95 ms"] = m.get('jerp_lock_held_p95_seconds{lock="write"}', 0) * 1000
    report["lock held write max ms"] = m.get('jerp_lock_held_max_seconds{lock="write"}', 0) * 1000
    n = m.get('jerp_lock_held_seconds_count{lock="write"}', 0)
    report["lock held write mean ms"] = m.get('jerp_lock_held_seconds_sum{lock="write"}', 0) * 1000 / max(n, 1)
    memory(report, "at the end")
    for kind in ("rev", "refresh", "save", "login"):
        ms = [ms for k, ms, _, _ in steady if k.split()[0] == kind]
        if ms:
            report[f"{kind} p50/p95/max ms"] = f"{statistics.median(ms):.0f} / {pct(ms, 0.95):.0f} / {max(ms):.0f}"
    print("\nSummary")
    for k, v in report.items():
        print(f"  {k:<28}{v:.1f}" if isinstance(v, float) else f"  {k:<28}{v}")
    if failed:
        sys.exit("Load test failed:\n  " + "\n  ".join(failed))
    print("Load test passed")


if __name__ == "__main__":
    main()
