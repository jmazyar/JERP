[User guide](../GUIDE.md) › **Purchasing, inventory and manufacturing**

# Purchasing, inventory and manufacturing

**On this page:** [Purchasing: from order to payment](#purchasing-from-order-to-payment) · [Inventory](#inventory) · [Manufacturing](#manufacturing)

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
3. Click **Send to vendor**. The status becomes *Ordered*.
4. When the goods arrive, click **Receive goods**. Stock goes up, the moving-average cost is updated, and the value is booked against the *GR/IR clearing* account. Click **New inspection** to record an incoming quality check.
5. When the supplier's invoice arrives, click **Create bill**. The bill is created with the order's lines and **posted at once** (GR/IR clearing and input VAT against payables); compare it with the supplier's invoice under **Vendor bills**. If they differ, cancel the bill (the order goes back to *Received*), settle the difference with the supplier, and click **Create bill** again.
6. To pay, open the bill and click **Pay bill**.

Bills for things that are not stock, such as rent or utilities, can be entered directly under **Vendor bills → New** with their expense account. They start as drafts: check them and click **Post**. A bill must come to more than zero; a supplier's credit note is not entered as a negative bill.

---

## Inventory

<img src="../icons/inventory.svg" width="40" align="right"/>

<img src="../screenshots/stock.png" alt="Stock levels per warehouse" width="100%"/>

| Page | Use it to… |
|---|---|
| **Products** | Create items (*Stockable*, *Consumable* or *Service*) with SKU, prices, tax rate, reorder level, **preferred vendor** and **lead time** (used by material planning). |
| **Stock levels** | See quantity and value per product and warehouse. Tick **Only items to reorder** to see what is low. Click **Adjust** to correct a count. |
| **Stock moves** | The full stock ledger: receipts, deliveries, transfers, production and adjustments. |
| **Stock transfers** | Move goods from one warehouse to another (see [Stock transfers](#stock-transfers)). |
| **Warehouses** | Add locations. |

**Stock count:** on **Stock levels**, click **Adjust** next to a product. Choose the warehouse, enter the difference between the counted and the shown quantity (for example `-3` if three are missing), and save. The value of the difference is booked to *Inventory adjustments*. Goods you add at another unit cost change the average cost, as a goods receipt does; goods you take out always leave at the average cost.

**Cost price:** while a product is in stock, its cost price is the average cost of that stock and cannot be edited. To revalue the stock, take it out with an adjustment and book it in again at the new unit cost.

### Stock transfers

To move goods between warehouses, open **Stock transfers → New** (or **Transfers** on **Stock levels**). Choose the date, the warehouse the goods leave (**From**) and the one they go to (**To**), and the products with their quantities. Click **Save**: the transfer is a *Draft* and can still be changed or deleted.

- **One step** (the default): click **Complete transfer**. The goods leave one warehouse and arrive in the other at once.
- **Ship and receive** (turn on *Transfers are shipped and received* under [Company settings → Inventory](administration.md#inventory)): click **Ship** when the goods leave. Until the other warehouse clicks **Receive**, they show in the column **In transit** on **Stock levels** and on the product. **Take back** returns goods in transit to the source warehouse and cancels the transfer.

A transfer is refused when the source warehouse (or, for **Receive**, the goods in transit) holds less than it moves; nothing is moved then. The goods move at their average cost: the stock moves of type *Transfer* carry the transfer's number, nothing is posted and the inventory account keeps its value, as the goods stay in the company. The average cost does not change.

Once shipped or completed, a transfer can no longer be changed. To undo a completed one, click **Reverse**: a counter-transfer with its own number moves the same goods back at once (refused if they have left the destination since). Both transfers link to each other. **Print transfer note** prints the list of goods with room for the signatures of sender and receiver.

The [data integrity check](administration.md#data-integrity) watches that the stock of every warehouse, and the goods in transit, never go below zero.

---

## Manufacturing

<img src="../icons/manufacturing.svg" width="40" align="right"/>

1. **Bills of materials → New**: choose the finished product, the quantity produced, and the components with their quantities. A product cannot contain itself, not even through the bill of materials of one of its components: JERP names the component that closes the circle.
2. Open the BOM and click **New work order**, or use **Work orders → New**. Enter how many to produce and the warehouse.
3. Click **Start** when production begins. This step is optional.
4. Click **Complete**. JERP consumes the components, adds the finished goods to stock at the summed component cost, and books the value move. Services on the bill of materials (labour, for example) are for information: nothing is consumed and their cost is not added.

If a component is short, JERP tells you which one and how many are missing. Nothing is changed.

### Material planning (MRP)

<img src="../icons/planning.svg" width="32" align="right"/>

<img src="../screenshots/planning.png" alt="Material planning with buy and make suggestions" width="100%"/>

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

<img src="../icons/quality.svg" width="32" align="right"/>

1. **Quality inspections → New**, or **New inspection** on a received purchase order (*Incoming*) or a completed work order (*Final*). Enter the product, inspector, sample size and the number of defects.
2. Click **Passed** or **Failed**. The **defect rate** is calculated for you, and the result is locked.

### Plant maintenance

<img src="../icons/maintenance.svg" width="32" align="right"/>

1. **Equipment → New**: code, name, category, location, linked fixed asset (optional) and the **service interval** in days and the **last service** date. JERP calculates the **next service** date.
2. **Maintenance orders → Plan next 14 days** creates a preventive order for every machine that is due. Or open a machine and click **Plan service** or **Report a fault** (a corrective order with high priority).
3. Open the order, click **Start** when work begins, enter the **cost** and the **resolution**, then click **Complete**. The cost is booked to *Repairs and maintenance*, a machine that was *Down* is marked *Operational* again, and its next service date is set to the completion day plus the interval. Starting a corrective order marks the machine *Down* until the order is completed.

A machine's panel shows its maintenance history and total maintenance cost. Overdue orders are counted in the sidebar and shown on the dashboard and the calendar.

---

← [Sales and CRM](sales-and-crm.md) · [Contents](../GUIDE.md) · [Finance and accounting](finance.md) →
