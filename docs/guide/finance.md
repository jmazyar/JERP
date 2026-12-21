[User guide](../GUIDE.md) › **Finance and accounting**

# Finance and accounting

<img src="../icons/finance.svg" width="40" align="right"/>

<img src="../screenshots/invoice.png" alt="Invoice side panel" width="100%"/>

## Everyday finance

| Page | Purpose |
|---|---|
| **Customer invoices** / **Vendor bills** | Create, post, cancel (credit note) and pay documents. A draft shows *Draft* instead of a number: the number is given when it is posted (see [Document numbers](#document-numbers)). The **Open** column shows what is still unpaid; for a vendor credit note it shows, as a negative amount, what is left of the credit. Overdue items are flagged. |
| **Payments** | Every incoming and outgoing payment with its reference. Refunds to customers, salary payments and maintenance costs are listed too, so their bank lines can be matched. |
| **Journal entries** | Manual bookings such as accruals or corrections. Debits must equal credits before you can **Post**. Use **Reverse** to undo a posted manual entry. The control accounts *1100 Accounts receivable*, *1200 Inventory*, *2000 Accounts payable* and *2050 GR/IR clearing* cannot be posted to by hand: only their documents (invoices, credit notes and payments; stock moves; bills and vendor payments; goods receipts and purchase-order bills) post there, so they always agree with the open items. Balances taken over from a previous system are entered as the open invoices and bills, and stock as a stock adjustment. |
| **Chart of accounts** | Accounts with live balances. Add your own. Accounts that are in use cannot be deleted. The accounts JERP posts to itself keep their code and type; you can rename them. |
| **Cost centers** | Tag lines with a department or cost center for analysis. |
| **Fixed assets** | Register equipment with cost, salvage value and useful life. **Run depreciation** charges all active assets up to the chosen month, including months skipped since the last run. Months that have not started yet are refused. An asset taken over with **Accumulated depreciation** counts as depreciated for as many months as that amounts to; its first run charges every month after those, never more than its remaining value. Once an asset has been depreciated, its cost, salvage value, useful life and purchase date are fixed and it cannot be deleted: set it to *Disposed* instead. |

## Bank reconciliation

<img src="../icons/bank.svg" width="32" align="right"/>

<img src="../screenshots/bank.png" alt="Bank reconciliation" width="100%"/>

1. Download your bank statement as CSV from online banking.
2. Open **Bank reconciliation**, click **Import statement**, choose the file or paste the lines. Each line needs **date, description, amount** and optionally a **reference**; commas, semicolons or tabs all work, and money going out is negative. Dates like `2026-12-01`, `01.12.2026` or `01/12/2026` and amounts like `1.234,56` are understood; `1,500` and `1.500` both mean one thousand five hundred. Lines that were imported before are skipped.
3. JERP matches each line to a payment with the same amount and direction, preferring the one whose number or document appears in the reference. Click **Auto-match** to try again later.
4. Open an **Unmatched** line:
   - **Match** it to one of the suggested payments (those with the same amount are marked), or
   - **Book directly** to an account, for example *6800 Bank charges* for fees or *4900 Other income* for interest. A journal entry against the bank account is posted. Money for an invoice or bill is matched to its payment instead: the control accounts (receivables, payables, inventory, GR/IR) are refused here.
5. **Undo** on a matched or booked line releases it again (a booked line's journal entry is reversed).

The key figures show the bank balance in the books, open statement lines and payments that no statement has confirmed yet.

## Document numbers

Invoices, bills and credit notes get their number when they are **posted** (a credit note: when it is issued), not when the draft is saved, so the numbers of posted documents run without gaps: a draft that is deleted or cancelled never used one. Each type has its own sequence, by default per year:

| Document | Default format | Example |
|---|---|---|
| Customer invoice | `INV-{YYYY}-{seq:5}` | INV-2026-00042 |
| Customer credit note (a cancelled invoice, or a return or credit note issued) | `CN-{YYYY}-{seq:5}` | CN-2026-00003 |
| Vendor bill (our own number; the vendor's is in *Vendor invoice #*) | `BILL-{YYYY}-{seq:5}` | BILL-2026-00117 |
| Vendor credit note | `VC-{YYYY}-{seq:5}` | VC-2026-00001 |

An administrator changes the formats under **Company settings → Document numbers**: `{YYYY}`, `{YY}` and `{MM}` are the year and month of the document's date, `{seq}` the running number and `{seq:5}` the same with zeros up to 5 digits. Every format needs `{seq}`. **Numbers start again every year** (on by default) starts the running number at 1 for the first document of each year; off, it keeps counting. The settings page shows the numbers the next documents will get. Documents that already have a number (from an earlier version of JERP, or open invoices imported from a previous system) keep it; a number that is already in use is passed over.

## Credit notes

**To customers.** Cancelling a posted invoice that has no payments yet (**Cancel** on the invoice) issues a **credit note for the whole invoice**, with its own number from the credit note sequence: the invoice's journal entry is reversed on the credit note's date. **Print credit note** on the cancelled invoice prints it for the customer. For part of an invoice, or once it has payments, use **Credit note** on the invoice: it opens a new credit note (a return marked *Credit note only*, no goods come back) with the invoice's lines, to lower to what you credit: fewer hours, a lower price, one service line. **Issue credit note** books it, sets it against what the invoice still has open and keeps the rest as the customer's credit (account 2150), which a manager can refund. Goods that come back go through a normal return: see [Returns and credit notes](sales-and-crm.md#returns-and-credit-notes). Credit notes reduce the open amount and the aging, show in the VAT return (less output VAT) and in sales by customer.

**From vendors.** When a vendor credits you (a price reduction, goods sent back, a bill charged twice), enter the vendor's credit note as a **new vendor bill** with **Vendor credit note** ticked, the vendor's reference and the credited amounts as positive lines. Choose **Credits bill** to set it against that bill. **Post** gives it its number and books it: the expense (the bill's expense account, or the one you choose) and the input VAT go down. The credit first settles what the chosen bill still has open (its status follows: *Partial* or *Paid*); the rest stays as a credit with the vendor (account 1450 *Vendor credits*). Then:

- **Use against open bills** sets what is left against the vendor's other open bills, the oldest due first, or
- **Refund received** records that the vendor paid it back into the bank account (an incoming payment, which bank reconciliation can match).

A vendor credit note that has not been used yet can be cancelled. Vendor credit notes do not show as payables; the payables aging counts only what you still owe. The VAT return counts them as negative purchases.

## Payment reminders (dunning)

When a posted invoice is past its due date, its panel shows **Send reminder**. Each click raises the dunning level (1 = reminder, 2 = second reminder, 3 = final notice) and logs an e-mail activity on the customer. **Print** then produces the reminder letter with the open amount instead of a plain invoice. Only one reminder per day is possible.

## Budgets

1. **Budgets → New**: name, year, account (for example *6100 Rent*), optional cost center and the yearly amount.
2. The list shows **Actual** and **Used %** live from posted journal entries. The panel shows a progress bar that turns amber above 85 % and red above 100 %.
3. **Financial reports → Budget vs actual** compares all budgets of a year, including the budget share for the months that have passed and the variance.

## Reports

<img src="../screenshots/reports.png" alt="Financial reports" width="100%"/>

Open **Financial reports** and pick a tab:

- **Profit & loss:** revenue, expenses and net profit for the chosen period.
- **Balance sheet:** assets, liabilities and equity on a date. It always balances.
- **Trial balance:** debit and credit totals for every account.
- **Receivables aging / Payables aging:** open amounts by age (current, 1–30, 31–60, 61–90, 90+ days).
- **Sales:** net sales by customer: invoices minus credit notes.
- **VAT return:** net sales and output VAT, net purchases and input VAT, and the amount to pay (or reclaim) for the period, straight from the ledger. Paying the VAT to the tax office (a bank line booked to *2100 Output VAT*) or setting input against output VAT (a journal entry only between *1400*, *2100* and the bank) is a settlement, not a sale or purchase: it is left out, so it does not shrink the next return.
- **Budget vs actual:** see [Budgets](#budgets).

Use the period buttons (**This month**, **This quarter**, **This year**, **Last year**) or enter your own dates. **Export CSV** and **Print** work on every tab. How the CSV files are written is set in [Company settings](administration.md#company-settings).

## Period closing

When the month-end work is done (bank reconciled, invoices and bills posted, depreciation and payroll run), close the books so nothing can be posted into finished months any more:

1. At the bottom of **Financial reports**, under **Period closing**, choose the last day to close (by default the end of last month).
2. Click **Close books up to this date**.

You can close up to yesterday at the latest: today stays open, because goods still arrive and leave today. From then on, any posting dated on or before that day is refused: invoices, bills, payments, journal entries, depreciation, payroll, stock receipts and bank bookings. Cancelling a posted document still works: its reversal is dated today, in the open period. JERP will not close a period that still has draft invoices, bills or journal entries in it; post them or change their date first. Accountants and administrators can close periods; only an **administrator** can reopen one, by closing up to an earlier date. Every closing and reopening is recorded in the audit log.

---

← [Purchasing, inventory and manufacturing](purchasing-inventory-manufacturing.md) · [Contents](../GUIDE.md) · [People and recruiting](people-and-recruiting.md) →
