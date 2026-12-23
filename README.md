<div align="center">

<a id="jerp"></a>

# <img src="docs/icons/logo-128.png" width="36" height="36" align="absmiddle" alt="" /> JERP

**All-in-one business software: ERP, CRM and HR (with payroll and recruiting) in one app.**

Finance · Sales & CRM · Contracts · Customer service · Purchasing · Inventory · Planning · Manufacturing · Quality · Maintenance · HR · Payroll · Recruiting · Projects

Built with **Rust** and **Tauri 2** by **Javad Mazyar**. Runs on **Windows, macOS, Linux, the web, Android and iOS**.

[![Latest release](https://img.shields.io/github/v/release/jmazyar/JERP?label=latest%20release&logo=github&sort=semver)](https://github.com/jmazyar/JERP/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/jmazyar/JERP/total?logo=github)](https://github.com/jmazyar/JERP/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

<p>
<a href="#jerp"><img src="docs/buttons/tab-overview-active.svg" height="36" alt="Overview (this page)"/></a>&nbsp;
<a href="docs/GUIDE.md"><img src="docs/buttons/tab-user-guide.svg" height="36" alt="User guide"/></a>&nbsp;
<a href="docs/SERVER.md"><img src="docs/buttons/tab-server-guide.svg" height="36" alt="Server guide"/></a>
</p>

<a href="https://github.com/jmazyar/JERP/releases/latest"><img src="docs/buttons/download-latest.svg" height="44" alt="Download the latest version"/></a>&nbsp;
<a href="https://jmazyar.github.io/JERP/"><img src="docs/buttons/try-in-browser.svg" height="44" alt="Try it in your browser"/></a>

The web version opens with a demo company: sign in as **admin** / **admin**. Your data stays in your browser.

<img src="docs/screenshots/dashboard.png" alt="JERP dashboard" width="100%" />

</div>

---

## 📑 Contents

1. [What is JERP?](#-what-is-jerp)
2. [Features](#-features)
3. [Screenshots](#-screenshots)
4. [Quick start](#-quick-start)
5. [Demo accounts](#-demo-accounts)
6. [User guide](#-user-guide)
   - [Company server administrator guide](docs/SERVER.md)
7. [Build from source](#-build-from-source)
8. [Build & release with GitHub Actions](#-build--release-with-github-actions)
9. [Architecture](#-architecture)
10. [Project structure](#-project-structure)
11. [Your data, backups & security](#-your-data-backups--security)
12. [FAQ](#-faq)
13. [License](#-license)

---

## 💡 What is JERP?

JERP covers the everyday work of a small or mid-sized company in one fast, private app. It does the jobs you would otherwise buy several products for: an ERP for finance, supply chain and production, a CRM for leads, deals, forecasts and customer service, and an HR suite for people, payroll and hiring.

- **Simple.** One consistent screen layout everywhere: a list, a search box, filters, and a side panel to edit records.
- **Complete.** Besides the everyday modules it covers the work that usually needs extra products: bank reconciliation, budgets, a 13-week cash forecast, invoices and bills in other currencies, VAT returns, dunning, price lists, returns and credit notes, subscriptions and service contracts, sales quotas, a knowledge base, a customer portal, purchase requests with approval, requests for quotation with vendor scorecards, material planning (MRP), quality inspections, plant maintenance, performance reviews, a shared calendar, a report builder, fields of your own and comments on every record.
- **Connected.** Converting a lead creates the account, contact and opportunity. A quote made from an opportunity wins the deal when the customer confirms it. Delivering an order moves stock and books the cost of goods sold. Posting an invoice creates the journal entry. Hiring a candidate creates the employee record. You never type the same data twice.
- **Correct.** Real double-entry bookkeeping, moving-average stock costing, locked posted documents and an audit log of every change.
- **Private.** Offline-first. Your data stays on your device: in a local file in the desktop and mobile apps, or in browser storage in the web edition.
- **Ready to try.** Ships with a realistic demo company, *Aurora Lighting GmbH*, so you can explore every module in seconds.

---

## ✨ Features

| | Module | What you can do | Area |
|---|---|---|---|
| <img src="docs/icons/finance.svg" width="32"/> | **Finance** | Chart of accounts, journal entries, customer invoices, vendor bills, payments (partial too), VAT, cost centers, fixed assets with monthly depreciation, **payment reminders in three levels (dunning)**, **invoices and bills in other currencies** with exchange rates, realized and unrealized exchange gains and losses | ERP |
| <img src="docs/icons/bank.svg" width="32"/> | **Bank reconciliation** | Import a bank statement (CSV file or pasted lines), automatic matching to payments by amount and reference, manual match, book fees and interest to any account, undo | ERP |
| <img src="docs/icons/reports.svg" width="32"/> | **Reports** | Live P&L, balance sheet, trial balance, receivables/payables aging, sales by customer, **VAT return**, **budget vs actual**, **period closing**, monthly charts, CSV export, print to PDF | ERP |
| <img src="docs/icons/builder.svg" width="32"/> | **Report builder** | Group any list (deals, invoices, cases, employees …) by any field or month, count or sum any amount, bar chart, table and CSV export | ERP · CRM · HR |
| <img src="docs/icons/finance.svg" width="32"/> | **Budgets** | Yearly budgets per account and cost center, actual vs budget with percentage used | ERP |
| <img src="docs/icons/finance.svg" width="32"/> | **Cash forecast** | 13 weeks of cash: open invoices and bills, contracts, salaries, VAT, recurring and planned items; expected, optimistic and pessimistic; weeks below the minimum flagged | ERP |
| <img src="docs/icons/crm.svg" width="32"/> | **CRM** | Leads with automatic scoring, duplicate check and one-click conversion; accounts with a 360° view; contacts; opportunity board with stages, probabilities and weighted amounts; sales forecast by month and owner; record ownership with a *Mine* filter | CRM |
| <img src="docs/icons/activities.svg" width="32"/> | **Activities** | Calls, e-mails, meetings, to-dos and notes on any lead, contact, account, deal or case; an activity timeline on every record; *My activities* agenda (overdue, today, next 7 days) | CRM |
| <img src="docs/icons/campaigns.svg" width="32"/> | **Campaigns** | Marketing campaigns with budget and cost, linked leads and deals, won revenue and ROI, lead-source report | CRM |
| <img src="docs/icons/sales.svg" width="32"/> | **Sales orders** | Quotes (also created from an opportunity) → orders → delivery → invoice, credit terms, customer balances, **customer price lists** with special prices, volume breaks and discounts | ERP |
| <img src="docs/icons/web.svg" width="32"/> | **Customer portal** | On the company server, customers' contacts sign in to see their quotations, orders, deliveries, invoices and balance, accept or decline quotations with a typed signature, ask for returns and open requests | CRM · ERP |
| <img src="docs/icons/returns.svg" width="32"/> | **Returns & credit notes** | Return orders (RMA) against an invoice, never more than was sold, goods back into stock at cost, credit note that settles the open invoice amount first and keeps the rest as customer credit, refund by a manager | ERP |
| <img src="docs/icons/contracts.svg" width="32"/> | **Contracts & subscriptions** | Service, subscription, maintenance and support contracts; monthly, quarterly or yearly billing in advance; automatic renewal; MRR/ARR; contracts ending soon | CRM · ERP |
| <img src="docs/icons/crm.svg" width="32"/> | **Sales quotas** | Quarterly or yearly targets per salesperson and live attainment from won deals | CRM |
| <img src="docs/icons/service.svg" width="32"/> | **Customer service** | Support cases with priority, origin and status board, service-level due dates, overdue alerts, resolution notes, case history per account, **suggested knowledge articles** | CRM |
| <img src="docs/icons/knowledge.svg" width="32"/> | **Knowledge base** | Help articles with categories, keywords, product link and draft/published/archived status | CRM |
| <img src="docs/icons/purchasing.svg" width="32"/> | **Purchasing** | **Purchase requests with approval**, **requests for quotation** to several vendors with a comparison of landed costs and award per line, **vendor scorecards** (on time, quantity, quality, price, response), purchase orders, goods receipt, three-way matching via GR/IR, vendor bills, a **supplier portal** on the company server where vendors answer orders and requests for quotation | ERP |
| <img src="docs/icons/inventory.svg" width="32"/> | **Inventory** | Products and services, multiple warehouses, stock moves and transfers, reorder levels, preferred vendor and lead time, low-stock alerts, valuation | ERP |
| <img src="docs/icons/planning.svg" width="32"/> | **Material planning (MRP)** | Compares stock, open orders and demand; suggests what to buy (grouped by vendor) and what to make; creates draft purchase orders and work orders in one click | ERP |
| <img src="docs/icons/manufacturing.svg" width="32"/> | **Manufacturing** | Bills of materials, work orders that consume components and produce finished goods at cost, **routings with work centers and capacity**, operation by operation | ERP |
| <img src="docs/icons/quality.svg" width="32"/> | **Quality** | Incoming, in-process and final inspections linked to purchase or work orders, sample size, defects and defect rate, pass/fail | ERP |
| <img src="docs/icons/maintenance.svg" width="32"/> | **Plant maintenance** | Equipment register with service intervals, preventive orders planned automatically, fault reports, maintenance cost posted to the books, history per machine | ERP |
| <img src="docs/icons/hr.svg" width="32"/> | **HR** | Employees, departments, org data, time-off requests and balances, expense claims with approval, **performance reviews** with goals and ratings | HR |
| <img src="docs/icons/payroll.svg" width="32"/> | **Payroll** | Monthly payroll **by the rules of a country** (templates for the UK, the US and China, or your own tax brackets and contributions), with flat rates, or through a payroll provider; bonuses and deductions, year-to-date limits, payslips, bank payment file, undo and booking | HR |
| <img src="docs/icons/recruiting.svg" width="32"/> | **Recruiting** | Jobs, drag-and-drop hiring pipeline with stage history, **public careers page** with screening (knockout) questions, cover letter and privacy consent, referrals, candidate ratings, one-click hire | HR |
| <img src="docs/icons/scorecards.svg" width="32"/> | **Interview scorecards** | Interviews with per-criterion ratings from the job's scorecard and a recommendation (strong yes … strong no), summed up on the candidate | HR |
| <img src="docs/icons/offers.svg" width="32"/> | **Offers** | Offer → approval → sent → accepted / declined, printable offer letter; hiring uses the accepted salary and start date | HR |
| <img src="docs/icons/email.svg" width="32"/> | **Candidate e-mails** | E-mail templates with placeholders, open in your mail app, logged on the candidate; disqualify with reasons | HR |
| <img src="docs/icons/privacy.svg" width="32"/> | **Candidate privacy & onboarding** | Consent date, anonymize a candidate, automatic clean-up after a retention period; onboarding checklist created as tasks on hire | HR |
| <img src="docs/icons/reports.svg" width="32"/> | **Recruiting reports** | Funnel with time in stage, sources and hire rate, time to hire, offer acceptance, jobs, disqualification reasons | HR |
| <img src="docs/icons/projects.svg" width="32"/> | **Projects** | Projects with budgets, task board (kanban), timesheets, progress tracking, **billable hours invoiced at the project rate** (each hour only once) | ERP |
| <img src="docs/icons/calendar.svg" width="32"/> | **Calendar** | One month view of meetings, interviews, absences, task and case due dates, maintenance and contract ends, with filters and *Only mine* | All |
| <img src="docs/icons/activities.svg" width="32"/> | **My day** | Each person's work list for today (approvals, agenda, quotations running out, late orders, overdue customers, certificates …), and for management and finance the **exceptions** of the whole company | All |
| <img src="docs/icons/approvals.svg" width="32"/> | **Approvals** | One inbox for time off, expense claims, purchase requests and job offers, approve or reject in one click | All |
| <img src="docs/icons/comments.svg" width="32"/> | **Comments** | A comment feed on every record so colleagues can discuss a deal, invoice or machine where it lives | All |
| <img src="docs/icons/admin.svg" width="32"/> | **Administration** | Users and 10 roles with permissions, company settings (currency, VAT, payment terms), your **logo, brand color and document layout**, **fields of your own** on records (text, numbers, dates, choices, links; visible to chosen roles only), backup/restore with automatic safety copies, audit log, **workflow rules** of your own (when, if, then; no code), **Data integrity** check of 15 areas, **Server console** for the company server (health, sessions, backups) | All |

**Everywhere:** global search (<kbd>Ctrl</kbd>/<kbd>⌘</kbd>+<kbd>K</kbd> or <kbd>/</kbd>), light and dark theme, sortable and filterable lists, CSV export, printable documents, a mobile-friendly layout, and keyboard-friendly forms (<kbd>Esc</kbd> closes panels).

<details>
<summary><b>Business rules built in (click to expand)</b></summary>

- Every posting is balanced (debits = credits). Commands either succeed fully or change nothing.
- Posted invoices, bills and journal entries are locked. Cancelling one posts a reversal.
- Delivering a sales order books COGS at moving-average cost. Receiving a purchase order books inventory against GR/IR.
- Payments update the open amount and the status (Posted → Partial → Paid).
- A converted lead is locked; a deal's amount follows its product lines; confirming a quote marks its opportunity *Closed won*, for the value of the order.
- An order over a customer's credit limit is confirmed with a warning, only by finance and managers, or not at all, as the company chooses.
- Lead and contact e-mail addresses must be unique. Case due dates follow the priority (Urgent 1 day, High 2, Medium 3, Low 5).
- Stock cannot go negative. Records that are still in use cannot be deleted.
- Leave balances are checked on approval. Payroll cannot run twice for the same month.
- Bank lines can be matched only once; booking or undoing a bank line posts or reverses its journal entry.
- Contract periods are billed once (billed-until date), project hours are invoiced once, and a journal entry can be reversed only once.
- Purchase requests need approval from a manager, buyer or accountant before they become purchase orders.
- A customer's price list fills prices automatically on new quotes, orders and invoices.
- Completing a maintenance order sets the machine's next service date from its interval.
- Applicants must agree to the privacy notice; failed knockout questions disqualify automatically. A job offer must be approved by a manager or HR who did not write it, and accepted by the candidate, before the candidate can be hired; changing it needs a new approval. Administrators can relax these rules in the company settings. Hired candidates cannot be anonymized.
- Each role sees only its modules. Every change is written to the audit log with user and time.
</details>

---

## 🖼 Screenshots

> Taken from the app with the demo company. To take them again after a change: `scripts/test.sh screenshots` (see [Testing](docs/TESTING.md)).

| Sign in | Dashboard (dark theme) |
|---|---|
| <img src="docs/screenshots/login.png" alt="Sign-in screen"/> | <img src="docs/screenshots/dashboard-dark.png" alt="Dashboard in dark theme"/> |
| **Opportunity board** | **Account 360° view** |
| <img src="docs/screenshots/opportunities.png" alt="Opportunity board"/> | <img src="docs/screenshots/account.png" alt="Account with contacts, deals, cases and activity timeline"/> |
| **Hiring pipeline** | **Invoice with side panel** |
| <img src="docs/screenshots/pipeline.png" alt="Hiring pipeline"/> | <img src="docs/screenshots/invoice.png" alt="Invoice detail"/> |
| **Bank reconciliation** | **Contracts & recurring revenue** |
| <img src="docs/screenshots/bank.png" alt="Bank reconciliation with match suggestions"/> | <img src="docs/screenshots/contracts.png" alt="Contracts with MRR and billing"/> |
| **Material planning (MRP)** | **Company calendar** |
| <img src="docs/screenshots/planning.png" alt="Material planning with buy and make suggestions"/> | <img src="docs/screenshots/calendar.png" alt="Month calendar with meetings, absences and due dates"/> |
| **Report builder** | **Financial reports** |
| <img src="docs/screenshots/report-builder.png" alt="Report builder grouping invoices by month"/> | <img src="docs/screenshots/reports.png" alt="Profit and loss report"/> |
| **Recruiting reports** | **Mobile** |
| <img src="docs/screenshots/recruiting-reports.png" alt="Recruiting funnel, sources and jobs"/> | <img src="docs/screenshots/mobile.png" alt="Mobile app"/> |
| **Customer return and credit note** | **Data integrity** |
| <img src="docs/screenshots/returns.png" alt="A credited customer return"/> | <img src="docs/screenshots/integrity.png" alt="Data integrity with one card per area"/> |
| **Server console** | **Data & backup** |
| <img src="docs/screenshots/server-console.png" alt="Server console with health, activity, users and backups"/> | <img src="docs/screenshots/data.png" alt="Data and backup page"/> |
| **Approvals** | **Approval rules** |
| <img src="docs/screenshots/approvals.png" alt="Requests waiting for approval"/> | <img src="docs/screenshots/approval-rules.png" alt="Approval rules in the company settings"/> |
| **Stock levels** | **Careers page** |
| <img src="docs/screenshots/stock.png" alt="Stock levels per warehouse"/> | <img src="docs/screenshots/careers.png" alt="Careers page with open jobs"/> |

---

## 🚀 Quick start

### Do I need a server?

No. JERP has the same business features with or without one. You need the company server only when several people work on the same data.

| How you use JERP | Where the data is | Good for |
|---|---|---|
| **Desktop app** (Windows, macOS, Linux) | a database file on that computer | one person; works offline |
| **Android app** | the phone's private storage | one person; works offline |
| **[Web version](https://jmazyar.github.io/JERP/)** | that browser only; clearing the site data deletes it | trying JERP out |
| **[Company server](#option-b-company-server-for-your-team-docker)**, opened in a browser, the desktop app or the Android app | one shared PostgreSQL database | a team |

Without a server:

- **Devices don't sync.** Each one has its own data. **Export backup** and **Import backup** move it to another device; importing replaces the data there.
- **Backups are up to you.** Export one regularly. The company server makes them every night.
- **Working alone?** Under **Company settings → Approval rules**, switch off the second person for salaries and refunds, and allow people to approve their own requests.

You can start without a server and move later: export a backup from the app and import it on the server.

### Option A: Download the app (recommended)

1. Open the repository's **Releases** page on GitHub.
2. Download the file for your device:

| | Platform | File |
|---|---|---|
| <img src="docs/icons/desktop.svg" width="24"/> | Windows 10/11 | `JERP_x.y.z_x64_en-US.msi` or `JERP_x.y.z_x64-setup.exe` |
| <img src="docs/icons/desktop.svg" width="24"/> | macOS | `JERP_x.y.z_universal.dmg` (Apple silicon and Intel) |
| <img src="docs/icons/desktop.svg" width="24"/> | Linux | `.AppImage` (any distro), `.deb` (Debian/Ubuntu) or `.rpm` (Fedora/openSUSE) |
| <img src="docs/icons/mobile.svg" width="24"/> | Android | `JERP-android-universal.apk` |
| <img src="docs/icons/web.svg" width="24"/> | Web | open **https://jmazyar.github.io/JERP/**, or host `JERP-web-x.y.z.zip` on any static web server |

3. Install and start JERP, then sign in with **admin / admin**.
4. Change the admin password under **Users & roles → Set password**.

> **macOS:** the builds are not notarized. The first time, right-click the app and choose **Open**.
> **Android:** allow "Install unknown apps" for your browser or file manager.

### Option B: Company server for your team (Docker)

One shared company database for everyone: people sign in from any browser and see each other's changes.

> 📗 **Administrators:** the full guide to installing, HTTPS, updating, backups, monitoring and troubleshooting is in **[docs/SERVER.md](docs/SERVER.md)**.

```sh
cp .env.example .env                          # set your passwords and your domain in .env
docker compose --profile https up -d --build  # PostgreSQL, the JERP server, HTTPS and nightly backups
```

Point your domain's DNS at the server, open **https://&lt;your domain&gt;** and sign in as **admin** with the `JERP_ADMIN_PASSWORD` from `.env`. HTTPS certificates are obtained and renewed automatically.

Without the `https` profile, JERP is only reachable on the server computer itself (**http://localhost:8080**). To try it out with demo data, set `JERP_MODE=development` and `JERP_START=demo`. Never use development mode for real data.

**Without building:** each release also publishes a ready-made image. Set `JERP_IMAGE=ghcr.io/jmazyar/jerp-server:latest` in `.env`, then run `docker compose pull app && docker compose --profile https up -d`.

**From the desktop or Android app:** an administrator of the app's own data (on a new installation *admin* / *admin*) opens **Data & backup → Company server**, enters the server's address and clicks **Connect**; other roles cannot. The app then opens the server every time it starts, and everyone signs in there with their own account. **Use this device's data instead** (on the sign-in screen) or **This device's data** (at the bottom of the sidebar) switches back and forgets the address. The device's own data is kept. See [Connect the app to the company server](docs/guide/administration.md#connect-the-app-to-the-company-server).

| Setting in `.env` | Meaning |
|---|---|
| `POSTGRES_PASSWORD` | Password of the database (only used between the containers) |
| `JERP_ADMIN_PASSWORD` | Password of `admin` on the first start. Required, at least 10 characters |
| `JERP_DOMAIN` | Your domain for HTTPS, e.g. `jerp.example.com` |
| `JERP_MODE` | `production` (default) or `development` (allows demo data, `admin/admin` and plain HTTP) |
| `JERP_START` | `empty` (only the administrator) or `demo` (development mode only) on the first start |
| `JERP_SESSION_MINUTES` | Sign out after this many minutes without activity (default 30) |
| `JERP_BACKUP_AT`, `JERP_BACKUP_DAYS`, `JERP_TIMEZONE` | Time of the nightly database backup, how many days to keep, time zone |
| `JERP_BACKUP_EXPORT_AT`, `JERP_BACKUP_EXPORT_KEEP` | Time of the server's daily JERP backup (`.json.gz`; empty: none) and how many to keep (default `02:30`, 14) |
| `JERP_BIND`, `JERP_PORT`, `JERP_SECURE_COOKIE` | Without HTTPS on a trusted network only: `JERP_BIND=0.0.0.0` and `JERP_SECURE_COOKIE=0` |
| `JERP_IMAGE` | A released image to use instead of building, e.g. `ghcr.io/jmazyar/jerp-server:1.2.0` |
| `JERP_LOG` | `json` for JSON log lines |
| `JERP_METRICS_TOKEN` | If set, `/metrics` asks for `Authorization: Bearer <token>` |

**Production safeguards.** In production mode the server refuses to start without an administrator password, with demo data, or while the user `admin` still has the password `admin`. Sign-in cookies are sent over HTTPS only.

**Backups.** The `backup` service writes a full copy of the database to `./backups` every night and at each start, checks that it can be read, and keeps 14 days. The JERP server also writes a daily JERP backup (the same format as **Export backup**) into that folder. Administrators can create, verify, download and restore JERP backups in **Administration → Server console**; a restore first saves a safety backup of the current data. Copy that folder somewhere else as well (another disk, encrypted cloud storage); a backup on the same machine does not protect against losing the machine. To restore a backup:

```sh
docker compose stop app
docker compose exec -T db dropdb -U jerp jerp
docker compose exec -T db createdb -U jerp jerp
docker compose exec -T db pg_restore -U jerp -d jerp < backups/jerp-2026-12-14_0230.dump
docker compose start app
```

Test a restore now and then, for example into a scratch database (`createdb -U jerp restore_test`, then `pg_restore -d restore_test`). **Export backup** in the app still works as well (a JSON file for any JERP edition). For point-in-time recovery, run PostgreSQL with WAL archiving (for example pgBackRest) or use a managed PostgreSQL service.

**Monitoring.** `GET /health/live` (the process runs), `GET /health/ready` (the database answers and data is served), `GET /version` (program and data format version) and `GET /metrics` for Prometheus or any compatible tool: whether data is served and the database answers, signed-in sessions, records, commands by result (saved, conflict, refused, failed), command duration, repeated requests, sign-ins and failed sign-ins, pauses, findings of the data integrity check (every 30 minutes) and the age of the newest backup. It holds counts only; set `JERP_METRICS_TOKEN` to keep it private. `docker compose logs app` shows one line per command with its name, user id, result and duration. Amounts, names and passwords are never logged.

- **Stop:** `docker compose down` keeps the data. **Update:** `docker compose --profile https up -d --build` after pulling the new version.
- **Remove everything,** including the data: `docker compose down -v --rmi all`.
- Run only **one JERP server per database**. A second one refuses to start.

### Option C: Run from source

See [Build from source](#-build-from-source).

---

## 👥 Demo accounts

On first start JERP creates the demo company **Aurora Lighting GmbH** (Berlin) with a year of history: leads, accounts, contacts, opportunities, campaigns, support cases, activities, orders, invoices, stock, production, employees, payroll and candidates, plus contracts, price lists, returns, bank statements, budgets, purchase requests, equipment and maintenance, inspections, knowledge articles, quotas, reviews and comments.

| User | Password | Role | Sees |
|---|---|---|---|
| `admin` | `admin` | Administrator | everything |
| `hannah` | `demo` | Manager | everything except administration |
| `emma` | `demo` | Accountant | finance, assets, payroll, sales, purchasing, projects, own time off and expenses |
| `lukas` | `demo` | Sales | CRM, sales, customer service, inventory, projects |
| `mia` | `demo` | Sales | same as lukas: log in as her to try the *Mine* filters |
| `lea` | `demo` | Warehouse | inventory, manufacturing, purchasing |
| `felix` | `demo` | HR | HR, payroll, recruiting |
| `amira` | `demo` | Recruiter | recruiting |
| `paul` | `demo` | Employee | dashboard, projects, own HR items |
| `nina` | `demo` | Support | customer service cases, CRM, activities |

To start with your own company, go to **Data & backup → Start fresh**. This removes all business records, the demo users and the demo company's settings; only your own account is kept. JERP then asks for your company's details and a new password. You start with the standard chart of accounts and one main warehouse. **Reset demo company** brings the demo back.

---

## 📘 User guide

The step-by-step guide with pictures is in **[docs/GUIDE.md](docs/GUIDE.md)**, one page per topic. It is also on the **[wiki](https://github.com/jmazyar/JERP/wiki)**, with a sidebar to move between the pages:

| | Chapter |
|---|---|
| <img src="docs/icons/guide.svg" width="22"/> | [Getting around](docs/guide/getting-started.md#getting-around): sign in, navigation, search, lists, side panel |
| <img src="docs/icons/crm.svg" width="22"/> | [CRM: leads, accounts, opportunities, forecast](docs/guide/sales-and-crm.md#crm-from-lead-to-won-deal) |
| <img src="docs/icons/sales.svg" width="22"/> | [Sell: quote to cash, price lists, returns, contracts](docs/guide/sales-and-crm.md#sales-orders-from-quote-to-cash) |
| <img src="docs/icons/service.svg" width="22"/> | [Customer service cases & knowledge base](docs/guide/sales-and-crm.md#customer-service) |
| <img src="docs/icons/purchasing.svg" width="22"/> | [Buy: purchase requests, purchase to pay](docs/guide/purchasing-inventory-manufacturing.md#purchasing-from-order-to-payment) |
| <img src="docs/icons/inventory.svg" width="22"/> | [Inventory](docs/guide/purchasing-inventory-manufacturing.md#inventory) and [Manufacturing, planning, quality & maintenance](docs/guide/purchasing-inventory-manufacturing.md#manufacturing) |
| <img src="docs/icons/finance.svg" width="22"/> | [Finance, bank, reminders, budgets & reports](docs/guide/finance.md) |
| <img src="docs/icons/hr.svg" width="22"/> | [People, time off, expenses, reviews & payroll](docs/guide/people-and-recruiting.md#people--payroll) |
| <img src="docs/icons/recruiting.svg" width="22"/> | [Recruiting: careers page, scorecards, offers, e-mails, privacy, onboarding, reports](docs/guide/people-and-recruiting.md#recruiting) |
| <img src="docs/icons/projects.svg" width="22"/> | [Projects, timesheets & time billing](docs/guide/projects-and-tools.md#projects) |
| <img src="docs/icons/admin.svg" width="22"/> | [Administration & backups](docs/guide/administration.md) |
| <img src="docs/icons/calendar.svg" width="22"/> | [Calendar, approvals, report builder & comments](docs/guide/projects-and-tools.md#calendar-approvals-report-builder--comments) |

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

### Build and test without installing anything

Only Docker and `python3` are needed. One script runs the essential tests, everything inside containers. **[TESTING.md](docs/TESTING.md)** lists every test and what it protects.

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

---

## 🤖 Build & release with GitHub Actions

There are two workflows:

- **Check** runs the tests and updates the [wiki](https://github.com/jmazyar/JERP/wiki): the wiki after every documentation change on `main`, the tests when a commit message ends with `, check` or when you start it.
- **Build / Release** builds and publishes the apps, only when you start it.

### Check: the tests and the wiki

The **Check** workflow runs the [essential tests](docs/TESTING.md) on every pull request and before every build:

- lints;
- engine, scenario, robustness and property tests;
- the company server with several users;
- the real browser;
- load and upgrade tests.

It builds nothing. After a push to `main`:

| What changed | What runs |
|---|---|
| The documentation (README.md, `docs/`) | link check, then the wiki |
| Code, and the latest commit's message ends with `, check` (e.g. `payroll fixes, check`) | engine, speed, company server and real browser, side by side |
| Code, without `, check` at the end | no tests |

The load and upgrade tests run before every build. Start Check under **Actions → Check → Run workflow** to tick what to run: load test, screenshots, soak, benchmark and wiki too. **Screenshots** retakes the guide's pictures, commits those that changed in your name, and updates the wiki. Every **Build / Release** run runs the essential tests beside its builds, on the server image it publishes, and publishes nothing if one fails.

The wiki is written from `docs/` and README.md: write the guides there. Edits made on the wiki itself are lost at the next update.

### <img src="docs/icons/release.svg" width="22"/> Build / Release: publish a release

1. On GitHub, open **Actions → Build / Release → Run workflow** and pick the branch.
2. Fill in the form:

   | Field | What to enter |
   |---|---|
   | **Tag** | The version, e.g. `v1.2.0`. A suffix such as `v1.2.0-beta.1` makes a **pre-release**. Left empty, it takes the next patch after the newest release (v1.2.3 → v1.2.4). |
   | **Platforms** | Tick what to build: Windows, macOS, Linux, Android, iOS, Web, and the company server image. |

3. Click **Run workflow**. It tests, builds and publishes the release with every file, pushes the company server image and updates the web app on GitHub Pages. Then it brings the guides up to date: if the app changed since the guides' pictures were taken, it takes them again and commits those that changed (pull before your next push), and it updates the wiki.

The release page lists every download with its size and a direct link, then the changes since the last release. `SHA256SUMS.txt` holds a checksum for each file.

- **From a terminal** with the [GitHub CLI](https://cli.github.com): `gh workflow run release.yml -f tag=v1.2.0`.
- **Safety checks.** Before anything is built, the workflow refuses a tag that is already published or a tag on another commit. Nothing is published unless every test passed and every chosen platform built. Publishing tags the commit the run was started on. If an earlier run left an unpublished release for the same tag, it is replaced.
- **Pre-releases** don't become the "latest" release. They don't move the server image's `:latest` tag or update GitHub Pages. The installers and the Android app carry the plain number (1.2.0), because Windows and macOS installers take numbers only; the web app and the server image show the full version (1.2.0-beta.1).
- **Server image.** It is published as `ghcr.io/<owner>/jerp-server:<version>`, and `:latest` for regular releases. A new package starts private: to let others pull it without signing in, make it public under **Packages → jerp-server → Package settings**.

### One-time repository setup

| What | Where | Why |
|---|---|---|
| **Actions permissions** | Settings → Actions → General → Workflow permissions → *Read and write* | lets the release job create tags, releases and the server image |
| **GitHub Pages** | Settings → Pages → Source: *GitHub Actions* | lets the release job publish the web edition |
| `ANDROID_KEYSTORE_BASE64` `ANDROID_KEYSTORE_PASSWORD` `ANDROID_KEY_ALIAS` `ANDROID_KEY_PASSWORD` | Settings → Secrets → Actions | signs the APK with your key. Without them a temporary test key is used: fine for testing, but users cannot update to a later APK signed with a different key |
| `APPLE_DEVELOPMENT_TEAM` (plus a signing certificate) | Settings → Secrets → Actions | needed only for iOS |
| **Wiki** | Settings → Features → tick *Wikis*; then open the **Wiki** tab and save a first page (any text) | lets the **Check** workflow copy the guides there. GitHub creates the wiki only when its first page is saved |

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
- **Tested as a business.** `core/tests/scenarios.rs` runs the essential processes end to end: order to cash, procure to pay, returns and refunds, payroll, period closing, roles, undo and backups. `core/tests/robustness.rs` throws random and hostile input at every command. `core/tests/properties.rs` runs random sequences of financial operations and checks that the books still balance. See [TESTING.md](docs/TESTING.md).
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

---

## 🗂 Project structure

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
├── docs/                  # user guide (GUIDE.md, guide/), server and testing guides, screenshots, icons
├── .github/workflows/     # check.yml (tests and docs → wiki), release.yml (Build / Release)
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
| Company server | the PostgreSQL database in the Docker volume `jerp-db` |

**Data & backup** shows the exact location and has **Export backup** (a JSON file) and **Import backup**. Back up regularly, especially in the web edition. Before **Import backup**, **Reset demo company** or **Start fresh** replaces the data, the desktop and mobile apps save a safety copy to `safety-copies/` next to `jerp.sqlite` (the last 5 are kept).

- Saves are transactions: each change is written completely or not at all, even after a crash or power cut. If the database cannot be opened or read, JERP refuses to start rather than risk overwriting it, and tells you what to do.
- **Export backup** always contains everything, including the password hashes, so it can be restored. On desktop it is produced by the backend and only administrators can export.
- Passwords are stored as salted Argon2id hashes.
- Permissions are enforced inside the engine, not only hidden in the UI.
- **Desktop and mobile:** the backend checks the password, keeps the session and sends the screen only what the role may see. Password hashes never reach the interface; payroll, recruiting, accounting and the audit log are left out for roles without access. You sign in again each time the app starts.

- **Company server:** the same checks happen on the server. A session ends after 30 minutes without activity (`JERP_SESSION_MINUTES`) (an idle screen signs itself out and clears the data from the screen), when the user's password changes, and for everybody when a backup is restored. Wrong passwords are slowed down, and requests must be JSON from the same site.
- **Company server, no double bookings:** every command carries a request id, bound to that command by a fingerprint. If the connection drops and the app sends it again, the server returns the first result instead of booking a payment, payroll or posting twice. The same id with a different command is refused, and commands that move money or stock are refused without an id.
- **Company server, never shows unsaved data:** if the database fails while saving, the change is taken back. If the server cannot tell whether it was saved, it pauses (and reports itself not ready) until it can read the database again. After reconnecting it compares the database's revision with the last one it saved, and reads the data again if they differ, so an outdated copy never overwrites newer data.

> ⚠️ The desktop, mobile and stand-alone web editions are single-user: for a team working on the same data, use the [company server](#option-b-company-server-for-your-team-docker), in the browser or with the apps connected to it. In the local editions, anyone with access to the computer's user account can open the company database itself; in the stand-alone **web edition** all data sits in the browser. For confidential payroll data on shared machines, use separate operating-system accounts. Check the tax and payroll rules against your local law before using the numbers for real filings.

---

## ❓ FAQ

**Can I change the currency, VAT rate or payment terms?**
Yes. Go to **Company settings**. Amounts are formatted with your currency everywhere. Customers and vendors can also be invoiced and paid in other currencies: list them with their rates under **Company settings → Currencies & exchange rates** (see [Other currencies](docs/guide/finance.md#other-currencies)).

**How do I print or save an invoice as PDF?**
Open the invoice, click **Print**, then **Print / PDF**, and choose *Save as PDF* in the print dialog. Payslips work the same way.

**How do I move my data to another computer?**
Use **Data & backup → Export backup** on the old device and **Import backup** on the new one. It works across desktop, web and mobile.

**Can candidates apply online?**
Yes. Jobs with status *Published* appear on the **Careers page**. Applicants answer the job's screening questions, add a cover letter and agree to the privacy notice. Applications arrive in the hiring pipeline as new candidates; those who fail a knockout question go straight to *Rejected* with the reason *Not qualified*. In the web edition you can host the careers page publicly.

**What does recruiting cover?**
The everyday applicant-tracking work: job posts with screening questions, careers page, pipeline with stage history, interview scorecards, offers with approval and a printable letter, e-mail templates, disqualification reasons, referrals, candidate privacy (consent, anonymize, retention clean-up), onboarding tasks and recruiting reports. Not included: posting to external job boards, sending candidate e-mails from the app (they are logged and opened in your mail program), interview self-scheduling, video interviews and AI sourcing.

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

**Can I run payroll for my country?**
Yes, in one of two ways. **Payroll rules** calculate it in JERP from tax brackets, allowances and contributions: there are templates for the UK, US federal payroll and China, and you can enter those of other countries. Or a **payroll provider** calculates it, and JERP exports the month's data and books the results; use this where the rules need certified software or formulas, as in Germany. JERP sends no reports to the authorities, and the rates have to be checked and renewed every year. See [Payroll by the rules of your country](docs/guide/people-and-recruiting.md#payroll-by-the-rules-of-your-country).

**What is not included?**
Several companies in one data set, payroll in other currencies (invoices, bills, orders, credit notes and bank accounts can be in other currencies; SEPA files are in euros, see [Other currencies](docs/guide/finance.md#other-currencies)), official payroll reports to the authorities, and posting jobs to external job boards. E-mail goes out from the company server (documents, password links, notifications); the desktop and browser editions print documents or open them in your mail program.

**I forgot the admin password.**
Another administrator can set a new one under **Users & roles**. If there is none, restore a backup.

---

## 📄 License

[MIT](LICENSE) © 2026 Javad Mazyar.
