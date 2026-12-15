[User guide](../GUIDE.md) › **Administration**

# Administration

<img src="../icons/admin.svg" width="40" align="right"/>

## Users & roles

- **Users & roles → New**: username, display name, role and linked employee. New users get the password `welcome`. Ask them to change it, or click **Set password**.
- Roles: **Administrator**, **Manager**, **Accountant**, **Sales**, **Purchasing**, **Warehouse**, **HR**, **Recruiter**, **Employee** and **Support**. Each role sees only its modules, and the engine enforces this too.

## Company settings

Company name, address, tax number, currency, default VAT rate, payment terms, income-tax and social-security rates, invoice footer and theme. Click **Save settings**.

## Data & backup

<img src="../icons/data.svg" width="32" align="left"/>

<img src="../screenshots/data.png" alt="Data and backup page" width="100%"/>

- **Storage** shows where your data is kept on this device.
- **Export backup** downloads everything as one JSON file (administrators only). Keep it somewhere safe. The desktop app stores your data in a database (`jerp.sqlite`); the backup file is the portable copy you can import on any device.
- **Import backup** replaces the current data with a backup after you confirm.
- **Reset demo company** loads the demo data again.
- **Start fresh** removes all business records and keeps your users and settings.
- **Safety copies.** Before **Import backup**, **Reset demo company** or **Start fresh** replaces your data in the desktop or mobile app, JERP saves the data from before to the `safety-copies` folder next to `jerp.sqlite`. It keeps the last 5. The message after the action names the file, and **Import backup** brings it back. On a company server, **Restore** in the [Server console](#server-console) saves such a copy first, but **Import backup** and **Start fresh** do not: click **Create backup now** in the Server console before you use them.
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
