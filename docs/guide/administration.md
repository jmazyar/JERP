[User guide](../GUIDE.md) › **Administration**

# Administration

<img src="../icons/admin.svg" width="40" align="right"/>

## Users & roles

- **Users & roles → New**: username, display name, role and linked employee. A new user cannot sign in until you give them a password: open the user and click **Set password** (at least 8 characters). Ask them to change it afterwards.
- Roles: **Administrator**, **Manager**, **Accountant**, **Sales**, **Purchasing**, **Warehouse**, **HR**, **Recruiter**, **Employee** and **Support**. Each role sees only its modules, and the engine enforces this too. Invoices, bills, payments and assets go only to roles with a page that shows them. Salaries, bank details and payslips go only to HR, accountants and administrators, not to managers. Colleagues' birth dates, addresses, emergency contacts, notes and reasons for time off go only to HR, administrators and the managers of their team; colleagues see sick leave and other time off (except vacation) only as *Absent*. Expense claims go to their owner, the managers of their team, HR and finance. Performance reviews go only to managers, HR and administrators. Interviewers see only their own interviews and the candidate's name and job. See [Who sees what about colleagues](people-and-recruiting.md#who-sees-what-about-colleagues).
- Accountants also see **Projects** and the **People** pages every employee has: they bill projects, and enter their own hours, time off and expenses. They cannot approve requests or change employee records.
- At least one active administrator with a password always remains.

## Company settings

Company name, address, tax number, currency, default VAT rate, payment terms, flat income-tax and social-security rates (used without [payroll rules](people-and-recruiting.md#payroll-by-the-rules-of-your-country)), the company's bank account for salary payment files, invoice footer, what happens to [orders over a credit limit](sales-and-crm.md#credit-limits), whether a [payroll provider](people-and-recruiting.md#payroll-through-a-provider) calculates the payroll, and theme. Click **Save settings**.

**Document numbers** sets the number formats of invoices, credit notes, bills and vendor credit notes and whether their sequences start again every year: see [Document numbers](finance.md#document-numbers).

**Expenses & protection of the books**:

- **Approved expense claims are paid** *separately* (default: **Pay out** on each claim) or *with the next salary payment*: see [Expenses](people-and-recruiting.md#expenses).
- **Start fresh and restore without typing the company name** (off by default): see [Data & backup](#data--backup).
- **Administrators may delete documents of posted records** (off by default): files attached to posted invoices, bills and journal entries, to payments and to paid expense claims belong to the books and cannot be deleted. With this on, administrators can still delete them; everybody else cannot.

**Spreadsheet files with semicolons and decimal commas** decides how every CSV export is written (lists, reports, payroll files). On (the default): cells separated by semicolons and numbers like `1234,50`, which spreadsheets set up for Germany and most of Europe open in columns. Off: commas and `1234.50`, for UK and US settings. Either way the file starts with a UTF-8 byte order mark, so umlauts and accents arrive whole. Imports (bank statements, payroll results) read both kinds.

### Approval rules

<img src="../screenshots/approval-rules.png" alt="Approval rules in the company settings" width="100%"/>

These are strict by default. An administrator can relax them, for example in a small company.

| Setting | Default | What it means |
| --- | --- | --- |
| **Offers need approval** | on | A manager, HR user or administrator approves an offer before it is sent and before the candidate is hired. |
| **Candidates must accept before they are hired** | on | When off, an approved offer is enough. |
| **Changed offers need approval again** | on | Changing an approved offer ends its approval. |
| **People may approve their own requests** | off | Nobody approves their own time off, expenses, purchase requests, hours or offers. Turn it on when only one person in the company can approve; the audit log then marks these approvals with *own request*. |
| **Managers approve anyone's time off** | off | A manager approves or rejects only the time off of the people who report to them, directly or through others (and their own, if the rule above allows it). HR and administrators decide all. Turn it on when managers stand in for each other. |
| **Hours need approval** | on | Only hours approved by the project manager are invoiced. |
| **Salaries are paid by a second person** | on | Whoever runs the payroll of a month cannot pay it too. |
| **Refunds are paid by a second person** | on | Whoever issues a credit note cannot refund it too. |
| **Project managers create draft invoices** | on | For the projects they manage. |
| **Everyone on projects creates draft invoices** | off | Every role with access to projects, not only finance and the project manager. |

### Inventory

| Setting | Default | What it means |
| --- | --- | --- |
| **Transfers are shipped and received** | off | Off: a [stock transfer](purchasing-inventory-manufacturing.md#stock-transfers) moves the goods at once (**Complete transfer**). On: two steps, **Ship** and **Receive**; in between the goods show as *In transit* on **Stock levels**. Transfers already on their way can still be received after switching it off. |

### Approval limits

Under **Company settings → Approval limits**, set stricter rules for large expenses and purchase requests. The list is empty at first: everyone who may approve can then approve any amount. Click **Add limit** and choose:

- **For**: expenses or purchase requests.
- **Above**: the rule applies to amounts above this one. For purchase requests the total with tax counts. If several limits apply, the highest counts.
- **Approved by**: the role that has to approve. An administrator can always stand in.
- **and a second person**: two different people have to approve, in any order, one of them with the chosen role. The request stays open after the first approval, and nothing is booked yet. Changing or rejecting it ends the first approval.

For example: expenses above 1,000 by a manager, and above 10,000 by an administrator and a second person.

Posting invoices and registering payments is always up to roles with access to finance (accountants, managers and administrators).

## Data & backup

<img src="../icons/data.svg" width="32" align="left"/>

<img src="../screenshots/data.png" alt="Data and backup page" width="100%"/>

- **Storage** shows where your data is kept on this device.
- **Bring your data over** imports customers, vendors, products with opening stock, employees, accounts, opening balances and open invoices and bills from CSV files, for example from your previous system. Every file is checked row by row first. See [Bringing your data over](getting-started.md#bringing-your-data-over).
- **Export backup** downloads everything as one JSON file (administrators only). Keep it somewhere safe. The desktop app stores your data in a database (`jerp.sqlite`); the backup file is the portable copy you can import on any device.
- **Import backup** replaces the current data with a backup after you confirm.
- **Posted books are protected.** Once the books hold posted entries, **Start fresh** and **Import backup** ask you to type the company name (*DELETE* when it has none) before they replace them. The untouched demo company needs no name typed; neither does any company when **Company settings → Start fresh and restore without typing the company name** is on. **Restore** in the Server console has its own confirmation and always writes a safety backup first.
- **Reset demo company** loads the demo data again.
- **Start fresh** removes all business records, all other users (in the demo, those with the password *demo*) and the company settings, including the demo company's details and bank account. Only your own account is kept. JERP then asks for your company's name, address, VAT ID, bank account (IBAN and BIC) and currency, and for a new password for your account, before anything else.
- **Safety copies.** Before **Import backup**, **Reset demo company** or **Start fresh** replaces your data in the desktop or mobile app, JERP saves the data from before to the `safety-copies` folder next to `jerp.sqlite`. It keeps the last 5. The message after the action names the file, and **Import backup** brings it back. On a company server, the server does the same: before **Import backup**, **Reset demo company**, **Start fresh** or **Restore** in the [Server console](#server-console), it writes a backup of the data from before (listed in the Server console as *Before import*, *Before demo reset*, *Before start fresh* or *Before restore*). The message after the action names it. If that backup cannot be written, nothing is replaced.
- A backup is checked before it replaces anything. A backup with broken links or impossible values is refused, and your current data stays as it was.

**Working as a team (company server).** When your company runs the JERP server (see the [company server administrator guide](../SERVER.md)), everyone opens JERP in the browser and works on the same data. The bottom of the sidebar says **Company server**. Colleagues' changes appear on your screen within about 15 seconds, or as soon as you switch back to the JERP window. If you save a record that a colleague changed after you opened it, JERP does not overwrite their work: close the panel, open the record again to see their changes, and make yours.

**Connect the desktop app to the company server.** On **Data & backup**, under **Company server**, enter the address your administrator gave you (for example `http://jerp.company.local:8080`) and click **Connect**. From then on the app opens the team's data, and you sign in with your company account. To go back, click **Use this device's data instead** on the sign-in screen or **This device's data** at the bottom of the sidebar. If the server cannot be reached when the app starts, JERP opens this device's data and tells you.

## Audit log

Every change, with time, user and description. Use it to answer "who changed this, and when?"

## Data integrity

**Administration → Data integrity** (administrators, managers and accountants) checks that everything adds up. It looks at 15 areas:

- the ledger, receivables, payables, inventory value, payroll, VAT and fixed assets;
- sales and returns, purchasing, contracts, and HR and leave;
- links between documents, duplicate records, dates, and the audit log.

<img src="../screenshots/integrity.png" alt="Data integrity with one card per area" width="100%"/>

How to use it:

- **Run full check** checks everything again. The header shows when the last check ran. A check only reads your data; it never changes anything.
- Each area card shows **✓ Healthy**, or how many **critical** findings, **warnings** and notes it has. Click a card to list only that area's findings.
- Each finding names the record (click it to open the record), what was **expected**, what was **actual**, and a **suggestion** for fixing it. Fix a finding with a normal correction, for example a reversal and a new entry. Never edit the data directly.
- **Export diagnostic report** saves the full report as a file, ready to send to whoever supports your installation.

Every change is already checked when it is saved, so findings are rare. Critical findings mean money or stock figures disagree; look at them the same day. On a company server, the server also runs the check by itself every 30 minutes, so your IT administrator can be alerted to critical findings.

## Server console

On a company server, **Administration → Server console** (administrators only) shows the server's state:

<img src="../screenshots/server-console.png" alt="Server console with health, activity, users and backups" width="100%"/>

- **Health**: whether the database is reachable, the version, how long the server has been running and the time of the last backup. A **Maintenance** banner appears while the server cannot reach its database; it continues by itself.
- **Activity** since the server started: signed-in users, saved changes (**Commands OK**), **Conflicts**, **Refused** and **Failed** changes, response time and failed sign-ins.
- **Data integrity**: a summary of the last check, with a link to the full report.
- **Signed-in users**: click **Sign out** to end someone's session, for example on a lost laptop.
- **Backups**: **Create backup now** writes a backup on the server. **Verify** checks a backup without touching the live data. **Download** saves a copy as a backup file, which also works with **Import backup**. **Restore** puts a backup back: JERP first saves a copy of the current data (listed as *Before restore*), and afterwards everyone has to sign in again. By default the server also makes one by itself every night. Database copies (marked *Database*) are restored by your IT administrator ([server guide](../SERVER.md#restoring-a-backup)).
- **Recent events** and the server's **Settings**, which are read-only because they are set on the server.

The page refreshes every 10 seconds.

---

← [Projects, calendar and approvals](projects-and-tools.md) · [Contents](../GUIDE.md) · [Troubleshooting](troubleshooting.md) →
