<div align="center">

<img src="icons/logo-128.png" width="72" alt="JERP" />

# JERP user guide

Step-by-step help for everyday tasks. Try each step with the demo company before you use your own data.

<p>
<a href="../README.md"><img src="buttons/tab-overview.svg" height="36" alt="Overview"/></a>&nbsp;
<a href="GUIDE.md"><img src="buttons/tab-user-guide-active.svg" height="36" alt="User guide (this page)"/></a>&nbsp;
<a href="SERVER.md"><img src="buttons/tab-server-guide.svg" height="36" alt="Server guide"/></a>
</p>

</div>

## Contents

1. [Getting around](#1-getting-around)
2. [CRM: from lead to won deal](#2-crm-from-lead-to-won-deal)
3. [Sales orders: from quote to cash](#3-sales-orders-from-quote-to-cash)
4. [Customer service](#4-customer-service)
5. [Purchasing: from order to payment](#5-purchasing-from-order-to-payment)
6. [Inventory](#6-inventory)
7. [Manufacturing](#7-manufacturing)
8. [Finance & accounting](#8-finance--accounting)
9. [People & payroll](#9-people--payroll)
10. [Recruiting](#10-recruiting)
11. [Projects](#11-projects)
12. [Administration](#12-administration)
13. [Calendar, approvals, report builder & comments](#13-calendar-approvals-report-builder--comments)
14. [Tips & keyboard shortcuts](#14-tips--keyboard-shortcuts)
15. [Troubleshooting](#15-troubleshooting)

**Find a feature quickly**

| I want to… | Go to |
|---|---|
| reconcile the bank account | [8 → Bank reconciliation](#bank-reconciliation) |
| send a payment reminder | [8 → Payment reminders](#payment-reminders-dunning) |
| plan a budget, file VAT | [8 → Budgets](#budgets) · [8 → Reports](#reports) |
| give a customer special prices | [3 → Price lists](#price-lists) |
| take goods back, credit or refund them | [3 → Returns and credit notes](#returns-and-credit-notes) |
| bill a subscription or service contract | [3 → Contracts and subscriptions](#contracts-and-subscriptions) |
| set sales targets | [2 → Sales quotas](#sales-quotas) |
| write help articles for support | [4 → Knowledge base](#knowledge-base) |
| ask for something to be bought | [5 → Purchase requests](#purchase-requests-and-approval) |
| find out what to buy or make | [7 → Material planning](#material-planning-mrp) |
| record a quality check | [7 → Quality inspections](#quality-inspections) |
| service machines | [7 → Plant maintenance](#plant-maintenance) |
| review an employee | [9 → Performance reviews](#performance-reviews) |
| ask applicants screening questions | [10 → Screening questions](#screening-questions) |
| rate interviews with a scorecard | [10 → Interviews and scorecards](#interviews-and-scorecards) |
| make and approve a job offer | [10 → Offers](#offers) |
| e-mail a candidate from a template | [10 → E-mail templates](#e-mail-templates) |
| delete old applicant data | [10 → Candidate privacy](#candidate-privacy) |
| see time to hire and best sources | [10 → Recruiting reports](#recruiting-reports) |
| invoice project hours | [11 → Invoice project time](#invoice-project-time) |
| back up my data, or get it back after an import or reset | [12 → Data & backup](#data--backup) |
| check that the books and records add up | [12 → Data integrity](#data-integrity) |
| see who is signed in, make or restore a server backup | [12 → Server console](#server-console) |

> The pictures in this guide are taken from the app with the demo company. Your screen may differ slightly depending on window size, theme and role.

---

## 1. Getting around

<img src="screenshots/login.png" alt="Sign-in screen" width="100%"/>

### Sign in

1. Start JERP. In the web edition, open the site address.
2. Type your **username** and **password**, then click **Sign in**.
   With the demo company, click one of the **demo account** chips to fill in the details.
3. To sign out, click your name in the top-right corner, then **Sign out**. The web edition remembers you until you sign out; the desktop and mobile apps ask for your password each time they start.

### The screen

<img src="screenshots/dashboard.png" alt="Dashboard" width="100%"/>

| Area | What it does |
|---|---|
| **Sidebar** (left) | All modules, grouped as Overview, Sales & CRM, Service, Purchasing, Inventory, Manufacturing, Maintenance, Finance, People and so on. You see only what your role allows. Red numbers show items waiting for you: your activities due today, new leads, overdue cases, approvals, bank lines to reconcile, contract periods to bill, overdue maintenance. On phones, open it with the ☰ button. |
| **Search** (top) | Finds accounts, contacts, deals, cases, contracts, articles, equipment, invoices, products, people and more. Press <kbd>Ctrl</kbd>+<kbd>K</kbd>, <kbd>⌘</kbd>+<kbd>K</kbd> or <kbd>/</kbd>. |
| **🌙 / ☀️** (top right) | Switches between light and dark theme. |
| **Dashboard** | Key figures (weighted pipeline, won this year, open cases, activities due today), a revenue chart, the sales pipeline, items that need attention (overdue invoices, low stock, approvals, bank lines, contracts ending, overdue maintenance), upcoming interviews and headcount. Click a card to jump to the details. |

### Lists

Every module uses the same list layout:

- **Search box:** filters as you type.
- **Chips** (All, Draft, Posted…): show one status only. The number shows how many records have it.
- **Mine** chip (CRM lists and boards): shows only the records you own.
- **Column headers:** click to sort, click again to reverse.
- **Export CSV:** downloads the filtered list for Excel or LibreOffice.
- **New** (top right): creates a record.

### The side panel

Click any row to open it in the side panel on the right.

- Change the fields and click **Save**. Required fields are marked with `*`.
- The buttons at the bottom change with the record's status. For example, a draft invoice shows **Post**, and a posted invoice shows **Register payment**.
- **Posted documents are locked.** To correct one, use **Cancel**, which posts a reversal, and create a new document.
- Below the fields you find related information (for example the invoices of a contract or the history of a machine) and a **Comments** box: see [chapter 13](#comments).
- Press <kbd>Esc</kbd> or click ✕ to close the panel.

---

## 2. CRM: from lead to won deal

<img src="icons/crm.svg" width="40" align="right"/>

JERP's CRM follows the classic sales model. A **lead** is someone who might buy but is not yet qualified. When they are qualified, you **convert** the lead into an **account** (the company), a **contact** (the person) and an **opportunity** (the deal). You work the deal through its stages, send a quote, and the deal is won when the customer confirms.

```text
Lead ──Convert──▶ Account + Contact + Opportunity ──Create quote──▶ Quote ──Confirm order──▶ Deal won
```

Every CRM record has an **owner**. New records belong to you unless you choose someone else. Click the **Mine** chip to see only your own.

### Leads

1. Open **Leads** and click **New**. Enter the name and/or company, e-mail, phone, source, rating (*Hot*, *Warm*, *Cold*) and the estimated value.
2. The **score** (0–100) is calculated for you: rating, source, how complete the details are, the estimated value and how often you have been in touch. Work the highest scores first.
3. Use the buttons on the lead to track progress: **Start working**, then either **Convert** or **Disqualify**. *Nurturing* (via the status field) is for leads that are not ready yet.
4. Click **Convert** when the lead is qualified. JERP:
   - creates the **account**, or reuses one with the same company name,
   - adds the person as a **contact**, or reuses an existing contact with the same e-mail,
   - opens an **opportunity** in *Qualification* with the lead's estimated value, closing in 30 days,
   - moves the lead's activities to the new records and locks the lead. Use **Open opportunity** or **Open account** to continue.

> JERP warns you if another open lead or a contact already uses the same e-mail address, so you do not create duplicates.

### Opportunities

<img src="screenshots/opportunities.png" alt="Opportunity board" width="100%"/>

1. Open **Opportunities**. Deals are shown as cards in stages: *Prospecting → Qualification → Needs analysis → Proposal → Negotiation → Closed won / Closed lost*.
2. **Drag a card** to another stage. The probability changes with the stage (10 %, 20 %, 40 %, 60 %, 80 %, 100 %). You can overwrite it on the deal. A red card is past its close date.
3. Open a deal to set the amount, close date, contact, next step and campaign. Add **products** if you like: the amount then follows the product lines.
4. The panel shows the **weighted amount** (amount × probability) and the **forecast category**: *Pipeline*, *Best case* (Proposal), *Commit* (Negotiation), *Closed*.
5. Click **Create quote**. JERP creates a quotation under **Quotes & orders** with the deal's products, or one line with the deal amount, and moves the deal to *Proposal*.
6. When the customer accepts, open the quote (**Open quote**) and click **Confirm order**. The deal is marked **Closed won** automatically. Use **Lost** if the customer says no and note the lost reason.

Use the **All owners** list above the board to see one salesperson's deals, or switch to the **List** view.

### Accounts and contacts

<img src="screenshots/account.png" alt="Account 360° view" width="100%"/>

- **Accounts** are the companies you sell to. Opening one shows the **360° view**: open pipeline, won revenue, open balance, its contacts, open deals, open cases, invoices and orders, and the full activity timeline.
- The buttons at the bottom start the next step with the account filled in: **New opportunity**, **New contact**, **New case**, **New quote**, **New invoice**.
- **Contacts** are the people at an account: job title, e-mail, phone, department, *primary contact* and *e-mail opt-out*. From a contact click **New opportunity** or **New case**.

### Activities

Calls, e-mails, meetings, to-dos and notes can be attached to any lead, contact, account, opportunity or case. They also show up on the account the record belongs to.

**Log from any record.** Every lead, contact, account, opportunity and case has an **Activity** section:

1. Choose the type: **Call**, **Email**, **Meeting**, **To-do** or **Note**.
2. Write a few words and pick the date.
3. Click **Log**. Tick the box next to an activity to mark it done. Untick it to reopen.

**Plan your day.** Open **Activities** to see your agenda: **Overdue**, **Today** and **Next 7 days**. Use **Log a call**, **Schedule meeting** or **New to-do** at the top, and tick items off as you go. Switch **Mine / Everyone** to see the whole team. The full list is below the agenda.

### Campaigns

1. **Campaigns → New**: name, type (e-mail, event, webinar, advertising, social, referral), dates, budget, actual cost and expected revenue.
2. Link leads and opportunities to the campaign with their **Campaign** field, or click **New lead** on the campaign.
3. The campaign shows its **leads**, **won revenue** and **ROI**: won revenue compared with the actual cost.

### Sales forecast

Open **Sales forecast** and choose **3**, **6** or **12** months.

- **Key figures:** open pipeline, weighted pipeline, won this year, win rate, open leads and open cases.
- **Forecast by close month:** stacked bars for *Closed*, *Commit*, *Best case* and *Pipeline*. The dots show the weighted amount of the open deals. Open deals that are past their close date are counted in the current month.
- **Pipeline by stage**, a **forecast table** with totals, results **by owner** and **lead sources**.
- **Quota attainment:** each salesperson's won amount against their target (see below).

### Sales quotas

1. **Sales quotas → New**: choose the salesperson, the year and the quarter (or *0* for the whole year), and enter the target amount.
2. The **Won** and **Attainment** columns update by themselves from opportunities that the person owns and closed as *won* in that period.
3. The **Sales forecast** page shows all quotas of the current year as bars: green at 100 % or more, blue from 60 %, amber below.

---

## 3. Sales orders: from quote to cash

<img src="icons/sales.svg" width="40" align="right"/>

### Quote → order → delivery → invoice

| Step | Where | Button | What happens |
|---|---|---|---|
| 1 | **Quotes & orders → New**, or **Create quote** on an opportunity | **Save** | Pick the customer and add lines. The product fills in its price and tax. The status is *Quotation*. |
| 2 | open the quotation | **Confirm order** | The status becomes *Confirmed*. If the quote came from an opportunity, the deal is marked *Closed won*. |
| 3 | open the order | **Deliver** | Stock leaves the warehouse and the cost of goods sold is booked. JERP warns you if stock is short. |
| 4 | open the order | **Create invoice** | A draft invoice is created with the same lines. |
| 5 | open the invoice | **Post** | The invoice gets its number and the journal entry is booked: receivables against revenue and VAT. |
| 6 | open the invoice | **Register payment** | Enter the amount, date and method. Partial payments are allowed. |

> **Shortcut:** on an account, click **New quote** or **New invoice** and the customer is filled in for you. On an order that came from a deal, **Open opportunity** takes you back to it.

### Print or e-mail an invoice

Open the invoice and click **Print**. A clean A4 document opens with your company details, which you set under **Company settings**. Choose *Save as PDF* in the print dialog to attach it to an e-mail.

### Price lists

<img src="icons/sales.svg" width="32" align="right"/>

Give key customers their own prices.

1. **Price lists → New**: name, validity dates (optional) and a **general discount %** that applies to every product without its own line.
2. Add lines for special products: product, **unit price** (leave 0 to keep the normal price), **discount %** and **minimum quantity**. Add several lines for the same product to create volume breaks, for example 10 % from 1 piece and 15 % from 50 pieces.
3. Open the customer and choose the price list in **Price list**.

When you pick a product on a quote, order or invoice for that customer, the price and discount come from the price list. Lines you leave at price 0 are also priced when you save.

### Returns and credit notes

<img src="icons/returns.svg" width="32" align="right"/>

1. **Returns → New**, or **New return** on a posted invoice or an account. Choose the customer, the original invoice, the warehouse and the returned lines, and write the reason. With an invoice, each returned line must be on that invoice, and JERP takes the price, discount and VAT from the invoice. You can return at most what the invoice sold, minus earlier returns: JERP tells you how much is left.
2. **Receive goods** when the parcel arrives. Products go back into stock at their current cost, and the value is booked back from cost of goods sold to inventory.
<img src="screenshots/returns.png" alt="A credited customer return in its side panel" width="100%"/>

3. **Issue credit note.** The credit first settles what the invoice still has open (its status follows: *Partial* or *Paid*). Whatever is left becomes the customer's **credit** (account 2150 *Customer credits*). No money leaves the bank at this point. Returns of services only can be credited right away. A return without an invoice is an exception: only a manager or administrator can credit it.
   *Example:* invoice 1,000, the customer paid 800, goods worth 300 come back: 200 settles the invoice (now *Paid*), and 100 is kept as customer credit.
4. **Refund to customer** (managers and administrators) pays the customer credit back from the bank, once. Use it only when the customer wants the money rather than the credit.
5. **Print credit note** gives a printable credit note for the customer.

### Contracts and subscriptions

<img src="icons/contracts.svg" width="32" align="right"/>

<img src="screenshots/contracts.png" alt="Contracts page with recurring revenue" width="100%"/>

Use contracts for anything you bill again and again: software subscriptions, maintenance agreements, support plans.

1. **Contracts → New**, or **New contract** on an account: customer, type, start date, term in months, **billing cycle** (monthly, quarterly, yearly), **amount per billing period** and VAT rate. Tick **Auto renew** if the contract continues by itself.
2. Click **Activate**.
3. Click **Bill due periods** on the Contracts page (on a contract the button is called **Bill all due contracts**, because it bills every contract). JERP creates and posts one invoice for every period that has started and has not been billed yet, and moves the **Billed until** date. Running it again the same day bills nothing twice.
4. At the end date, contracts with *Auto renew* extend by one term; the others become *Expired*. **Renew** extends a contract by hand.

The Contracts page shows **monthly recurring revenue (MRR)**, the yearly value, the periods waiting to be billed and contracts ending within 30 days without renewal. The sidebar number next to **Contracts** counts the periods to bill.

---

## 4. Customer service

<img src="icons/service.svg" width="40" align="right"/>

**Cases** are customer questions and problems: a faulty product, a delivery issue, a how-to question.

1. **Cases → New**, or **New case** on an account or contact. Enter the subject, account or contact, product, priority and origin (e-mail, phone, web, chat, in person). Choosing a contact fills in the account.
2. JERP sets the **due date** from the priority: *Urgent* 1 day, *High* 2 days, *Medium* 3 days, *Low* 5 days. If you change the priority, the due date is calculated again.
3. Work the case on the **board**: *New → Working → Waiting → Resolved → Closed*. Drag the card, or use **Start working**, **Waiting on customer**, **Resolve** and **Close**. **Reopen** brings a case back.
4. Write the **resolution** before you resolve. The panel shows whether the case was resolved within the service level.
5. Log calls and e-mails with the customer in the case's **Activity** section. They appear on the account's timeline too.

Overdue cases are marked red on the board, counted next to **Cases** in the sidebar and listed under *Needs attention* on the dashboard.

> The **Support** role sees cases, the CRM and activities. It does not see finance, HR or purchasing.

### Knowledge base

<img src="icons/knowledge.svg" width="32" align="right"/>

1. **Knowledge base → New**: title, category, keywords, related product and the article text. New articles are *Draft*.
2. Set the status to **Published** when the article is ready. *Archived* articles stay for reference but are no longer suggested.
3. When you open a case, **Suggested articles** lists published articles whose title, keywords or product match the case. Click one to read it and send the answer to the customer.

---

## 5. Purchasing: from order to payment

<img src="icons/purchasing.svg" width="40" align="right"/>

### Purchase requests and approval

Anyone can ask for something to be bought; a buyer turns approved requests into orders.

1. **Purchase requests → New**: what you need (lines), when you need it, the reason and optionally a vendor. Click **Submit for approval**.
2. A manager, buyer or accountant sees it in **Approvals** (and on the dashboard) and clicks **Approve** or **Reject**. A rejected request can be changed and submitted again.
3. The buyer opens the approved request and clicks **Create purchase order**. JERP uses the chosen vendor, or the product's preferred or last vendor, and fills in missing prices from the product cost. The request becomes *Ordered* and links to the new order.

### From order to payment

1. **Vendors → New**: add the supplier with payment terms. You can also open a vendor and click **New purchase order**.
2. **Purchase orders → New**: choose the vendor, the warehouse and the lines, then click **Save**. The status is *Draft*.
3. Click **Send to vendor**. The status becomes *Ordered*.
4. When the goods arrive, click **Receive goods**. Stock goes up, the moving-average cost is updated, and the value is booked against the *GR/IR clearing* account. Click **New inspection** to record an incoming quality check.
5. When the supplier's invoice arrives, click **Create bill**. Check it under **Vendor bills** and click **Post**.
6. To pay, open the bill and click **Pay bill**.

Bills for things that are not stock, such as rent or utilities, can be entered directly under **Vendor bills → New** with an expense account on each line.

---

## 6. Inventory

<img src="icons/inventory.svg" width="40" align="right"/>

| Page | Use it to… |
|---|---|
| **Products** | Create items (*Stockable*, *Consumable* or *Service*) with SKU, prices, tax rate, reorder level, **preferred vendor** and **lead time** (used by material planning). |
| **Stock levels** | See quantity and value per product and warehouse. Tick **Only items to reorder** to see what is low. Click **Adjust** to correct a count. |
| **Stock moves** | The full stock ledger: receipts, deliveries, transfers, production and adjustments. |
| **Warehouses** | Add locations. To move stock between them, record a negative quantity in the source warehouse and the same positive quantity in the target. |

**Stock count:** on **Stock levels**, click **Adjust** next to a product. Choose the warehouse, enter the difference between the counted and the shown quantity (for example `-3` if three are missing), and save. The value of the difference is booked to *Inventory adjustments*.

---

## 7. Manufacturing

<img src="icons/manufacturing.svg" width="40" align="right"/>

1. **Bills of materials → New**: choose the finished product, the quantity produced, and the components with their quantities.
2. Open the BOM and click **New work order**, or use **Work orders → New**. Enter how many to produce and the warehouse.
3. Click **Start** when production begins. This step is optional.
4. Click **Complete**. JERP consumes the components, adds the finished goods to stock at the summed component cost, and books the value move.

If a component is short, JERP tells you which one and how many are missing. Nothing is changed.

### Material planning (MRP)

<img src="icons/planning.svg" width="32" align="right"/>

<img src="screenshots/planning.png" alt="Material planning with buy and make suggestions" width="100%"/>

Open **Material planning**. For every product JERP shows:

| Column | Meaning |
|---|---|
| **On hand** | Stock in all warehouses |
| **Demand** | Confirmed sales orders not yet delivered, plus components needed by planned work orders |
| **Supply** | Open purchase orders and planned production |
| **Projected** | On hand + supply − demand (red when below zero) |
| **Suggested** | When projected stock falls below the reorder level: enough to reach twice the reorder level |
| **Action** | *Make* for products with a bill of materials, *Buy* for the rest |
| **Needed by** | Today plus the product's lead time |

Click **Create suggested orders**. JERP creates **draft purchase orders**, one per vendor, and **planned work orders**. Check them, then send the purchase orders as usual. Products without a vendor are skipped: set a preferred vendor on the product.

### Quality inspections

<img src="icons/quality.svg" width="32" align="right"/>

1. **Quality inspections → New**, or **New inspection** on a received purchase order (*Incoming*) or a completed work order (*Final*). Enter the product, inspector, sample size and the number of defects.
2. Click **Passed** or **Failed**. The **defect rate** is calculated for you, and the result is locked.

### Plant maintenance

<img src="icons/maintenance.svg" width="32" align="right"/>

1. **Equipment → New**: code, name, category, location, linked fixed asset (optional) and the **service interval** in days and the **last service** date. JERP calculates the **next service** date.
2. **Maintenance orders → Plan next 14 days** creates a preventive order for every machine that is due. Or open a machine and click **Plan service** or **Report a fault** (a corrective order with high priority).
3. Open the order, click **Start** when work begins, enter the **cost** and the **resolution**, then click **Complete**. The cost is booked to *Repairs and maintenance*, a machine that was *Down* is marked *Operational* again, and its next service date is set to the completion day plus the interval. Starting a corrective order marks the machine *Down* until the order is completed.

A machine's panel shows its maintenance history and total maintenance cost. Overdue orders are counted in the sidebar and shown on the dashboard and the calendar.

---

## 8. Finance & accounting

<img src="icons/finance.svg" width="40" align="right"/>

<img src="screenshots/invoice.png" alt="Invoice side panel" width="100%"/>

### Everyday finance

| Page | Purpose |
|---|---|
| **Customer invoices** / **Vendor bills** | Create, post, cancel (credit note) and pay documents. The **Open** column shows what is still unpaid. Overdue items are flagged. |
| **Payments** | Every incoming and outgoing payment with its reference. |
| **Journal entries** | Manual bookings such as accruals or corrections. Debits must equal credits before you can **Post**. Use **Reverse** to undo a posted manual entry. |
| **Chart of accounts** | Accounts with live balances. Add your own. Accounts that are in use cannot be deleted. |
| **Cost centers** | Tag lines with a department or cost center for analysis. |
| **Fixed assets** | Register equipment with cost, salvage value and useful life. **Run depreciation** books one month for all active assets. |

### Bank reconciliation

<img src="icons/bank.svg" width="32" align="right"/>

<img src="screenshots/bank.png" alt="Bank reconciliation" width="100%"/>

1. Download your bank statement as CSV from online banking.
2. Open **Bank reconciliation**, click **Import statement**, choose the file or paste the lines. Each line needs **date, description, amount** and optionally a **reference**; commas, semicolons or tabs all work, and money going out is negative. Dates like `2026-12-01`, `01.12.2026` or `01/12/2026` and amounts like `1.234,56` are understood. Lines that were imported before are skipped.
3. JERP matches each line to a payment with the same amount and direction, preferring the one whose number or document appears in the reference. Click **Auto-match** to try again later.
4. Open an **Unmatched** line:
   - **Match** it to one of the suggested payments (those with the same amount are marked), or
   - **Book directly** to an account, for example *6800 Bank charges* for fees or *4900 Other income* for interest. A journal entry against the bank account is posted.
5. **Undo** on a matched or booked line releases it again (a booked line's journal entry is reversed).

The key figures show the bank balance in the books, open statement lines and payments that no statement has confirmed yet.

### Payment reminders (dunning)

When a posted invoice is past its due date, its panel shows **Send reminder**. Each click raises the dunning level (1 = reminder, 2 = second reminder, 3 = final notice) and logs an e-mail activity on the customer. **Print** then produces the reminder letter with the open amount instead of a plain invoice. Only one reminder per day is possible.

### Budgets

1. **Budgets → New**: name, year, account (for example *6100 Rent*), optional cost center and the yearly amount.
2. The list shows **Actual** and **Used %** live from posted journal entries. The panel shows a progress bar that turns amber above 85 % and red above 100 %.
3. **Financial reports → Budget vs actual** compares all budgets of a year, including the budget share for the months that have passed and the variance.

### Reports

<img src="screenshots/reports.png" alt="Financial reports" width="100%"/>

Open **Financial reports** and pick a tab:

- **Profit & loss:** revenue, expenses and net profit for the chosen period.
- **Balance sheet:** assets, liabilities and equity on a date. It always balances.
- **Trial balance:** debit and credit totals for every account.
- **Receivables aging / Payables aging:** open amounts by age (current, 1–30, 31–60, 61–90, 90+ days).
- **Sales:** revenue by customer.
- **VAT return:** net sales and output VAT, net purchases and input VAT, and the amount to pay (or reclaim) for the period, straight from the ledger.
- **Budget vs actual:** see [Budgets](#budgets).

Use the period buttons (**This month**, **This quarter**, **This year**, **Last year**) or enter your own dates. **Export CSV** and **Print** work on every tab.

### Period closing

When the month-end work is done (bank reconciled, invoices and bills posted, depreciation and payroll run), close the books so nothing can be posted into finished months any more:

1. At the bottom of **Financial reports**, under **Period closing**, choose the last day to close (by default the end of last month).
2. Click **Close books up to this date**.

You can close up to yesterday at the latest: today stays open, because goods still arrive and leave today. From then on, any posting dated on or before that day is refused: invoices, bills, payments, journal entries, depreciation, payroll, stock receipts and bank bookings. Cancelling a posted document still works: its reversal is dated today, in the open period. JERP will not close a period that still has draft invoices, bills or journal entries in it; post them or change their date first. Accountants and administrators can close periods; only an **administrator** can reopen one, by closing up to an earlier date. Every closing and reopening is recorded in the audit log.

---

## 9. People & payroll

<img src="icons/hr.svg" width="40" align="right"/>

### Employees and departments

- **Employees → New**: personal details, job title, department, manager, start date, salary, employment type and annual leave days.
- **Departments**: organisation units with their head and live headcount.

### Time off

<img src="screenshots/mobile.png" alt="Approving time off on a phone" width="100%"/>

1. The employee, or HR on their behalf, opens **Time off → New** and enters the type, dates and number of days. From an employee you can also click **Request time off**.
2. A manager or HR opens the request and clicks **Approve** or **Reject**.
3. Vacation is checked against the remaining allowance for that year. JERP refuses to approve more days than are left. Leave over New Year counts in both years: the days are split by the working days in each year, and each part must fit that year's allowance.

### Expenses

1. **Expenses → New**: date, category, amount and description.
2. The approver clicks **Approve**, which books the expense and the amount owed to the employee, or **Reject**.

### Performance reviews

<img src="icons/reviews.svg" width="32" align="right"/>

1. **Performance reviews → New**, or **New review** on an employee (the manager is filled in as reviewer). Enter the period, for example *2026 H2*, and the due date.
2. Fill in **goals**, **strengths** and **areas to improve** during the conversation, then choose a **rating** from 1 to 5.
3. Set the status to **Completed**. A rating is required to complete a review, and nobody can review themselves.

### Payroll

<img src="icons/payroll.svg" width="40" align="right"/>

1. Open **Payroll** and choose the month.
2. Click **Run payroll**. JERP creates a payslip for everyone employed in that month: gross pay, income tax, social contributions and net pay, using the rates in **Company settings**. The salary cost is booked.
   - People who join or leave during the month are paid pro rata by calendar days. Set **Last working day** on a leaver (and the status *Terminated*); earlier months can still be run for them afterwards.
   - The calculation is deliberately simple (annual salary ÷ 12, flat rates). Salary changes are not dated, so run each month before changing salaries, and check the figures against your local payroll rules.
3. Check the payslips. Open one and click **Print payslip** for a printable version.
4. Click **Pay salaries** to book the bank payment.

Payroll can run only once per month, which prevents double payments.

---

## 10. Recruiting

<img src="icons/recruiting.svg" width="40" align="right"/>

<img src="screenshots/pipeline.png" alt="Hiring pipeline" width="100%"/>

JERP includes the main features of an applicant-tracking system: job posts with screening questions, a careers page, a drag-and-drop pipeline, interview scorecards, offers with approval, e-mail templates, disqualification reasons, privacy tools, onboarding and recruiting reports. Everything is under **Recruiting** in the sidebar.

### Publish a job

1. **Jobs → New**: title, department, location, employment type, salary range, description and requirements. Pick the **Recruiter** who owns the job.
2. Optional: add **Screening questions** (see below) and the **Scorecard** criteria interviewers rate, one per line (for example *Communication*, *Technical skills*, *Culture fit*).
3. Click **Publish**. The job now appears on the **Careers page** and JERP records the publish date for the *Days open* figure.
4. Click **Close job** when the position is filled.

### Screening questions

Each job can ask applicants questions on the careers page. Add a line per question under **Screening questions**:

| Column | Meaning |
|---|---|
| Question | The text the applicant sees, for example *Do you have a valid work permit?* |
| Kind | **Yes / No**, **Number** or **Text** |
| Required | Tick it if the applicant must answer |
| Must be | The knockout rule. Yes / No: the answer you need (`Yes` or `No`). Number: the minimum (for example `3` for *Years of experience*). Leave it empty to just collect the answer. |

Applicants whose answers fail a knockout rule are still saved, but go straight to *Rejected* with the reason *Not qualified*. The candidate's side panel shows every answer, and failed answers are marked **✗ knockout** in red.

### The careers page

<img src="icons/careers.svg" width="32" align="left"/> Applicants can open the careers page from the sign-in screen (**View our careers page**) without an account. They choose a job, answer the screening questions, write a cover letter, tick the **privacy consent** and click **Send application**. The application arrives in the **Hiring pipeline** as a new candidate in *Applied*, with the consent date stored.

Change the introduction text, the retention period shown in the consent text and the onboarding checklist under **Company settings → Recruiting & careers page**.

### Move candidates through the pipeline

- Open **Hiring pipeline**. Filter by job with the chips at the top.
- **Drag** a candidate card to the next stage, or use the ‹ › arrows: *Applied → Screening → Interview → Offer → Hired*.
- Every move is written to the candidate's **Stage history** with the date and the user, so you can see how long they spent in each stage.
- Open a candidate to rate them (★), add notes, see the scorecard, answers, offers and history, and use the buttons at the bottom: **Schedule interview**, **Make offer**, **E-mail**, **Hire**, **Disqualify** and **Anonymize**.
- If an employee recommended the candidate, choose them in **Referred by**. The source is set to *Referral* automatically.

### Interviews and scorecards

1. On the candidate, click **Schedule interview**. The interview is created with the job's scorecard criteria already listed.
2. After the interview, the interviewer opens it, sets the status to *Completed*, gives each criterion 1–5 stars, picks a **Recommendation** (*Strong yes*, *Yes*, *No*, *Strong no*) and writes feedback.
3. The overall score is the average of the criteria. The candidate's side panel sums up all completed interviews: average per criterion and the count of each recommendation. The **Interview score** column in the candidate list shows the average.

### Offers

<img src="icons/offers.svg" width="32" align="left"/> An offer goes through *Draft → Pending approval → Approved → Sent → Accepted* (or *Declined* / *Withdrawn*).

1. On the candidate, click **Make offer**. Salary (from the expected salary), job, start date (in 30 days) and expiry (in 10 days) are filled in. Adjust salary, bonus, employment type and terms, then **Create**. The candidate moves to *Offer*.
2. Click **Submit for approval**. A manager, HR user or admin sees it in **Approvals** and on the dashboard and clicks **Approve** (or **Return to draft**).
3. Click **Print offer letter** to print or save it as PDF, send it to the candidate, then click **Mark as sent**.
4. When the candidate answers, click **Accepted** or **Declined**. A declined offer moves the candidate to *Rejected* with the reason *Offer declined*.
5. Click **Hire**. The employee record is created with the offer's salary, start date and employment type, and the start date appears on the **Calendar** as *First day*.

Only draft offers can be edited. To change an approved offer, withdraw it and make a new one.

### E-mail templates

<img src="icons/email.svg" width="32" align="left"/> Under **E-mail templates** you keep the messages you send again and again: application received, interview invitation, offer, rejection. A template can be linked to a stage so it is suggested first. Use these placeholders in the subject and text:

`{first_name}` `{last_name}` `{full_name}` `{job_title}` `{company}` `{interview_date}` `{interview_time}` `{interview_type}` `{salary}` `{start_date}` `{sender}`

On a candidate, click **E-mail**, pick a template and check the text. **Open in mail app** opens your own e-mail program with everything filled in; **Log as sent** saves the message to the candidate's comments so the whole team can see what was sent. JERP does not send e-mail itself.

### Disqualify

Click **Disqualify** on the candidate and choose a reason (dragging a card onto *Rejected* in the pipeline works too, but stores no reason): *Not qualified*, *Overqualified*, *Salary expectations*, *Offer declined*, *Withdrew*, *Position filled*, *No show* or *Other*. Open offers for the candidate are withdrawn. Changed your mind? Click **Reopen** to move the candidate back to *Screening*. The reasons are counted in **Recruiting reports**, so you can see why candidates drop out.

### Candidate privacy

- Applicants agree to the privacy notice on the careers page. The date is stored as **Consent on**.
- **Anonymize** on a candidate removes their name, contact details, résumé, cover letter, answers, notes and logged e-mails for good. Stage, source, dates and scores stay, so the statistics stay correct.
- Set **Keep rejected candidates (months)** in **Company settings** (default 12). **Recruiting reports → Candidate privacy** shows how many rejected candidates are older than that and anonymizes them all with **Anonymize now**.
- Hired candidates are never anonymized: their data lives on in the employee record.

### Hire and onboarding

Open the candidate (or the accepted offer) and click **Hire**. The button appears once the candidate is in *Offer* or has an accepted offer; dragging the card onto *Hired* works from any stage. JERP marks the candidate as hired and creates the **employee record** with the job's department and title, and the salary, start date and employment type from the accepted offer. It also creates an **Employee onboarding** project with one task per line of the onboarding checklist (by default *Send welcome e-mail and first-day schedule*, *Prepare laptop and accounts*, *Sign employment contract*, *Add to payroll*, *Introduce team and buddy* and a *30-day check-in*). Edit the checklist under **Company settings → Recruiting & careers page**.

### Recruiting reports

<img src="screenshots/recruiting-reports.png" alt="Recruiting reports" width="100%"/>

**Recruiting reports** shows, for candidates who applied in the period you choose:

- **Applicants**, **Hired**, **Average time to hire** (application to hire), **Offer acceptance** and **Open jobs**.
- **Hiring funnel**: how many applicants reached each stage and the average days spent there.
- **Why candidates were disqualified**: the reasons and their share.
- **Sources**: applicants, interviewed and hired per source (careers page, LinkedIn, referral …) and the hire rate.
- **Jobs**: days open, applicants, candidates still in the pipeline, offers and hired / openings. Click a job to open it.
- **Candidate privacy**: the retention clean-up described above.

---

## 11. Projects

<img src="icons/projects.svg" width="40" align="right"/>

1. **Projects → New**: name, customer, manager, dates and budget.
2. Open the project and click **New task**. Tasks have an assignee, priority and due date.
3. **Task board**: drag tasks between *To do → In progress → Review → Done*. Switch between board and list with the **Board / List** buttons.
4. **Log time** on a project, or use **Timesheets → New**. Project progress updates from the share of tasks that are done.

### Invoice project time

1. Give the project a customer and an **hourly rate**. Tick **Billable** on the time entries that the customer pays for.
2. The **Unbilled** column and the project panel show billable hours not yet invoiced and their value.
3. Open the project and click **Invoice time**. JERP creates a **draft invoice** with one line per task. The hours are marked as billed (the **Billed** column on timesheets shows the invoice) and are locked, so nothing is invoiced twice. Cancelling the invoice releases the hours again.

---

## 12. Administration

<img src="icons/admin.svg" width="40" align="right"/>

### Users & roles

- **Users & roles → New**: username, display name, role and linked employee. New users get the password `welcome`. Ask them to change it, or click **Set password**.
- Roles: **Administrator**, **Manager**, **Accountant**, **Sales**, **Purchasing**, **Warehouse**, **HR**, **Recruiter**, **Employee** and **Support**. Each role sees only its modules, and the engine enforces this too.

### Company settings

Company name, address, tax number, currency, default VAT rate, payment terms, income-tax and social-security rates, invoice footer and theme. Click **Save settings**.

### Data & backup

<img src="icons/data.svg" width="32" align="left"/>

<img src="screenshots/data.png" alt="Data and backup page" width="100%"/>

- **Storage** shows where your data is kept on this device.
- **Export backup** downloads everything as one JSON file (administrators only). Keep it somewhere safe. The desktop app stores your data in a database (`jerp.sqlite`); the backup file is the portable copy you can import on any device.
- **Import backup** replaces the current data with a backup after you confirm.
- **Reset demo company** loads the demo data again.
- **Start fresh** removes all business records and keeps your users and settings.
- **Safety copies.** Before **Import backup**, **Reset demo company** or **Start fresh** replaces your data in the desktop or mobile app, JERP saves the data from before to the `safety-copies` folder next to `jerp.sqlite`. It keeps the last 5. The message after the action names the file, and **Import backup** brings it back. On a company server, **Restore** in the [Server console](#server-console) saves such a copy first, but **Import backup** and **Start fresh** do not: click **Create backup now** in the Server console before you use them.
- A backup is checked before it replaces anything. A backup with broken links or impossible values is refused, and your current data stays as it was.

**Working as a team (company server).** When your company runs the JERP server (see the [company server administrator guide](SERVER.md)), everyone opens JERP in the browser and works on the same data. The bottom of the sidebar says **Company server**. Colleagues' changes appear on your screen within about 15 seconds, or as soon as you switch back to the JERP window. If you save a record that a colleague changed after you opened it, JERP does not overwrite their work: close the panel, open the record again to see their changes, and make yours.

**Connect the desktop app to the company server.** On **Data & backup**, under **Company server**, enter the address your administrator gave you (for example `http://jerp.company.local:8080`) and click **Connect**. From then on the app opens the team's data, and you sign in with your company account. To go back, click **Use this device's data instead** on the sign-in screen or **This device's data** at the bottom of the sidebar. If the server cannot be reached when the app starts, JERP opens this device's data and tells you.

### Audit log

Every change, with time, user and description. Use it to answer "who changed this, and when?"

### Data integrity

**Administration → Data integrity** (administrators, managers and accountants) checks that everything adds up. It looks at 15 areas:

- the ledger, receivables, payables, inventory value, payroll, VAT and fixed assets;
- sales and returns, purchasing, contracts, and HR and leave;
- links between documents, duplicate records, dates, and the audit log.

<img src="screenshots/integrity.png" alt="Data integrity with one card per area" width="100%"/>

How to use it:

- **Run full check** checks everything again. The header shows when the last check ran. A check only reads your data; it never changes anything.
- Each area card shows **✓ Healthy**, or how many **critical** findings, **warnings** and notes it has. Click a card to list only that area's findings.
- Each finding names the record (click it to open the record), what was **expected**, what was **actual**, and a **suggestion** for fixing it. Fix a finding with a normal correction, for example a reversal and a new entry. Never edit the data directly.
- **Export diagnostic report** saves the full report as a file, ready to send to whoever supports your installation.

Every change is already checked when it is saved, so findings are rare. Critical findings mean money or stock figures disagree; look at them the same day. On a company server, the server also runs the check by itself every 30 minutes, so your IT administrator can be alerted to critical findings.

### Server console

On a company server, **Administration → Server console** (administrators only) shows the server's state:

<img src="screenshots/server-console.png" alt="Server console with health, activity, users and backups" width="100%"/>

- **Health**: whether the database is reachable, the version, how long the server has been running and the time of the last backup. A **Maintenance** banner appears while the server cannot reach its database; it continues by itself.
- **Activity** since the server started: signed-in users, saved changes (**Commands OK**), **Conflicts**, **Refused** and **Failed** changes, response time and failed sign-ins.
- **Data integrity**: a summary of the last check, with a link to the full report.
- **Signed-in users**: click **Sign out** to end someone's session, for example on a lost laptop.
- **Backups**: **Create backup now** writes a backup on the server. **Verify** checks a backup without touching the live data. **Download** saves a copy as a backup file, which also works with **Import backup**. **Restore** puts a backup back: JERP first saves a copy of the current data (listed as *Before restore*), and afterwards everyone has to sign in again. By default the server also makes one by itself every night. Database copies (marked *Database*) are restored by your IT administrator ([server guide](SERVER.md#restoring-a-backup)).
- **Recent events** and the server's **Settings**, which are read-only because they are set on the server.

The page refreshes every 10 seconds.

---

## 13. Calendar, approvals, report builder & comments

### Calendar

<img src="icons/calendar.svg" width="32" align="right"/>

<img src="screenshots/calendar.png" alt="Company calendar" width="100%"/>

**Calendar** shows one month with everything that has a date: meetings, calls and to-dos, interviews, approved time off, task and case due dates, planned maintenance and contract end dates.

- Use **‹ ›** to change month and **Today** to come back.
- The coloured chips switch layers on and off (*Sales & contracts*, *Service*, *People*, *Projects*, *Maintenance*). **Only mine** shows your own items.
- Click a day to see its agenda on the right; click an entry to open it. **New meeting** creates a meeting on the selected day.

### Approvals

<img src="icons/approvals.svg" width="32" align="right"/>

**Approvals** collects everything waiting for a decision that your role may take: time-off requests, expense claims and job offers (HR, managers) and purchase requests (managers, buyers, accountants). Click **Approve** or **Reject**, or click the text to open the record first. The sidebar number shows how many are waiting.

### Report builder

<img src="icons/builder.svg" width="32" align="right"/>

<img src="screenshots/report-builder.png" alt="Report builder" width="100%"/>

1. Open **Report builder** and choose the **records**, for example *Opportunities*, *Invoices* or *Cases*.
2. Choose **Group by**: any status, choice, link (customer, owner, product …), yes/no field or date. Dates can be grouped by **month** or **year**.
3. Choose the **measure**: the number of records, or the sum of any amount (for example *Sum of Amount* or *Sum of Total*).
4. Optionally limit the date range. Sort by **Largest first** or **A–Z**.
5. The table shows count, sum, average and share; the bars show the top 25 groups. **Export CSV** and **Print** work as everywhere.

Examples: *Opportunities by owner, sum of amount*; *Invoices by date (month), sum of total*; *Cases by product*; *Employees by department*.

### Comments

<img src="icons/comments.svg" width="32" align="right"/>

Every record's side panel ends with a **Comments** box. Write a note for your colleagues and click **Post**; your name and the time are added. You can delete your own comments (administrators can delete any). Use comments for discussion and the **Activity** section for calls, e-mails and meetings with customers.

---

## 14. Tips & keyboard shortcuts

| Keys | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>K</kbd> / <kbd>⌘</kbd>+<kbd>K</kbd> / <kbd>/</kbd> | Search everything |
| <kbd>Esc</kbd> | Close the side panel, dialog or search |
| <kbd>Enter</kbd> | Submit the sign-in form or a dialog |

- Links can be bookmarked. Every page has its own address, for example `#invoices`.
- On a phone, turn the device sideways for wide lists, or scroll them horizontally.
- Status colours are the same everywhere: grey = draft, blue = posted or open, amber = partial or pending, green = done or paid, red = overdue, cancelled or rejected.

---

## 15. Troubleshooting

| Problem | Solution |
|---|---|
| A button is missing | Your role may not allow the action, or the record is in a status where the action does not apply. For example, posted invoices cannot be edited. |
| "Not enough … in …" | Not enough stock in that warehouse. Receive goods, transfer stock or adjust the count first. |
| "Journal is not balanced" | The debit and credit totals of the entry differ. Fix the lines. |
| "… cannot be deleted because …" | The record is used elsewhere, for example a customer with invoices, or it has been processed. Keep it. For products, untick **Active** to mark them as no longer sold. |
| "Possible duplicate: lead … already uses …" or "Duplicate: contact … already uses …" | A duplicate exists. Search for the address with <kbd>Ctrl</kbd>+<kbd>K</kbd> and use that record instead. |
| "Unqualified leads cannot be converted" | Set the lead's status back (for example **Reopen**), then click **Convert**. |
| A converted lead cannot be edited | Converted leads are locked. Edit the account, contact or opportunity instead. |
| "Add products or an amount to the opportunity first" | A quote needs either product lines or an amount on the deal. |
| "Amounts differ: statement …, payment …" | The bank line and the payment have different amounts. Pick another payment, or record the difference (for example a fee) as its own payment or book the line directly. |
| "Every statement line is already reconciled" | Nothing is left to auto-match. Import a newer statement. |
| "… is not overdue yet" / "A reminder was already sent today" | Reminders are possible only after the due date and once per day. |
| "Receive the goods before issuing the credit" | Click **Receive goods** on the return first. |
| "only … of '…' can still be returned (invoice … sold …, … already returned)" | You can't return more than the invoice sold, minus earlier returns. Lower the quantity. |
| "'…' is not on invoice …" | Every returned line must come from the original invoice. Choose a product from that invoice. |
| "Credits for invoice … would exceed its total" | That invoice has already been credited in full. |
| "A return without an invoice needs a manager or administrator to issue the credit" | Choose the original invoice on the return, or ask a manager to click **Issue credit note**. |
| "Only a manager or administrator can refund money to a customer" | Ask a manager to click **Refund to customer**. The customer credit stays booked until then. |
| "'…' is not a valid date" | The date doesn't exist on the calendar, for example 30 February. Pick it from the date picker. |
| "… is posted and cannot be changed; reverse it and enter a correction" | Posted documents and journal entries are final. Reverse the entry and enter a correction. |
| "… refers to a … that does not exist" | A linked record was deleted, or the import file is incomplete. Choose an existing record. |
| "Nothing to bill: every active contract is billed up to date" | All contract periods that have started are already invoiced. |
| "Only submitted requests can be approved or rejected" | Click **Submit for approval** on the purchase request first. |
| "Choose a vendor on the request first" | Set a vendor on the request, or a preferred vendor on its products. |
| "Nothing to plan: stock and open orders cover all demand" | Material planning found no shortage. |
| "Please agree to the privacy notice to apply" | On the careers page, tick the consent box above **Send application**. |
| "Please answer: …" | The job has a required screening question. Answer it and send the application again. |
| "Only draft offers can be submitted for approval" | The offer was already submitted. Look at its status in the side panel. |
| "Only managers and HR can approve offers" | Ask a manager, HR user or admin to approve it in **Approvals**. |
| "The offer must be approved before it is sent" | Click **Submit for approval** and wait for the approval, then **Mark as sent**. |
| Choosing *Hired* in the candidate's **Stage** field has no effect | Click **Hire** on the candidate, or drag the card onto *Hired* in the pipeline. Both create the employee record and onboarding tasks. |
| "… expired on …. Make a new offer instead" | The offer passed its expiry date before the candidate accepted. Make a new offer with a later **Expires on** date. |
| "… was disqualified. Move them back into the pipeline …" | Click **Reopen** on the candidate, then make the offer or hire. |
| "Only managers and HR can change employee records" | Employees can file their own time off and expenses, but only managers, HR and admins edit people records. |
| "The opportunity '…' is marked as lost. Reopen it before confirming this quote" | Move the opportunity back to an open stage, then confirm the quote. Marking a deal lost cancels its open quotes automatically. |
| "JERP cannot read your company file …" or "… its database … Nothing was changed." | JERP stopped to protect your data. Close it, copy the named file somewhere safe, then remove it or replace it with a backup and start JERP again. |
| "Nothing was changed: a safety copy of the current data could not be written …" | Before replacing your data, JERP could not save a copy of it (for example, the disk is full). Free some space and try again. |
| "This backup contains no passwords, so nobody could sign in" | The file was not made with **Export backup** (for example a copy saved by hand). Export a new backup as an administrator. |
| "Save your changes first" | You edited the form and then clicked a workflow button. Click **Save** (or close the panel to discard), then the button again. |
| "Someone else changed this after you opened it" | Company server only: a colleague changed this record (or the company settings) while you had it open. Close the panel, open it again and repeat your change. |
| "JERP cannot reach http://…" when connecting | Check the address (including the port, for example `:8080`) and that the server is running and reachable from this computer. |
| "The company server cannot be reached" | Check your network connection, or ask your administrator whether the JERP server is running. |
| "Your session has ended. Please sign in again." | Company server only: you were inactive for 30 minutes, your password was changed, a backup was restored, or the server was restarted. Sign in again. |
| "You were signed out after 30 minutes without activity." | JERP signs out an unattended screen so nobody can read company data on it. Sign in again. |
| "This screen is out of date. Reload the page and try again." | Company server only: reload the page (<kbd>F5</kbd>) and repeat your change. |
| "JERP is paused because the company database cannot be reached …" | Company server only: wait; JERP continues by itself when the database is back. Then check whether your last change is there. |
| "… Your change was not saved; try again." | Saving failed and nothing was changed. Try again; if it keeps failing, tell your administrator. |
| "The books are closed up to …" | That date is in a closed period. Use a later date, or ask an administrator to reopen the period (**Financial reports → Period closing**). |
| "… draft document(s) are dated on or before …" when closing the books | Post the listed drafts or change their date, then close the books. |
| "Hired candidates are kept with their employee record" | Hired candidates cannot be anonymized. Edit the employee instead. |
| "No rejected candidates older than … months" | Nothing to clean up yet. |
| "Set an hourly rate on the project first" | Enter the **Hourly rate** on the project, then click **Invoice time**. |
| Data is gone in the web edition | Browser storage was cleared. Import your latest backup. Export backups regularly. |
| macOS says the app "can't be opened" | Right-click the app, choose **Open**, then confirm. |

Need more help? Open an issue in the repository and include what you did and the message you saw.
