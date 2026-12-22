[User guide](../GUIDE.md) › **Coming from another system**

# Coming from another system

**On this page:** [Words for the same thing](#words-for-the-same-thing) · [Where things are](#where-things-are) · [Bringing the data over](#bringing-the-data-over)

Moving to JERP from another ERP, CRM or HR system? Most things are there under a plainer name. The search at the top (<kbd>Ctrl</kbd>+<kbd>K</kbd>) also finds pages by the words below: type *business partner*, *material*, *goods issue* or *debtors* and it offers the right page.

## Words for the same thing

| Other systems say | JERP says | Where |
|---|---|---|
| Business partner, debtor, client, account (CRM) | **Customer** | Sales & CRM → Customers |
| Business partner, creditor, supplier | **Vendor** | Purchasing → Vendors |
| Contact person | **Contact** | Sales & CRM → Contacts |
| Prospect, suspect | **Lead** | Sales & CRM → Leads |
| Deal, opportunity, sales chance | **Opportunity** | Sales & CRM → Opportunities |
| Quote, offer, sales quotation | **Quotation** (a sales order in status *Quotation*) | Sales & CRM → Quotes & orders |
| Sales order, order acknowledgement | **Sales order** (*Confirmed*), printed as *Order confirmation* | Sales & CRM → Quotes & orders |
| Material, item, article, SKU | **Product** | Inventory → Products |
| Plant, storage location | **Warehouse** (bins inside it) | Inventory → Warehouses |
| Goods issue, outbound delivery | **Delivery** | on the sales order: **Deliver** |
| Goods receipt, inbound delivery | **Receipt** | on the purchase order: **Receive** |
| Material movement, stock transaction | **Stock move** | Inventory → Stock moves |
| Purchase requisition | **Purchase request** | Purchasing → Purchase requests |
| RFQ, request for quotation, tender | **Request for quotation** | Purchasing → Requests for quotation |
| Supplier quotation, bid | **Vendor quote** | Purchasing → Vendor quotes |
| Vendor evaluation, supplier rating | **Scorecard** | on the vendor |
| Bill of materials | **Bill of materials** | Manufacturing → Bills of materials |
| Production order, manufacturing order | **Work order** | Manufacturing → Work orders |
| Accounts receivable invoice, billing document | **Invoice** | Finance → Invoices |
| Accounts payable invoice, vendor invoice | **Bill** | Finance → Bills |
| General ledger, G/L account | **Chart of accounts**, **Account** | Finance → Chart of accounts |
| Journal entry, posting, document | **Journal entry** | Finance → Journal entries |
| Cost center, cost centre, profit center | **Cost center** | Finance → Cost centers |
| Company code, legal entity | **Company** (one per data set) | Administration → Company settings |
| User-defined field, custom field | **Field of your own** | Administration → Company settings → Fields of your own |
| Fixed asset, asset accounting | **Asset** | Finance → Fixed assets |
| Liquidity planning, cash flow forecast | **Cash forecast** | Finance → Cash forecast |
| Foreign currency, exchange rate table | **Currencies & exchange rates** | Administration → Company settings |
| Dunning | **Payment reminders** | Finance → Invoices: **Send reminder** |
| Ticket, service request | **Case** | Service → Cases |
| Personnel, staff, worker | **Employee** | People → Employees |
| Absence, vacation | **Time off** | People → Time off |
| Applicant | **Candidate** | Recruiting → Candidates |

## Where things are

- **Numbers.** Customers and vendors are numbered automatically (*C-00001*, *V-00001*); set the formats under **Company settings → Sales & CRM**. Invoices, credit notes and bills get their numbers when posted: see [Document numbers](finance.md#document-numbers).
- **Several addresses per customer** (billing, shipping, other), the **language** of its documents, and its **customer number** are on the customer: see [Customers and contacts](sales-and-crm.md#customers-and-contacts).
- **Document flow.** Quotation → order → delivery → invoice → payment, each started from the one before: see [Sales orders: from quote to cash](sales-and-crm.md#sales-orders-from-quote-to-cash). Purchasing works the same way.
- **Reports** such as profit and loss, balance sheet, the sales analysis by customer, product or salesperson, VAT and the EU sales list are under **Finance → Reports**.
- **Configuration** that other systems keep in customizing tables is under **Administration → Company settings**: numbers, taxes, currencies, approval rules, pipeline stages, e-mail texts, daily jobs, the logo and document layout, and fields of your own.

## Bringing the data over

Customers, vendors, products with opening stock, employees, the chart of accounts, opening balances, open invoices and bills, contacts, leads and opportunities come over from CSV files exported from the old system: see [Bringing your data over](getting-started.md#bringing-your-data-over). Column names such as *Name 1*, *Kunde*, *Debitor*, *Material number* or *USt-IdNr.* are recognized.

---

← [Troubleshooting](troubleshooting.md) · [Contents](../GUIDE.md)
