[User guide](../GUIDE.md) › **Sales and CRM**

# Sales and CRM

**On this page:** [CRM: from lead to won deal](#crm-from-lead-to-won-deal) · [Sales orders: from quote to cash](#sales-orders-from-quote-to-cash) · [Sales and CRM settings](#sales-and-crm-settings) · [Customer portal](#customer-portal) · [Customer service](#customer-service)

## CRM: from lead to won deal

<img src="../icons/crm.svg" width="40" align="right"/>

JERP's CRM follows the classic sales model. A **lead** is someone who might buy but is not yet qualified. When they are qualified, you **convert** the lead into a **customer** (the company; CRM systems often call it an *account*), a **contact** (the person) and an **opportunity** (the deal). You work the deal through its stages, send a quote, and the deal is won when the customer confirms.

```text
Lead ──Convert──▶ Customer + Contact + Opportunity ──Create quote──▶ Quote ──Confirm order──▶ Deal won
```

Every CRM record has an **owner**. New records belong to you unless you choose someone else. Click the **Mine** chip to see only your own.

### Leads

1. Open **Leads** and click **New**. Enter the name and/or company, e-mail, phone, source, rating (*Hot*, *Warm*, *Cold*) and the estimated value.
2. The **score** (0–100) is calculated for you: rating, source, how complete the details are, the estimated value and how often you have been in touch. Work the highest scores first.
3. Use the buttons on the lead to track progress: **Start working**, then either **Convert** or **Disqualify**. *Nurturing* (via the status field) is for leads that are not ready yet.
4. Click **Convert** when the lead is qualified. JERP:
   - creates the **customer**, or reuses one with the same company name,
   - adds the person as a **contact**, or reuses an existing contact with the same e-mail,
   - opens an **opportunity** in *Qualification* with the lead's estimated value, closing in 30 days,
   - moves the lead's activities to the new records and locks the lead. Use **Open opportunity** or **Open customer** to continue.

> JERP warns you if another open lead or a contact already uses the same e-mail address, so you do not create duplicates.

### Opportunities

<img src="../screenshots/opportunities.png" alt="Opportunity board" width="100%"/>

1. Open **Opportunities**. Deals are shown as cards in stages: *Prospecting → Qualification → Needs analysis → Proposal → Negotiation → Closed won / Closed lost*.
2. **Drag a card** to another stage. The probability changes with the stage (10 %, 20 %, 40 %, 60 %, 80 %, 100 %). You can overwrite it on the deal. A red card is past its close date. An administrator can rename the stages, change their probabilities and hide stages the company does not use under **Company settings → Sales & CRM → Pipeline stages** (see [Sales and CRM settings](#sales-and-crm-settings)).
3. Open a deal to set the amount, close date, contact, next step and campaign. Add **products** if you like: the amount then follows the product lines.
4. The panel shows the **weighted amount** (amount × probability) and the **forecast category**: *Pipeline*, *Best case* (Proposal), *Commit* (Negotiation), *Closed*.
5. Click **Create quote**. JERP creates a quotation under **Quotes & orders** with the deal's products, or one line with the deal amount, and moves the deal to *Proposal*.
6. When the customer accepts, open the quote (**Open quote**) and click **Confirm order**. The deal is marked **Closed won** automatically, for the net value of the confirmed order. Your original estimate stays in **Amount**. If the order is cancelled later, the deal counts with what is left of it. A deal you mark as won yourself, without an order, counts with its estimate. Use **Lost** if the customer says no and note the lost reason.

Use the **All owners** list above the board to see one salesperson's deals, or switch to the **List** view.

### Customers and contacts

<img src="../screenshots/account.png" alt="Customer 360° view" width="100%"/>

- **Customers** are the companies and people you sell to (CRM systems call them *accounts*, some ERP systems *business partners* or *debtors*: see [Coming from another system](coming-from-another-erp.md)). Opening one shows the **360° view**: open pipeline, won revenue, open balance, its contacts, open deals, open cases, invoices and orders, and the full activity timeline.
- Every customer gets a **customer number** when it is saved (*C-00001*, from the format in the sales settings); type your own instead if you have one. Vendors are numbered the same way (*V-00001*).
- **Addresses:** add any number of *billing*, *shipping* and *other* addresses, and tick **Default** on the one of each kind that new documents use. Without a billing address, the customer's main address is used.
- **Language of documents:** *English* or *German*. Quotes, orders, invoices, credit notes and payment reminders print in that language (with its date and number format: *03.12.2026*, *1.234,50 €*), and e-mails use the template of that language. Empty: the company's default.
- The buttons at the bottom start the next step with the customer filled in: **New opportunity**, **New contact**, **New case**, **New quote**, **New invoice**.
- A customer's **Tax position** decides how sales to it are taxed: *Domestic*, *EU business* (needs its VAT ID: goods are tax-free intra-EU supplies, services reverse charge), *EU consumer* or *Outside the EU* (exports). Tick **Public sector** for public authorities and enter their **Buyer reference** (routing ID) for e-invoices. See [Taxes and VAT](finance.md#taxes-and-vat).
- **Contacts** are the people at a customer: job title, e-mail, phone, department, *primary contact* and *e-mail opt-out*, and their **consent** (date, source and purpose). From a contact click **New opportunity** or **New case**.

### Duplicates

Entered the same customer, vendor, contact or lead twice? Open the record to keep, choose the other one under **Merge a duplicate** and click **Merge**. Everything of the duplicate moves to the record you keep: quotes, orders, invoices (posted ones too), payments, deliveries, contacts, deals, cases, contracts, activities, comments and attached files. With **Fill empty fields** ticked, fields the kept record lacks are taken from the duplicate; a customer also takes over the duplicate's addresses. The duplicate is then removed, and the merge is noted in the audit log and in the kept record's notes. Two customers with posted invoices and different tax positions, contacts of two different customers and converted leads are not merged: JERP says what to correct first.

**Administration → Data integrity** finds likely duplicates (same name or e-mail address) and offers **Merge** right on the finding.

### Personal data (privacy)

Contacts and leads carry their **consent**: the date, where it came from (web form, event, phone …) and its purpose. Under **Personal data** on a contact or lead:

- **Export (JSON)** or **Export (CSV)** gives the person a copy of everything JERP stores about them: the record, its activities, comments, attached files (by name), deals, cases and documents.
- **Anonymize** removes the name, e-mail, phone and notes from the record and the notes of its activities, and deletes the comments on it. Deals, cases and accounting documents stay; the audit log names the person only by number. Earlier entries of the audit log stay too (who changed what, and when), but the values they recorded are replaced by *(anonymized)*: the old and new values of the record's personal fields, the notes of its activities and the texts of its comments, and the person's name, e-mail and phone wherever an entry mentions them (a note on the customer, say). The record's **History** still opens and shows those changes without the values. Backups made before keep the old entries.

To remove old data by itself, set **Remove personal data of contacts and leads untouched for (months)** in the [sales settings](#sales-and-crm-settings) and switch on the daily job **Anonymize inactive contacts and leads** (company server). A contact or lead counts as untouched when no activity, consent, deal, case, document or change in the audit log is newer than that; contacts with an open deal or case are kept. The rule is off until you set a period.

### Activities

Calls, e-mails, meetings, to-dos and notes can be attached to any lead, contact, customer, opportunity or case. They also show up on the customer the record belongs to.

**Log from any record.** Every lead, contact, customer, opportunity and case has an **Activity** section:

1. Choose the type: **Call**, **Email**, **Meeting**, **To-do** or **Note**.
2. Write a few words and pick the date.
3. Click **Log**. Tick the box next to an activity to mark it done. Untick it to reopen.

**Plan your day.** Open **Activities** to see your agenda: **Overdue**, **Today** and **Next 7 days**. Use **Log a call**, **Schedule meeting** or **New to-do** at the top, and tick items off as you go. Switch **Mine / Everyone** to see the whole team. The full list is below the agenda.

**Meetings and reminders.** Open an activity to add a **location** and a **Remind me** time (*2026-12-03 09:00*; a date alone reminds at 08:00). Under **Attendees**, add the customer's contacts and your colleagues. From the reminder time on, the owner and the colleagues taking part see it in their notifications (the bell, and the daily e-mail if they chose it under **Notifications** in their account). **Add to calendar (.ics)** downloads the meeting for Outlook, Google Calendar or any calendar app, with the attendees and the reminder.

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

## Sales orders: from quote to cash

<img src="../icons/sales.svg" width="40" align="right"/>

### Quote → order → delivery → invoice

| Step | Where | Button | What happens |
|---|---|---|---|
| 1 | **Quotes & orders → New**, or **Create quote** on an opportunity | **Save** | Pick the customer and add lines. The product fills in its price and tax. The status is *Quotation*, valid for the days of the sales settings (*Quotation valid until*). |
| 2 | open the quotation | **Confirm order** | The status becomes *Confirmed* and the goods are reserved. If they are not available, JERP warns you (or refuses, as the company sets it). If the quote came from an opportunity, the deal is marked *Closed won*. |
| 3 | open the order | **Deliver all** or **Deliver in parts** | Stock leaves the warehouse and the cost of goods sold is booked (see [Deliveries in parts](#deliveries-in-parts-and-back-orders)). An order of services only has nothing to deliver: it offers **Create invoice** right away. |
| 4 | open the order | **Create invoice** | The invoice is created with what was delivered and not invoiced yet, at the order's prices, and **posted at once**: it gets its number and the journal entry is booked (receivables against revenue and VAT). To correct it, cancel it (what it invoiced can then be invoiced again). |
| 5 | open the invoice | **Register payment** | Enter the amount, date and method. Partial payments are allowed. |

Invoices you write yourself (**Invoices → New**, or **New invoice** on a customer) start as drafts: check them and click **Post**. An invoice must come to more than zero; money owed back to a customer is a credit note (see [Returns and credit notes](#returns-and-credit-notes)).

> **Shortcut:** on a customer, click **New quote** or **New invoice** and the customer is filled in for you. On an order that came from a deal, **Open opportunity** takes you back to it.

### Deliveries in parts and back orders

**Deliver in parts** prepares a *delivery* (number DN-…) with what is still to deliver and the ship-to address of the order. Lower the quantities to what goes out now, enter the **carrier** and **tracking number**, and the bin, lot or serial numbers if needed (JERP proposes the lots that expire first), or scan the items in the **Scan** box. Click **Ship**: the goods leave stock. **Print delivery note** prints it with the ship-to address, carrier and tracking number, lots and what is still to come.

The rest stays on the order as a **back order**; the order's panel shows per line what was ordered, delivered, invoiced and what is still open. The order stays *Confirmed* until all is delivered, then becomes *Delivered*, and *Invoiced* when all of that is invoiced. If the customer no longer wants the rest, click **Close back order** (the order counts as delivered as far as it went). Each delivery can be invoiced on its own: **Create invoice** takes what was delivered and not invoiced yet.

More than ordered cannot be delivered, unless the company allows a margin (*Over-delivery allowed*). Companies that invoice before shipping set *Invoice what is ordered* under [Company settings → Inventory](administration.md#inventory): then **Create invoice** invoices the whole order at once, also before delivery.

Quantities and prices of a line are in the line's **unit** (for example a box of 12; see [Units of measure](purchasing-inventory-manufacturing.md#units-of-measure)).

### Customer details on quotes, orders and invoices

- **Contact:** the person you deal with (one of the customer's contacts). **Customer reference:** the customer's own order number, printed as *Your reference*.
- **Salesperson:** the customer's salesperson, else whoever enters the document. The sales analysis counts revenue per salesperson.
- **Bill to** and **Ship to:** filled from the customer's default billing and shipping addresses when you save, and kept as text on the document, so a printed or e-mailed document keeps the address it was sent to even when the customer moves. Change them on the document for a one-off address.
- An order's details go onto its invoice.

### Quotation validity and versions

- A new quotation is valid for the days set in the [sales settings](#sales-and-crm-settings) (30 by default; 0: no end date). Change **Quotation valid until** on the quote if you like.
- Quotations whose date has passed become **Expired**: every day with the daily job **Expire old quotations** (company server), or whenever the job runs. An expired quotation cannot be confirmed. Salespeople see their quotations that run out within 3 days in their notifications.
- **Revise (new version)** on a quotation (open or expired) makes a copy dated today with a new validity: *SO-00012* becomes *SO-00012-v2*, the old one is marked **Superseded** and links to the new one, and a deal it came from follows the new version. The panel lists the other versions.

### Credit limits

Finance or a manager sets a **Credit limit** on a customer (0 = no limit); sales staff see it but cannot change it. When a quotation is confirmed, JERP adds up, with tax, the customer's open invoices and confirmed orders that are not invoiced yet, less credit notes not used or refunded. If the new order goes over the limit, the order says so, and **Company settings → Orders over a customer's credit limit** decides what happens:

- **Confirm, with a warning** (default): the order is confirmed; the message and the audit log name the amount.
- **Only managers and finance confirm**: salespeople are refused.
- **Cannot be confirmed**: the customer pays first, or finance raises the limit.

The limit is checked when a quotation is confirmed. Invoices written without an order, and contract or project invoices, are not stopped, but they count towards the limit once they are posted.

### Print or e-mail an invoice

Open the invoice and click **Print**. A clean A4 document opens with your company details, which you set under **Company settings**: the payment terms and due date, your bank account (**Company IBAN** and **BIC**) for the transfer, the delivery date of the order's goods, and your VAT ID in the footer (left out when you have none). Choose *Save as PDF* in the print dialog to attach it to an e-mail. With several VAT rates the VAT is shown per rate; tax-free and reverse-charge lines get their note, and with the legal details filled in the footer carries them (see [Printed invoices](finance.md#printed-invoices)). Enter the **Service date** or the **Service from / to** period on the invoice when it was not a delivery of an order. **E-invoice XML** next to **Print / PDF** downloads the invoice as XRechnung, EN 16931 or Peppol UBL file: see [E-invoices](finance.md#e-invoices).

### Sales analysis

**Reports → Sales analysis** shows the net revenue of posted invoices in the period, less credit notes for returns, by **customer**, **product**, **product category**, **salesperson** or **month**: quantity, net revenue, cost, margin and margin %, and how many invoices. Cancelled invoices do not count. The cost is what the delivered goods of the invoiced orders cost (from their stock movements); services and invoices without an order have no cost. **CSV** downloads the table.

### Price lists

<img src="../icons/sales.svg" width="32" align="right"/>

Give key customers their own prices.

1. **Price lists → New**: name, validity dates (optional) and a **general discount %** that applies to every product without its own line.
2. Add lines for special products: product, **unit price** (leave 0 to keep the normal price), **discount %** and **minimum quantity**. Add several lines for the same product to create volume breaks, for example 10 % from 1 piece and 15 % from 50 pieces.
3. Open the customer and choose the price list in **Price list**.

When you pick a product on a quote, order or invoice for that customer, the price and discount come from the price list. When you then change the quantity, the line moves to the volume break for the new quantity, as long as you have not typed a price of your own (a price you typed is kept). Lines you leave at price 0 are also priced when you save.

A price list has a **currency** (empty: the company's). A customer invoiced in another currency (its **Currency** field) gets quotations, orders and invoices in it: prices from a list in that currency as they are, other prices converted at the rate of the document's date. See [Other currencies](finance.md#other-currencies).

### Returns and credit notes

<img src="../icons/returns.svg" width="32" align="right"/>

1. **Returns → New**, or **New return** on a posted invoice or a customer. Choose the customer, the original invoice, the warehouse and the returned lines, and write the reason. With an invoice, each returned line must be on that invoice, and JERP takes the price, discount and VAT from the invoice line it comes from. When the invoice has the same product on several lines (for example at different prices), JERP takes the units back from the first of those lines first and splits your line when it covers more than one, each part at its own price. You can return at most what each invoice line sold, minus earlier returns: JERP tells you how much is left. **New return** on an invoice fills in every line that can still be returned, with the quantity left; lower the quantities or remove the lines that do not come back. The *Invoice line* column shows which invoice line each returned line takes back.
2. **Receive goods** when the parcel arrives. Products go back into stock at their current cost, and the value is booked back from cost of goods sold to inventory. Goods on an invoice you wrote directly, without a sales order, never left stock in JERP, so stock stays as it is.
<img src="../screenshots/returns.png" alt="A credited customer return in its side panel" width="100%"/>

3. **Issue credit note.** The credit first settles what the invoice still has open (its status follows: *Partial* or *Paid*). Whatever is left becomes the customer's **credit** (account 2150 *Customer credits*). No money leaves the bank at this point. Returns of services only can be credited right away. The credit note gets its number from the credit note sequence (for example *CN-2026-00004*, see [Document numbers](finance.md#document-numbers)). A return without an invoice is an exception: only a manager or administrator can credit it.
   *Example:* invoice 1,000, the customer paid 800, goods worth 300 come back: 200 settles the invoice (now *Paid*), and 100 is kept as customer credit.
4. **Refund to customer** (managers and administrators, but not whoever issued the credit note; see [Approval rules](administration.md#approval-rules)) pays the customer credit back from the bank, once. Use it only when the customer wants the money rather than the credit. A refund never exceeds what the customer actually paid on the invoice, minus earlier refunds on it: a credit for an unpaid invoice is never paid out.
5. **Print credit note** gives a printable credit note for the customer.

An invoice with returns cannot be cancelled: cancel its draft returns first, and for goods already received issue the credit note instead. Receiving and crediting a return also check its invoice again: a return whose invoice is cancelled or not posted is refused.

**A credit note without goods.** For a price reduction, a service not delivered or a goodwill credit, use **Credit note** on the posted invoice. It opens a return marked **Credit note only**, with the invoice's lines: lower the quantities or prices to what you credit, remove the rest, choose the reason and click **Issue credit note**. Nothing comes back into stock, and the amounts are not limited to the invoice's prices. Together, the credit notes of an invoice never credit more than its total: a partial credit note can be at most what is still creditable, the invoice total less earlier credit notes and returns, and JERP says how much that is when it refuses one. For a goodwill credit above that, switch on **Company settings → Sales & CRM → Allow credit notes above the invoice** (off by default): the excess then becomes customer credit, and the integrity check lists it as information only. It settles the invoice and keeps any rest as customer credit like any credit note, and **Print credit note** prints it.

**Cancelling a posted invoice** that has no payments and no returns issues a credit note for the whole invoice, with its own number: see [Credit notes](finance.md#credit-notes).

Cancelling the invoice of a sales order makes the order *Delivered* again (*Confirmed* when it has no stock items), so you can invoice it once more.

### Contracts and subscriptions

<img src="../icons/contracts.svg" width="32" align="right"/>

<img src="../screenshots/contracts.png" alt="Contracts page with recurring revenue" width="100%"/>

Use contracts for anything you bill again and again: software subscriptions, maintenance agreements, support plans.

1. **Contracts → New**, or **New contract** on a customer: customer, type, start date, term in months, **billing cycle** (monthly, quarterly, yearly), **amount per billing period** and VAT rate. Tick **Auto renew** if the contract continues by itself.
2. Click **Activate**.
3. Click **Bill due periods** on the Contracts page (on a contract the button is called **Bill all due contracts**, because it bills every contract). JERP creates and posts one invoice for every period that has started and has not been billed yet, and moves the **Billed until** date. Running it again the same day bills nothing twice. A last period cut short by the end date costs the full amount. Cancelling the latest invoice of a contract makes its period due again; if the customer has left, cancel the contract too.
4. At the end date, contracts with *Auto renew* extend by one term; the others become *Expired*. **Renew** extends a contract by hand.

The Contracts page shows **monthly recurring revenue (MRR)**, the yearly value, the periods waiting to be billed and contracts ending within 30 days without renewal. The sidebar number next to **Contracts** counts the periods to bill.

### Sales and CRM settings

Administrators set these under **Company settings → Sales & CRM**:

| Setting | Default | What it does |
|---|---|---|
| Customer numbers / Vendor numbers | *C-{seq:5}* / *V-{seq:5}* | The number new customers and vendors get. `{seq}` or `{seq:5}` is the running number, `{YYYY}` the year. Empty: you number them by hand. |
| Quotations are valid for (days) | 30 | The validity of new quotations; 0: no end date. |
| Language of documents | English | For customers without a language of their own. |
| Remove personal data … untouched for (months) | 0 (never) | The retention rule of the daily job *Anonymize inactive contacts and leads*. |
| Pipeline stages | standard | A name, the probability of new deals, and whether each open stage is used. *Won* and *Lost* always count 100 % and 0 %; the forecast categories stay with the stages. The names are used wherever stages show: the board, the deal list and panel, the forecast report and dashboard, and exports. |
| Allow credit notes above the invoice | off | Off: the credit notes of an invoice credit at most its total, less earlier credit notes. On: a credit note only (goodwill) may go above it; the excess becomes customer credit. |

The daily jobs *Expire old quotations* and *Anonymize inactive contacts and leads* are switched on under **Daily jobs**, and the e-mail texts per language under **E-mail** (see [Administration](administration.md#company-settings)).

**Importing** contacts, leads and opportunities from a spreadsheet works like the other imports (**Data → Import**, or **Import** on their lists): contacts are matched by e-mail or name at the same customer, leads by e-mail or name and company, deals by number or name at the same customer. Check the file first; nothing is imported while a row has an error.

---

## Customer portal

On a [company server](../SERVER.md), your customers can sign in to their own **customer portal**. There they see their quotations, orders, deliveries, invoices, credit notes, payments and open balance, print them, and answer you online. The desktop and mobile apps working on their own data and the stand-alone web version have no portal: there the section on the customer says so (an app [connected to the company server](administration.md#connect-the-app-to-the-company-server) has it).

**Invite a contact** (you need access to sales):

1. Open the customer. Under **Customer portal**, click **Invite to portal**.
2. Pick one of the customer's contacts (name and e-mail are filled in) or enter someone else, and click **Invite**. Their e-mail address is their username.
3. With e-mail set up on the server, they get a link to choose their password. Without e-mail, JERP shows the link: send it to them yourself, and to nobody else. It works once, for 7 days. **New link** sends a fresh one (for example when they lost it); older links stop working.
4. **Switch off** ends their access at once (and signs them out); **Switch on** gives it back.

Portal accounts have the role *Customer*. You cannot make one in **Users & roles**, and they are never linked to an employee.

**What the customer sees.** Only their own company's documents, and only what is meant for them:

- **Quotations** only after you click **Show in customer portal** on the quotation (**Hide from customer portal** takes it back). Drafts you are still working on stay hidden.
- Confirmed **orders**, their **deliveries** with carrier and tracking number, posted **invoices** (never drafts), **credit notes** and **payments**.
- Their **requests** (cases) and **returns**.
- Of your company: name, address, logo and colours, currency, bank details, payment terms, and what the printed documents show. Nothing else: no other customers, no costs, accounts, warehouses, internal notes or attached documents, and of your staff only the name and e-mail of their contact.

**What the customer can do:**

- **Accept a quotation**: they type their full name as signature and may add their own order number. JERP records who accepted it, when and the signature; the quotation is then locked and no longer expires. It is *not* confirmed by itself: the salesperson gets a to-do *Confirm …* and confirms it as usual (credit limit and stock checks stay with you). The quotation's panel shows the answer.
- **Decline a quotation** with a reason. The quotation is cancelled and the salesperson gets a to-do.
- Expired, replaced or withdrawn quotations cannot be answered.
- **Return goods** from an invoice line: this makes a **draft return** for you to check, receive and credit as usual (see [Returns and credit notes](#returns-and-credit-notes)).
- **Open a request**: a case with origin *Web*, owned by their salesperson.
- **Report changed details** (phone, e-mail, delivery address): this opens a case; you check it and change the customer record yourself.

**Limits.** So that nobody floods you with cases or e-mails:

- A portal account sends at most **10 requests a day**: requests, changes of details and returns together. More are refused with a message to try again tomorrow or to call or e-mail you. Change the number under **Company settings → Sales & CRM → Requests and returns a customer portal account may send per day** (1 to 1000).
- JERP counts these on the account itself. Editing a request or a return (its origin, contact or note) does not change the count. Undoing a request gives it back.
- Invitations: each member of staff invites at most 30 people an hour, and one customer gets at most 10 new accounts an hour. The same goes for invitation links. More are refused with the minutes to wait.
- A customer has at most 50 portal accounts. Switch an old one on again instead of inviting the same person twice.

Everything the customer does is in the audit log under their username. The salesperson is the owner of the quotation or invoice, else of the customer.

---

## Customer service

<img src="../icons/service.svg" width="40" align="right"/>

**Cases** are customer questions and problems: a faulty product, a delivery issue, a how-to question.

1. **Cases → New**, or **New case** on a customer or contact. Enter the subject, customer or contact, product, priority and origin (e-mail, phone, web, chat, in person). Choosing a contact fills in the customer.
2. JERP sets the **due date** from the priority: *Urgent* 1 day, *High* 2 days, *Medium* 3 days, *Low* 5 days. If you change the priority, the due date is calculated again.
3. Work the case on the **board**: *New → Working → Waiting → Resolved → Closed*. Drag the card, or use **Start working**, **Waiting on customer**, **Resolve** and **Close**. **Reopen** brings a case back.
4. Write the **resolution** before you resolve. The panel shows whether the case was resolved within the service level.
5. Log calls and e-mails with the customer in the case's **Activity** section. They appear on the customer's timeline too.

Overdue cases are marked red on the board, counted next to **Cases** in the sidebar and listed under *Needs attention* on the dashboard.

> The **Support** role sees cases, the CRM and activities. It does not see finance, HR or purchasing.

### Knowledge base

<img src="../icons/knowledge.svg" width="32" align="right"/>

1. **Knowledge base → New**: title, category, keywords, related product and the article text. New articles are *Draft*.
2. Set the status to **Published** when the article is ready. *Archived* articles stay for reference but are no longer suggested.
3. When you open a case, **Suggested articles** lists published articles whose title, keywords or product match the case. Click one to read it and send the answer to the customer.

---

← [Getting started](getting-started.md) · [Contents](../GUIDE.md) · [Purchasing, inventory and manufacturing](purchasing-inventory-manufacturing.md) →
