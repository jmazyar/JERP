<div align="center">

<img src="docs/icons/logo-128.png" width="96" alt="JERP logo" />

# JERP

**All-in-one business software: the main features of SAP and Salesforce, plus HR, payroll and recruiting, in one app.**

Finance · Sales & CRM · Contracts · Customer service · Purchasing · Inventory · Planning · Manufacturing · Quality · Maintenance · HR · Payroll · Recruiting · Projects

Built with **Rust** and **Tauri 2**. Runs on **Windows, macOS, Linux, the web, Android and iOS**.

<img src="docs/screenshots/dashboard.svg" alt="JERP dashboard" width="100%" />

</div>

---

## 📑 Contents

1. [What is JERP?](#-what-is-jerp)
2. [Features](#-features)
3. [Screenshots](#-screenshots)
4. [Quick start](#-quick-start)
5. [Demo accounts](#-demo-accounts)
6. [User guide](#-user-guide)
7. [Build from source](#-build-from-source)
8. [Build & release with GitHub Actions](#-build--release-with-github-actions)
9. [Architecture](#-architecture)
10. [Project structure](#-project-structure)
11. [Your data, backups & security](#-your-data-backups--security)
12. [FAQ](#-faq)
13. [License](#-license)

---

## 💡 What is JERP?

JERP covers the everyday work of a small or mid-sized company in one fast, private app. It does the jobs you would otherwise buy several products for: an ERP suite such as SAP Business One for finance, supply chain and production, a CRM such as Salesforce for leads, deals, forecasts and customer service, an HR suite for people and payroll, and an applicant-tracking system such as Workable for hiring.

- **Simple.** One consistent screen layout everywhere: a list, a search box, filters, and a side panel to edit records.
- **Complete.** Besides the everyday modules it covers the work that usually needs extra products: bank reconciliation, budgets, VAT returns, dunning, price lists, returns and credit notes, subscriptions and service contracts, sales quotas, a knowledge base, purchase requests with approval, material planning (MRP), quality inspections, plant maintenance, performance reviews, a shared calendar, a report builder and comments on every record.
- **Connected.** Converting a lead creates the account, contact and opportunity. A quote made from an opportunity wins the deal when the customer confirms it. Delivering an order moves stock and books the cost of goods sold. Posting an invoice creates the journal entry. Hiring a candidate creates the employee record. You never type the same data twice.
- **Correct.** Real double-entry bookkeeping, moving-average stock costing, locked posted documents and an audit log of every change.
- **Private.** Offline-first. Your data stays on your device: in a local file in the desktop and mobile apps, or in browser storage in the web edition.
- **Ready to try.** Ships with a realistic demo company, *Aurora Lighting GmbH*, so you can explore every module in seconds.

---

## ✨ Features

| | Module | What you can do | Familiar from |
|---|---|---|---|
| <img src="docs/icons/finance.svg" width="32"/> | **Finance** | Chart of accounts, journal entries, customer invoices, vendor bills, payments (partial too), VAT, cost centers, fixed assets with monthly depreciation, **payment reminders in three levels (dunning)** | SAP FI/CO |
| <img src="docs/icons/bank.svg" width="32"/> | **Bank reconciliation** | Import a bank statement (CSV file or pasted lines), automatic matching to payments by amount and reference, manual match, book fees and interest to any account, undo | SAP bank accounting |
| <img src="docs/icons/reports.svg" width="32"/> | **Reports** | Live P&L, balance sheet, trial balance, receivables/payables aging, sales by customer, **VAT return**, **budget vs actual**, monthly charts, CSV export, print to PDF | SAP reporting |
| <img src="docs/icons/builder.svg" width="32"/> | **Report builder** | Group any list (deals, invoices, cases, employees …) by any field or month, count or sum any amount, bar chart, table and CSV export | Salesforce reports |
| <img src="docs/icons/finance.svg" width="32"/> | **Budgets** | Yearly budgets per account and cost center, actual vs budget with percentage used | SAP CO |
| <img src="docs/icons/crm.svg" width="32"/> | **CRM** | Leads with automatic scoring, duplicate check and one-click conversion; accounts with a 360° view; contacts; opportunity board with stages, probabilities and weighted amounts; sales forecast by month and owner; record ownership with a *Mine* filter | Salesforce Sales Cloud |
| <img src="docs/icons/activities.svg" width="32"/> | **Activities** | Calls, e-mails, meetings, to-dos and notes on any lead, contact, account, deal or case; an activity timeline on every record; *My activities* agenda (overdue, today, next 7 days) | Salesforce activities |
| <img src="docs/icons/campaigns.svg" width="32"/> | **Campaigns** | Marketing campaigns with budget and cost, linked leads and deals, won revenue and ROI, lead-source report | Salesforce campaigns |
| <img src="docs/icons/sales.svg" width="32"/> | **Sales orders** | Quotes (also created from an opportunity) → orders → delivery → invoice, credit terms, customer balances, **customer price lists** with special prices, volume breaks and discounts | SAP SD |
| <img src="docs/icons/returns.svg" width="32"/> | **Returns & credit notes** | Return orders (RMA) against an invoice, goods back into stock at cost, credit note that reduces the open invoice or refunds the customer | SAP SD returns |
| <img src="docs/icons/contracts.svg" width="32"/> | **Contracts & subscriptions** | Service, subscription, maintenance and support contracts; monthly, quarterly or yearly billing in advance; automatic renewal; MRR/ARR; contracts ending soon | Salesforce CPQ & Billing, SAP contract billing |
| <img src="docs/icons/crm.svg" width="32"/> | **Sales quotas** | Quarterly or yearly targets per salesperson and live attainment from won deals | Salesforce forecasting |
| <img src="docs/icons/service.svg" width="32"/> | **Customer service** | Support cases with priority, origin and status board, service-level due dates, overdue alerts, resolution notes, case history per account, **suggested knowledge articles** | Salesforce Service Cloud |
| <img src="docs/icons/knowledge.svg" width="32"/> | **Knowledge base** | Help articles with categories, keywords, product link and draft/published/archived status | Salesforce Knowledge |
| <img src="docs/icons/purchasing.svg" width="32"/> | **Purchasing** | **Purchase requests with approval**, vendors, purchase orders, goods receipt, three-way matching via GR/IR, vendor bills | SAP MM / Ariba |
| <img src="docs/icons/inventory.svg" width="32"/> | **Inventory** | Products and services, multiple warehouses, stock moves and transfers, reorder levels, preferred vendor and lead time, low-stock alerts, valuation | SAP MM/WM |
| <img src="docs/icons/planning.svg" width="32"/> | **Material planning (MRP)** | Compares stock, open orders and demand; suggests what to buy (grouped by vendor) and what to make; creates draft purchase orders and work orders in one click | SAP MRP |
| <img src="docs/icons/manufacturing.svg" width="32"/> | **Manufacturing** | Bills of materials, work orders that consume components and produce finished goods at cost | SAP PP |
| <img src="docs/icons/quality.svg" width="32"/> | **Quality** | Incoming, in-process and final inspections linked to purchase or work orders, sample size, defects and defect rate, pass/fail | SAP QM |
| <img src="docs/icons/maintenance.svg" width="32"/> | **Plant maintenance** | Equipment register with service intervals, preventive orders planned automatically, fault reports, maintenance cost posted to the books, history per machine | SAP PM |
| <img src="docs/icons/hr.svg" width="32"/> | **HR** | Employees, departments, org data, time-off requests and balances, expense claims with approval, **performance reviews** with goals and ratings | SAP HCM / SuccessFactors |
| <img src="docs/icons/payroll.svg" width="32"/> | **Payroll** | Monthly payroll run, income tax and social contributions, payslips (printable), salary payment and booking | SAP Payroll |
| <img src="docs/icons/recruiting.svg" width="32"/> | **Recruiting** | Jobs, drag-and-drop hiring pipeline with stage history, **public careers page** with screening (knockout) questions, cover letter and privacy consent, referrals, candidate ratings, one-click hire | Workable |
| <img src="docs/icons/scorecards.svg" width="32"/> | **Interview scorecards** | Interviews with per-criterion ratings from the job's scorecard and a recommendation (strong yes … strong no), summed up on the candidate | Workable scorecards |
| <img src="docs/icons/offers.svg" width="32"/> | **Offers** | Offer → approval → sent → accepted / declined, printable offer letter; hiring uses the accepted salary and start date | Workable offers |
| <img src="docs/icons/email.svg" width="32"/> | **Candidate e-mails** | E-mail templates with placeholders, open in your mail app, logged on the candidate; disqualify with reasons | Workable templates |
| <img src="docs/icons/privacy.svg" width="32"/> | **Candidate privacy & onboarding** | Consent date, anonymize a candidate, automatic clean-up after a retention period; onboarding checklist created as tasks on hire | Workable GDPR & onboarding |
| <img src="docs/icons/reports.svg" width="32"/> | **Recruiting reports** | Funnel with time in stage, sources and hire rate, time to hire, offer acceptance, jobs, disqualification reasons | Workable reports |
| <img src="docs/icons/projects.svg" width="32"/> | **Projects** | Projects with budgets, task board (kanban), timesheets, progress tracking, **billable hours invoiced at the project rate** (each hour only once) | SAP PS |
| <img src="docs/icons/calendar.svg" width="32"/> | **Calendar** | One month view of meetings, interviews, absences, task and case due dates, maintenance and contract ends, with filters and *Only mine* | Salesforce calendar |
| <img src="docs/icons/approvals.svg" width="32"/> | **Approvals** | One inbox for time off, expense claims, purchase requests and job offers, approve or reject in one click | SAP Fiori My Inbox |
| <img src="docs/icons/comments.svg" width="32"/> | **Comments** | A comment feed on every record so colleagues can discuss a deal, invoice or machine where it lives | Salesforce Chatter |
| <img src="docs/icons/admin.svg" width="32"/> | **Administration** | Users and 10 roles with permissions, company settings (currency, VAT, payment terms), backup/restore, audit log | SAP Basis |

**Everywhere:** global search (<kbd>Ctrl</kbd>/<kbd>⌘</kbd>+<kbd>K</kbd> or <kbd>/</kbd>), light and dark theme, sortable and filterable lists, CSV export, printable documents, a mobile-friendly layout, and keyboard-friendly forms (<kbd>Esc</kbd> closes panels).

<details>
<summary><b>Business rules built in (click to expand)</b></summary>

- Every posting is balanced (debits = credits). Commands either succeed fully or change nothing.
- Posted invoices, bills and journal entries are locked. Cancelling one posts a reversal.
- Delivering a sales order books COGS at moving-average cost. Receiving a purchase order books inventory against GR/IR.
- Payments update the open amount and the status (Posted → Partial → Paid).
- A converted lead is locked; a deal's amount follows its product lines; confirming a quote marks its opportunity *Closed won*.
- Lead and contact e-mail addresses must be unique. Case due dates follow the priority (Urgent 1 day, High 2, Medium 3, Low 5).
- Stock cannot go negative. Records that are still in use cannot be deleted.
- Leave balances are checked on approval. Payroll cannot run twice for the same month.
- Bank lines can be matched only once; booking or undoing a bank line posts or reverses its journal entry.
- Contract periods are billed once (billed-until date), project hours are invoiced once, and a journal entry can be reversed only once.
- Purchase requests need approval from a manager, buyer or accountant before they become purchase orders.
- A customer's price list fills prices automatically on new quotes, orders and invoices.
- Completing a maintenance order sets the machine's next service date from its interval.
- Applicants must agree to the privacy notice; failed knockout questions disqualify automatically. A job offer must be approved by a manager or HR before it is sent, and only drafts can be edited. Hired candidates cannot be anonymized.
- Each role sees only its modules. Every change is written to the audit log with user and time.
</details>

---

## 🖼 Screenshots

> These images are drawn to match the app's layout, colours and demo data. Replace them with real captures from your own build whenever you like (same file names in [`docs/screenshots/`](docs/screenshots)).

| Sign in | Dashboard (dark theme) |
|---|---|
| <img src="docs/screenshots/login.svg" alt="Sign-in screen"/> | <img src="docs/screenshots/dashboard-dark.svg" alt="Dashboard in dark theme"/> |
| **Opportunity board** | **Account 360° view** |
| <img src="docs/screenshots/opportunities.svg" alt="Opportunity board"/> | <img src="docs/screenshots/account.svg" alt="Account with contacts, deals, cases and activity timeline"/> |
| **Hiring pipeline** | **Invoice with side panel** |
| <img src="docs/screenshots/pipeline.svg" alt="Hiring pipeline"/> | <img src="docs/screenshots/invoice.svg" alt="Invoice detail"/> |
| **Bank reconciliation** | **Contracts & recurring revenue** |
| <img src="docs/screenshots/bank.svg" alt="Bank reconciliation with match suggestions"/> | <img src="docs/screenshots/contracts.svg" alt="Contracts with MRR and billing"/> |
| **Material planning (MRP)** | **Company calendar** |
| <img src="docs/screenshots/planning.svg" alt="Material planning with buy and make suggestions"/> | <img src="docs/screenshots/calendar.svg" alt="Month calendar with meetings, absences and due dates"/> |
| **Report builder** | **Financial reports** |
| <img src="docs/screenshots/report-builder.svg" alt="Report builder grouping invoices by month"/> | <img src="docs/screenshots/reports.svg" alt="Profit and loss report"/> |
| **Recruiting reports** | **Mobile** |
| <img src="docs/screenshots/recruiting-reports.svg" alt="Recruiting funnel, sources and jobs"/> | <img src="docs/screenshots/mobile.svg" alt="Mobile app"/> |

---

## 🚀 Quick start

### Option A: Download the app (recommended)

1. Open the repository's **Releases** page on GitHub.
2. Download the file for your device:

| | Platform | File |
|---|---|---|
| <img src="docs/icons/desktop.svg" width="24"/> | Windows 10/11 | `JERP_x.y.z_x64_en-US.msi` or `JERP_x.y.z_x64-setup.exe` |
| <img src="docs/icons/desktop.svg" width="24"/> | macOS | `JERP_x.y.z_aarch64.dmg` (Apple Silicon) or `JERP_x.y.z_x64.dmg` (Intel) |
| <img src="docs/icons/desktop.svg" width="24"/> | Linux | `.AppImage` (any distro), `.deb` (Debian/Ubuntu) or `.rpm` (Fedora/openSUSE) |
| <img src="docs/icons/mobile.svg" width="24"/> | Android | `JERP-android-universal.apk` |
| <img src="docs/icons/web.svg" width="24"/> | Web | open the GitHub Pages link of the repository, or host `JERP-web-x.y.z.zip` on any static web server |

3. Install and start JERP, then sign in with **admin / admin**.
4. Change the admin password under **Users & roles → Set password**.

> **macOS:** the builds are not notarized. The first time, right-click the app and choose **Open**.
> **Android:** allow "Install unknown apps" for your browser or file manager.

### Option B: Run from source

See [Build from source](#-build-from-source).

---

## 👥 Demo accounts

On first start JERP creates the demo company **Aurora Lighting GmbH** (Berlin) with a year of history: leads, accounts, contacts, opportunities, campaigns, support cases, activities, orders, invoices, stock, production, employees, payroll and candidates, plus contracts, price lists, returns, bank statements, budgets, purchase requests, equipment and maintenance, inspections, knowledge articles, quotas, reviews and comments.

| User | Password | Role | Sees |
|---|---|---|---|
| `admin` | `admin` | Administrator | everything |
| `hannah` | `demo` | Manager | everything except administration |
| `emma` | `demo` | Accountant | finance, assets, payroll, sales, purchasing |
| `lukas` | `demo` | Sales | CRM, sales, customer service, inventory, projects |
| `mia` | `demo` | Sales | same as lukas: log in as her to try the *Mine* filters |
| `lea` | `demo` | Warehouse | inventory, manufacturing, purchasing |
| `felix` | `demo` | HR | HR, payroll, recruiting |
| `amira` | `demo` | Recruiter | recruiting |
| `paul` | `demo` | Employee | dashboard, projects, own HR items |
| `nina` | `demo` | Support | customer service cases, CRM, activities |

To start with your own company, go to **Data & backup → Start fresh**. This removes all business records and keeps your users and company settings. You start with the standard chart of accounts and one main warehouse. **Reset demo company** brings the demo back.

---

## 📘 User guide

The step-by-step guide with pictures is in **[docs/GUIDE.md](docs/GUIDE.md)**:

| | Chapter |
|---|---|
| <img src="docs/icons/guide.svg" width="22"/> | [Getting around](docs/GUIDE.md#1-getting-around): sign in, navigation, search, lists, side panel |
| <img src="docs/icons/crm.svg" width="22"/> | [CRM: leads, accounts, opportunities, forecast](docs/GUIDE.md#2-crm-from-lead-to-won-deal) |
| <img src="docs/icons/sales.svg" width="22"/> | [Sell: quote to cash, price lists, returns, contracts](docs/GUIDE.md#3-sales-orders-from-quote-to-cash) |
| <img src="docs/icons/service.svg" width="22"/> | [Customer service cases & knowledge base](docs/GUIDE.md#4-customer-service) |
| <img src="docs/icons/purchasing.svg" width="22"/> | [Buy: purchase requests, purchase to pay](docs/GUIDE.md#5-purchasing-from-order-to-payment) |
| <img src="docs/icons/inventory.svg" width="22"/> | [Inventory](docs/GUIDE.md#6-inventory) and [Manufacturing, planning, quality & maintenance](docs/GUIDE.md#7-manufacturing) |
| <img src="docs/icons/finance.svg" width="22"/> | [Finance, bank, reminders, budgets & reports](docs/GUIDE.md#8-finance--accounting) |
| <img src="docs/icons/hr.svg" width="22"/> | [People, time off, expenses, reviews & payroll](docs/GUIDE.md#9-people--payroll) |
| <img src="docs/icons/recruiting.svg" width="22"/> | [Recruiting: careers page, scorecards, offers, e-mails, privacy, onboarding, reports](docs/GUIDE.md#10-recruiting) |
| <img src="docs/icons/projects.svg" width="22"/> | [Projects, timesheets & time billing](docs/GUIDE.md#11-projects) |
| <img src="docs/icons/admin.svg" width="22"/> | [Administration & backups](docs/GUIDE.md#12-administration) |
| <img src="docs/icons/calendar.svg" width="22"/> | [Calendar, approvals, report builder & comments](docs/GUIDE.md#13-calendar-approvals-report-builder--comments) |

---

## 🛠 Build from source

### Prerequisites

| Tool | Install | Needed for |
|---|---|---|
| [Rust](https://rustup.rs) (stable) | `rustup target add wasm32-unknown-unknown` | everything |
| [Trunk](https://trunkrs.dev) | `cargo install trunk --locked` | the user interface |
| [Tauri CLI 2](https://v2.tauri.app) | `cargo install tauri-cli --version "^2" --locked` | desktop and mobile apps |
| System libraries | see [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) | desktop (WebView2 on Windows, webkit2gtk-4.1 on Linux) |
| Android Studio, SDK, NDK, JDK 17 | see Tauri prerequisites | Android |
| Xcode | macOS only | iOS |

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

---

## 🤖 Build & release with GitHub Actions

Both workflows run **only when you start them by hand**. Nothing builds on push.

### <img src="docs/icons/build.svg" width="22"/> Build: test builds for any platform

1. On GitHub, open **Actions → Build → Run workflow**.
2. Tick the platforms you want: Desktop, Web, Android, iOS.
3. When the run finishes, download the installers from the run's **Artifacts** section.

From a terminal with the [GitHub CLI](https://cli.github.com): `gh workflow run build.yml -f android=true -f ios=false`

What it does: runs the core tests, then builds the web app, Windows (`.msi`, `.exe`), macOS (Apple Silicon and Intel `.dmg`), Linux (`.deb`, `.rpm`, `.AppImage`), a signed Android `.apk`, and an iOS `.ipa` if you ticked it.

### <img src="docs/icons/release.svg" width="22"/> Release: publish a version

1. Open **Actions → Release → Run workflow**.
2. Enter a version such as `1.1.0`. Windows installers need plain `X.Y.Z` numbers.
3. Choose the options: Android, iOS, deploy web, pre-release, draft.

The workflow then:

- writes the version into `Cargo.toml` and `tauri.conf.json` for this build,
- builds every platform,
- creates the git tag `v1.1.0` and a **GitHub Release** with all installers and `SHA256SUMS.txt`,
- deploys the web edition to **GitHub Pages** (optional).

From a terminal: `gh workflow run release.yml -f version=1.1.0`

### One-time repository setup

| What | Where | Why |
|---|---|---|
| **Actions permissions** | Settings → Actions → General → Workflow permissions → *Read and write* | lets the release job create tags and releases |
| **GitHub Pages** | Settings → Pages → Source: *GitHub Actions* | lets the release job publish the web edition |
| `ANDROID_KEYSTORE_BASE64` `ANDROID_KEYSTORE_PASSWORD` `ANDROID_KEY_ALIAS` `ANDROID_KEY_PASSWORD` | Settings → Secrets → Actions | signs the APK with your key. Without them a temporary test key is used: fine for testing, but users cannot update to a later APK signed with a different key |
| `APPLE_DEVELOPMENT_TEAM` (plus a signing certificate) | Settings → Secrets → Actions | needed only for iOS |

Create an Android key once with:

```bash
keytool -genkeypair -v -keystore release.jks -alias jerp -keyalg RSA -keysize 2048 -validity 10000
base64 -w0 release.jks   # paste the output into ANDROID_KEYSTORE_BASE64
```

---

## 🧱 Architecture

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
    T -- "Browser" --> W["Same core compiled to WASM<br/>browser localStorage"]
    TA --> C
    W --> C
```

- **One engine, every platform.** All business rules live in `core/`, a plain Rust library with no UI and no I/O. The desktop and mobile apps run it natively behind Tauri commands. The web edition compiles the same code to WebAssembly.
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
- **Versioned data.** Saved data carries a schema version. Older data is upgraded on load (`Database::from_value`), so backups and databases from earlier versions keep working.
- **Record-level storage.** On desktop and mobile the data lives in SQLite, one row per record (`core/src/store.rs`, `src-tauri/src/sqlite.rs`). After each command the engine works out which records changed and only those rows are written, in one transaction. The audit log is append-only on disk. The web edition keeps a JSON copy in browser storage. The first start of this version moves an existing `jerp-data.json` into the database and keeps the file as `jerp-data.json.migrated`.
- **Exact money.** Amounts are stored as plain numbers, but every money calculation goes through exact decimal arithmetic (`core/src/money.rs`, using `rust_decimal`). Rounding is to cents, half away from zero. Each line's net amount and tax are rounded, and totals are exact sums of the lines. Journal entries are checked for balance to the cent.
- **Business areas in their own modules.** `db.rs` holds the data, the command bus and permissions. The workflows live next to their domain: `finance.rs`, `sales.rs`, `supply.rs`, `people.rs`, `hiring.rs`, `crm.rs` and `ops.rs`.
- **Schema-driven screens.** Every record type describes its fields once (`core/src/schema.rs`). Lists, filters, forms, CSV export and search are generated from that description.

---

## 🗂 Project structure

```text
JERP/
├── core/                  # jerp-core: business engine (pure Rust, unit-tested)
│   └── src/
│       ├── model.rs       # all record types and enums
│       ├── db.rs          # Database, command bus, permissions, generic record access
│       ├── finance.rs     # journal entries, posting invoices and bills, payments, depreciation
│       ├── sales.rs       # confirm, deliver and invoice sales orders
│       ├── supply.rs      # purchase orders and work orders
│       ├── people.rs      # time off, expenses, payroll
│       ├── money.rs       # exact decimal money arithmetic and rounding
│       ├── store.rs       # record-level saving (rows, change detection, loading)
│       ├── crm.rs         # lead conversion, quotes from deals, scoring, forecast, timeline, data upgrades
│       ├── ops.rs         # bank, dunning, returns, contracts, price lists, requisitions, MRP, maintenance, budgets, VAT
│       ├── hiring.rs      # screening, offers, scorecards, e-mail templates, privacy, onboarding, recruiting reports
│       ├── records.rs     # validation, numbering, locking per record type
│       ├── schema.rs      # field definitions that drive the UI
│       ├── reports.rs     # P&L, balance sheet, aging, KPIs, charts
│       ├── auth.rs        # password hashing, roles, permissions, what each role may see
│       ├── seed.rs        # chart of accounts and demo company
│       └── util.rs        # date helpers
├── ui/                    # jerp-ui: Leptos user interface
│   ├── src/
│   │   ├── app.rs         # shell, login, sidebar, top bar, search
│   │   ├── entity.rs      # generic list and side panel for every record type
│   │   ├── pages/         # dashboard, boards, CRM, reports, stock, payroll, careers, admin,
│   │   │                  # ops (bank, contracts, planning, maintenance, approvals), calendar, report builder,
│   │   │                  # hiring (recruiting reports)
│   │   ├── modals.rs      # dialogs, payments, printable documents
│   │   └── api.rs         # Tauri / browser bridge
│   └── styles.css         # design system (light and dark, responsive, print)
├── src-tauri/             # Tauri 2 shell for desktop and mobile
│   ├── src/lib.rs         # sign-in, sessions, load / execute / export commands
│   ├── src/sqlite.rs      # the SQLite company database
│   ├── tauri.conf.json
│   └── icons/
├── assets/                # favicon and source app icon
├── docs/                  # user guide, screenshots, icons
├── .github/workflows/     # build.yml and release.yml (manual triggers)
├── index.html             # Trunk entry point
├── Trunk.toml
└── Cargo.toml             # workspace
```

---

## 🔒 Your data, backups & security

| Edition | Where data is stored |
|---|---|
| Windows | `%APPDATA%\com.jerp.erp\jerp.sqlite` |
| macOS | `~/Library/Application Support/com.jerp.erp/jerp.sqlite` |
| Linux | `~/.local/share/com.jerp.erp/jerp.sqlite` |
| Android / iOS | the app's private storage |
| Web | the browser's local storage for the site (cleared if you clear site data) |

**Data & backup** shows the exact location and has **Export backup** (a JSON file) and **Import backup**. Back up regularly, especially in the web edition.

- Saves are transactions: each change is written completely or not at all, even after a crash or power cut. If the database cannot be opened or read, JERP refuses to start rather than risk overwriting it, and tells you what to do.
- **Export backup** always contains everything, including the password hashes, so it can be restored. On desktop it is produced by the backend and only administrators can export.
- Passwords are stored as salted, iterated SHA-256 hashes.
- Permissions are enforced inside the engine, not only hidden in the UI.
- **Desktop and mobile:** the backend checks the password, keeps the session and sends the screen only what the role may see. Password hashes never reach the interface; payroll, recruiting, accounting and the audit log are left out for roles without access. You sign in again each time the app starts.

> ⚠️ JERP is a single-user, local application. There is no server, so several people cannot work on the same data at the same time. Roles separate what people see on a shared device, but anyone with access to the computer's user account can open the company database itself; in the **web edition** all data sits in the browser. For confidential payroll data on shared machines, use separate operating-system accounts. Check the tax and payroll rules against your local law before using the numbers for real filings.

---

## ❓ FAQ

**Can I change the currency, VAT rate or payment terms?**
Yes. Go to **Company settings**. Amounts are formatted with your currency everywhere.

**How do I print or save an invoice as PDF?**
Open the invoice and click **Print / PDF**, then choose *Save as PDF* in the print dialog. Payslips work the same way.

**How do I move my data to another computer?**
Use **Data & backup → Export backup** on the old device and **Import backup** on the new one. It works across desktop, web and mobile.

**Can candidates apply online?**
Yes. Jobs with status *Published* appear on the **Careers page**. Applicants answer the job's screening questions, add a cover letter and agree to the privacy notice. Applications arrive in the hiring pipeline as new candidates; those who fail a knockout question go straight to *Rejected* with the reason *Not qualified*. In the web edition you can host the careers page publicly.

**Does it do what Workable does?**
The everyday applicant-tracking work, yes: job posts with screening questions, careers page, pipeline with stage history, interview scorecards, offers with approval and a printable letter, e-mail templates, disqualification reasons, referrals, candidate privacy (consent, anonymize, retention clean-up), onboarding tasks and recruiting reports. Not included: posting to external job boards, sending e-mail from the app, interview self-scheduling, video interviews and AI sourcing.

**How do I turn a lead into a customer?**
Open the lead and click **Convert**. JERP creates (or reuses) the account, adds the person as a contact and opens an opportunity with the lead's estimated value. The lead's activities move along with it.

**Why does the forecast not match the pipeline total?**
The forecast only covers the months you choose (3, 6 or 12), placing each deal in its close month. Open deals whose close date has passed count in the current month. Lost deals and deals won before this month are left out. The bars show full amounts by category (Closed, Commit, Best case, Pipeline). The dots show the probability-weighted amount of the open deals.

**How do I reconcile the bank account?**
Open **Finance → Bank reconciliation**, click **Import statement** and choose your bank's CSV export (or paste the lines). JERP matches lines to payments with the same amount and reference automatically. Open any remaining line to match it by hand or book it to an account such as *Bank charges*.

**How do subscriptions get invoiced?**
Create a contract with an amount per billing period and set it to *Active*. **Bill due periods** on the Contracts page creates one invoice for every period that has started and not been billed yet. Contracts with *Auto renew* extend themselves by one term when they end; the others expire.

**What does material planning do?**
**Manufacturing → Material planning** adds up confirmed sales orders and components for planned work orders, compares them with stock and open orders, and suggests quantities to buy or make. **Create suggested orders** turns the suggestions into draft purchase orders (one per vendor) and planned work orders that you can check before sending.

**What is not included?**
Multi-currency, batch and serial numbers, automatic workflow rules, sending e-mail and posting jobs to external job boards. Payment reminders, candidate e-mails and offer letters are logged and printed (or opened in your mail app); send them from your own mail program.

**I forgot the admin password.**
Another administrator can set a new one under **Users & roles**. If there is none, restore a backup.

---

## 📄 License

[MIT](LICENSE) © 2026 JERP contributors.
