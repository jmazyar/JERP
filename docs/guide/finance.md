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
| **Cost centers** | Tag lines with a department or cost center for analysis. Invoice and bill lines carry a cost center and a project too (see [Accounts, cost centers and projects per line](#accounts-cost-centers-and-projects-per-line)). |
| **Fixed assets** | Register equipment with cost, salvage value and useful life. **Run depreciation** charges all active assets up to the chosen month, including months skipped since the last run. Months that have not started yet are refused. An asset taken over with **Accumulated depreciation** counts as depreciated for as many months as that amounts to; its first run charges every month after those, never more than its remaining value. Once an asset has been depreciated, its cost, salvage value, useful life and purchase date are fixed and it cannot be deleted: set it to *Disposed* instead. **Dispose of asset** (sold or scrapped) first charges the depreciation still due up to the month of the disposal, the same as a depreciation run would, so the book value and the gain or loss are right. |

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

The key figures show the bank balance in the books, open statement lines and payments that no statement has confirmed yet. Open lines are totalled per currency: lines of an account in another currency are never added to those in the company's currency.

### Bank, cash and card accounts

The company's bank accounts, cash boxes and credit cards are set up in [Company settings → Finance](administration.md#finance-settings): a short code (*BANK*, *CASH*, *CARD*), a name, the kind, the currency ([other currencies](#other-currencies) too), the IBAN and BIC, and the account of the chart it posts to. Existing companies start with one bank account, *BANK*, on *1000 Bank*, which takes every payment that names no account. Payments, statement lines and payment files name their account; **Payments → Bank account** chooses it. With **Bank and card ledgers only through payments** on, manual journal entries cannot post to bank and card accounts, so the books always agree with the bank; cash accounts stay open for petty cash.

### Statement files: CSV, CAMT.053 and MT940

**Import statement** asks for the bank account and the format:

- **CAMT.053** (the ISO 20022 XML statement) and **MT940** are read as the bank sends them. The IBAN in the file must be the bank account's: a statement of another account is refused. The counterparty, its IBAN, the purpose and the end-to-end reference are kept on each line.
- **CSV** is read with a **profile** that says which column holds what (date, value date, one signed amount or a debit and a credit column, name, IBAN, purpose, reference), how many header lines to skip, the separator and whether amounts use a decimal comma and dates start with the day. Save a profile per bank in the settings and name it on the bank account; without one, the simple layout *date, description, amount, reference* is used. Negative amounts are read however the bank writes them: `-12,00`, `12,00-`, `(12.00)`, with or without a currency (`EUR -12,00`, `-12,00 EUR`).

Lines imported before (same account, date, amount and reference or text) are skipped, so overlapping files can be imported safely; a file with nothing new is refused.

### Settling a line against invoices and bills

**Settle a line** lists the open invoices and bills that fit a statement line, best first: the document number in the purpose, the partner's name or IBAN, the amount (or the amount less the early-payment discount). Tick one or more of them, even invoices and bills together (a customer who is also a vendor nets them):

- each document gets an amount; what is left of it **stays open** (a partial payment), becomes a **discount** (the VAT is corrected) or is **written off**;
- what the documents do not explain goes to **bank fees**, to **an account** (with a tax code if needed), to the customer's **credit** (money without an invoice yet, kept on *2150 Customer credits* until it is set against an invoice or paid back) or to the **suspense account** until someone knows what it is.

With **Settle open items on import** on, a line that names one open invoice or bill and pays it exactly (or less its discount) is settled as soon as the statement is imported.

**Bank statement rules** book recurring lines by themselves: a line whose text contains *Account fee* goes to bank charges, *Rent* to the rent account. A rule with **Book on import** on works during the import; the others when you click **Apply rules**.

### Payment runs and direct debits

**Payment run** lists the bills due by a date (or whose discount ends by then) with the amount to pay, less the discount where it still applies. Tick the bills and click **Make the payment file**: you get a SEPA credit transfer file (pain.001) for your online banking. Vendors need an IBAN (and, outside the euro area, a BIC) on their record. Every SEPA file (payments, direct debits, salaries) names the company: without a company name in Company settings it is not made. The bills are paid when the file is made, or, with **Payment runs book the payments at once** off, when the statement shows the money going out.

**Direct debits** does the same for invoices of customers with an active SEPA mandate (on the customer: mandate reference, date signed, CORE or B2B, IBAN and account holder): **Make the direct debit file** writes a SEPA direct debit (pain.008) with the company's creditor identifier. The first collection under a mandate is marked as such; later ones are recurring.

### Payments taken back and remainders written off

- **Reverse payment** (on a payment) posts its mirror image and opens the invoice or bill again: money returned by the bank, a payment booked to the wrong document, a direct debit the customer took back. A statement line the payment settled is open again (*Unmatched*), to settle anew; a line that settled several payments opens once all of them are reversed, and an amount it booked besides (bank fees) is reversed with it.
- **Write off the rest** (on a partly paid invoice) writes off what is still open, with the VAT corrected. Finance staff may write off up to the amount in the settings (5.00 by default); above that only managers and administrators.
- **Bad debt** writes off an invoice the customer will never pay, also with the VAT corrected.
- **Pay less discount** pays an invoice or bill within its discount period from the default bank account and books the discount.

## Payment terms

Payment terms (Company settings → Finance) have a code, the days until the invoice is due and up to two early-payment discounts (for example *2 % within 10 days, 30 days net*). Customers and vendors name their term; invoices and bills take it from them (or the default term) and set their due date and discount dates by themselves. The printed invoice shows the term's own text, or the discount with the amount to pay and the dates. A bill's due and discount dates are counted from the vendor's invoice date, while the bill itself is posted on its own date (the posting date), so a bill entered late still gets the vendor's terms.

When a payment leaves exactly the discount open, **Book the early-payment discount by itself** (on by default) settles the rest as discount: the revenue (or the expense) and its VAT are reduced on *Discounts granted* or *Discounts received*.

## Other currencies

The books are kept in the company's currency (**Company settings → Currency**). Customers can be invoiced, and vendors paid, in other currencies too:

1. **Company settings → Currencies & exchange rates**: list the other currencies by their ISO 4217 code (USD, GBP, CHF …) and enter their rates: on a date, how many units of the company's currency one unit of the other is worth (USD 0.92: one dollar is 0.92 euros). Paste a table with one rate per line, `date;currency;rate` (a header line is skipped; a decimal comma works with semicolons), to add many at once, for example the reference rates of the central bank. A currency cannot be removed while documents in it are open.
2. Give a customer or vendor its **currency**, and its new quotations, orders, invoices, bills, returns and contracts take it. A price list has a currency of its own; documents in another currency get the product prices converted at the rate of their date. A document made from another (an invoice from an order, a bill from a purchase order, a credit note from an invoice) keeps its currency. Purchase orders from an awarded request for quotation are in the quote's currency.
3. When a document is **posted** its rate is fixed: the rate entered on it, else the latest rate on or before its date. Without one it is not posted (*There is no exchange rate of USD for the invoice of …*). Its lines, totals and payments stay in its currency; the journal entry is in the company's currency, each line converted at that rate (VAT rounded once per line), and the line on receivables or payables keeps the amount in the other currency.

**Payments.** **Register payment** on an invoice (**Pay bill** on a bill) in another currency asks for the amount in its currency and for what the bank booked in the company's currency (proposed at today's rate). The document's booked value goes off receivables or payables, the money into the bank, and the difference to *Exchange rate gains* or *Exchange rate losses* (realized; their accounts are under Company settings → Finance → Accounts of the roles). A partial payment takes its share of the booked value, the last one what is left of it, so a document paid in full has left receivables exactly. On a statement line of an account in the company's currency, the line's amount settles what it is worth at the rate of the line's date: less than is open leaves the rest open (the part settled takes its share of the booked value, with its exchange difference), as much or more settles all that is open (so does a line whose rest is closed as discount or write-off, or a date without a rate). One line pays documents of one currency only.

**Bank accounts in other currencies.** A bank, cash or card account can be in one of the company's other currencies: its **Currency** in [Company settings → Finance](administration.md#finance-settings) (empty: the company's; list the currency under Currencies first). Its statement lines and payments are in that currency; each journal entry is in the company's currency at the rate of its date, and the line on the account's ledger account keeps the amount in the account's currency, so its balance is known in both. Such an account pays and receives documents in its own currency only: an invoice in dollars from the dollar account (the amount in dollars, valued at the rate of the payment's date), an invoice in the company's currency from an account in it. Exchanging money between currencies is the bank's business, not a document's: book the statement line of each account to the same transit account. The default account stays in the company's currency (salaries, refunds and expenses are paid from it), an account with payments or statement lines keeps its currency, and manual journal entries do not post to the ledger account of an account in another currency. A CAMT.053 or MT940 file that says its currency is imported only into an account in that currency. With **Settle open items on import** on, a line of such an account settles a document in the same currency by itself when it names the document and pays exactly what is open (valued at the rate of the line's date). In **Settle a line**, the amounts of its documents are in the account's currency. A transit account stays in the company's currency. The opening balance of an account in another currency needs its balance in that currency too: the column *Balance in the account's currency* of the opening balances file (see [Bringing your data over](getting-started.md#bringing-your-data-over)). In SEPA files an account in another currency names its own IBAN: without one the file is not made (the company's IBAN is of another account).

**Credit in other currencies.** Money kept as customer credit from a line of an account in another currency is credit in that currency, at the rate of the line's date: it settles the customer's invoices in that currency only (credit in the company's currency those in it), and the difference between the two rates is a realized exchange gain or loss. A vendor credit note is in the currency of the bill it credits and booked at that bill's rate (one on its own at the rate of its date); what is kept stays with the vendor at that value. Set against another bill in its currency, or paid back, the difference is a realized exchange gain or loss. **Refund received** books the money into the first bank account in the note's currency (else the default one), at today's rate; with more accounts in that currency, **Refund received into another account** chooses one. On the vendor's statement of account, credit set against a bill in another currency shows its amount in that currency, what it took off the credit and what it settled of the bill: the difference is the exchange gain or loss.

**Revaluation.** At the end of a month or year, **Financial reports → Year-end → Revalue open items** values the open invoices and bills in other currencies at the rate of a date and books the difference to their booked value as *unrealized* exchange gains and losses; what is left of vendor credit notes and customer credit in other currencies is revalued with them. The entry is reversed on the next day, so payments still book their difference to the document's rate. Bank accounts in other currencies are revalued too: their balance in their currency at the rate of the date, against their balance in the books. That difference also goes to the *unrealized* exchange gains and losses, but it stays (it is not reversed): money leaving the account is booked at the rate of its day, not at the value in the books, so only a revaluation that stays brings the books to the account's value. Once per date, and not in a closed period. After the bank accounts were revalued on a date, an earlier date revalues the open items only.

**Reports** are in the company's currency: balances of customers and vendors, aging, statements of account (payments at the value they took off the books, their amount in the other currency in the text), sales by customer, the sales analysis, the VAT return and EU sales list, credit limits, My day and the dashboard; the cash forecast takes open items and orders at today's rate. The comparison of quotes shows both. Printed documents, e-mails, the customer portal and e-invoices are in the document's currency: the e-invoice names it (BT-5) and adds the VAT total in the company's currency (BT-6, BT-111), the printed document shows the rate and the VAT in the company's currency. Dunning fees are charged in the invoice's currency.

**SEPA** payment runs and direct debits are in euros: bills and invoices in euros, from a bank account in euros. A company in another currency pays its bills in euros from its account in euros; bills in other currencies are paid with **Pay bill**. Payroll and expenses stay in the company's currency.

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

## Taxes and VAT

Every invoice, bill and order line is taxed by a **tax code**. The code decides the rate, the VAT accounts, the box of the VAT return and the note printed on the invoice. An administrator sets the codes under **Company settings → Taxes** (see [Company settings](administration.md#company-settings)); templates for Germany (with the boxes of the advance VAT return), Austria, other EU countries, the United Kingdom and a company without VAT (sales tax as a rate per line) fill them in.

| Kind of code | What it posts | On the invoice |
|---|---|---|
| Standard, reduced and zero rate | Output VAT on sales, input VAT on purchases | The VAT per rate |
| Exempt, not taxable here, export | Only the net amount | The exemption note |
| Intra-EU supply of goods | Only the net amount; listed in the EU sales list | "Tax-free intra-Community supply", both VAT IDs |
| Services to EU businesses (reverse charge) | Only the net amount; listed in the EU sales list | "Reverse charge", both VAT IDs |
| Intra-EU acquisition, reverse charge received | The VAT owed **and** the same amount as input VAT (self-assessed) | — (a purchase) |
| Import VAT | The line amount (the VAT paid at customs) as input VAT | — (a purchase) |

**Which code a line gets.** A line keeps the code you choose in its **Tax code** column. Without one, a product's own **Sales tax code** / **Purchase tax code** is used, else the domestic code of the line's rate. That code is then turned into the code for the partner's **tax position** (on the customer or vendor: *Domestic*, *EU business*, *EU consumer*, *Outside the EU*) by the mappings in the settings: with the Germany template, a product sold to an EU business becomes an intra-EU supply, a service becomes reverse charge, and a service bought from an EU business becomes reverse charge received. A domestic line taxed by its rate keeps no code of its own, so documents from before tax codes read exactly as they did.

**VAT IDs.** A customer or vendor taxed as an *EU business* needs a VAT ID in the format of its country (for example `ATU12345678`, `FR12345678901`; Greece is `EL`). JERP checks the format and writes it the standard way; whether the number is registered is confirmed with the official EU VAT ID service, which you do yourself, and note on the partner. Invoices with intra-EU supplies or reverse charge are posted only with the customer's valid VAT ID and your own.

**Accounts.** Every code names its VAT account (empty: *2100 Output VAT*) and input VAT account (empty: *1400 Input VAT*). With **Input VAT is reclaimed** off (sales tax as in the US), VAT on bills is part of the cost.

## E-invoices

A posted invoice, the credit note of a cancelled invoice, and an issued credit note of a return can be downloaded as an **e-invoice**: **Print** on the document, then **E-invoice XML**, in the format chosen next to it (the default is set in **Company settings → Taxes**):

- **XRechnung (CII)**: required by public authorities in Germany; also read as ZUGFeRD / Factur-X XML.
- **EN 16931 (CII)**: the European standard in the cross-industry syntax.
- **Peppol BIS Billing 3.0 (UBL)**: for the Peppol network.

The file follows EN 16931: seller and buyer with addresses and VAT IDs, the lines, the VAT per category and rate with the exemption reasons, the payment terms and the IBAN, the delivery date or service period, and for a credit note the invoice it corrects. What is missing is named before anything is made, such as *Enter the customer's postcode in front of the city* or *Enter the company's IBAN*. For a **public authority** tick **Public sector** on the customer and enter its **buyer reference** (routing ID, Leitweg-ID); the invoice takes it over, and it can be changed per invoice.

**Receiving e-invoices.** On **Vendor bills**, **Import e-invoice** reads a vendor's XML file (XRechnung, ZUGFeRD / Factur-X XML, Peppol UBL; a PDF with embedded XML must be unpacked first). JERP finds the vendor by VAT ID or name, or creates it, and makes a **draft bill** with the vendor's number, dates, lines and tax codes, the file attached. Totals that do not match the file and an invoice addressed to another VAT ID are pointed out; an invoice already entered is refused. Check the draft, then **Post** it.

## Accounts, cost centers and projects per line

Invoice and bill lines can each go to their own **account**, **cost center** and **project**:

- **Revenue**: the line's account, else the product's **Revenue account**, else *4000 Sales revenue*.
- **Costs**: the line's account, else the bill's **Expense account**, else the product's **Expense account**, else the vendor's **Default expense account**, else *6900 Other expenses*. Bills of purchase orders settle *2050 GR/IR clearing*.
- **Cost center**: the line's, else the project's (set **Cost center** on the project). **Project**: the line's, else the invoice's.

**Financial reports → Cost centers & projects** shows income, expense and result per cost center and per project, from every posting that carries one (invoice and bill lines, journal entries, payroll).

## Printed invoices

The printed invoice shows the delivery or service date (or the service period, both entered on the invoice; else the delivery date of its sales order), the VAT per rate when there is more than one, the notes the tax codes need (exempt, reverse charge, intra-EU supply), the customer's buyer reference and, with **Print the legal details on invoices** on, the company's legal details in the footer: name and legal form, address, register court and number, managing directors, tax number, VAT ID and bank. The print window lists what is still missing for an invoice that meets the legal requirements. A credit note prints as **Credit note** with the invoice it corrects, without a due date.

## Payment reminders (dunning)

When a posted invoice is past its due date, its panel shows **Send reminder**. Each click raises the dunning level and logs an e-mail activity on the customer. **Print** then produces the reminder letter with the open amount instead of a plain invoice. Only one reminder per day is possible.

The **dunning levels** are set in Company settings → Finance: after how many days overdue each reminder goes out, its fee, the default interest per year and the letter's title and text, with `{number}`, `{amount}`, `{due}`, `{days}`, `{fee}`, `{interest}` and `{total}` filled in. Without levels of your own, the standard three are used (reminder, second reminder, final notice, no fees). An invoice already reminded more often than there are levels (levels removed since) gets the last level's letter, fee and interest. With **Invoice reminder fees and interest** on, the fee and interest of a reminder become a posted invoice to the customer (without VAT).

**Bank reconciliation → Dunning run** lists every overdue invoice with the reminder it gets next, its fee and interest. Tick the invoices and click **Send the reminders**; print or e-mail the letters from the invoices.

## Budgets

1. **Budgets → New**: name, year, account (for example *6100 Rent*), optional cost center and the yearly amount.
2. The list shows **Actual** and **Used %** live from posted journal entries. The panel shows a progress bar that turns amber above 85 % and red above 100 %.
3. **Financial reports → Budget vs actual** compares all budgets of a year, including the budget share for the months that have passed and the variance.

## Cash forecast

**Finance → Cash forecast** shows, week by week (Monday to Sunday) for the next 13 weeks, the cash at the start of each week, the money expected in and out by line, and the cash at the end of the week. Weeks that end below the **minimum cash** are red, in the table, the chart and the week list. Accountants, managers and administrators see it; it changes nothing.

Everything comes from what is already in JERP:

| Line | Where it comes from |
|---|---|
| **Opening cash** | The balance today of every bank, cash and card account (Company settings → Finance). |
| **Customer invoices** | What is still open of each posted invoice, on its due date moved by the days the customer paid late on average (from their paid invoices, up to the limit set). Overdue invoices are expected today at the earliest. Invoices paid by direct debit come on the due date, or on the day they were collected. |
| **Contracts to bill** | Each period of an active contract not billed yet, with VAT, paid after the customer's payment term. |
| **Sales orders to invoice** / **Purchase orders to bill** | Only with **Sales and purchase orders not invoiced yet** ticked: confirmed or delivered orders without an invoice, and ordered or received purchase orders without a bill, less what of them is invoiced or billed already. |
| **Vendor bills** | What is open of each posted bill on its due date. With **Pay bills within their discount** on, a bill with an early-payment discount is paid on the discount's last day, less the discount, as a payment run proposes. Bills in a payment file are paid on the file's date. Blocked bills are left out (a note says how many). |
| **Salaries** | Net salaries booked and not paid yet, then for each month not run yet the net pay of the last payroll (without a payroll yet: the salaries at the flat rates), on the pay day. |
| **Taxes and VAT** | Payroll taxes and contributions still owed, and those of the months ahead, on their day of the next month. The VAT the VAT accounts hold: that of earlier periods when it is due (today at the earliest), that of the current period the set number of days after it ends. A VAT refund is an *Other receipt*. |
| **Recurring entries** | Recurring journal entries that post to a bank, cash or card account, on each of their dates. Accruals (reversed next month) are left out. |
| **Other receipts** / **Other payments** | The planned items of the settings, and approved expense claims not paid out yet. |

Choose the **Scenario** at the top:

- **Expected:** customers pay as late as they did on average.
- **Optimistic:** customers pay on the due date; what is overdue comes in now.
- **Pessimistic:** customers pay later still by the days set, and the share set of every overdue invoice never comes in.

Bills, salaries, taxes and planned items are the same in every scenario. **What makes up each week** lists the invoices, bills and other items of a week: open a week, and click an item to open its invoice, bill, contract, order or expense claim. **Weeks CSV** exports the table, **Items CSV** every item (money in positive, money out negative); **Print** prints the page with the weeks that are open.

The settings are in **Company settings → Finance → Cash forecast**: the minimum cash, how many days of a customer's average delay count, the pessimistic delay and share never collected, the day salaries are paid (0: the last day of the month, as **Pay salaries** books them), the day of the next month payroll taxes are paid, how often VAT returns are filed and how many days after the period the VAT is paid, and whether orders are counted when the page opens.

**Planned cash items** are money no document holds yet: loan repayments, investments, tax prepayments, an expected one-off receipt. Each has a date (like `2027-01-31`), a description, an amount (positive for money in, negative for money out), and repeats once, monthly or quarterly, until an end date if one is given. Dates already past are left out. Saving refuses an item without a description, a date or an amount, and an end date before its first date.

The forecast is only as good as the books: post invoices and bills, run payroll and reconcile the bank before you rely on it.

## Reports

<img src="../screenshots/reports.png" alt="Financial reports" width="100%"/>

Open **Financial reports** and pick a tab:

- **Profit & loss:** revenue, expenses and net profit for the chosen period.
- **Balance sheet:** assets, liabilities and equity on a date. It always balances.
- **Trial balance:** debit and credit totals for every account.
- **Receivables aging / Payables aging:** open amounts by age (current, 1–30, 31–60, 61–90, 90+ days).
- **Sales:** net sales by customer: invoices minus credit notes.
- **VAT return:** net sales and output VAT, net purchases and input VAT, and the amount to pay (or reclaim) for the period, straight from the ledger. Below, the same **by box of the return** (net amount and VAT per box, as the tax codes name them) and **by tax code**; **CSV** exports the boxes. VAT booked without a code (journal entries by hand, documents from before tax codes) is shown on its own, to put in the right box yourself. Paying the VAT to the tax office (a bank line booked to *2100 Output VAT*) or setting input against output VAT (a journal entry only between the VAT accounts and the bank) is a settlement, not a sale or purchase: it is left out, so it does not shrink the next return.
- **EU sales list:** the net intra-EU supplies of goods and services under the reverse charge per customer VAT ID, minus their credit notes, with **CSV** for the filing.
- **Cost centers & projects:** see [Accounts, cost centers and projects per line](#accounts-cost-centers-and-projects-per-line).
- **Budget vs actual:** see [Budgets](#budgets).
- **General ledger:** every posting of an account in the period, with the opening balance, a running balance and the other accounts of each entry. Click a row to open its journal entry; **Export CSV** gives the ledger as a file.
- **Journal:** every journal entry of the period with its lines, in date order.
- **Statements of account:** for a customer (what they owe) or a vendor (what the company owes them): the opening balance, each invoice, credit note and payment with the running balance, and the open items. **Print** sends it.
- **Cash flow:** the cash flow statement by the indirect method: the profit, adjusted for depreciation and the changes in receivables, payables, stock and the other working capital (operating), fixed assets (investing) and loans and equity (financing), down to the change in cash.
- **Exports:** the **bookings export for your tax adviser** (a CSV file in the bookings layout widely used by German tax advisers' accounting software: amount, debit or credit, account and contra account, tax code, document date and number, text; customers and vendors get account numbers of their own from 10000 and 70000, set in the settings) and the **data export for tax auditors** (journal, accounts, customers, vendors, invoices, bills and payments as CSV files with an index.xml that describes them).
- **Year-end:** see [Year-end closing](#year-end-closing).

Use the period buttons (**This month**, **This quarter**, **This year**, **Last year**) or enter your own dates. **Export CSV** and **Print** work on every tab. How the CSV files are written is set in [Company settings](administration.md#company-settings).

## Period closing

When the month-end work is done (bank reconciled, invoices and bills posted, depreciation and payroll run), close the books so nothing can be posted into finished months any more:

1. At the bottom of **Financial reports**, under **Period closing**, choose the last day to close (by default the end of last month).
2. Click **Close books up to this date**.

You can close up to yesterday at the latest: today stays open, because goods still arrive and leave today. From then on, any posting dated on or before that day is refused: invoices, bills, payments, journal entries, depreciation, payroll, stock receipts and bank bookings. Cancelling a posted document still works: its reversal is dated today, in the open period. JERP will not close a period that still has draft invoices, bills or journal entries in it; post them or change their date first. Accountants and administrators can close periods; only an **administrator** can reopen one, by closing up to an earlier date. Every closing and reopening is recorded in the audit log.

With **Close receivables and payables on their own dates** on (Company settings → Finance), **Financial reports → Year-end** also closes customers (invoices and their payments) and vendors (bills and their payments) up to dates of their own, for example when the receivables are finished before the rest of the month.

## Year-end closing

The fiscal year starts in the month set in Company settings → Finance (January by default); a year is named after the calendar year it ends in. **Financial reports → Year-end** shows the **closing checklist** of a year: draft documents, open statement lines, depreciation and recurring entries posted, VAT returns filed (mark them with **VAT returns filed up to this date**), the books balanced. **Close the year** posts the year's profit or loss to *3100 Retained earnings* in one closing entry, so the income and expense accounts start the next year at zero, and closes the books up to the year's last day. The closing entry is left out of the profit and loss of the year, the VAT return and the exports. An administrator can **Reopen the year** (the latest closed year first): the closing entry is reversed and the books open again from the year's first day.

## Recurring entries, accruals and deferred revenue

**Recurring journal entries** (Company settings → Finance) post the same entry every month, quarter or year from their next date on, up to an end date if they have one: rent paid in advance spread over the months, insurance, a monthly accrual. An entry marked **Reversed next month** is an accrual: each posting is taken back on the first day of the next month. The daily job *Recurring journal entries and deferred revenue* posts what is due (Automation); **Financial reports → Year-end → Post what is due** does it by hand. A manual journal entry with **Reverse automatically** on is reversed on the first day of the next month too. A recurring entry whose amounts all round to zero posts nothing: it is skipped with a note and stays due.

With **Spread revenue over service periods** on, an invoice whose service period is longer than a month posts its revenue to *2160 Deferred revenue*; the recurring entries job releases each month's share to revenue. Cancelling the invoice takes the deferral back.

## Fixed assets from bills

On a posted bill (not one of a purchase order), **Capitalize line 1, 2 …** makes a fixed asset of that line: its cost moves from the expense account to the fixed assets account and it is depreciated from then on. **Asset classes** (Company settings → Finance: office equipment, IT, vehicles, machinery …) give an asset its useful life and, if they differ from the standard ones, its asset, depreciation and expense accounts.

An active asset is **sold** (enter the price in **Proceeds** first) or **scrapped** from its panel: its book value goes out, the proceeds are paid into the default bank account, and the gain or loss is booked.

---

← [Purchasing, inventory and manufacturing](purchasing-inventory-manufacturing.md) · [Contents](../GUIDE.md) · [People and recruiting](people-and-recruiting.md) →
