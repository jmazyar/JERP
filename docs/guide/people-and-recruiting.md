[User guide](../GUIDE.md) › **People and recruiting**

# People and recruiting

**On this page:** [People & payroll](#people--payroll) · [Recruiting](#recruiting)

## People & payroll

<img src="../icons/hr.svg" width="40" align="right"/>

### Employees and departments

- **Employees → New**: personal details, job title, department, manager, start date, salary, employment type and annual leave days.
- **Departments**: organisation units with their head and live headcount.

### Time off

<img src="../screenshots/mobile.png" alt="Approving time off on a phone" width="100%"/>

1. The employee, or HR on their behalf, opens **Time off → New** and enters the type, dates and number of days. From an employee you can also click **Request time off**.
2. A manager or HR opens the request and clicks **Approve** or **Reject**.
3. Vacation is checked against the remaining allowance for that year. JERP refuses to approve more days than are left. Leave over New Year counts in both years: the days are split by the working days in each year, and each part must fit that year's allowance.

### Expenses

1. **Expenses → New**: date, category, amount and description.
2. The approver clicks **Approve**, which books the expense and the amount owed to the employee, or **Reject**.

### Performance reviews

<img src="../icons/reviews.svg" width="32" align="right"/>

1. **Performance reviews → New**, or **New review** on an employee (the manager is filled in as reviewer). Enter the period, for example *2026 H2*, and the due date.
2. Fill in **goals**, **strengths** and **areas to improve** during the conversation, then choose a **rating** from 1 to 5.
3. Set the status to **Completed**. A rating is required to complete a review, and nobody can review themselves.

### Payroll

<img src="../icons/payroll.svg" width="40" align="right"/>

1. Open **Payroll** and choose the month.
2. Click **Run payroll**. JERP creates a payslip for everyone employed in that month: gross pay, income tax, social contributions and net pay, using the rates in **Company settings**. The salary cost is booked.
   - People who join or leave during the month are paid pro rata by calendar days. Set **Last working day** on a leaver (and the status *Terminated*); earlier months can still be run for them afterwards.
   - The calculation is deliberately simple (annual salary ÷ 12, flat rates). Salary changes are not dated, so run each month before changing salaries, and check the figures against your local payroll rules.
3. Check the payslips. Open one and click **Print payslip** for a printable version.
4. A second person clicks **Pay salaries** to book the bank payment (an administrator can allow the same person to do both, see [Approval rules](administration.md#approval-rules)). It is dated the last day of the month, or the first open day if that month is already closed.

Payroll can run only once per month, which prevents double payments, and not for months that have not started yet.

---

## Recruiting

<img src="../icons/recruiting.svg" width="40" align="right"/>

<img src="../screenshots/pipeline.png" alt="Hiring pipeline" width="100%"/>

JERP includes the main features of an applicant-tracking system: job posts with screening questions, a careers page, a drag-and-drop pipeline, interview scorecards, offers with approval, e-mail templates, disqualification reasons, privacy tools, onboarding and recruiting reports. Everything is under **Recruiting** in the sidebar.

### Publish a job

1. **Jobs → New**: title, department, location, employment type, salary range, description and requirements. Pick the **Recruiter** who owns the job.
2. Optional: add **Screening questions** (see below) and the **Scorecard** criteria interviewers rate, one per line (for example *Communication*, *Technical skills*, *Culture fit*).
3. Click **Publish**. The job now appears on the **Careers page** and JERP records the publish date for the *Days open* figure.
4. Click **Close job** when the position is filled.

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

<img src="../icons/careers.svg" width="32" align="left"/> Applicants can open the careers page from the sign-in screen (**View our careers page**) without an account. They choose a job, answer the screening questions, write a cover letter, tick the **privacy consent** and click **Send application**. The application arrives in the **Hiring pipeline** as a new candidate in *Applied*, with the consent date stored.

Change the introduction text, the retention period shown in the consent text and the onboarding checklist under **Company settings → Recruiting & careers page**.

### Move candidates through the pipeline

- Open **Hiring pipeline**. Filter by job with the chips at the top.
- **Drag** a candidate card to the next stage, or use the ‹ › arrows: *Applied → Screening → Interview → Offer → Hired*.
- Every move is written to the candidate's **Stage history** with the date and the user, so you can see how long they spent in each stage.
- Open a candidate to rate them (★), add notes, see the scorecard, answers, offers and history, and use the buttons at the bottom: **Schedule interview**, **Make offer**, **E-mail**, **Hire**, **Disqualify** and **Anonymize**.
- If an employee recommended the candidate, choose them in **Referred by**. The source is set to *Referral* automatically.

### Interviews and scorecards

1. On the candidate, click **Schedule interview**. The interview is created with the job's scorecard criteria already listed.
2. After the interview, the interviewer opens it, sets the status to *Completed*, gives each criterion 1–5 stars, picks a **Recommendation** (*Strong yes*, *Yes*, *No*, *Strong no*) and writes feedback.
3. The overall score is the average of the criteria. The candidate's side panel sums up all completed interviews: average per criterion and the count of each recommendation. The **Interview score** column in the candidate list shows the average.

### Offers

<img src="../icons/offers.svg" width="32" align="left"/> An offer goes through *Draft → Pending approval → Approved → Sent → Accepted* (or *Declined* / *Withdrawn*).

1. On the candidate, click **Make offer**. Salary (from the expected salary), job, start date (in 30 days) and expiry (in 10 days) are filled in. Adjust salary, bonus, employment type and terms, then **Create**. The candidate moves to *Offer*.
2. Click **Submit for approval**. A manager, HR user or admin sees it in **Approvals** and on the dashboard and clicks **Approve** (or **Return to draft**). Whoever entered or last changed the terms cannot approve the offer.
3. Click **Print offer letter** to print or save it as PDF, send it to the candidate, then click **Mark as sent**.
4. When the candidate answers, click **Accepted** or **Declined**. A declined offer moves the candidate to *Rejected* with the reason *Offer declined*.
5. Click **Hire**. The employee record is created with the offer's salary, start date and employment type, and the start date appears on the **Calendar** as *First day*.

Only draft offers can be edited. To change an approved or sent offer, click **Change offer**: it becomes a draft and has to be approved again. These rules can be relaxed under [Company settings → Approval rules](administration.md#approval-rules).

### E-mail templates

<img src="../icons/email.svg" width="32" align="left"/> Under **E-mail templates** you keep the messages you send again and again: application received, interview invitation, offer, rejection. A template can be linked to a stage so it is suggested first. Use these placeholders in the subject and text:

`{first_name}` `{last_name}` `{full_name}` `{job_title}` `{company}` `{interview_date}` `{interview_time}` `{interview_type}` `{salary}` `{start_date}` `{sender}`

On a candidate, click **E-mail**, pick a template and check the text. **Open in mail app** opens your own e-mail program with everything filled in; **Log as sent** saves the message to the candidate's comments so the whole team can see what was sent. JERP does not send e-mail itself.

### Disqualify

Click **Disqualify** on the candidate and choose a reason (dragging a card onto *Rejected* in the pipeline works too, but stores no reason): *Not qualified*, *Overqualified*, *Salary expectations*, *Offer declined*, *Withdrew*, *Position filled*, *No show* or *Other*. Open offers for the candidate are withdrawn. Changed your mind? Click **Reopen** to move the candidate back to *Screening*. The reasons are counted in **Recruiting reports**, so you can see why candidates drop out.

### Candidate privacy

- Applicants agree to the privacy notice on the careers page. The date is stored as **Consent on**.
- **Anonymize** on a candidate removes their name, contact details, résumé, cover letter, answers, notes and logged e-mails for good. Stage, source, dates and scores stay, so the statistics stay correct. The audit log calls candidates by number (*Candidate #12*), so no name is left there either.
- Set **Keep rejected candidates (months)** in **Company settings** (default 12, at most 1200). **Recruiting reports → Candidate privacy** shows how many rejected candidates are older than that and anonymizes them all with **Anonymize now**.
- Hired candidates are never anonymized: their data lives on in the employee record.

### Hire and onboarding

Open the candidate (or the accepted offer) and click **Hire**. The button appears once the candidate has accepted an approved offer; dragging the card onto *Hired* follows the same rule. JERP marks the candidate as hired and creates the **employee record** with the job's department and title, and the salary, start date and employment type from the accepted offer. It also creates an **Employee onboarding** project with one task per line of the onboarding checklist (by default *Send welcome e-mail and first-day schedule*, *Prepare laptop and accounts*, *Sign employment contract*, *Add to payroll*, *Introduce team and buddy* and a *30-day check-in*). Edit the checklist under **Company settings → Recruiting & careers page**.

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
