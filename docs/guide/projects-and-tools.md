[User guide](../GUIDE.md) › **Projects, calendar and approvals**

# Projects, calendar and approvals

**On this page:** [Projects](#projects) · [Calendar, approvals, report builder & comments](#calendar-approvals-report-builder--comments)

## Projects

<img src="../icons/projects.svg" width="40" align="right"/>

1. **Projects → New**: name, customer, manager, dates and budget.
2. Open the project and click **New task**. Tasks have an assignee, priority and due date.
3. **Task board**: drag tasks between *To do → In progress → Review → Done*. Switch between board and list with the **Board / List** buttons.
4. **Log time** on a project, or use **Timesheets → New**. Project progress updates from the share of tasks that are done.

The **customer** and **hourly rate** of a project are changed by its project manager and by finance, the **budget** by managers and finance, and the **project manager** by managers and administrators. Everyone else on the project sees these fields but cannot change them.

### Approve hours

1. Everyone enters their own hours. Managers and administrators can also enter them for others.
2. The project manager (or a manager) sees waiting hours in **Approvals**, one line per project, and clicks **Approve**. To check single entries first, open **Timesheets**; **Return** on an entry sends it back to the employee, who corrects it. Nobody approves their own hours.
3. Approved hours are locked. To correct them, the project manager clicks **Return** first. Invoiced hours can only be corrected after the invoice is cancelled.

### Invoice project time

1. Give the project a customer and an **hourly rate**. Tick **Billable** on the time entries that the customer pays for.
2. The **Unbilled** column and the project panel show billable hours not yet invoiced and their value. **Ready to invoice** counts only the approved ones.
3. Open the project and click **Invoice time**. The button is there for the project's manager (the user whose linked employee is the **Project manager**) and for roles with access to finance; see [Approval rules](administration.md#approval-rules). Only managers and administrators can choose the project manager. JERP creates a **draft invoice** with one line per task. The hours are marked as billed (the **Billed** column on timesheets shows the invoice) and are locked, so nothing is invoiced twice. Cancelling the invoice releases the hours again.
4. An accountant or manager checks the draft and posts it.

---

## Calendar, approvals, report builder & comments

### Calendar

<img src="../icons/calendar.svg" width="32" align="right"/>

<img src="../screenshots/calendar.png" alt="Company calendar" width="100%"/>

**Calendar** shows one month with everything that has a date: meetings, calls and to-dos, interviews, approved time off, task and case due dates, planned maintenance and contract end dates.

- Use **‹ ›** to change month and **Today** to come back.
- The coloured chips switch layers on and off (*Sales & contracts*, *Service*, *Time off*, *Projects*, *Maintenance*). **Only mine** shows your own items.
- Every user linked to an employee gets the *Time off* layer: their own time off with its type, and colleagues' as *Absent* unless they may know why (HR, payroll and the people they report to). Without Human resources only one's own time off opens from the calendar.
- Click a day to see its agenda on the right; click an entry to open it. **New meeting** creates a meeting on the selected day.

### Approvals

<img src="../icons/approvals.svg" width="32" align="right"/>

<img src="../screenshots/approvals.png" alt="Requests waiting for approval" width="100%"/>

**Approvals** collects everything waiting for a decision that you may take: time-off requests, expense claims and job offers (HR, managers), purchase requests (managers, buyers, accountants) and hours (project managers, managers). Your own requests are not listed: someone else has to approve them (see [Approval rules](administration.md#approval-rules)). Click **Approve** or **Reject**, or click the text to open the record first. The sidebar number shows how many are waiting.

### Report builder

<img src="../icons/builder.svg" width="32" align="right"/>

<img src="../screenshots/report-builder.png" alt="Report builder" width="100%"/>

1. Open **Report builder** and choose the **records**, for example *Opportunities*, *Invoices* or *Cases*.
2. Choose **Group by**: any status, choice, link (customer, owner, product …), yes/no field or date. Dates can be grouped by **month** or **year**.
3. Choose the **measure**: the number of records, or the sum of any amount (for example *Sum of Amount* or *Sum of Total*).
4. Optionally limit the date range. Sort by **Largest first** or **A–Z**.
5. The table shows count, sum, average and share; the bars show the top 25 groups. **Export CSV** and **Print** work as everywhere.

Examples: *Opportunities by owner, sum of amount*; *Invoices by date (month), sum of total*; *Cases by product*; *Employees by department*.

### Comments

<img src="../icons/comments.svg" width="32" align="right"/>

Every record's side panel ends with a **Comments** box. Write a note for your colleagues and click **Post**; your name and the time are added. You can change and delete your own comments (administrators can do so with any). You can comment only on records your role can see. Use comments for discussion and the **Activity** section for calls, e-mails and meetings with customers.

---

← [People and recruiting](people-and-recruiting.md) · [Contents](../GUIDE.md) · [Administration](administration.md) →
