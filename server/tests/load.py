#!/usr/bin/env python3
"""Load test of a running JERP company server (Python standard library only).

    python3 server/tests/load.py http://localhost:8080 [--users 50] [--seconds 60] [--ramp 10] [--invoices 0]

Each simulated person signs in and then, like an open browser tab: checks for
news every few seconds, now and then fetches colleagues' changes, opens and saves their
own records, and sometimes saves a record a colleague is editing too (an
expected conflict). People sign in one after another over --ramp seconds;
then everybody works for --seconds. At the end it prints how long each kind
of request took once everybody was signed in (sign-ins separately) and fails
if any request failed or took too long.

--invoices N first restores a backup grown to N extra invoices (a large
company), so the same test shows how the server copes with a lot of data.

The server must run with JERP_MODE=development JERP_START=demo. The test
changes the data: use a test database.
"""

import argparse
import json
import random
import statistics
import sys
import threading
import time

import multi_user as mu

EDITORS = {"Admin", "Accountant", "Sales", "Manager", "Support"}  # roles that may edit customers
LIMITS_MS = {"rev": 500, "save": 2000, "refresh": 2000, "login": 10000}  # 95th percentile


def grow(admin, extra):
    """Restore a backup with `extra` more invoices (copies of the demo ones)."""
    status, _, text = admin.call("export_backup")
    assert status == 200, text
    db = json.loads(text)
    templates = db["invoices"]
    next_id = max(i["id"] for i in templates)
    for n in range(extra):
        next_id += 1
        inv = dict(random.choice(templates), id=next_id, number=f"INV-L{next_id:07d}", journal_id=None, notes="Load test")
        inv.update(status="Draft", paid=0.0)
        db["invoices"].append(inv)
    db["next_ids"]["Invoice"] = next_id
    started = time.time()
    status, body = admin.run({"type": "Import", "data": db})
    assert status == 200, f"restoring the grown backup: {status} {str(body)[:300]}"
    print(f"Restored a backup with {len(db['invoices'])} invoices in {time.time() - started:.1f} s")


class Person(threading.Thread):
    def __init__(self, n, login, editor, shared_customer, stop, results):
        super().__init__(daemon=True)
        self.n, self.login_as, self.editor, self.shared, self.stop, self.results = n, login, editor, shared_customer, stop, results
        self.client = mu.Client()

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
            status, rev, body = c.call("login", username=user, password=password)
            if status == 200:
                # Downloaded like a browser would, but not kept: 50 parsed copies
                # of a large company would fill this machine's memory.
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
    ap.add_argument("--ramp", type=float, default=10.0)
    a = ap.parse_args()
    mu.BASE = a.url.rstrip("/") + "/api/"

    mu.wait_until_up()
    admin = mu.Client()
    db = admin.login("admin", "admin")
    if a.invoices:
        grow(admin, a.invoices)
        db = admin.login("admin", "admin")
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
    if failed:
        sys.exit("Load test failed:\n  " + "\n  ".join(failed))
    print("Load test passed")


if __name__ == "__main__":
    main()
