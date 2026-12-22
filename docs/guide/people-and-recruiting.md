[User guide](../GUIDE.md) › **People and recruiting**

# People and recruiting

**On this page:** [People & payroll](#people--payroll) · [Recruiting](#recruiting)

## People & payroll

<img src="../icons/hr.svg" width="40" align="right"/>

### Employees and departments

- **Employees → New**: personal details, job title, department, manager, start date, salary, employment type and annual leave days. Under the terms of employment: permanent or fixed-term contract (with its end), end of the probation period, hours per week, working days and the region of public holidays. Empty hours, working days and region use the company's (**Company settings → People**).
- **Departments**: organisation units with their head and live headcount.
- **Org chart**: who reports to whom, as a tree. Click the arrow to fold a team away, search for a name, job title or department, and see the open positions of published jobs under their hiring manager.
- The employee drawer shows the leave balance of each type, sick days this year, overtime, the employment history, certificates and, for a leaver, the exit.

### Employment history

Salary, job title, department, manager, contract, hours, working days and annual leave days are kept with the date they apply from, so changes are never lost and payroll pays each day by the terms valid that day.

- **Contract change** on an employee (or **Employment history → New**, HR and administrators only) records new terms from a date: a raise, a promotion, part-time instead of full-time. Only what you enter changes; the rest is taken from the terms before. The first change also keeps the terms the employee had until then, from the hire date.
- Changing these fields on the employee itself records a new entry from the first of the current month.
- A change that has started shows on the employee at once; one still ahead applies on its day.
- Managers see the history of their team without the salaries.

### My HR (self-service)

Every user linked to an employee (**Users & roles**) opens **Me → My HR**, whatever their role: a salesperson, a warehouse worker or a recruiter keeps their own HR records like everybody else.

- **Request time off** and see the balance of each type, sick days and overtime.
- **New expense claim**: receipts, mileage and per diem, with the receipt attached under *Documents*.
- **Record time**, when working time is recorded at all.
- **My payslips**: the employee's own payslips, to view and print.
- **My training & certificates**, and the documents on their own employee record.
- **My contact details**: phone, address and emergency contact. Name, job, pay and bank details stay with HR.
- **Employment history**: the employee's own contract changes, to read (opening one shows it read-only; HR keeps them).

On their own records employees also see the **history** of changes (with what they may not see hidden) and write **comments**, for example to ask about a request or an expense claim. The **Calendar** shows every employee the *Time off* layer: their own time off with its type, colleagues' as *Absent* (unless they may know why, see below).

Each list shows the employee's own records only, and the engine refuses anything for somebody else. Approving, rejecting and paying stay with managers, HR and finance. Roles without Human resources also get **Time off**, **Expenses**, **Working time** and **Training & certificates** under *People*, with their own records and colleagues' absences as *Absent*. An administrator can switch self-service off, or its time off, expenses or working time, under [Company settings → People](administration.md#people); roles with Human resources keep these pages either way.

### Who sees what about colleagues

- **Salaries, bank details and payslips**: only HR, accountants (payroll) and administrators. Managers do not see them. When a manager saves an employee, these fields are left out of the form and stay as they are. Every employee sees their own payslips ([My HR](#my-hr-self-service)).
- **Birth date, address, emergency contact, notes and reasons for time off**: HR, administrators, the employee, and a manager for the people of their team (everyone who reports to them, directly or through others).
- **Time off**: everybody sees who is away and when, so calendars keep working. The type of a vacation is visible to all. Any other type (sick, unpaid, parental, other) shows as **Absent**, except to HR, payroll, administrators, the employee and whoever they report to.
- **Expense claims**: employees see their own, managers those of their team, HR, accountants and administrators all of them. Managers approve and change only their team's claims.

### Time off

<img src="../screenshots/mobile.png" alt="Approving time off on a phone" width="100%"/>

1. The employee, or HR on their behalf, opens **Time off → New** and enters the type and the dates. From an employee you can also click **Request time off**. JERP counts the days: the employee's working days, without public holidays and company holidays (half days count half). Tick **Starts at noon** or **Ends at noon** for half days. HR can tick **Days entered by hand (HR)** and type the number of days instead.
2. A manager or HR opens the request (or **Approvals**) and clicks **Approve** or **Reject**. A manager decides the time off of their team only: everyone who reports to them, directly or through others. HR and administrators decide all requests. An administrator can let managers decide anyone's time off under [Company settings → Approval rules](administration.md#approval-rules). **Approvals**, the dashboard and the counter next to **Time off** show only the requests you may decide.
3. Vacation is checked against the remaining allowance for that year. JERP refuses to approve more days than are left. Leave over New Year counts in both years: the days are split by the working days in each year, and each part must fit that year's allowance.

**Leave policies** (**Company settings → People: leave policies**) decide the allowance of each type: days per year (0 for vacation: the days of the employee's contract), all on 1 January or a twelfth each month, how many unused days carry over into the next year and the day they expire (for example 03-31), and whether the balance may run into minus. Joiners and leavers get their share of the year. Carried-over days are used first. Types without a policy, usually sick leave, have no allowance.

**Sick leave**: longer than the days set under **Sick note needed after** (3 by default), the request needs a sick note. Attach it under *Documents*; until then the dashboard reminds HR, the manager and the employee.

**Time off in lieu** is paid time off taken from the overtime balance (see [Working time](#working-time-and-overtime)). It is approved only while there are enough overtime hours, unless the company allows minus hours.

### Holiday calendar

**Holiday calendar** lists the public holidays of a region for any year. They come from built-in templates (Germany by state, Austria, Switzerland, the parts of the United Kingdom, the United States, with Easter-based and substitute days) and need no typing. Choose the company's region under **Company settings → People**; an employee in another region gets theirs on the employee.

Below, HR and managers add the company's own days: a company day off, a half day (such as Christmas Eve), or a template holiday that is worked after all (**Worked after all**). Each can apply to everybody or to one region.

### Working time and overtime

Under **Company settings → People: working time** choose whether working time is recorded: not at all, as hours per day, or as start and end times with breaks. **Working time → Record time** (or **Record time** on an employee) adds a day. Employees enter their own hours; HR and managers those of their team.

**Overtime** is the hours worked minus the contract hours on working days that were no holiday and no time off, counted from the first entry or from a date you choose. Approved time off in lieu uses it up. The table on **Working time** shows the balance of everybody you may see.

### Training and certificates

**Training & certificates → Add training** (or **Add certificate** on an employee) records a course, certificate or licence with the date issued, the date it runs out, the provider and the cost. Attach the certificate under *Documents*.

The dashboard and the page warn about certificates that run out within the days set under **Company settings → People** (60 by default) or have run out. Under **Certificates required per job title** list what a job needs, one line per job title, for example `Forklift driver: Forklift licence, First aid`; employees with that job title who miss one are flagged.

### Leavers and offboarding

**Record termination** on an employee (HR and administrators) records the notice date, the last working day, the reason, who ended the employment, whether the person would be hired again, and what happens with vacation left. Reason details and rehire are seen only by HR and administrators.

- The last working day goes onto the employee; payroll pays up to that day.
- The vacation left on the last day is worked out. **Paid out** adds it to the last payslip (*Vacation not taken*: the salary per working day × days); **Taken before leaving** adds a task to plan it.
- An offboarding checklist is created as tasks in the project *Employee offboarding*, assigned to the manager: one task per line of the company's checklist (**Company settings → People: leavers**) and one per company asset the person holds.
- After the last working day the employee is set to *Terminated*, and their sign-in ends (unless switched off in the settings; never the last administrator).

### Expenses

1. **Expenses → New**: date, category, amount and description. Choose the **Kind**:
   - **Receipt**: the amount paid, and the VAT on it if the company reclaims it (**Company settings → People: travel & expenses**: the expense is then booked net and the VAT as input VAT).
   - **Mileage**: the kilometres driven with a private car; JERP multiplies them by the company's rate per km.
   - **Per diem**: the country, the full days and the days of arrival or departure; JERP uses the company's rates per country.

   If the company requires receipts, claims with a receipt above the set amount can only be approved with the receipt attached under *Documents*.
2. The approver clicks **Approve**, which books the expense and the amount owed to the employee (*6300 Travel and expenses* against *2400 Employee reimbursements*), or **Reject**.
3. The employee gets the money back. **Company settings → Approved expense claims are paid** decides how:
   - **Separately** (the default): finance clicks **Pay out** on the approved claim. JERP registers a payment from the bank account to the employee (reimbursements against the bank), which bank reconciliation can match. **Pay all approved claims** on the Expenses and Approvals pages (shown to finance while claims wait) pays every waiting claim in one go: the dialog shows how many and the total first, and only those claims are paid, not ones approved while it was open.
   - **With the next salary payment**: **Pay salaries** pays the approved claims dated up to the end of that month together with the net salaries, and the salary payment file lists each claim as a transfer to the employee's bank account. **Pay out** still pays a single claim at once (for a leaver, say).

   A paid claim shows the status *Paid* and the date in **Paid on**; its documents (receipts) are then kept with the books.

### Performance reviews

<img src="../icons/reviews.svg" width="32" align="right"/>

1. **Performance reviews → New**, or **New review** on an employee (the manager is filled in as reviewer). Enter the period, for example *2026 H2*, and the due date.
2. Fill in **goals**, **strengths** and **areas to improve** during the conversation, then choose a **rating** from 1 to 5.
3. Set the status to **Completed**. A rating is required to complete a review, and nobody can review themselves.

### Payroll

<img src="../icons/payroll.svg" width="40" align="right"/>

<img src="../screenshots/payroll.png" alt="Payroll: this month's payslips as a preview, before the payroll is run" width="100%"/>

1. Open **Payroll** and choose the month. Until it is booked you see a preview, with anything that should be checked first.
2. Click **Run payroll**. JERP creates a payslip for everyone employed in that month: gross pay, income tax, social contributions and net pay, by your [payroll rules](#payroll-by-the-rules-of-your-country), or with the two flat rates in **Company settings** if there are none. The salary cost is booked.
   - People who join or leave during the month are paid pro rata by calendar days. Set **Last working day** on a leaver (and the status *Terminated*); earlier months can still be run for them afterwards.
   - Approved **unpaid leave** lowers the pay: the monthly salary × unpaid working days ÷ the employee's working days of the month (without public holidays).
   - A salary that changes during the month is paid pro rata: each day by the [employment history](#employment-history) valid that day.
   - A leaver's vacation left is paid with the last salary when the termination says so.
3. Check the payslips. Open one to see every line and print it. If something is wrong, click **Undo**, correct it and run the month again. This works until the salaries are paid; undo later months first.
4. Click **Payment file** for the transfers: a SEPA file (pain.001) for your online banking if the currency is euro and the company's IBAN is in **Company settings**, otherwise a CSV list. Try a SEPA file with a small amount first, because banks differ in what they accept.
   - The file pays the bank accounts that the employees had when the payroll was booked. A changed account counts from the next month; to use it now, undo the payroll and run it again.
   - Once the salaries are recorded as paid, no new file is made, so they cannot be paid twice. Let a second person approve the transfer in your online banking.
5. A second person clicks **Pay salaries** to book the bank payment (an administrator can allow the same person to do both, see [Approval rules](administration.md#approval-rules)). It is dated the last day of the month, or the first open day if that month is already closed.

**Year** next to *Payroll history* saves all payslips of the calendar year as a table, for your accountant or yearly reports.

#### Bonuses, benefits and deductions

Add a **pay item** for everything besides the salary (**Pay items → New**, or from an employee). It is an amount, a percentage of the month's salary, or both, paid once or every month:

| What | Effect |
|---|---|
| Pay | Taxed like the salary: a bonus, overtime, a taxable benefit |
| Tax free pay | Paid out without tax or contributions, such as travel costs |
| Deduction | Taken from the net pay, such as a loan or garnishment |
| Deduction before tax | Also lowers the income tax, but not the contributions, such as many pensions |
| Employer contribution | A cost for the company on top of the pay |

Somebody paid by the hour or only now and then can have a salary of 0 and pay items. If the deductions are higher than the pay, the payroll is refused and names the employee.

#### Payroll by the rules of your country

The **Payroll rules** page holds tax brackets, allowances, tax credits and contributions with their limits. They are data that you can read, correct and extend, not hidden in the program.

1. Choose a template, or click **New** to enter the rules of another country.

   | Template | Tax years | Not included |
   |---|---|---|
   | United Kingdom (not Scotland) | 2026/27 | Scottish rates, student loans, Employment Allowance, statutory pay |
   | United States: single, married filing jointly, head of household | 2026 and 2027 | state and local taxes, state unemployment insurance |
   | China (residents) | 2026 | social insurance and housing fund, which differ by city |

2. **Compare every rate with its source** and add what is missing. Each rate line is an *amount* plus a *rate* on the part of the pay between *Above* and *Up to* (0 = no limit), per month or per year:

   | What | Counts on |
   |---|---|
   | Tax | taxable pay after allowances; one line per bracket |
   | Allowance | lowers the taxable pay |
   | Credit | lowers the income tax |
   | Surcharge | the income tax itself |
   | Social | pay; withheld from the employee. *Lowers tax* deducts it before income tax |
   | Employer | pay; paid by the company |

   *Lowest base* is the least pay that a monthly contribution is charged on.
3. Choose how income tax is withheld: **Annualised** looks at each month as if the year were like it (United States). **Cumulative** works on all pay of the tax year so far and pays back too much tax (United Kingdom). **Cumulative yearly** does so with the limits of the whole year and without paying back (China).
4. Make one set the **default**. Employees with other rules, for example in another country, get theirs on the employee record.
5. Complete the employees:
   - **Extra tax allowance / year** is added to the allowance and may be negative. With the British tax code 1100L, enter −1,570 (11,000 instead of 12,570). In China, enter the yearly special additional deductions.
   - **Tax credit / year** lowers the yearly tax, such as step 3 of the American Form W-4.
   - **Pay before JERP**, if you start during a tax year or somebody joins with earlier pay: the year the tax year began in, pay that counts for contribution limits *in your company*, taxable pay and tax withheld.
6. Run the first months next to your old payroll and compare every payslip.

Rates are valid until their **last month**. After that the payroll is refused instead of using old rates: open the rules, click **Rates of the next year** and enter the new ones. The name stays the same.

**What JERP does not do:** it reports nothing to the authorities and makes no official forms. Payroll is always in the company's currency. Some countries, such as Germany, calculate wage tax with formulas that brackets cannot express, and others require certified software: use a provider there. You are responsible for correct payroll; have somebody who knows the rules of the country check it.

#### Payroll through a provider

A payroll provider (a service or your accountant) calculates the payroll and reports to the authorities, and JERP keeps the costs, payslip figures and payments. This works for any country and any provider that can give you a table.

1. An administrator switches on **Company settings → A payroll provider calculates the payroll**.
2. Open **Payroll**, choose the month and click **Export for the provider**. The CSV file lists everyone employed in that month with the month's salary, pay items, bank details and approved days off. The provider works out unpaid leave and adds the pay items. It is personal data: send it only over a safe channel.
3. When the provider has calculated the payroll, click **Import results** and choose its file, or paste the table. The first line names the columns, then comes one line per employee:

   | Column | Needed | Meaning |
   |---|---|---|
   | Employee no | yes | as on the employee record |
   | Gross | yes | gross pay; tax-free payments belong here too |
   | Income tax | | withheld from the employee |
   | Social security | | the employee's share |
   | Other deductions | | withheld for others, such as a pension or garnishment |
   | Net | yes | what the employee is paid |
   | Employer contributions | | what the employer pays on top |

   Many other names are recognised, also in German, French, Spanish, Dutch, Italian and Portuguese. Rename a column if JERP does not know it. Amounts are in your company currency.
4. JERP shows what it read and anything to check. It refuses the file if a line does not add up, if a *Period* or *Month* column names another month, if a *Currency* column names another currency than the company's, or if the same file was booked for another month. If somebody employed that month is not in the file, tick that they are not paid this month, or ask the provider for the complete file. Click **Book payroll**.
5. A second person clicks **Pay salaries**, as above.

Employer contributions are booked as a cost (account 6050) and owed together with the employees' share (2210). Other deductions are owed on account 2220. The provider's own payslip stays the official one, and the provider or you report to the authorities; JERP does not.

#### Once per month

Payroll can run only once per month, which prevents double payments, and not for months that have not started yet.

---

## Recruiting

<img src="../icons/recruiting.svg" width="40" align="right"/>

<img src="../screenshots/pipeline.png" alt="Hiring pipeline" width="100%"/>

JERP includes the main features of an applicant-tracking system: job posts with screening questions, a careers page, a drag-and-drop pipeline, interview scorecards, offers with approval, e-mail templates, disqualification reasons, privacy tools, onboarding and recruiting reports. Everything is under **Recruiting** in the sidebar.

### Publish a job

1. **Jobs → New**: title, department, location and employment type. Pick the **Recruiter** who owns the job.
2. Write the ad. Each list takes one item per line (bullets such as `•` or `-` are removed on the careers page):

   | Field | On the careers page |
   |---|---|
   | **About the role** | A few sentences about the job |
   | **Tasks and responsibilities** | *Your tasks* |
   | **Must have** | *What you bring* |
   | **Nice to have** | *Nice to have* |
   | **What we offer** | *What we offer*: benefits such as vacation, pension, training |
   | **Contract** and **Fixed term (months)** | *Permanent*, *Fixed term, 12 months*, *Temporary*, *Freelance*, *Apprenticeship* or *Internship* |
   | **Hours per week** | *40 hours a week*; leave it at 0 to leave it out |
   | **Salary from / to** | Always gross per year, shown as *€55k – €70k gross per year* |
   | **Contact person** and **Contact e-mail** | *Questions about this job?* with a link to write an e-mail |
   | **Applications until** | *Apply by …*. After that day the ad disappears and applications are refused. Leave it empty to take applications until you close the job |
   | **Hiring steps** | *How we hire*, as a numbered list, so applicants know what to expect |

3. Optional: add **Screening questions** (see below) and the **Scorecard** criteria interviewers rate, one per line (for example *Communication*, *Technical skills*, *Culture fit*).
   Applicants must attach a **CV** unless you tick **CV optional when applying** (for example for student jobs or internal postings).
4. Click **Publish**. The job now appears on the **Careers page** and JERP records the publish date for the *Days open* figure.
5. When you hire for the last opening, the job closes by itself (see [Hire and onboarding](#hire-and-onboarding)). Click **Close job** to stop it earlier.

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

<img src="../screenshots/careers.png" alt="Careers page with open jobs" width="100%"/>

<img src="../icons/careers.svg" width="32" align="left"/> Applicants can open the careers page from the sign-in screen (**View our careers page**) without an account. They choose a job, answer the screening questions, attach their documents, tick the **privacy consent** and click **Send application**. The application arrives in the **Hiring pipeline** as a new candidate in *Applied*, with the consent date stored.

Under **Salary and availability** applicants can state their **expected salary** (gross per year), their **notice period** (for example *3 months*) and the **earliest start date**. All three are optional. They are shown on the candidate under *Salary and availability* and can be changed there; **Make offer** starts from the expected salary.

**The privacy consent** states your retention rule from **Company settings → Keep rejected candidates (months)**: *If I am not hired, my personal data is anonymized 12 months after my application is turned down.* With 0 months it says instead that the applicant can ask you to delete it. The months count from the day the candidate was disqualified, exactly as **Anonymize now** in the recruiting reports counts them. Click it regularly, for example every month, so that you keep the promise.

**Documents with the application.** Under **Your documents** applicants attach:

| Document | |
|---|---|
| **CV (résumé)** | Required, unless the job says **CV optional when applying** |
| **Cover letter** as a file | Optional. They can also type the letter in the form, or both |
| **Certificates, references and other documents** | Optional, several files at once |

Accepted are PDF, DOC, DOCX, ODT, RTF, TXT, JPG and PNG files, up to 10 MB each and 25 MB per application (on a company server the administrator can change these limits). JERP checks each file's contents, not only its name: a program renamed to `cv.pdf` is refused with a clear message before anything is sent. Web pages and SVG images are never accepted.

Recruiters find the files in the candidate's **Documents** section, with what each one is (*Resume*, *Cover letter*, *Certificate* …), its size and date. Click a name to download it: documents are always saved as files and never opened inside JERP. When you **Hire** the candidate, the documents are copied to the new employee record.

Change the introduction text, the retention period shown in the consent text and the onboarding checklist under **Company settings → Recruiting & careers page**.

### Documents on records

Not only candidates have documents. The side panel of **candidates, employees, customers, vendors, quotations and sales orders, purchase orders, invoices, bills, contracts, projects, offers, assets, leave requests and expense claims** has a **Documents** section:

- **Upload file**: choose what the document is (*Contract*, *Receipt*, *Certificate* …), then the file. The same types and limits apply as on the careers page.
- **Download**: click the name or ⤓. The file is saved, never shown inside JERP.
- **Delete** (🗑, after a confirmation): whoever may see the document. Documents of employees, leave requests and expense claims only whoever uploaded them, managers, HR and administrators.
- **Who sees documents**: everybody whose role may see the record, with these exceptions. An employee's documents (contract, certificates) are visible to the employee, HR and the managers of their team only. The documents of a leave request or expense claim are visible to whoever attached them, HR and the managers of the employee's team (expense receipts also to finance). Invoice documents are visible to finance and sales.
- Deleting a record deletes its documents. **Data integrity** reports any document whose record is gone.

Where the files are kept depends on the edition: on a company server in its PostgreSQL database, in the desktop app in its local database file. The plain browser edition stores them in the browser itself (its IndexedDB), so they stay after a reload, up to **Company settings → Documents kept in this browser** (200 MB by default; 0: as much as the browser allows); an upload that would go above it is refused with a message. Where the browser does not allow this (some private windows) or its storage is full, documents are kept only until the page is reloaded or closed, and the section says so. Clearing the browser's site data deletes them.

### Move candidates through the pipeline

- Open **Hiring pipeline**. Filter by job with the chips at the top.
- **Drag** a candidate card to the next stage, or use the ‹ › arrows: *Applied → Screening → Interview → Offer → Hired*.
- Every move is written to the candidate's **Stage history** with the date and the user, so you can see how long they spent in each stage.
- Open a candidate to rate them (★), add notes, see the scorecard, answers, offers and history, and use the buttons at the bottom: **Schedule interview**, **Make offer**, **E-mail**, **Hire**, **Disqualify** and **Anonymize**.
- If an employee recommended the candidate, choose them in **Referred by**. The source is set to *Referral* automatically.

### Interviews and scorecards

1. On the candidate, click **Schedule interview** and choose the **Interviewer** (an employee). The interview is created with the job's scorecard criteria already listed.
2. After the interview, the interviewer clicks **Record feedback**: 1–5 stars per criterion, a **Recommendation** (*Strong yes*, *Yes*, *No*, *Strong no*) and their notes. Saving completes the interview and stores who recorded the feedback and when. **Change feedback** corrects it later.
   - Interviewers do not need access to recruiting. Colleagues who are not recruiters find their interviews on the dashboard under **My interviews** and record their feedback there. They see only their own interviews, with the candidate's name and job (no contact details, CV or salary), and can give feedback only on those. **Interviews** in the sidebar and the **Calendar** show these interviews too.
   - Recruiters, HR and managers can record feedback on any interview, for example from notes sent by e-mail.
3. The overall score is the average of the criteria. The candidate's side panel sums up all completed interviews: average per criterion and the count of each recommendation. The **Interview score** column in the candidate list shows the average.

### Offers

<img src="../icons/offers.svg" width="32" align="left"/> An offer goes through *Draft → Pending approval → Approved → Sent → Accepted* (or *Declined* / *Withdrawn*).

1. On the candidate, click **Make offer**. Salary (from the expected salary), job, start date (in 30 days) and expiry (in 10 days) are filled in. Adjust salary, signing bonus, **vacation days per year**, employment type and terms, then **Create**. The candidate moves to *Offer*.
2. Click **Submit for approval**. A manager, HR user or admin sees it in **Approvals** and on the dashboard and clicks **Approve** (or **Return to draft**). Whoever entered or last changed the terms cannot approve the offer.
3. Click **Print offer letter** to print or save it as PDF, send it to the candidate, then click **Mark as sent**.
4. When the candidate answers, click **Accepted** or **Declined**. A declined offer moves the candidate to *Rejected* with the reason *Offer declined*.
5. Click **Hire**. The employee record is created with the offer's salary, start date, employment type and vacation days, and the start date appears on the **Calendar** as *First day*. A signing bonus becomes a **pay item** paid once with the first salary.

Only draft offers can be edited. To change an approved or sent offer, click **Change offer**: it becomes a draft and has to be approved again. These rules can be relaxed under [Company settings → Approval rules](administration.md#approval-rules).

### E-mail templates

<img src="../icons/email.svg" width="32" align="left"/> Under **E-mail templates** you keep the messages you send again and again: application received, interview invitation, offer, rejection. A template can be linked to a stage so it is suggested first. Use these placeholders in the subject and text:

`{first_name}` `{last_name}` `{full_name}` `{job_title}` `{company}` `{interview_date}` `{interview_time}` `{interview_type}` `{salary}` `{start_date}` `{sender}`

On a candidate, click **E-mail**, pick a template and check the text. **Open in mail app** opens your own e-mail program with everything filled in; **Log as sent** saves the message to the candidate's comments so the whole team can see what was sent. JERP does not send e-mail itself.

### Disqualify

Click **Disqualify** on the candidate and choose a reason (dragging a card onto *Rejected* in the pipeline works too, but stores no reason): *Not qualified*, *Overqualified*, *Salary expectations*, *Offer declined*, *Withdrew*, *Position filled*, *No show* or *Other*. Open offers for the candidate are withdrawn. Changed your mind? Click **Reopen** to move the candidate back to *Screening*. The reasons are counted in **Recruiting reports**, so you can see why candidates drop out.

### Candidate privacy

- Applicants agree to the privacy notice on the careers page. The date is stored as **Consent on**.
- **Anonymize** on a candidate removes their name, contact details, résumé, cover letter, answers, notes and logged e-mails for good, and deletes all their uploaded documents (CV, certificates …) with the files. Stage, source, dates and scores stay, so the statistics stay correct. The audit log calls candidates by number (*Candidate #12*), and the values earlier entries recorded (the candidate's changed fields, offer terms, interview feedback, comments, and their name, e-mail and phone anywhere) become *(anonymized)*, so no name is left there either; the entries themselves (who, when, what kind of change) stay.
- Set **Keep rejected candidates (months)** in **Company settings** (default 12, at most 1200). **Recruiting reports → Candidate privacy** shows how many rejected candidates are older than that and anonymizes them all with **Anonymize now**, which deletes their documents too.
- Hired candidates are never anonymized: their data lives on in the employee record.

### Hire and onboarding

Open the candidate (or the accepted offer) and click **Hire**. The button appears once the candidate has accepted an approved offer; dragging the card onto *Hired* follows the same rule. JERP marks the candidate as hired and creates the **employee record** with the job's department and title, and the salary, start date, employment type and vacation days from the accepted offer (without vacation days on the offer, the usual 25). A **signing bonus** on the offer becomes a pay item *Signing bonus*, paid once in the month of the start date.

**When the job is filled.** Each hire takes one of the job's **Openings**. When the last one is taken, the job closes and every candidate still in its pipeline moves to *Rejected* with the reason *Position filled*; their open offers are withdrawn. The message after **Hire** says how many. Send them the *Rejection* e-mail template, so that nobody waits for an answer. Candidates who have already accepted an offer are left alone: talk to them yourself. If you close a job by hand while candidates are still in its pipeline, the job's side panel says how many, so that you can disqualify them or publish the job again. It also creates an **Employee onboarding** project with one task per line of the onboarding checklist (by default *Send welcome e-mail and first-day schedule*, *Prepare laptop and accounts*, *Sign employment contract*, *Add to payroll*, *Introduce team and buddy* and a *30-day check-in*). Edit the checklist under **Company settings → Recruiting & careers page**.

### Recruiting reports

<img src="../screenshots/recruiting-reports.png" alt="Recruiting reports" width="100%"/>

**Recruiting reports** shows, for candidates who applied in the period you choose:

- **Applicants**, **Hired**, **Average time to hire** (application to hire), **Offer acceptance** and **Open jobs**.
- **Hiring funnel**: how many applicants reached each stage and the average days spent there.
- **Why candidates were disqualified**: the reasons and their share.
- **Sources**: applicants, interviewed and hired per source (careers page, LinkedIn, referral …) and the hire rate.
- **Jobs**: days open, applicants, candidates still in the pipeline, offers and hired / openings. Click a job to open it.
- **Candidate privacy**: the retention clean-up described above.

---

← [Finance and accounting](finance.md) · [Contents](../GUIDE.md) · [Projects, calendar and approvals](projects-and-tools.md) →
