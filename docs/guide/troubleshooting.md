[User guide](../GUIDE.md) › **Troubleshooting**

# Troubleshooting

| Problem | Solution |
|---|---|
| A button is missing | Your role may not allow the action, or the record is in a status where the action does not apply. For example, posted invoices cannot be edited. |
| "Not enough … in …" | Not enough stock in that warehouse. Receive goods, transfer stock or adjust the count first. |
| "Journal is not balanced" | The debit and credit totals of the entry differ. Fix the lines. |
| "… cannot be deleted because …" | Other records use it (the message names them), for example a customer with invoices, or it has been processed, or JERP posts to the account automatically. Keep it, or change the records named first. For products, untick **Active** to mark them as no longer sold. |
| "Possible duplicate: lead … already uses …" or "Duplicate: contact … already uses …" | A duplicate exists. Search for the address with <kbd>Ctrl</kbd>+<kbd>K</kbd> and use that record instead. |
| "Unqualified leads cannot be converted" | Set the lead's status back (for example **Reopen**), then click **Convert**. |
| A converted lead cannot be edited | Converted leads are locked. Edit the account, contact or opportunity instead. |
| "Add products or an amount to the opportunity first" | A quote needs either product lines or an amount on the deal. |
| "Amounts differ: statement …, payment …" | The bank line and the payment have different amounts. Pick another payment, or record the difference (for example a fee) as its own payment or book the line directly. |
| "Every statement line is already reconciled" | Nothing is left to auto-match. Import a newer statement. |
| "… is not overdue yet" / "A reminder was already sent today" | Reminders are possible only after the due date and once per day. |
| "Receive the goods before issuing the credit" | Click **Receive goods** on the return first. |
| "only … of '…' can still be returned (invoice … line … sold …, … already returned)" | You can't return more than that invoice line sold, minus earlier returns. Lower the quantity. |
| "'…' is not on invoice …" | Every returned line must come from the original invoice. Choose a product from that invoice. |
| "Credits for invoice … would exceed its total" | That invoice has already been credited in full. |
| "A return without an invoice needs a manager or administrator to issue the credit" | Choose the original invoice on the return, or ask a manager to click **Issue credit note**. |
| "Only a manager or administrator can refund money to a customer" | Ask a manager to click **Refund to customer**. The customer credit stays booked until then. |
| "This invoice has returns (…). Cancel the draft returns first; …" | An invoice with returns cannot be cancelled. Cancel the returns that are still drafts. If the goods were already received, click **Issue credit note** on the return instead: the credit settles what the invoice has open. |
| "Invoice … was cancelled: there is nothing to take back or credit" | The return's invoice was cancelled. Cancel the return; if goods really came back, record them on a new return against a posted invoice. |
| "The customer has not paid invoice …: there is no money to refund" | A refund pays back only money the customer actually paid on the invoice. The credit stays with the customer. |
| "Everything the customer paid on invoice … has already been refunded" | Earlier refunds already paid back all payments on that invoice. The rest of the credit stays with the customer. |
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
| "This is your own request, so someone else has to approve it" | Ask another manager, HR user or administrator. If nobody else can, an administrator can turn on **People may approve their own requests** in **Company settings**. |
| "Make an offer first: …" when hiring | Hiring needs an approved offer that the candidate accepted. Make one on the candidate, or relax the rules under **Company settings → Approval rules**. |
| "The project's manager has to approve the hours first" | Open **Approvals** (as the project manager or a manager) and approve the hours, then click **Invoice time**. |
| "You can only enter and change your own hours" | Ask the colleague, or a manager, to change them. |
| "Only … can change the hourly rate / customer / budget of a project" | Ask the project manager or an accountant. |
| "You ran this payroll, so someone else has to pay it", "You issued this credit note, so someone else has to refund it" | Ask a colleague with access. If you are the only one, an administrator can turn the rule off under **Company settings → Approval rules**. |
| "Above …, the role … has to approve", "… a second person has to approve" | The amount is above one of the company's [approval limits](administration.md#approval-limits). |
| "Only finance and the manager of this project can create its invoices" | Ask the project manager or an accountant. |
| "Only managers and administrators can change the project manager of a project" | Leave the **Project manager** as it is and ask a manager to change it. |
| "The offer must be approved before it is sent" | Click **Submit for approval** and wait for the approval, then **Mark as sent**. |
| Choosing *Hired* in the candidate's **Stage** field has no effect | Click **Hire** on the candidate, or drag the card onto *Hired* in the pipeline. Both create the employee record and onboarding tasks. |
| "… expired on …. Make a new offer instead" | The offer passed its expiry date before the candidate accepted. Make a new offer with a later **Expires on** date. |
| "… was disqualified. Move them back into the pipeline …" | Click **Reopen** on the candidate, then make the offer or hire. |
| "At least one active administrator with a password must remain" | Make another user an administrator and set their password first. |
| "You can only enter and change your own time off" (or "… expense claims", "… purchase requests") | Ask that person, a manager or HR to enter it. For time off and expenses, your user must be linked to your employee record (**Users & roles**). |
| "The data file is damaged: more than one … has the number …" | Two records in the import file share an id, so only one could be kept. Export the backup again. |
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
| "The books are closed up to …" | That date is in a closed period. Use a later date, or ask an administrator to reopen the period (**Financial reports → Period closing**). A time of day does not matter: 30 November 12:00 is still 30 November. |
| "Journal entry …: the books are closed up to …" | An import or an action tried to post an entry into a closed period. Change the entry's date to an open period, or ask an administrator to reopen the period. |
| "'…' is not a plain date (…); write it as …" | Usually from an import file: business dates are stored as plain dates (`2026-11-30`), without a time of day. Use the date shown in the message. |
| "'…' is not a valid payment date" or "… billing date; enter it like 2026-12-31" | Enter the date as year-month-day, for example 2026-12-31. |
| "A posting needs a date" | Enter the document's date, then post it again. |
| "Period must look like 2026-12" (payroll, depreciation) | Enter the month as year-month. A date in the month (2027-01-15) also works and means that month. |
| "… has not started yet. Choose a month up to …" | Payroll and depreciation run for the current month or earlier ones, not in advance. |
| "Payroll for … has already been run" or "Salaries for … have already been paid" | Each month is paid once, however it is written (2027-01, 2027-01-31 or 2027-01-01T00:00 are all January 2027). |
| "… would owe …, over the credit limit of …" | The customer pays open invoices first, or a manager or accountant confirms the order or raises the [credit limit](sales-and-crm.md#credit-limits), depending on the company's rule. |
| "Only managers and finance can change a customer's credit limit" | Ask a manager or accountant. |
| "Payroll is calculated by your payroll provider: import its results" | Click **Import results** on the **Payroll** page, see [Payroll through a provider](people-and-recruiting.md#payroll-through-a-provider). |
| "The payroll rules '…' have no rates for …" | The tax year of the rules is over. Open them under **Payroll rules**, click **Rates of the next year** and enter the new rates. |
| "There are no payslips for part of the tax year" | If the employee was paid earlier in the tax year, enter it as *Pay before JERP* on the employee. If not, enter only the tax year, and the note goes away. |
| "the deductions are … more than the pay" | Lower or end a deduction of that employee under **Pay items** for this month. |
| "… has already been paid, and this month would change it" | Months are run in order. Undo the later month if it is not paid yet. |
| "Enter a valid IBAN for the company" | Enter it under **Company settings**; it is only needed for the SEPA payment file. |
| "…: gross … minus deductions … is not the net pay of …" when importing payroll | Something withheld or paid is in a column JERP does not know. Add it to a deduction, or a tax-free payment to the gross pay, and import again. |
| "this file is for …, not for …" or "the amounts are in …" when importing payroll | The provider's file is for another month or in another currency. Choose the right month, or ask for the right file. |
| "This file has been booked already, for …" | The same file was imported for another month. Ask the provider for this month's file. |
| "Not in the file: …" when importing payroll | Import the complete file, or tick that these employees are not paid this month. |
| "The salaries for … are recorded as paid" | Its payment file is not made again, so nobody is paid twice. |
| "No bank account was known for … when the payroll was booked" | Enter the account on the employee, click **Undo** on the payroll and run it again. |
| "no employee has the number …" when importing payroll | Enter the provider's number as **Employee no** on the employee, or correct the file. |
| "Payslip …: the period '…' must look like 2026-12" | Usually from an import file: payslip periods are months written year-month. |
| "… draft document(s) are dated on or before …" when closing the books | Post the listed drafts or change their date, then close the books. |
| "Hired candidates are kept with their employee record" | Hired candidates cannot be anonymized. Edit the employee instead. |
| "No rejected candidates older than … months" | Nothing to clean up yet. |
| "Set an hourly rate on the project first" | Enter the **Hourly rate** on the project, then click **Invoice time**. |
| Data is gone in the web edition | Browser storage was cleared. Import your latest backup. Export backups regularly. |
| macOS says the app "can't be opened" | Right-click the app, choose **Open**, then confirm. |

Need more help? Open an issue in the repository and include what you did and the message you saw.

---

← [Administration](administration.md) · [Contents](../GUIDE.md) · [Coming from another system](coming-from-another-erp.md) →
