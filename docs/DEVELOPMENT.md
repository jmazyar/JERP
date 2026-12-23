# Developing JERP

How JERP is built, how it is put together, and where the code lives. To use
the app, see the [README](../README.md) and the [user guide](GUIDE.md).

**On this page:** [Build from source](#build-from-source) · [Architecture](#architecture) · [Project structure](#project-structure)

## Build from source

To test, build and publish the apps on GitHub instead, see **[Building and releasing](RELEASING.md)**.

### Prerequisites

| Tool | Install | Needed for |
|---|---|---|
| [Rust](https://rustup.rs) (stable) | `rustup target add wasm32-unknown-unknown` | everything |
| [Trunk](https://trunkrs.dev) | `cargo install trunk --locked` | the user interface |
| [Tauri CLI 2](https://v2.tauri.app) | `cargo install tauri-cli --version "^2" --locked` | desktop and mobile apps |
| System libraries | see [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) | desktop (WebView2 on Windows, webkit2gtk-4.1 on Linux) |
| Android Studio, SDK, NDK, JDK 17 | see Tauri prerequisites | Android |
| Xcode | macOS only | iOS |

### Build and test without installing anything

Only Docker and `python3` are needed. One script runs the essential tests, everything inside containers. **[TESTING.md](TESTING.md)** lists every test and what it protects.

```sh
scripts/test.sh quick   # lints + engine tests: before every commit (~5 min)
scripts/test.sh full    # + company server, real browser, load and upgrade: before a release (~30 min)
```

To run single commands yourself, use the toolbox image. It has Rust, the WebAssembly target and the Linux libraries for Tauri:

```sh
docker build -t jerp-dev -f docker/dev.Dockerfile docker
docker run --rm -v "$PWD":/w -v jerp-cargo:/usr/local/cargo/registry jerp-dev cargo test --workspace --exclude jerp-ui
docker run --rm -v "$PWD":/w -v jerp-cargo:/usr/local/cargo/registry jerp-dev cargo check -p jerp-ui --target wasm32-unknown-unknown
```

Browser tests run the real web app in Chromium against a company server with demo data (sign-in, two people editing the same record, colleagues' changes appearing, period closing, the Server console, the data integrity check, idle sign-out, and no crashes in the browser console). `scripts/test.sh browser` does all of this; by hand:

```sh
printf 'POSTGRES_PASSWORD=local-test-db\nJERP_MODE=development\nJERP_START=demo\n' > test.env
docker compose -p jerp-test --env-file test.env up -d --build --wait db app
docker run --rm --network jerp-test_default -v "$PWD/server/tests:/tests:ro" mcr.microsoft.com/playwright/python:v1.49.1-noble \
  sh -c "pip install -q --break-system-packages playwright==1.49.1 && python3 /tests/browser.py http://app:8080"
docker compose -p jerp-test --env-file test.env down -v
```

### Commands

```bash
# Web edition: open http://localhost:1420
trunk serve

# Desktop app with hot reload
cargo tauri dev

# Desktop installers (written to target/release/bundle/)
cargo tauri build

# Web edition, static files in dist/
trunk build --release

# Run the business-logic tests
cargo test -p jerp-core

# Android (first time: cargo tauri android init)
cargo tauri android dev
cargo tauri android build --apk

# iOS (macOS with Xcode; first time: cargo tauri ios init)
cargo tauri ios dev
cargo tauri ios build
```

## Architecture

```mermaid
flowchart LR
    subgraph UI["ui/ · Leptos (Rust → WebAssembly)"]
        P[Pages & forms] --> S[App state]
    end
    subgraph CORE["core/ · jerp-core (pure Rust)"]
        C[Command bus] --> A[Authorize · validate · apply · audit]
        A --> D[(Database)]
        R[Reports]
    end
    S -- "Command" --> T{Running in}
    T -- "Desktop / mobile" --> TA["src-tauri/ · Tauri 2<br/>SQLite database in app data folder"]
    T -- "Company server" --> SV["server/ · jerp-server (HTTP)<br/>PostgreSQL, shared by the team"]
    T -- "Browser" --> W["Same core compiled to WASM<br/>browser localStorage"]
    TA --> C
    SV --> C
    W --> C
```

- **One engine, every platform.** All business rules live in `core/`, a plain Rust library with no UI and no I/O. The desktop and mobile apps run it natively behind Tauri commands, the company server behind an HTTP API with the same commands. The web edition compiles the same code to WebAssembly.
- **Apps as server clients.** With a company server set, the desktop or mobile app shows the server's web app in its window. That page has no access to the app's local commands or files, so it behaves exactly like the browser version.
- **Company server.** `server/` serves the web app and stores the data in PostgreSQL, using the same record-level storage as SQLite. Changes run one at a time (so they can never interleave half-way); reading data runs side by side. If saving fails, the data is read back from the database, so memory and database never disagree. Sign-in uses an HttpOnly cookie.
- **No lost updates.** Every saved change gets a revision number, stored with each changed record. Every command on an existing record (and on the company settings) must name the revision its screen showed; the server refuses a save or workflow action (post, approve, hire …) on a record that a colleague changed in the meantime, instead of overwriting their work. `Command::target` names the record of each command. This works across server restarts. Commands that work on many records at once (payroll, contract billing, planning) are protected by their own rules, for example payroll runs once per month. Open screens pick up colleagues' changes within about 15 seconds, and a reply older than what is already on screen is never shown. The web app finds the server by itself (`POST api/health`); the same files still run stand-alone on a static host.
- **Invalid data is never saved.** Every command runs on a copy of the data, then central validation (`core/src/validation.rs`) checks everything it changed. Dates must exist, links must point to existing records, journals must balance, payments can't exceed what is open, returns can't exceed what was sold, and posted documents can't be changed. Only then is the change kept; otherwise the whole command is taken back. Backups being imported go through the same checks.
- **Self-checking.** The Data Integrity Center (`core/src/integrity/`) checks 15 areas, including the ledger against the subledgers, stock value, VAT, payroll, links, duplicates and the audit trail. Each finding names the record, what was expected, what was found, and how to fix it. The company server runs the check every 30 minutes and reports it in `/metrics`.
- **Tested as a business.** `core/tests/scenarios.rs` runs the essential processes end to end: order to cash, procure to pay, returns and refunds, payroll, period closing, roles, undo and backups. `core/tests/robustness.rs` throws random and hostile input at every command. `core/tests/properties.rs` runs random sequences of financial operations and checks that the books still balance. See [TESTING.md](TESTING.md).
- **Tested with several users.** `server/tests/multi_user.py` drives a running server as several people at once: what each role sees, conflicting saves, approvals and settings, a payment sent twice, a reused request id, the Server console's backups, idle sessions, the database stopping during a save, a second server, and restarts. The **Check** workflow runs it against a real PostgreSQL.
- **Tested in a real browser.** `server/tests/browser.py` (Playwright, Chromium) signs in as several people, saves conflicting changes, waits for a colleague's new record to appear, closes the books, makes a backup in the Server console, runs the integrity check, lets a screen sit idle for 30 minutes on a fake clock, and fails if the app logs a crash. The **Check** workflow runs it after every change to the code.
- **Tested under load and across upgrades.** `server/tests/load.py` has 50 people working at once on a company with 20,000 extra invoices (100,000 by hand with `--invoices 100000`), and fails if a request fails or takes too long. `server/tests/upgrade.py` checks that a database written by the previous release keeps working after an update, and `core/tests/upgrade.rs` that backups from older releases open with nothing lost.
- **Only changes travel.** After signing in, saving and refreshing send just the records that changed since the data on screen, filtered for the user's role (on the company server and inside the desktop app). Replies are compressed, and the web app's files are compressed once when the server image is built.
- **Command bus.** The UI never edits data directly. It sends a `Command` (for example `PostInvoice` or `HireCandidate`). The engine checks permissions, validates, applies the change atomically, writes the audit log, and returns the new state.
- **Connected CRM.** Leads, accounts, contacts, opportunities, activities, cases and campaigns live in the same database as orders and invoices (`core/src/crm.rs`). The sales flow is one chain of linked records:

  ```text
  Lead ──Convert──▶ Account + Contact + Opportunity ──Create quote──▶ Quote ──Confirm──▶ Order (deal won) ──▶ Delivery ──▶ Invoice ──▶ Payment
  ```

  Activities attach to any of these records and roll up to the account, so the account timeline shows the whole relationship.
- **Operations layer.** Bank reconciliation, dunning, returns, contract billing, price lists, purchase requests, MRP, maintenance, project billing, budgets and the VAT return live in `core/src/ops.rs`. Each is a command (for example `ImportBank`, `BillContracts`, `RunMrp`, `CompleteMaintenance`) that posts its own balanced journal entries, so the ledger and reports always agree with the operational records:

  ```text
  Equipment ──interval──▶ Maintenance order ──Complete──▶ cost posted, next service date set
  Stock + orders + demand ──MRP──▶ draft purchase orders (by vendor) and work orders
  Purchase request ──Approve──▶ Purchase order ──Receive──▶ Inspection ──▶ Bill ──▶ Payment ──▶ Bank line matched
  Contract ──Bill due periods──▶ Invoice per period ──▶ automatic renewal or expiry
  ```
- **Ownership.** CRM records have an owner (defaults to the person who creates them). Lists and boards have a *Mine* filter, and the forecast groups by owner.
- **Versioned data.** Saved data carries a schema version. Files from a newer version are refused. Older data is not upgraded yet (nobody runs an older version); upgrades will go in `Database::from_value` once the format changes after JERP is in use.
- **Record-level storage.** On desktop and mobile the data lives in SQLite, one row per record (`core/src/store.rs`, `src-tauri/src/sqlite.rs`). After each command the engine works out which records changed and only those rows are written, in one transaction. The audit log is append-only on disk. The web edition keeps a JSON copy in browser storage.
- **Exact money.** Amounts are stored as plain numbers, but every money calculation goes through exact decimal arithmetic (`core/src/money.rs`, using `rust_decimal`). Rounding is to cents, half away from zero. Each line's net amount and tax are rounded, and totals are exact sums of the lines. Journal entries are checked for balance to the cent.
- **Business areas in their own modules.** `db.rs` holds the data, the command bus and permissions. The workflows live next to their domain: `finance.rs`, `sales.rs`, `supply.rs`, `people.rs`, `hiring.rs`, `crm.rs` and `ops.rs`.
- **Schema-driven screens.** Every record type describes its fields once (`core/src/schema.rs`). Lists, filters, forms, CSV export and search are generated from that description.

## Project structure

```text
JERP/
├── core/                  # jerp-core: business engine (pure Rust, unit-tested)
│   ├── src/
│   │   ├── model.rs       # all record types and enums
│   │   ├── db.rs          # Database, command bus, permissions, generic record access
│   │   ├── finance.rs     # journal entries, posting invoices and bills, payments, depreciation
│   │   ├── sales.rs       # confirm, deliver and invoice sales orders
│   │   ├── supply.rs      # purchase orders and work orders
│   │   ├── people.rs      # time off, expenses, payroll
│   │   ├── payroll.rs     # payroll by the rules of a country, bank files
│   │   ├── payroll_import.rs # payroll calculated by a provider
│   │   ├── money.rs       # exact decimal money arithmetic and rounding
│   │   ├── store.rs       # record-level saving (rows, change detection, loading)
│   │   ├── sync.rs        # sending only the changes to a screen
│   │   ├── crm.rs         # lead conversion, quotes from deals, scoring, forecast, timeline, data upgrades
│   │   ├── ops.rs         # bank, dunning, returns and refunds, contracts, price lists, requisitions, MRP, maintenance, budgets, VAT
│   │   ├── hiring.rs      # screening, offers, scorecards, e-mail templates, privacy, onboarding, recruiting reports
│   │   ├── records.rs     # per-record rules, numbering, locking per record type
│   │   ├── validation.rs  # central validation of every change (dates, links, posted documents, business rules)
│   │   ├── integrity/     # Data Integrity Center: 15 areas of consistency checks
│   │   ├── schema.rs      # field definitions that drive the UI
│   │   ├── reports.rs     # P&L, balance sheet, aging, KPIs, charts
│   │   ├── auth.rs        # password hashing, roles, permissions, what each role may see
│   │   ├── seed.rs        # chart of accounts and demo company
│   │   └── util.rs        # date helpers
│   └── tests/             # business scenarios, robustness, properties
├── ui/                    # jerp-ui: Leptos user interface
│   ├── src/
│   │   ├── app.rs         # shell, login, sidebar, top bar, search
│   │   ├── entity.rs      # generic list and side panel for every record type
│   │   ├── pages/         # dashboard, boards, CRM, reports, stock, payroll, careers, admin,
│   │   │                  # ops (bank, contracts, planning, maintenance, approvals), calendar, report builder,
│   │   │                  # hiring (recruiting reports), integrity (Data Integrity Center),
│   │   │                  # server (Server console)
│   │   ├── modals.rs      # dialogs, payments, printable documents
│   │   ├── api.rs         # Tauri / browser / company server bridge
│   │   └── admin_api.rs   # Server console requests (status, sessions, backups)
│   └── styles.css         # design system (light and dark, responsive, print)
├── src-tauri/             # Tauri 2 shell for desktop and mobile
│   ├── src/lib.rs         # sign-in, sessions, load / execute / export commands, safety copies, integrity check
│   ├── src/sqlite.rs      # the SQLite company database
│   ├── tauri.conf.json
│   └── icons/
├── server/                # jerp-server: company server (web app + HTTP API)
│   ├── src/main.rs        # settings, start-up, recovery after a database outage
│   ├── src/api.rs         # the web app's requests: reading, signing in, sending commands
│   ├── src/commands.rs    # running a command: edit-conflict check, saving, taking back
│   ├── src/session.rs     # who is signed in (cookies)
│   ├── src/throttle.rs    # limits on wrong passwords
│   ├── src/pg.rs          # the PostgreSQL company database, reconnection checks
│   ├── src/admin.rs       # Server console API: status, sessions, backups, events, integrity
│   ├── src/backup.rs      # backups in the backup folder: write, list, verify, restore
│   ├── src/idempotency.rs # request ids: a retried command runs once
│   ├── src/metrics.rs     # /metrics counters for Prometheus
│   └── tests/             # multi-user, browser, load and upgrade tests against a running server
├── docker/                # server.Dockerfile (company server), dev.Dockerfile (build toolbox), backup.sh
├── docker-compose.yml     # PostgreSQL, JERP server, HTTPS front door, nightly backups
├── .env.example           # settings for docker compose
├── assets/                # favicon and source app icon
├── scripts/
│   └── test.sh            # runs the essential tests in Docker (quick, server, browser, scale, full, soak)
├── docs/                  # user guide (GUIDE.md, guide/), server, testing and releasing guides, screenshots, icons
├── .github/workflows/     # check.yml (tests and docs → wiki), release.yml (Build / Release)
├── index.html             # Trunk entry point
├── Trunk.toml
└── Cargo.toml             # workspace
```
