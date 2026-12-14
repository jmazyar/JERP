#!/usr/bin/env python3
"""Upgrade test: a company database written by an older JERP server keeps
working after the server is updated (Python standard library only).

    python3 server/tests/upgrade.py before http://localhost:8080   # older server running
    python3 server/tests/upgrade.py after  http://localhost:8080   # same database, new server

`before` runs on an older server started with JERP_MODE=development
JERP_START=demo on an empty database: it records some changes. Then stop it,
start the new server on the same database and run `after`.
"""

import json
import sys

sys.argv = [sys.argv[0], sys.argv[2] if len(sys.argv) > 2 else "http://localhost:8080", *sys.argv[1:2]]
import multi_user as mu  # noqa: E402  (reads the address from sys.argv[1])

NOTE = "Written by the older server"


def before():
    mu.wait_until_up()
    admin = mu.Client()
    db = admin.login("admin", "admin")
    customer = db["customers"][0]
    status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes=NOTE)})
    mu.check(status == 200, "the older server saves a change")
    status, _ = admin.run({"type": "Save", "kind": "Customer", "record": {"name": "Upgrade Test Ltd"}}, None)
    mu.check(status == 200, "the older server creates a customer")


def after():
    mu.wait_until_up()
    admin, hannah = mu.Client(), mu.Client()
    db = admin.login("admin", "admin")
    hannah.login("hannah", "demo")
    customer = db["customers"][0]
    mu.check(customer["notes"] == NOTE, "changes made by the older server are still there")
    mu.check(any(c["name"] == "Upgrade Test Ltd" for c in db["customers"]), "records created by the older server are still there")
    mu.check(len(db["invoices"]) > 0 and len(db["employees"]) > 0, "the rest of the company data is still there")

    opened = hannah.rev
    status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes="After the upgrade")})
    mu.check(status == 200, "the new server saves changes to old records")
    status, _ = hannah.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes="Older copy")}, opened)
    mu.check(status == 409, "an older copy of an old record is refused (409) after the upgrade")
    status, _ = admin.run({"type": "Save", "kind": "Customer", "record": dict(customer, notes="No revision")}, None)
    mu.check(status == 428, "the new server asks for revisions on old records too (428)")
    status, _, body = admin.call("export_backup")
    mu.check(status == 200 and json.loads(body)["schema_version"] >= 1, "a backup can be exported after the upgrade")


if __name__ == "__main__":
    {"before": before, "after": after}[sys.argv[2]]()
    if mu.FAILURES:
        sys.exit(f"{len(mu.FAILURES)} upgrade check(s) failed")
    print(f"All {sys.argv[2]}-upgrade checks passed")
