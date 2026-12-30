<div align="center">

<a id="jerp"></a>

# <img src="docs/icons/logo-128.png" width="36" height="36" align="absmiddle" alt="" /> JERP

**All-in-one business software: ERP, CRM and HR (with payroll and recruiting) in one app.**

Finance · Sales & CRM · Contracts · Customer service · Purchasing · Inventory · Planning · Manufacturing · Quality · Maintenance · HR · Payroll · Recruiting · Projects

Built with **Rust** and **Tauri 2** by **Javad Mazyar**. Runs on **Windows, macOS, Linux, the web, Android and iOS**.

[![Latest release](https://img.shields.io/github/release-date/jmazyar/JERP?label=latest%20release&logo=github)](https://github.com/jmazyar/JERP/releases/latest)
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
7. [Your data, backups & security](#-your-data-backups--security)
8. [FAQ](#-faq)
9. [License](#-license)

For developers: [building, architecture and code](docs/DEVELOPMENT.md) · [testing](docs/TESTING.md) · [building and releasing](docs/RELEASING.md)

---

## 💡 What is JERP?

JERP covers the everyday work of a small or mid-sized company in one fast, private app. It does the jobs you would otherwise buy several products for: an ERP for finance, supply chain and production, a CRM for leads, deals, forecasts and customer service, and an HR suite for people, payroll and hiring.

- **Simple.** One consistent screen layout everywhere: a list, a search box, filters, and a side panel to edit records.
- **Complete.** Besides the everyday modules it covers the work that usually needs extra products: bank reconciliation, budgets, a 13-week cash forecast, invoices and bills in other currencies, VAT returns, dunning, price lists, returns and credit notes, subscriptions and service contracts, sales quotas, a knowledge base, a customer portal, purchase requests with approval, requests for quotation with vendor scorecards, material planning (MRP), quality inspections, plant maintenance, performance reviews, a shared calendar, a report builder, fields of your own and comments on every record.
- **Connected.** Converting a lead creates the account, contact and opportunity. A quote made from an opportunity wins the deal when the customer confirms it. Delivering an order moves stock and books the cost of goods sold. Posting an invoice creates the journal entry. Hiring a candidate creates the employee record. You never type the same data twice.
- **Correct.** Real double-entry bookkeeping, moving-average stock costing, locked posted documents and an audit log of every change.
- **Private.** Offline-first. Your data stays on your device: in a local file in the desktop and mobile apps, or in browser storage in the web edition.
- **Modular.** Finance, sales and CRM, purchasing, inventory, HR and payroll are always there. Customer service, manufacturing, fixed assets, recruiting and projects are add-ons that an administrator switches on or off for the company; switched off, they leave the menu and their records are kept.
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

1. Open the [release](https://github.com/jmazyar/JERP/releases/latest): there is one, always the newest build, and the files keep their names, so the links below always give the newest.
2. Download the file for your device:

| | Platform | File |
|---|---|---|
| <img src="docs/icons/desktop.svg" width="24"/> | Windows 10/11 | [`JERP-windows-x64.msi`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-windows-x64.msi) or [`JERP-windows-x64-setup.exe`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-windows-x64-setup.exe) |
| <img src="docs/icons/desktop.svg" width="24"/> | macOS | [`JERP-macos.dmg`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-macos.dmg) (Apple silicon and Intel) |
| <img src="docs/icons/desktop.svg" width="24"/> | Linux | [`JERP-linux-x64.AppImage`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-linux-x64.AppImage) (any distro), [`.deb`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-linux-x64.deb) (Debian/Ubuntu) or [`.rpm`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-linux-x64.rpm) (Fedora/openSUSE) |
| <img src="docs/icons/mobile.svg" width="24"/> | Android | [`JERP-android-universal.apk`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-android-universal.apk) |
| <img src="docs/icons/web.svg" width="24"/> | Web | open **https://jmazyar.github.io/JERP/**, or host [`JERP-web.zip`](https://github.com/jmazyar/JERP/releases/latest/download/JERP-web.zip) on any static web server |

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

**Without building:** the release also publishes a ready-made image. Set `JERP_IMAGE=ghcr.io/jmazyar/jerp-server:latest` in `.env`, then run `docker compose pull app && docker compose --profile https up -d`.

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
| `JERP_IMAGE` | The released image to use instead of building: `ghcr.io/jmazyar/jerp-server:latest` |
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

See [Build from source](docs/DEVELOPMENT.md#build-from-source).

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
Several companies in one data set (give each company [its own server](docs/SERVER.md#-several-companies) instead), payroll in other currencies (invoices, bills, orders, credit notes and bank accounts can be in other currencies; SEPA files are in euros, see [Other currencies](docs/guide/finance.md#other-currencies)), official payroll reports to the authorities, and posting jobs to external job boards. E-mail goes out from the company server (documents, password links, notifications); the desktop and browser editions print documents or open them in your mail program.

**I forgot the admin password.**
Another administrator can set a new one under **Users & roles**. If there is none, restore a backup.

---

## 📄 License

[MIT](LICENSE) © 2026 Javad Mazyar.
