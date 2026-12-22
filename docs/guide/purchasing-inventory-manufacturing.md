[User guide](../GUIDE.md) › **Purchasing, inventory and manufacturing**

# Purchasing, inventory and manufacturing

**On this page:** [Purchasing: from order to payment](#purchasing-from-order-to-payment) · [Supplier portal](#supplier-portal) · [Inventory](#inventory) · [Manufacturing](#manufacturing)

## Purchasing: from order to payment

<img src="../icons/purchasing.svg" width="40" align="right"/>

### Purchase requests and approval

Anyone can ask for something to be bought; a buyer turns approved requests into orders.

1. **Purchase requests → New**: what you need (lines), when you need it, the reason and optionally a vendor. Click **Submit for approval**. Only you and the people who approve requests can change, submit or cancel it.
2. A manager, buyer or accountant sees it in **Approvals** (and on the dashboard) and clicks **Approve** or **Reject**. A rejected request can be changed and submitted again.
3. The buyer opens the approved request and clicks **Create purchase order**. JERP uses the chosen vendor, or the product's preferred or last vendor, and fills in missing prices from the product cost. The request becomes *Ordered* and links to the new order.

### From order to payment

1. **Vendors → New**: add the supplier with payment terms. You can also open a vendor and click **New purchase order**.
2. **Purchase orders → New**: choose the vendor, the warehouse and the lines, then click **Save**. The status is *Draft*.
3. Click **Send to vendor**. The status becomes *Ordered*. Lines without a price get the vendor's price from **Vendor prices** (see below).
4. When the goods arrive, click **Receive all**, or **Receive in parts** to enter what really came (see [Goods receipts](#goods-receipts-in-parts)). Stock goes up, the moving-average cost is updated, and the value is booked against the *GR/IR clearing* account (2050). Click **New inspection** to record an incoming quality check.
5. When the supplier's invoice arrives, click **Enter vendor bill** (see [Vendor bills and the three-way match](#vendor-bills-and-the-three-way-match)). **Bill at order prices** creates and posts the bill at once, for what was received and not billed yet.
6. To pay, open the bill and click **Pay bill**.

The order shows on its panel what each line ordered, received and billed and what is still to come (the *back order*). It stays *Ordered* until everything has come, then becomes *Received*, and *Billed* when all of that is billed.

### Goods receipts in parts

**Receive in parts** prepares a *goods receipt* (number GR-…) with what is still to come. Lower the quantities to what arrived, enter the vendor's delivery note number, the **lot** (or serial numbers) and expiry date of tracked products and the **bin** where they go, or scan the barcodes in the **Scan** box. Click **Validate**: the goods come into stock at the order's price. What did not come stays on the back order; receive it later the same way. If the rest will not come, click **Close back order** (or **Cancel**) on the order.

More than ordered is refused, unless the company allows a margin (*Over-receipt allowed* under [Company settings → Inventory](administration.md#inventory)).

**Quarantine:** when the company inspects goods on arrival (*Receive goods into quarantine until inspected*), received goods go to the bin *QUARANTINE* and an incoming inspection is created for each product. They count as on hand but cannot be delivered. When the inspection is **Passed**, the goods move to their bin; when it fails, send them back with **Return to vendor**.

**Return to vendor:** open the goods receipt and click **Return to vendor**. A return (number RV-…) is prepared with what can still go back; lower the quantities and click **Send back**. The goods leave stock at what they cost when they came in (a difference to today's average goes to *Purchase price variances*, 5200). If they were billed already, a **draft vendor credit note** is made for them: post it when the vendor's credit note arrives.

**Reverse** on a goods receipt takes it back as a whole, as if the goods never came: only while nothing of it is billed. The order is open for the goods again.

### Vendor bills and the three-way match

**Enter vendor bill** (on the order, or on a goods receipt for that receipt only) creates a **draft** bill with what was received and not billed yet, at the order's prices. Compare it with the vendor's invoice:

- enter the **vendor's invoice number** (required to post) and **invoice date**; the bill date is the posting date;
- change quantities or prices to what the vendor charges, and add freight or other charges as lines of their own (with their account).

On **Post** JERP matches the bill against the order and the receipts:

| Check | Rule |
|---|---|
| Quantity | Not more than was received (plus *Bills: more than received allowed*). |
| Price | Within *Bills: price difference allowed without approval* (5 % by default) of the order's price. Beyond it someone in finance or a manager clicks **Approve price difference** first. |

The received goods are cleared from GR/IR (2050) at exactly the value they were received at; a price difference goes to **Purchase price variances** (5200), other charges to their accounts. An order in [another currency](finance.md#other-currencies) (the vendor's **Currency**) fixes its rate when it is sent: goods are received at that rate, the bill is booked at its own, and the difference between the two goes to the price variances too. Cancelling a posted bill reverses all of it, and what it billed can be billed again.

### Landed costs

Freight, customs duty or insurance can be added to the value of the goods they belong to. On the bill (of the carrier, or other-charge lines on the vendor's bill), list the **goods receipts** under *Landed cost for goods receipts* and choose how the cost is shared (*By value* or *By quantity*; the default is in Company settings). When the bill is posted, the share of goods still in stock raises their average cost (stock moves of type *Revaluation*); the share of goods already sold goes to *Cost of goods sold*. A bill whose cost went into stock cannot be cancelled: enter the vendor's credit note instead.

### Vendor prices

**Vendor prices → New**: vendor, product, the vendor's item number, price (per unit, or per the unit you choose, for example a box), minimum order quantity, lead time in days and how long the price is valid. New purchase order lines without a price get the vendor's best price for the quantity; material planning buys from the vendor with the best price and plans with its lead time.

Bills for things that are not stock, such as rent or utilities, can be entered directly under **Vendor bills → New** with their expense account. They start as drafts: check them and click **Post**. A bill must come to more than zero; a supplier's credit note is not entered as a negative bill.

### Requests for quotation

Before a larger purchase, ask several vendors for their prices and buy from the best.

1. **Requests for quotation → New**: the items (product or description, quantity, unit and the date you need them), the date the answers are due, the vendors to ask and notes for them. Or open an approved purchase request and click **Request quotations**: the request's items go on a draft, with the request's vendor, the products' preferred vendors and every vendor with a price for them.
2. Click **Send to vendors**. The request gets its number (RFQ-…). Click **Print** to print it, or to e-mail it to each vendor: choose the vendor, and **E-mail** opens your mail program with the vendor's address. A vendor added later gets it with **Send to new vendors**. Once sent, the items cannot be changed: cancel the request and make a new one.
3. When a vendor answers, click **Enter quote** next to the vendor on the request. Enter, per line, the price of one unit, the quantity offered (empty: as asked), the lead time in days and the smallest quantity the vendor sells; then freight, other costs, payment terms and the date the quote is valid until. Only vendors on the request can quote, once each. Amounts are in the quote's currency (empty: the vendor's); the comparison shows quotes in [other currencies](finance.md#other-currencies) in the company's currency at today's rate, with their own amounts below, and the purchase orders of an award are in the quote's currency.
4. The request shows the **comparison**: per line each vendor's price, total, share of freight and other costs (shared by value), landed cost per unit, delivery date against the date needed, and whether the quantity reaches the vendor's minimum; per quote the totals, payment terms, validity and the vendor's score. The best of each is marked. Quotes that ran out cannot be chosen.
5. Choose the quote for each line (**Best per line** picks the lowest landed cost per unit, **All to** a vendor gives it every line it quoted), and click **Award**. Tick **Update vendor prices** to keep the quoted prices under **Vendor prices**. JERP makes one draft purchase order per vendor at the quoted prices; freight and other costs are written in its notes, to expect on the bill. The chosen quotes become *Selected*, the others *Rejected*, the request *Closed*, and its purchase requests *Ordered*. Send the orders as usual.

**Cancel** on a request cancels it and declines its open quotes; **Decline** on a quote declines it alone. Requests for quotation and quotes are seen by the roles with purchasing.

### Vendor scorecards

The vendor's panel shows its **scorecard**, worked out from its history:

| Measure | How |
|---|---|
| On time | Goods receipts that came by the order's expected date. |
| Quantity accuracy | What came against what was ordered, on orders that are complete. |
| Quality | Goods kept (not sent back) and inspections passed. |
| Price trend | The last price paid for each product against the average before it. |
| Response | Requests for quotation answered, and the days the answers took. |
| Orders and spend | Orders sent and their net value. |

The **score** weighs on time 40 %, quality 30 %, quantity 20 % and answering requests 10 %, of what there is to go by. The comparison of quotes shows it for each vendor.


## Supplier portal

On a [company server](../SERVER.md), your vendors can sign in to their own **supplier portal**. There they answer your requests for quotation, confirm your purchase orders, announce deliveries, send their invoices and see when you paid them. The desktop and mobile apps working on their own data and the stand-alone web version have no portal: there the section on the vendor says so.

**Invite a person at a vendor** (you need access to purchasing):

1. Open the vendor. Under **Supplier portal**, click **Invite to the supplier portal**.
2. Name and e-mail start as the vendor's contact person and e-mail; change them if someone else answers you. Click **Invite**. Their e-mail address is their username.
3. With e-mail set up on the server, they get a link to choose their password. Without e-mail, JERP shows the link: send it to them yourself, and to nobody else. It works once, for 7 days. **New link** sends a fresh one; older links stop working.
4. **Switch off** ends their access at once; **Switch on** gives it back.

Each member of staff invites at most 30 people an hour, and one vendor gets at most 10 new accounts an hour. More are refused with the minutes to wait. A vendor has at most 50 accounts.

Supplier portal accounts have the role *Supplier*. You cannot make one in **Users & roles**, and they are never linked to an employee or a customer.

**What the vendor sees.** Only their own company's documents, and only what is meant for them:

- **Requests for quotation** sent to them, with the items, quantities and dates needed. Of the vendors asked they see only themselves, and of an award only whether their own quote won.
- Their own **quotes**.
- **Purchase orders** once sent (never drafts), with what you asked for, prices and the delivery address; without your internal notes, accounts or cost centers.
- The **goods receipts** of those orders (what you received and when), their **invoices** (posted bills, and the ones they sent in the portal while you check them) and the **payments** on them.
- Of your company: name, address, e-mail, phone, logo and colours, and what the printed documents show. Nothing else: no other vendors, no customers, stock, costs, comments or attached documents, and none of your staff.

**What the vendor can do:**

- **Quote** for an open request, until its due date: per line a price (lines without one are not offered), the quantity, the lead time; freight, other costs, payment terms and how long the prices hold. Until you award or cancel the request they can update their quote; the request gets a note, and the first quote gives its owner in purchasing a to-do. Compare and award as usual (see [Requests for quotation](#requests-for-quotation)).
- **Confirm a purchase order** with the delivery date you asked for, or **propose another date**. A proposal does not change the order: you get a to-do and the order's panel shows **Accept date** (it becomes the expected date) and **Decline** (the vendor sees that you keep your date).
- **Announce a shipment**: when it left and arrives, carrier, tracking number and the quantity of each line. The order's panel lists the announcements and you get a to-do; receive the goods as usual when they come.
- **Send an invoice**: invoice number, date, total and the order it is for. This makes a **draft bill** (from the order's lines when it names one, else one line with the total) with the vendor's invoice number and date. A vendor never posts a bill: you get a to-do, check it as usual (the three-way match applies) and post it, or cancel it. The vendor sees it as *Being checked* until then. They cannot send the same invoice number twice.
- **Ask for a change of details** (contact person, phone, e-mail, address): the vendor record does not change by itself, you get a to-do. Bank details are never changed this way.
- Change their password, preferences and two-factor sign-in.

They cannot attach documents, and each account sends at most 60 answers and notices a day. JERP counts these on the account itself, so deleting the notes they left does not change the count. Every action is in the audit log and leaves a note on the record. The to-dos go to the last person in purchasing who worked on the record, else to someone with purchasing.

---

## Inventory

<img src="../icons/inventory.svg" width="40" align="right"/>

<img src="../screenshots/stock.png" alt="Stock levels per warehouse" width="100%"/>

| Page | Use it to… |
|---|---|
| **Products** | Create items (*Stockable*, *Consumable* or *Service*) with SKU, barcode, prices, tax rate, reorder level, **safety stock**, **minimum order quantity** and **order multiple**, **preferred vendor** and **lead time** (used by material planning), **other units** (a box of 12) and whether it is tracked by **lot** or **serial number**. The panel shows stock by warehouse, bin and lot, and what is reserved and available. |
| **Warehouse mode** | Receive, put away, pick, pack, ship, transfer, count and inspect returns by scanning barcodes, on a handheld scanner or a phone (see [Warehouse mode](#warehouse-mode)). |
| **Stock levels** | See quantity, **reserved**, **available** and value per product and warehouse, and lots that expire soon. Tick **Only items to reorder** to see what is low. Click **Adjust** to correct a single product. |
| **Deliveries** | Delivery notes of sales orders (see [Sales and CRM](sales-and-crm.md#deliveries-in-parts-and-back-orders)). |
| **Stock moves** | The full stock ledger: receipts, deliveries, returns, transfers, production, counts and adjustments, with lot, bin and document. |
| **Stock transfers** | Move goods from one warehouse to another (see [Stock transfers](#stock-transfers)). |
| **Stock counts** | Count a warehouse and post all differences at once (see [Stock counts](#stock-counts)). |
| **Warehouses** | Add locations. |
| **Inventory reports** | Stock valuation on any date, movements of a period, stock aging and lot traceability (see [Inventory reports](#inventory-reports)). |

**Adjusting one product:** on **Stock levels**, click **Adjust** next to a product. Choose the warehouse, enter the difference between the counted and the shown quantity (for example `-3` if three are missing), and save. The value of the difference is booked to *Inventory adjustments*. Goods you add at another unit cost change the average cost, as a goods receipt does; goods you take out always leave at the average cost.

**Costing:** stock is valued at the **moving average cost**, the only method JERP uses. Goods coming in (receipts, production, adjustments, landed costs) blend their cost into the average; goods going out (deliveries, consumption, adjustments, counts) leave at it. A return to a vendor leaves at its received cost.

### Units of measure

A product is kept in its **unit** (pcs, kg, l). Under **Other units** add package units with how many stock units they hold and their own barcode (box = 12 pcs). Choose the **purchase unit** and **sales unit**: new order lines use them, priced per that unit. Quantities on orders, deliveries and receipts are in the line's unit and converted to the stock unit for stock; a unit the product does not have is refused. Scanning a box's barcode counts a whole box.

### Reservation and availability

Confirmed sales orders **reserve** what they have still to deliver in their warehouse. **Available** = on hand (out of quarantine) − reserved. When a quotation is confirmed, its goods are checked against what is available, as Company settings say: confirm with a warning (default), refuse, or do not check.

### Lots, serial numbers and expiry

Set **Tracking** on the product to *Lot* or *Serial number*. Goods receipts then need the lot (with an optional expiry date) or one serial number per piece (separated by commas); a serial number can be in stock once only. Deliveries take the lots that expire first (*first expired, first out*) and list them on the delivery note. **Inventory reports → Lot trace** shows where a lot or serial number came from and to which customers it went. Lots expiring within the warning period (30 days by default) show on **Stock levels**.

### Bins

A warehouse can be divided into bins (shelf, rack). Goods receipts, deliveries, counts and adjustments have a **bin** field; the product's panel shows the stock by bin. Bins are optional: goods without a bin are taken first.

### Stock counts

1. **Stock counts → New**: the warehouse and date, optionally only one product **category** or **bin**. JERP takes a snapshot of what should be there (by product, lot and bin).
2. Enter the counted quantities, or open the count on a phone and **scan** each item (each scan adds one, or the quantity you enter). Print the **count sheet** for counting on paper.
3. Click **Post count**: every difference becomes a stock move of type *Count* at the average cost, all booked in **one entry** against *Inventory adjustments*. Lines left empty are not changed.

While a count is open, no goods move in that warehouse (deliveries, receipts, adjustments are refused), so the count stays right. Turn this off under Company settings if you count during work.

### Inventory reports

| Report | Shows |
|---|---|
| **Valuation** | Quantity and value of each product on any past date, at the cost of the stock moves up to then; it matches the inventory account on that date. |
| **Movements** | Opening stock, received, issued, adjusted, transferred and closing stock of a period. |
| **Stock aging** | How long the stock has been there: 0–30, 31–90, 91–180 and more than 180 days. |
| **Lot trace** | Every move of a lot or serial number, with its order, document and customer or vendor. |

**Cost price:** while a product is in stock, its cost price is the average cost of that stock and cannot be edited. To revalue the stock, take it out with an adjustment and book it in again at the new unit cost.

### Stock transfers

To move goods between warehouses, open **Stock transfers → New** (or **Transfers** on **Stock levels**). Choose the date, the warehouse the goods leave (**From**) and the one they go to (**To**), and the products with their quantities. Click **Save**: the transfer is a *Draft* and can still be changed or deleted.

- **One step** (the default): click **Complete transfer**. The goods leave one warehouse and arrive in the other at once.
- **Ship and receive** (turn on *Transfers are shipped and received* under [Company settings → Inventory](administration.md#inventory)): click **Ship** when the goods leave. Until the other warehouse clicks **Receive**, they show in the column **In transit** on **Stock levels** and on the product. **Take back** returns goods in transit to the source warehouse and cancels the transfer.

A transfer is refused when the source warehouse (or, for **Receive**, the goods in transit) holds less than it moves; nothing is moved then. The goods move at their average cost: the stock moves of type *Transfer* carry the transfer's number, nothing is posted and the inventory account keeps its value, as the goods stay in the company. The average cost does not change.

Once shipped or completed, a transfer can no longer be changed. To undo a completed one, click **Reverse**: a counter-transfer with its own number moves the same goods back at once (refused if they have left the destination since). Both transfers link to each other. **Print transfer note** prints the list of goods with room for the signatures of sender and receiver.

The [data integrity check](administration.md#data-integrity) watches that the stock of every warehouse, and the goods in transit, never go below zero.

### Warehouse mode

**Inventory → Warehouse mode** fills the screen with large buttons, for a handheld scanner or a phone. Choose the warehouse at the top (the device remembers it), then one of the tasks. Everyone with access to inventory uses it; **Receive** also needs access to purchasing.

**Scanning.** The scan field always has the cursor: a handheld scanner types the code and presses Enter. On a phone, the camera button reads barcodes with the camera where the browser can (Chrome on Android, for example; the address must be *https*). Without it, type the code. JERP reads a code as:

- a document by its number: purchase order, goods receipt, sales order, delivery, transfer, return or stock count;
- a product by its **barcode** or **SKU**, or a package unit's barcode (a box's barcode counts the pieces in the box). Barcodes are unique: a product cannot be saved with another product's barcode or SKU;
- a lot or serial number;
- a bin of the warehouse.

Each scan shows its result large in green or red, with a beep and a vibration where the device has them (the bell button turns them off). There is no extra message in the corner: the large one is the answer. Warehouse mode works online only: every scan is checked against the company data.

| Task | What happens |
|---|---|
| **Receive** | Scan the purchase order (or choose it): JERP opens its draft goods receipt or starts one, and lists what is ordered, received before and scanned now. Scan each product (scanning it again adds one), enter the quantity, the lot or serial numbers and the expiry date, and the bin (JERP suggests one). Receiving more than ordered is allowed up to the over-receipt tolerance. **Done** books the receipt; partial receipts leave the rest open. |
| **Put away** | Scan a product or lot: JERP shows where it is and suggests a bin: the bin that holds most of the product, else one with products of the same category, else an empty known bin. Scan the bin and click **Move**. |
| **Pick** | Choose or scan confirmed sales orders and click **Pick list**: one list for all of them (a wave), in the order of the bins (A-2 before A-10) and taking the lots that expire first. Go to each bin, scan it, then scan the goods. What is not in stock shows as missing. **Finish** prepares a draft delivery per order with exactly what was picked. |
| **Pack** | Scan the delivery (or its sales order), set the number of packages, put each line into a package and enter weight and size. A line can go into several packages: click **Split** and enter how much goes into each package. JERP shows how much of the line is packed, and refuses to pack more than the line holds. **Print labels and slip** prints a shipping label per package (ship-to address, package *n of m*, weight, the delivery number as a Code 128 barcode) and the packing slip. |
| **Ship** | Scan the delivery, enter the carrier and scan the tracking number, then **Ship**: the goods leave the stock. |
| **Transfer** | Choose the destination warehouse and scan the goods, then **Move the goods** (at once, or shipped and received when transfers go in two steps). Or scan a transfer to ship, complete or receive it. Goods with a lot or serial number, or kept in bins, move like in **Put away**: scan the product or lot, check the lot and the bin they come from, and click **Add**. For serial numbers, scan each one. **To bin** is the bin they go into in the other warehouse. A lot keeps its expiry date. **Reverse** puts the goods back into the bins they came from. |
| **Count** | Scan a bin (or count the whole warehouse) and each product in it; enter how many there are. A code that is no bin yet asks *New bin X?*. Confirm it (or scan it again) to count it as a new bin; the goods counted there go into it. **Finish** books the count; with *What was not scanned is not there*, products expected in the bin but not scanned are counted as none. |
| **Returns** | Scan a customer return and inspect the goods: **Good** puts them back into stock (into the bin scanned), **Quarantine** holds them in the bin *QUARANTINE* (not available for sale), **Scrap** books them as not restocked. Goods in quarantine are later released into stock or scrapped. The credit note stays with sales. |

Bins are free text: a bin exists once goods were put into it. *QUARANTINE* is reserved for returns waiting for inspection.

---

## Manufacturing

<img src="../icons/manufacturing.svg" width="40" align="right"/>

1. **Bills of materials → New**: choose the finished product, the quantity produced, and the components with their quantities. A product cannot contain itself, not even through the bill of materials of one of its components: JERP names the component that closes the circle.
2. Open the BOM and click **New work order**, or use **Work orders → New**. Enter how many to produce and the warehouse.
3. Click **Start** when production begins. This step is optional.
4. Click **Complete**. JERP consumes the components, adds the finished goods to stock at the summed component cost, and books the value move. Services on the bill of materials (labour, for example) are for information: nothing is consumed and their cost is not added.

If a component is short, JERP tells you which one and how many are missing. Nothing is changed.

**Revisions of a bill of materials**

- A bill of materials used by a work order in progress cannot be changed. The order keeps the revision it started with.
- To change it, open it and click **New revision**. JERP copies it as the next revision (2, 3 …), valid from today. Change the date if needed.
- A work order takes the newest revision valid on the day it starts. A revision without a *valid from* date replaces nothing: use that for alternatives of the same product.
- Revisions of one bill of materials have the same product and name. A routing of one revision fits the others too.

### Material planning (MRP)

<img src="../icons/planning.svg" width="32" align="right"/>

<img src="../screenshots/planning.png" alt="Material planning with buy and make suggestions" width="100%"/>

Open **Material planning**. For every product JERP shows:

| Column | Meaning |
|---|---|
| **On hand** | Stock in all warehouses (or the chosen one) |
| **Demand** | What is still to deliver on confirmed sales orders, plus components needed by planned work orders |
| **Supply** | What is still to receive on open purchase orders, and planned production |
| **Projected** | On hand + supply − demand (red when below zero) |
| **Suggested** | When projected stock falls below the reorder level or the safety stock: enough to reach twice the reorder level (at least the safety stock), raised to the minimum order quantity of the product and of the vendor's price, and rounded up to the order multiple |
| **Action** | *Make* for products with a bill of materials, *Buy* for the rest |
| **Vendor** | The vendor with the best price (**Vendor prices**), else the preferred or last vendor |
| **Needed by** | Today plus the vendor's (else the product's) lead time |

Choose a warehouse at the top to plan it alone; its orders are then for that warehouse. Click **Create suggested orders**. JERP creates **draft purchase orders**, one per vendor and at the vendor's prices, and **planned work orders**. Check them, then send the purchase orders as usual. Products without a vendor are skipped: set a preferred vendor on the product or add a vendor price.

### Routings, work centers and capacity

A **routing** says how a product is made, step by step, and on which **work center**. With a routing, a work order is made operation by operation, planned against the hours the work centers have, and costed at standard. Work orders of products without a routing are made in one step, as described above.

1. **Work centers → New**: a code and name, the **hours per weekday**, the number of **machines or people** working in parallel, the **efficiency** (100 % when an hour of the calendar is an hour of work), the **machine rate** and **labour rate** per hour, and the **equipment** that belongs to it. A machine that is *Down* or *Retired*, or has a maintenance order planned on a day, takes its share of the hours away. Company holidays (**Holidays**, and the public holidays of the company's region) count as days off; half days as half.
2. **Routings → New**: the product or the bill of materials, and the **operations** in order: sequence, name, work center, **setup** minutes (once a work order), **run** minutes per unit, the **yield** (95 % when 5 of every 100 units are lost), the skill it needs, instructions and whether a **quality check** follows it.
3. **Revisions**: a routing used by a started work order cannot be changed. Open it and click **New revision**: JERP copies the operations into revision 2 (and so on), with the date it is valid from. A work order takes the newest revision valid on the day it starts; started work orders keep the operations they started with.

**Running a work order with a routing**

1. Click **Start** on the work order. JERP copies the operations of the routing, fixes the **standard cost** of a unit and plans the operations on the work centers.
2. The operations are listed in the work order's panel and on **Production planning**. An operation is *Ready* when the one before it has given good units. Click **Start** when an operator begins and **Report** to enter the setup and run minutes, the **good** units, **scrap** and **rework**, and whether the operation is **done**.
3. Good units of the last operation go into stock straight away (partial completion). Scrapped units consume their materials. When an operation with a quality check is done, a quality inspection is planned for it.
4. Click **Complete**. Units not reported yet are confirmed at standard times, and the work order is closed.
5. If no operation was reported at all, JERP asks first: *No operations reported: confirm all at standard times?* Confirm, or cancel and report the operations.

**Production planning** shows, for each work center and day (or week), the hours planned against the hours available, coloured from free to overloaded. The open work orders are planned one after the other by their planned date (**forward, finite capacity**): every operation takes the earliest free hours of its work center, and the next one may start on the day it ends. Click **Plan again** after changes to write the new dates into the operations.

**Costs**

| | |
|---|---|
| **Standard cost of a unit** | Materials of the bill of materials, raised for the yield losses, plus run time at the work centers' rates (machine + labour), plus the setup spread over the lot |
| **Yield** | Lost units are made up by starting more. Materials are divided by the yield of all operations. The run time of an operation is divided by its own yield and the yield of the operations after it. Setup is not divided by the yield: it happens once a lot, and the lot already counts good units only |
| **Actual cost** | Materials consumed (scrapped units included) plus the reported times at the rates |
| **Variance** | Actual − standard of the good units: positive when it cost more |

The work order's panel compares standard and actual cost. The postings (journal source *Manufacturing*, the work order number as reference):

| When | Debit | Credit |
|---|---|---|
| Time is reported | 1250 Work in progress | 4950 Production time absorbed |
| Materials are consumed | 1250 Work in progress | 1200 Inventory |
| Finished goods go into stock (at standard) | 1200 Inventory | 1250 Work in progress |
| The work order is completed or cancelled | 5300 Production variances (or the other way round) | 1250 Work in progress |

After completion nothing of the work order is left in work in progress. In the German chart template the accounts are 7050, 8990 and 3960. 1250 is a control account: only work orders post to it.

### Quality inspections

<img src="../icons/quality.svg" width="32" align="right"/>

1. **Quality inspections → New**, or **New inspection** on a received purchase order or goods receipt (*Incoming*) or a completed work order (*Final*). Enter the product, inspector, sample size and the number of defects.
2. Click **Passed** or **Failed**. The **defect rate** is calculated for you, and the result is locked. An inspection of goods in quarantine releases them when it passes.

### Plant maintenance

<img src="../icons/maintenance.svg" width="32" align="right"/>

1. **Equipment → New**: code, name, category, location, linked fixed asset (optional) and the **service interval** in days and the **last service** date. JERP calculates the **next service** date.
2. **Maintenance orders → Plan next 14 days** creates a preventive order for every machine that is due. Or open a machine and click **Plan service** or **Report a fault** (a corrective order with high priority).
3. Open the order, click **Start** when work begins, enter the **cost** and the **resolution**, then click **Complete**. The cost is booked to *Repairs and maintenance*, a machine that was *Down* is marked *Operational* again, and its next service date is set to the completion day plus the interval. Starting a corrective order marks the machine *Down* until the order is completed.

A machine's panel shows its maintenance history and total maintenance cost. Overdue orders are counted in the sidebar and shown on the dashboard and the calendar.

---

← [Sales and CRM](sales-and-crm.md) · [Contents](../GUIDE.md) · [Finance and accounting](finance.md) →
