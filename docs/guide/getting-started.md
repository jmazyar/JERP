[User guide](../GUIDE.md) › **Getting started**

# Getting started

**On this page:** [Getting around](#getting-around) · [Bringing your data over](#bringing-your-data-over) · [Tips & keyboard shortcuts](#tips--keyboard-shortcuts)

## Getting around

<img src="../screenshots/login.png" alt="Sign-in screen" width="100%"/>

### Sign in

1. Start JERP. In the web edition, open the site address (https://jmazyar.github.io/JERP/, or your company server's address).
2. Type your **username** and **password**, then click **Sign in**.
   With the demo company, click one of the **demo account** chips to fill in the details.
3. To sign out, click your name in the top-right corner, then **Sign out**. The web edition remembers you until you sign out; the desktop and mobile apps ask for your password each time they start.

### The screen

<img src="../screenshots/dashboard.png" alt="Dashboard" width="100%"/>

| Area | What it does |
|---|---|
| **Sidebar** (left) | All modules, grouped as Overview, Sales & CRM, Service, Purchasing, Inventory, Manufacturing, Maintenance, Finance, People and so on. You see only what your role allows. Red numbers show items waiting for you: your activities due today, new leads, overdue cases, approvals, bank lines to reconcile, contract periods to bill, overdue maintenance. On phones, open it with the ☰ button. |
| **Search** (top) | Finds customers, contacts, deals, cases, contracts, articles, equipment, invoices, products, people and more, and pages by the words other systems use (*business partner*, *material*, *goods issue* …: see [Coming from another system](coming-from-another-erp.md)). Press <kbd>Ctrl</kbd>+<kbd>K</kbd>, <kbd>⌘</kbd>+<kbd>K</kbd> or <kbd>/</kbd>. |
| **🌙 / ☀️** (top right) | Switches between light and dark theme. JERP keeps your choice with your account (see [Your preferences](#your-preferences)). |
| **Dashboard** | Key figures (weighted pipeline, won this year, open cases, activities due today), a revenue chart, the sales pipeline, items that need attention (overdue invoices, low stock, approvals, bank lines, contracts ending, overdue maintenance), upcoming interviews and headcount. Click a card to jump to the details. |
| **My day** | Your own work list: see [My day](#my-day). The dashboard shows its most pressing items too. |

### My day

**Overview › My day** lists what waits for you today, grouped by area (approvals, your agenda, sales, service, purchasing, warehouse, finance, people, projects). Each line shows how many records it concerns and how pressing it is: red = critical, amber = warning, blue = for your information. Click a line to see its records, and click a record to open it; **Open the list** goes to the page that lists them all.

You see only what your role allows, and mostly what is yours:

- **Approvals:** time off, expense claims, purchase requests, job offers and project hours that you may decide.
- **Your agenda:** your activities and project tasks that are overdue or due today, your interviews today and those still waiting for your feedback.
- **Sales:** your deals without a next activity or with one today, your quotations that run out within 7 days, your orders late for delivery, your customers with overdue invoices.
- **Service:** your cases that are overdue or due today.
- **People:** your own time off and expense claims still waiting for a decision, time off that was not approved, your certificates that run out within 30 days.
- **Warehouse and purchasing** (those roles): products below their safety stock or at their reorder level, purchase orders whose goods are late. **HR:** the certificates of the staff that run out within 30 days or are missing.

**Exceptions** (administrators, managers and accountants) is a second tab with what is outside its limits in the whole company: customers above their credit limit, sales orders late for delivery, contracts that end within 30 days and do not renew, purchase orders with late receipts, products below safety stock or at the reorder level, projects over budget (booked costs plus the hours logged at the project's rate), certificates that run out within 30 days, invoices overdue for more than 60 days, vendor bills due within 7 days, bank lines unmatched for more than 14 days, a payroll not yet run from the 25th of the month, and from the 1st to the 10th the VAT return of the month before. Each item appears only for those who may see its records: finance items need finance rights, stock items inventory rights, payroll items payroll rights.

Tick **Start on My day** to open it instead of the dashboard after you sign in. JERP keeps this with your account, on every device (see [Your preferences](#your-preferences)).

### Your preferences

Click your name in the top-right corner, then **Preferences**:

| Preference | What it does |
|---|---|
| **Theme** | *Follow the device* (light or dark as your computer or phone is set), *Light* or *Dark*. The 🌙 / ☀️ button changes it too. |
| **Dates** | How dates are written on screen and on the documents you print: *13 Dec 2026* (standard), *13.12.2026*, *2026-12-13* or *12/13/2026*. Date fields you type into stay as your browser shows them. |
| **Start page** | The **Dashboard** or **My day**, after you sign in. A link to a page opens that page instead. |
| **Compact rows** | Denser tables, so that more rows fit on the screen. |

Your preferences are kept with your account: they follow you to every browser and device you sign in on, and only you see them. Once you save them, your account's choice wins, even if you keep everything as it comes. Until then, each browser uses the last preferences it remembers. The browser also remembers them for its sign-in page. Customer and supplier portal accounts choose the theme and the date format.

### Lists

Every module uses the same list layout:

- **Search box:** filters as you type.
- **Chips** (All, Draft, Posted…): show one status only. The number shows how many records have it.
- **Mine** chip (CRM lists and boards): shows only the records you own.
- **Column headers:** click to sort, click again to reverse.
- **Export CSV:** downloads the filtered list for a spreadsheet; semicolons or commas as set in [Company settings](administration.md#company-settings).
- **New** (top right): creates a record.

### The side panel

Click any row to open it in the side panel on the right.

- Change the fields and click **Save**. Required fields are marked with `*`.
- The buttons at the bottom change with the record's status. For example, a draft invoice shows **Post**, and a posted invoice shows **Register payment**.
- **Posted documents are locked.** To correct one, use **Cancel**, which posts a reversal, and create a new document.
- Below the fields you find related information (for example the invoices of a contract or the history of a machine) and a **Comments** box: see [chapter 13](projects-and-tools.md#comments).
- Press <kbd>Esc</kbd> or click ✕ to close the panel.

---

## Bringing your data over

Moving from your previous system? You don't have to type your records in again. Import them from CSV files: click **Import** above the list of customers, vendors, contacts, leads, opportunities, products, employees, accounts, invoices or bills, or go to **Administration › Data & backup › Bring your data over**.

1. **Choose what to import** and click **Download template**. The template has one column per field JERP reads, separated the way your [export setting](administration.md#company-settings) says (semicolons and decimal commas, or commas and decimal points). You can also use an export from your previous system: JERP matches columns by name, ignoring case, and knows common alternatives such as *Name 1*, *Company*, *VAT ID* or *USt-IdNr.*, *Zip* or *PLZ*. Columns it doesn't know are listed as *Left out* and don't stop the import.
2. **Choose the CSV file.** Semicolons or commas, UTF-8 with or without a byte order mark, decimal comma or decimal point: JERP works it out and shows what it found. Up to 5,000 rows per file; split bigger files.
3. **Check the preview.** JERP checks every row without changing anything and shows what each row would do: *New*, *Update*, *Up to date* or *Error*, with the reason. Rows are numbered as in your spreadsheet: the header is row 1, the first record row 2.
4. **Click Import.** Either every row is imported or none is: as long as one row has an error, nothing changes. Correct the file and choose it again. The import is one change in the audit log (for example *Imported 120 customers*) and can be undone like any other change.

**Importing again updates.** A row whose natural key matches an existing record updates it instead of making a copy: customers and vendors by name or VAT ID, products by SKU, employees by e-mail or employee number, accounts by number, open invoices and bills by their number, contacts by e-mail (else name at the same customer), leads by e-mail (else name and company), opportunities by number (else name at the same customer). So you can correct a file and import it again.

**A good order:** chart of accounts (if you add accounts) → customers and vendors → contacts → leads and opportunities → products with their opening stock → employees → opening balances → open invoices and bills.

> Coming from another ERP or CRM? [Coming from another system](coming-from-another-erp.md) lists the words it may use for the same things.

- **Opening stock** comes with the products: quantity, cost price and warehouse (the first warehouse if left empty) on the date you choose. It is booked to inventory against account **3900 Opening balance**. Stock that is already there isn't booked twice; correct differences with a stock adjustment.
- **Opening balances** are one row per account with a debit and a credit, or one signed balance. JERP posts them as one journal entry; any difference goes to account 3900 Opening balance, which should come to zero once everything is in. Receivables, payables, inventory and customer credits don't take opening balances: they come in as open invoices, open bills and opening stock, so that every customer and vendor has their own items. To redo opening balances, cancel the journal entry and import again. A bank account in another currency also needs its balance in that currency, in the column *Balance in the account's currency* (same sign as its debit or credit).
- **Open invoices and bills** are the amounts still open from your previous system: one row per document with its number, customer or vendor, date, due date and open amount. They become posted invoices and bills, so reminders, dunning and payment matching work as for any other.
- **Who may import what:** the same people who may create those records by hand. Credit limits need finance rights; salaries and bank details of employees are read only for users who may see payroll, and left out for everyone else. Nothing is booked into a closed period.

---

## Tips & keyboard shortcuts

| Keys | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>K</kbd> / <kbd>⌘</kbd>+<kbd>K</kbd> / <kbd>/</kbd> | Search everything |
| <kbd>Esc</kbd> | Close the side panel, dialog or search |
| <kbd>Enter</kbd> | Submit the sign-in form or a dialog |

- Links can be bookmarked. Every page has its own address, for example `#invoices`.
- Put JERP on your phone's home screen, and it opens like an app. On an iPhone or iPad: open JERP in Safari, tap **Share**, then **Add to Home Screen**. On Android: open it in Chrome and choose **Add to Home screen** in the menu.
- On a phone, turn the device sideways for wide lists, or scroll them horizontally.
- Status colours are the same everywhere: grey = draft, blue = posted or open, amber = partial or pending, green = done or paid, red = overdue, cancelled or rejected.

---

[Contents](../GUIDE.md) · [Sales and CRM](sales-and-crm.md) →
