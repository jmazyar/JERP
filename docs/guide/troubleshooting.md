[User guide](../GUIDE.md) › **Troubleshooting**

# Troubleshooting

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

---

← [Administration](administration.md) · [Contents](../GUIDE.md)
