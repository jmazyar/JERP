[User guide](../GUIDE.md) › **Administration**

# Administration

<img src="../icons/admin.svg" width="40" align="right"/>

## Users & roles

- **Users & roles → New**: username, display name, role and linked employee. A new user cannot sign in until you give them a password: open the user and click **Set password** (at least 8 characters). Ask them to change it afterwards.
- Roles: **Administrator**, **Manager**, **Accountant**, **Sales**, **Purchasing**, **Warehouse**, **HR**, **Recruiter**, **Employee** and **Support**. Each role sees only its modules, and the engine enforces this too. Invoices, bills, payments and assets go only to roles with a page that shows them. Salaries, bank details and payslips go only to HR, accountants and administrators, not to managers; every employee gets their own payslips. Colleagues' birth dates, addresses, emergency contacts, notes and reasons for time off go only to HR, administrators and the managers of their team; colleagues see sick leave and other time off (except vacation) only as *Absent*. Expense claims go to their owner, the managers of their team, HR and finance. Performance reviews go only to managers, HR and administrators. Interviewers see only their own interviews and the candidate's name and job. See [Who sees what about colleagues](people-and-recruiting.md#who-sees-what-about-colleagues).
- Accountants also see **Projects** and the **People** pages every employee has: they bill projects, and enter their own hours, time off and expenses. They cannot approve requests or change employee records.
- Every user linked to an employee has **My HR**, whatever their role: their own time off, expense claims, working time, payslips, certificates and contact details, never a colleague's. See [My HR (self-service)](people-and-recruiting.md#my-hr-self-service).
- **Customer** is the role of [customer portal](sales-and-crm.md#customer-portal) accounts only. They are made from the customer's record, never under **Users & roles**, and see nothing but their own customer's documents.
- At least one active administrator with a password always remains.

## Company settings

Company name, address, tax number, currency, default VAT rate, payment terms, flat income-tax and social-security rates (used without [payroll rules](people-and-recruiting.md#payroll-by-the-rules-of-your-country)), the company's bank account for salary payment files, invoice footer, what happens to [orders over a credit limit](sales-and-crm.md#credit-limits), whether a [payroll provider](people-and-recruiting.md#payroll-through-a-provider) calculates the payroll, and theme (light or dark, remembered by each browser). Your logo, colors and the look of documents: see [Logo, colors and documents](#logo-colors-and-documents). Click **Save settings**.

**Add-ons**: switch on what your company uses. Finance, sales and CRM, purchasing, inventory, HR and payroll are part of every company and always on. These can be switched off:

| Add-on | What it brings |
| --- | --- |
| **Customer service** | Support cases with service levels, and the knowledge base. |
| **Manufacturing** | Bills of materials, work orders, routings and work centers, material planning, quality inspections and plant maintenance. |
| **Fixed assets** | The asset register with monthly depreciation. |
| **Recruiting** | Jobs, the careers page, candidates, interviews and offers. |
| **Projects** | Projects, tasks, timesheets and invoicing project hours. |

All are on by default. A switched-off add-on is gone for everybody, administrators included: its pages leave the menu, its records leave lists, search, reports and the API, and nobody can change them. Its settings, daily jobs and [workflow rules](#workflow-rules) rest. With **Recruiting** off, the careers page and its link on the sign-in page are gone too. The records are kept, and come back when the add-on is switched on again.

**Taxes**: the tax codes (code, rate, kind, VAT accounts, boxes of the VAT return, the note printed on invoices, active), the mappings that turn a code into another for customers and vendors abroad, and:

| Setting | Default | What it means |
| --- | --- | --- |
| **Template** | Germany | **Load the template's codes and mappings** replaces the codes and mappings with those of Germany (19 % / 7 %, advance VAT return boxes), Austria, another EU country, the United Kingdom or a company without VAT. Documents already posted keep their postings. |
| **E-invoice format** | XRechnung (CII) | The format offered first when an [e-invoice](finance.md#e-invoices) is downloaded: XRechnung (CII), EN 16931 (CII) or Peppol BIS Billing 3.0 (UBL). |
| **Input VAT is reclaimed** | on | Off (sales tax as in the US): VAT on bills is part of the cost instead of input VAT. |
| **EU businesses need a valid VAT ID** | on | Customers and vendors with the tax position *EU business* are saved only with a VAT ID in the format of another EU member state. |
| **Invoices need a delivery or service date** | off | Invoices are posted only with a service date or period (or a delivery of their sales order), as the EU VAT rules ask. |

See [Taxes and VAT](finance.md#taxes-and-vat). Saving refuses codes used twice, rates outside 0–100 %, accounts that are not in the chart and mappings to codes that do not exist.

**Currencies & exchange rates**: the other currencies customers and vendors can be in, and their rates by date (typed, or pasted as `date;currency;rate`). Saving refuses codes that are not three letters, the company's own currency, a rate of a currency not listed or of zero, two rates of one currency on one day, and removing a currency of open documents. See [Other currencies](finance.md#other-currencies).

**Legal details on invoices**: legal form, managing directors, register court and number, tax number (besides the VAT ID in **Company**), bank name and the contact for invoice questions, and **Print the legal details on invoices** (on by default). The card lists what is still missing for invoices that meet the legal requirements, such as the company's address or a VAT ID in the wrong format. See [Printed invoices](finance.md#printed-invoices).

**Document numbers** sets the number formats of invoices, credit notes, bills and vendor credit notes and whether their sequences start again every year: see [Document numbers](finance.md#document-numbers).

**Sales & CRM**: the formats of customer and vendor numbers (*C-{seq:5}*, *V-{seq:5}*), how many days quotations are valid (30), the language of documents for customers without one (English or German), after how many months the personal data of untouched contacts and leads is removed (0: never), and the pipeline stages: their names, the probability new deals get in each and which open stages are used, and whether credit notes may go above the invoice (off; the excess becomes customer credit). See [Sales and CRM settings](sales-and-crm.md#sales-and-crm-settings).

**Expenses & protection of the books**:

- **Approved expense claims are paid** *separately* (default: **Pay out** on each claim) or *with the next salary payment*: see [Expenses](people-and-recruiting.md#expenses).
- **Start fresh, demo reset and restore without typing the company name** (off by default): see [Data & backup](#data--backup).
- **Administrators may delete documents of posted records** (off by default): files attached to posted invoices, bills and journal entries, to payments and to paid expense claims belong to the books and cannot be deleted. With this on, administrators can still delete them; everybody else cannot.
- **Documents kept in this browser** (browser edition only; 200 MB by default, 0: as much as the browser allows): how much room uploaded documents may take in the browser. See [Documents](people-and-recruiting.md#documents-on-records).

**Spreadsheet files with semicolons and decimal commas** decides how every CSV export is written (lists, reports, payroll files). On (the default): cells separated by semicolons and numbers like `1234,50`, which spreadsheets set up for Germany and most of Europe open in columns. Off: commas and `1234.50`, for UK and US settings. Either way the file starts with a UTF-8 byte order mark, so umlauts and accents arrive whole. Imports (bank statements, payroll results) read both kinds.

**E-mail** (company server): the subject and text of the e-mail for each kind of document (quote, order confirmation, invoice, credit note, payment reminder, purchase order) and each language (English, German: customers get the text in their language, else in English; JERP has a standard German text too), with placeholders that are filled in when sending: `{number}`, `{date}`, `{due_date}`, `{delivery_date}`, `{valid_until}`, `{reference}` (the customer's reference), `{total}`, `{open_amount}`, `{credit_note}`, `{reminder_level}`, `{name}` (the customer or vendor), `{customer}`, `{vendor}`, `{contact}`, `{company}`, `{sender}` and `{currency}`. Also a signature under every e-mail, whether the sender gets a copy, and the address answers go to (default: the company's e-mail address). The mail server itself is set up on the server ([server guide](../SERVER.md#-e-mail)).

**Passwords and sign-in**: the shortest password, whether passwords need upper and lower case letters and a digit, after how many days a password has to be changed (0: never), who must use [two-factor sign-in](#two-factor-sign-in) (nobody, administrators, finance and HR, or everyone), and whether people can get a password link by e-mail and for how long it works. All are off or at their mildest by default.

**Daily jobs** (company server): what the server does by itself once a day and when: bill due contracts, book depreciation on the first of the month, propose payment reminders, anonymize old rejected candidates, run material planning, plan maintenance, send the notification e-mails, expire quotations whose validity ended, anonymize contacts and leads untouched for the retention period of the sales settings, and post the recurring journal entries and deferred revenue that are due. All are off by default; see the [server guide](../SERVER.md#-daily-jobs).

### Logo, colors and documents

**Logo & colors**: **Choose logo** takes a PNG, JPEG, WebP, SVG or GIF picture. It is made smaller in your browser before it is kept (an SVG becomes a picture, so no script in it is kept), and appears instead of JERP's in the menu, on the sign-in and careers pages, as the browser tab's icon and on printed and e-mailed documents. **Show the logo in the app** and **Show the logo on documents** switch the places off one by one. **Brand color** offers a few colors with one click, or any color with the picker; buttons, links, highlights and the titles of documents take it. Dark mode uses a lighter shade of it, chosen so that text stays readable, and a note warns when white text on the color would be hard to read. The preview shows a button, a highlight, a link and a document title in it.

**Document layout**:

| Setting | Default | What it means |
| --- | --- | --- |
| **Paper** | A4 | A4 or US Letter, for printing and saving as PDF. |
| **Header** | Logo on the left | The logo and address on the left and the title on the right, or the other way round. |
| **Typeface** | Modern | Modern (sans-serif), Classic (serif) or Clean (narrow sans-serif). Only fonts every computer has, so an e-mailed document looks the same for the customer. |
| **Document titles in the brand color** | on | Off: titles such as *Invoice* in black. A color too light to read on paper is printed darker. |
| **Company details in columns at the foot** | off | The footer of sales documents in columns (address, contact, register and management, bank and tax), as on a business letter, instead of centred lines. |
| **Terms on quotations / order confirmations / invoices** | empty | Printed on every document of the kind, after the payment terms and bank details (not on reminders and credit notes). |

**Careers page**: a **header picture** behind the page's title (darkened so the text stays readable) and **About the company**, shown above the open positions. The page also shows your logo and color.

Nothing changes until you click **Save settings**. Saving refuses pictures that are not PNG, JPEG or WebP inside, a logo over 200 KB, a header picture over 600 KB, and colors that are not in the form `#1a2b3c`.

### Finance settings

The **Finance** card of Company settings. Everything has a default, so existing companies work as before until they change something.

| Setting | Default | What it means |
| --- | --- | --- |
| **Bank, cash and card accounts** | *BANK*, main bank account on 1000 | Code, name, kind (bank, cash, card, transit), currency (empty: the company's; see [Other currencies](finance.md#other-currencies)), ledger account, IBAN, BIC, CSV profile, default, active. Payments and statement lines without an account go to the default one, which is in the company's currency. Saving refuses codes used twice, more than one default, ledger accounts that are not in the chart, and a new currency for an account with payments or statement lines. |
| **Bank and card ledgers only through payments** | off | Manual journal entries may not post to bank and card accounts. Cash accounts stay open. |
| **Payment terms** | 14 days net, 30 days net, 2 % within 10 days / 30 days net | Code, name, net days, up to two discounts (% and days) and an optional text for invoices. |
| **Default payment term** | empty | The term of customers, vendors and documents without one; empty: the payment days of the Company card. |
| **Write off remainders up to** | 5.00 | Finance staff may write off open amounts up to this; above it only managers and administrators. |
| **Book the early-payment discount by itself** | on | A payment that leaves exactly the discount open settles it as discount, VAT corrected. |
| **Dunning levels** | the standard three | Days overdue, fee, interest % a year, title and letter of each reminder. **Load the standard levels** to start from them. |
| **Invoice reminder fees and interest** | off | Fees and interest of a reminder become a posted invoice to the customer. |
| **Bank statement rules** | none | Text found in a line, direction, account, tax code, and whether the rule books during the import. |
| **Settle open items on import** | off | A statement line that pays one open invoice or bill exactly settles it during the import. |
| **CSV statement profiles** | none | The columns of a bank's CSV export (numbers from 1), header lines, separator, decimal comma, day first. |
| **SEPA creditor identifier** | empty | Needed for direct debit files (pain.008). |
| **Payment runs / direct debits book the payments at once** | on | Off: the bills or invoices are paid when the bank statement shows the money. |
| **Fiscal year starts in month** | 1 (January) | The first month of the fiscal year, for the year-end closing and its checklist. |
| **Close receivables and payables on their own dates** | off | Offers closing customers and vendors separately under Financial reports → Year-end. |
| **Spread revenue over service periods** | off | Invoices with a service period longer than a month defer their revenue month by month. |
| **Recurring journal entries** | none | Name, every month / quarter / year, next date, end date, lines (*account debit credit text*, separated by semicolons), reversed next month (an accrual), active. |
| **Cash forecast** | minimum 0; delay counted up to 60 days; pessimistic: 14 days later, 25 % of overdue never collected; salaries on the last day, payroll taxes on the 10th; VAT monthly, paid 10 days after; discounts taken; orders not counted | What [Finance → Cash forecast](finance.md#cash-forecast) assumes, and the weeks it flags below the minimum cash. |
| **Planned cash items** | none | Date, description, amount (negative: money out), once / monthly / quarterly, until. Loan repayments, investments, tax prepayments, one-off receipts for the cash forecast. |
| **Fixed asset classes** | office, IT, vehicles, machinery | Code, name, useful life in months and, if they differ from the roles', the asset, accumulated depreciation and depreciation expense accounts. |
| **Accounts of the roles** | JERP's standard chart | The account JERP posts each role to (bank, receivables, payables, VAT, revenue, discounts, retained earnings …). **Use the template's accounts** maps every role to the German standard chart for small companies (1200 bank, 1400 receivables, 1600 payables, 8400 revenue …) for a chart in that numbering. A code that is not in the chart yet is added when first used. |
| **Bookings export for the tax adviser** | customers from 10000, vendors from 70000 | Where the account numbers of customers and vendors start in the export, and the adviser's and the company's numbers in its header. |

Closed fiscal years are listed at the end of the card. See [Finance and accounting](finance.md#bank-reconciliation) for how they are used.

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
| **Invoice sales orders** | what is delivered | *What is delivered*: each invoice takes what was delivered and not invoiced yet. *What is ordered*: the whole order is invoiced at once, also before delivery. See [Deliveries in parts](sales-and-crm.md#deliveries-in-parts-and-back-orders). |
| **Over-delivery allowed (%)** | 0 | How much more than ordered may be delivered. |
| **Over-receipt allowed (%)** | 0 | How much more than ordered may be received from a vendor. |
| **Bills: more than received allowed (%)** | 0 | How much more than received a vendor bill of a purchase order may charge. |
| **Bills: price difference allowed without approval (%)** | 5 | A bill whose prices differ more from the order needs **Approve price difference** before it is posted. See [Vendor bills](purchasing-inventory-manufacturing.md#vendor-bills-and-the-three-way-match). |
| **When stock is not available** | warn | What happens when a sales order is confirmed and its goods are reserved for other orders or not in stock: *warn*, *refuse*, or *do not check*. |
| **Share landed costs** | by value | The default for new bills with landed costs: by the value or by the quantity of the goods. |
| **No moves during a stock count** | on | While a [stock count](purchasing-inventory-manufacturing.md#stock-counts) is open, goods do not move in its warehouse. |
| **Receive goods into quarantine until inspected** | off | Received goods wait in the bin *QUARANTINE* until their incoming inspection passes. |
| **Warn about lots expiring within (days)** | 30 | Lots expiring this soon are listed on **Stock levels**. |

Stock is always valued at the moving average cost.

### Approval limits

Under **Company settings → Approval limits**, set stricter rules for large expenses and purchase requests. The list is empty at first: everyone who may approve can then approve any amount. Click **Add limit** and choose:

- **For**: expenses or purchase requests.
- **Above**: the rule applies to amounts above this one. For purchase requests the total with tax counts. If several limits apply, the highest counts.
- **Approved by**: the role that has to approve. An administrator can always stand in.
- **and a second person**: two different people have to approve, in any order, one of them with the chosen role. The request stays open after the first approval, and nothing is booked yet. Changing or rejecting it ends the first approval.

For example: expenses above 1,000 by a manager, and above 10,000 by an administrator and a second person.

Posting invoices and registering payments is always up to roles with access to finance (accountants, managers and administrators).

### People

The **People** cards set how time off, working time, leavers, certificates and travel expenses work. Data from before these settings loads unchanged: with the defaults, no public holidays are counted and every employee works Monday to Friday.

| Setting | Default | What it means |
| --- | --- | --- |
| **Public holidays** | none | The region whose public holidays are days off: Germany (each state), Austria, Switzerland, England & Wales, Scotland, Northern Ireland, United States. The holidays of the current year are listed below the field. Employees can have their own region. See [Holiday calendar](people-and-recruiting.md#holiday-calendar). |
| **Usual hours per week** | 40 | Full-time hours; an employee's own hours replace them. Used for overtime and time off in lieu. |
| **Working days** | 12345 | Weekday numbers, 1 = Monday … 7 = Sunday. Leave days are counted on these days only. |
| **Sick note needed after** | 3 | Calendar days of sick leave without a sick note; longer requests are flagged until one is attached. |
| **Leave policies** | Vacation: the contract's days, all on 1 January, at most 5 days carried over until 03-31 | One line per type of leave: days per year, yearly or monthly accrual, carry-over and expiry, and whether the balance may run into minus. See [Time off](people-and-recruiting.md#time-off). |
| **Working time is recorded as** | Not recorded | Hours per day, or start and end times with breaks. See [Working time](people-and-recruiting.md#working-time-and-overtime). |
| **Overtime counted from** | the first entry | A date from which overtime is counted. |
| **Time off in lieu may run into minus** | off | On: time off in lieu is approved without overtime to take it from. |
| **Vacation left on the last day is** | Paid out | Paid with the last salary, or to be taken before leaving. Each termination can say otherwise. |
| **Offboarding checklist** | six steps | One task per line when a termination is recorded. |
| **Sign-ins end after the last working day** | on | A leaver's user can no longer sign in after the last working day. |
| **Warn this many days before a certificate runs out** | 60 | For the dashboard and **Training & certificates**. |
| **Certificates required per job title** | empty | One line per job title: `Job title: certificate, certificate`. |
| **Mileage rate** | 0.30 | Amount per km for mileage claims. |
| **Per diem rates** | Domestic = 28 / 14 | One line per country: `Country = full day / partial day`. |
| **Receipts are required** / **above** | off / 25 | Expense claims with a receipt above the amount are approved only with the receipt attached. |
| **Reclaim the VAT of expenses** | off | The VAT entered on a claim is booked as input VAT and the expense net. |
| **Self-service for all employees** | on | Every user linked to an employee gets **My HR**: their own payslips, certificates and contact details, whatever their role. Off: only roles with Human resources keep their own records. See [My HR](people-and-recruiting.md#my-hr-self-service). |
| **Request time off** / **File expense claims** / **Record working time** | on | What self-service covers besides payslips, certificates and contact details. |

### Fields of your own

Every company keeps a few things JERP has no field for: a customer's loyalty tier, an employee's shirt size, a project's internal code. Under **Company settings → Fields of your own**, choose the kind of record (customers, contacts, leads, deals, orders, products, employees, projects and most others) and click **Add field**:

| Setting | What it means |
| --- | --- |
| **Label** | The field's name in forms, lists, files and the history. It cannot be the name of a field the record already has. |
| **Type** | Text, long text, number, amount of money, date, yes / no, one choice, several choices, or a link to another record (choose which kind). |
| **Choices** | For the two choice types: one per line. |
| **Default for new records** | Filled in when a record is created; several choices separated by commas. |
| **Help text** | Shown below the field in the form. |
| **Required** | New records need a value, and a value once given cannot be emptied. Records from before keep working. |
| **Column in lists** | The list shows it as a column, and gets a filter for choice and yes / no fields. |
| **Only these roles** | None ticked: everybody who sees the record sees the field. Ticked: only those roles (and administrators) see and change it; for example **HR** for a field of employees. Other roles do not get the field at all: not its values in lists, exports, reports or the history, and not even its label or choices. |

The fields appear in the record's form after its own fields, in the order you set with the arrows. Lists can search them and export them, the [report builder](projects-and-tools.md#report-builder) can show, group and filter by them, and every change is in the record's history.

**Importing**: a column of the file named like the field's label fills it, the same way as the record's own columns: choices are matched without regard to case, dates and numbers are read as in the rest of the file, and an empty cell keeps what is stored. A row with a value that is not one of the choices, or without a required field, is named in the check.

A field keeps its name in the data once it is saved, so you can change its label later. A field whose records have values cannot be removed and its type cannot change (except between text and long text, or number and amount): tick **Archived** instead. It then disappears from forms and lists, and its values are kept. Click **Save settings** to apply the changes.

### Workflow rules

Rules of your own make JERP act by itself: *when* something happens to a record, *if* its conditions hold, *then* it does what you chose. Under **Company settings → Workflow rules**, click **Add rule** and build it from the dropdowns (no code):

| Part | What you choose |
| --- | --- |
| **When a record of** | The kind of record the rule watches: orders, invoices, customers, leads, cases, employees, certificates and most others. |
| **…** | What starts it: the record **is created**, **is changed**, **has a field changed** (to a value, or to anything), **has its status changed to** a status (chosen from the statuses that kind of record has), **has a date coming up** (a number of days before a date field, e.g. a certificate's *Valid until*), or **has a date passed** (a number of days after it). |
| **If** | Conditions, all or any of them: a field, a comparison (=, ≠, >, <, contains, is empty, is not empty) and a value. Fields of your own count, and so do the fields of a linked record (e.g. *Customer → Country*), the total and net total of orders, invoices and bills, and *Customer or vendor abroad*. Amounts are in the company's currency, whatever the document's currency. |
| **Then** | One or more actions: **Notify** the record's owner, a user or everyone with a role (in the bell, and in the daily e-mail of whoever chose it); **Create a to-do** for them, due a number of days later; **Set a field** to a value; **Send an e-mail** to them or to the record's contact (an e-mail to the contact fills in only the record's own fields, never fields of linked records or fields of your own kept to some roles); **Add a comment** to the record. |

Titles, texts and e-mails can name the record's fields in braces: `{number}`, `{customer_id.name}`, `{valid_until}`; `{record}` is the record's name and `{today}` the date. A date to set can be `today` or `today+7`.

For example: *when a sales order has its status changed to Confirmed, if Total > 50000 and Customer → Country ≠ Germany, then create a to-do for everyone with the role Warehouse, due in 2 days, and notify the managers*. Or: *30 days before Valid until of a certificate, notify HR and create a to-do for its holder*.

- **Part of the change.** A rule runs right after the change that starts it, in the same step: it is saved with it, and if the change is taken back, so is what the rule did. What a rule does is in the audit log (by *system*, naming the rule and its version).
- **Never in the way.** A rule that fails (e.g. the record has no owner to notify) does nothing at all, and the change that started it goes through. The rule log says why.
- **No chains.** Rules do not start other rules, nor themselves again: they see only what the change itself did, and act on each record once.
- **Only plain fields.** Rules never set amounts, statuses, numbers, currencies or taxes, nor anything of the books, payroll, users or stock moves; nor do they read pay or bank details. A rule that tries is refused when you save it. Statuses change through the record's own buttons, with their checks.
- **Dates once a day.** Rules that wait for a date are checked once a day: by the company server with its [daily jobs](#server-console), and in the desktop app when an administrator opens it on a new day. **Run date rules now** checks them at once. Each record is acted on once per date; a date that passed is still caught up to a week late.
- **E-mails** are sent by a company server with e-mail set up; the desktop app does not send them.
- **Test on this record** shows, without changing anything, whether the conditions hold for a record you pick and what the rule would do.
- **Versions and the log.** Every saved change of a rule gives it a new version. The **Rule log** below the rules shows the newest 200 entries: which rule (and version) did what to which record, and why a rule failed. Only administrators see the rules and the log. Switch a rule off with its switch to keep it without it running.
- **Statuses.** A status trigger offers the real statuses of the record kind. Saving a rule with another status is refused.
- **Kept apart from the settings.** The rule log, the notices and the dates acted on are stored on their own, not with the company settings. A rule that runs does not save the settings again, so it never clashes with an administrator saving them. Older data is moved over when it is opened.

## Data & backup

<img src="../icons/data.svg" width="32" align="left"/>

<img src="../screenshots/data.png" alt="Data and backup page" width="100%"/>

- **Storage** shows where your data is kept on this device.
- **Bring your data over** imports customers, vendors, products with opening stock, employees, accounts, opening balances, open invoices and bills, contacts, leads and opportunities from CSV files, for example from your previous system. Every file is checked row by row first. See [Bringing your data over](getting-started.md#bringing-your-data-over).
- **Export backup** downloads everything as one JSON file (administrators only). Keep it somewhere safe. The desktop app stores your data in a database (`jerp.sqlite`); the backup file is the portable copy you can import on any device.
- **Import backup** replaces the current data with a backup after you confirm.
- **Posted books are protected.** Once the books hold posted entries, **Start fresh**, **Reset demo company** and **Import backup** ask you to type the company name (*DELETE* when it has none) before they replace them. The untouched demo company needs no name typed; neither does any company when **Company settings → Start fresh, demo reset and restore without typing the company name** is on. **Restore** in the Server console has its own confirmation and always writes a safety backup first.
- **Reset demo company** loads the demo data again.
- **Start fresh** removes all business records, all other users (in the demo, those with the password *demo*) and the company settings, including the demo company's details and bank account. Only your own account is kept. JERP then asks for your company's name, address, VAT ID, bank account (IBAN and BIC) and currency, and for a new password for your account, before anything else.
- **Safety copies.** Before **Import backup**, **Reset demo company** or **Start fresh** replaces your data in the desktop or mobile app, JERP saves the data from before to the `safety-copies` folder next to `jerp.sqlite`. It keeps the last 5. The message after the action names the file, and **Import backup** brings it back. On a company server, the server does the same: before **Import backup**, **Reset demo company**, **Start fresh** or **Restore** in the [Server console](#server-console), it writes a backup of the data from before (listed in the Server console as *Before import*, *Before demo reset*, *Before start fresh* or *Before restore*). The message after the action names it. If that backup cannot be written, nothing is replaced.
- A backup is checked before it replaces anything. A backup with broken links or impossible values is refused, and your current data stays as it was.

**Working as a team (company server).** When your company runs the JERP server (see the [company server administrator guide](../SERVER.md)), everyone opens JERP in the browser (or in the [connected app](#connect-the-app-to-the-company-server)) and works on the same data. The bottom of the sidebar says **Company server**. Colleagues' changes appear on your screen within about 15 seconds, or as soon as you switch back to the JERP window. If you save a record that a colleague changed after you opened it, JERP does not overwrite their work: close the panel, open the record again to see their changes, and make yours.

### Connect the app to the company server

The desktop app (Windows, macOS, Linux) and the mobile app (Android, iOS) can work on the company server's data instead of their own. An administrator sets this up once on each device:

1. Sign in to the app's own data as an administrator (on a new installation: *admin* / *admin*). Only administrators see **Data & backup**, and the app refuses to connect for any other role.
2. On **Data & backup**, under **Company server**, enter the server's address (for example `https://jerp.example.com`, or `http://jerp.company.local:8080` on a trusted network) and click **Connect**. If nothing answers there, JERP says so and nothing changes.
3. The app remembers the address and shows the server's sign-in page. Everyone signs in with their own account on the server, with the rights of their role there.

From then on the app opens the server every time it starts. If the server cannot be reached, the app opens this device's own data and says so, and tries the server again next time. In the app the server's pages work exactly like in a browser: they cannot reach the device's own data or files.

To go back, click **Use this device's data instead** on the sign-in screen or **This device's data** at the bottom of the sidebar. The app forgets the server's address (anyone using the device can do this) and opens the device's own data, which is kept as it was. To use the server again, an administrator connects again.

On phones and tablets, use the server's `https://` address: Android and iOS may refuse to open unencrypted `http://` pages in the app.

## Audit log

Every change, with time, user and description. Use it to answer "who changed this, and when?" A save also notes which fields it changed, from what to what.

**History of a record.** Every record's panel has **History** at the bottom: **Show history** lists who changed it and when, with the fields each save changed (old → new). Values you may not see stay hidden there too: someone without access to payroll sees that a salary changed, not the amounts. On a company server the history goes back to the very first change; elsewhere it covers the newest 5,000 changes the app keeps.

Changes made by the company server itself (its [daily jobs](../SERVER.md#-daily-jobs), a password chosen with a link from an e-mail) are listed under the user `system` or the person concerned.

## Notifications

The bell at the top shows what waits for you: requests to approve (time off, expenses, purchase requests, offers, hours), decisions on your own requests, tasks, cases, leads and to-dos assigned to you, overdue invoices (finance), contracts and offers that run out soon and last working days (for those who handle them), your upcoming interviews, and reminders of calls and meetings you own or attend, and of your quotations that run out within 3 days. Each one opens its record; **Mark all read** clears the count.

Notices of your company's [workflow rules](#workflow-rules) appear here too, as *From workflow rules*.

Everybody chooses for each kind (account menu → **Notifications**): **In the app**, **In the app and daily e-mail** (a company server with e-mail and the *Daily notification e-mails* job), or **Off**. You only ever hear about records you may open.

## Two-factor sign-in

On a company server, everybody can protect their account with a second step (account menu → **Two-factor sign-in**): scan the QR code with an authenticator app on your phone, enter the 6-digit code it shows, and keep the 10 **recovery codes** somewhere safe; each works once if the phone is lost. From then on, signing in asks for the current code after the password. Switching it off needs a code too. When the company requires it for your role (**Company settings → Passwords and sign-in**), you are asked to set it up before you can change anything, and you cannot switch it off. An administrator resets it for someone who lost their phone in the [Server console](#server-console).

## Single sign-on

When your IT administrator has connected the company server to the company's identity provider, the sign-in page shows **Sign in with …** (the provider's name). Click it, sign in at the provider as usual, and you come back to JERP signed in; if you set up [two-factor sign-in](#two-factor-sign-in) in JERP and the provider did not already ask for a second step, JERP asks for your code. Depending on the setup, only administrators (or nobody) may still sign in with a password. Signing out of JERP does not sign you out of the provider. The provider may also create and switch off accounts by itself (*provisioning*): such changes appear in the [audit log](#audit-log) by *scim*, and a switched-off account can no longer sign in either way. How to set it up: [server guide](../SERVER.md#single-sign-on-openid-connect).

## Sending documents by e-mail

On a company server with e-mail set up, quotes, order confirmations, invoices, credit notes, payment reminders and purchase orders have an **E-mail** action (**E-mail invoice**, **E-mail quote** …). JERP fills in the recipient (the customer's or main contact's address, or the vendor's), the subject and the text from the company's templates; change them as needed, add a copy address and click **Send**. The document is attached as a page that opens in any browser and prints or saves as PDF like the printout. The e-mail is noted on the document and, for customers, as an *E-mail* activity. Drafts cannot be sent, and a reminder only for an overdue invoice. In the desktop app and the browser-only edition the same action helps you print the document and open your own e-mail program with the text.

## Data integrity

**Administration → Data integrity** (administrators, managers and accountants) checks that everything adds up. It looks at 15 areas:

- the ledger, receivables, payables, inventory value, payroll, VAT and fixed assets;
- sales and returns, purchasing, contracts, and HR and leave;
- links between documents, duplicate records, dates, and the audit log.

<img src="../screenshots/integrity.png" alt="Data integrity with one card per area" width="100%"/>

How to use it:

- **Run full check** checks everything again. The header shows when the last check ran. A check only reads your data; it never changes anything.
- Each area card shows **✓ Healthy**, or how many **critical** findings, **warnings** and notes it has. Click a card to list only that area's findings.
- Each finding names the record (click it to open the record), what was **expected**, what was **actual**, and a **suggestion** for fixing it. A suspected duplicate customer, vendor, contact or lead has a **Merge** button that merges it into the earlier record (see [Duplicates](sales-and-crm.md#duplicates)). Fix a finding with a normal correction, for example a reversal and a new entry. Never edit the data directly.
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
- **E-mail**: whether a mail server is set up, the latest e-mails with their state (*queued*, *sent*, *failed*) and error, **Send again** and **Delete**, and a test e-mail to any address.
- **Daily jobs**: when they run next, and for each job whether it is on, its last run and result, and **Run now**.
- **API tokens**: tokens for other programs (a web shop, a reporting tool), each acting as one user, read-only or not. The token is shown once when created; **Revoke** stops it at once. See [Connecting other systems](../SERVER.md#-connecting-other-systems).
- **Webhooks**: addresses of other programs that are told when something happens (an invoice posted, an order confirmed …), with the latest deliveries, **Test** and **Delete**.
- **Two-factor sign-in**: who uses it, and **Reset** for someone who lost their phone (make sure it is really them first).
- **Single sign-on**: whether it is on, its settings, **Test the provider**, the last sign-in and the last error, the log of sign-ins and provisioning, and the **SCIM tokens** the identity provider uses to create and switch off accounts (shown once when created; **Revoke** stops one at once).
- **Recent events** and the server's **Settings**, which are read-only because they are set on the server.

The page refreshes every 10 seconds.

---

← [Projects, calendar and approvals](projects-and-tools.md) · [Contents](../GUIDE.md) · [Troubleshooting](troubleshooting.md) →
