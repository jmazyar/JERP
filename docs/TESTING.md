# Testing JERP

JERP holds a company's money, stock and staff records, so a change is only
done when the essential tests pass. This page lists those tests, what each one
protects, and when to run them.

## Running the tests

You need Docker and `python3`. Rust, PostgreSQL and the browser run in
containers, so nothing gets installed on your computer.

| Command | What runs | Time | When |
|---|---|---|---|
| `scripts/test.sh quick` | Documentation links, lints, every engine test, the server and desktop unit tests, and the integrity speed test | ~5 min | Before every commit |
| `scripts/test.sh server` | Company server with several users, outages and backups | ~5 min | After changing the server or the sync |
| `scripts/test.sh browser` | The web app in a real browser | ~5 min | After changing the user interface |
| `scripts/test.sh scale` | Load test, and upgrade from the last release | ~10 min | Before a release |
| `scripts/test.sh full` | `quick`, `server`, `browser` and `scale` | ~30 min | Before a release; nearly the same as CI (see below) |
| `scripts/test.sh soak` | Random testing with 2,000 cases per property | ~20 min | Now and then, and after changing the rules |
| `scripts/test.sh bench` | Benchmark of a large company under load: memory, request times, lock waits, start-up time (not part of `full` or CI) | ~12 min | Before changing how the server keeps or saves data; after a big change to it |
| `scripts/test.sh screenshots` | Retakes the pictures in `docs/screenshots/` from the demo company (`server/tests/screenshots.py`) | ~5 min | After a visible change to the app |

The script prints a summary and exits with an error if any test failed. It uses
port 18080 (`JERP_TEST_PORT`) and the Docker project `jerp-test`. `scale`
skips the upgrade test when the repository has no release tag yet.

**On GitHub instead of your computer:** the **Check** workflow
(`.github/workflows/check.yml`) runs the same tests on GitHub's computers, so
nothing has to be compiled on yours. Start it by hand (Actions → Check → Run
workflow) and tick what to run: `quick`, `server`, `browser` and `scale` are
ticked already, `screenshots`, `soak`, `bench` and the wiki can be added. A
push to `main` updates the wiki when documentation changed, and runs `quick`,
`server` and `browser` (about 8 minutes) when code changed and the latest
commit's message ends with `, check`, e.g. `git commit -m "payroll fixes,
check"`. Every pull request runs the four essential ones, and every
**Build / Release** run (including *Build only*) passes them first and builds
nothing if one fails.

- **Screenshots** retakes the pictures in `docs/screenshots/` and commits
  those whose pixels changed to the branch it ran on, in the name of whoever
  started the run (`git pull` afterwards). The browser test's own pictures are
  under *Artifacts* on the run's page.
- **Bench** writes its figures to the run's summary.
- Compiler and lint errors, failed Rust tests and failed server or browser
  checks are also listed as annotations on the run's page, with file and line,
  so they can be read without opening the log.

The tests leave half of the computer free: they use half of Docker's processors
and at most half of its memory per container. Set other limits with
`JERP_TEST_CPUS=2 JERP_TEST_MEMORY=4g scripts/test.sh quick`.

To run one suite on its own, call cargo inside the build container (`test.sh`
builds the `jerp-dev` image the first time; or run
`docker build -t jerp-dev -f docker/dev.Dockerfile docker`):

```sh
docker run --rm -v "$PWD":/w -v jerp-cargo:/usr/local/cargo/registry jerp-dev \
  cargo test -p jerp-core --test scenarios return_credit_and_refund
```

## The essential tests

### 1. Business scenarios: `core/tests/scenarios.rs`

Each test runs one process the company depends on, from start to finish. It
uses the same commands as the app, with the demo users and their roles. The
process tests end with `assert_sound`: the books must balance, every record
must pass validation, and the integrity check must find nothing critical.

| Test | What it proves |
|---|---|
| `the_demo_company_is_sound` | The demo data is consistent, and sign-in accepts only the right password. |
| `order_to_cash` | Sales order → delivery (stock goes down) → invoice (VAT is right) → payment. Overpaying is refused. |
| `procure_to_pay` | Purchase order → receipt (stock goes up) → bill → payment to the vendor. |
| `return_credit_and_refund` | A return can't exceed what was sold. Prices come from the invoice. A return is credited once. Only a manager can refund, and only once. |
| `contract_billing_is_bounded` | Contract billing finishes, never bills a period twice, and refuses impossible dates. |
| `closed_periods_refuse_backdated_postings` | Once the books are closed, nothing can be booked into the closed period. |
| `a_contract_from_the_end_of_a_month_…`, `contract_periods_…`, `a_contract_…` | A contract year has twelve periods whatever day it starts. A closed month doesn't stop billing. 0 % VAT stays 0 %. |
| `cancelling_an_invoice_frees_…`, `cancelling_a_bill_frees_…`, `cancelling_contract_invoices_…` | After a cancellation, the sales order, purchase order or contract period can be billed again, once. |
| `returns_one_by_one_credit_exactly_the_invoice` | Returns in several parts credit the invoice to the cent. |
| `goods_that_never_left_stock_…`, `an_order_is_invoiced_at_its_confirmed_prices`, `impossible_discounts_…` | Stock only takes back what was delivered. Confirmed prices hold. Discounts and tax rates must make sense. |
| `reversing_an_entry_…`, `sales_and_vat_reports_agree_with_the_ledger` | Reports by cost center, sales by customer and the VAT return match the ledger after cancellations and credit notes. |
| `unbalanced_journal_entries_cannot_be_posted` | Debits must equal credits before an entry is posted. |
| `paying_vat_leaves_the_next_return_alone`, `control_accounts_take_no_postings_by_hand`, `invoices_and_bills_of_zero_or_less_…` | Paying or settling VAT doesn't shrink the next VAT return. Receivables, payables, inventory and GR/IR take no journal entries or bank bookings by hand. Invoices and bills must come to more than zero. |
| `depreciation_catches_up_…`, `taken_over_assets_…`, `depreciated_assets_keep_their_figures` | Depreciation charges every month due, also for assets taken over with earlier depreciation, never beyond the remaining value. A depreciated asset keeps its cost, life and date and can't be deleted. |
| `bills_of_materials_cannot_contain_their_own_product` | Bills of materials can't go round in a circle, directly or through components. |
| `lead_to_quote` | A lead becomes an opportunity, then a quote. The same lead can't be converted twice. |
| `hire_to_payroll` | Hiring creates the employee. Payroll creates payslips and never creates them twice for a period. |
| `british_payroll_…`, `american_contributions_…`, `chinese_payroll_…` | Payroll by the rules of a country, against amounts worked out by hand: refunds during the year, yearly limits, rising brackets. |
| `bonuses_and_deductions_…`, `old_rates_and_months_out_of_order_…` | Pay items, refused negative pay, no payroll with last year's rates, earlier pay of the tax year. |
| `payroll_is_undone_…`, `salaries_are_transferred_…`, `only_payroll_sees_…` | Undo until paid, the bank file, and who sees payroll data. |
| `a_provider_calculates_…`, `an_unclear_payroll_file_…` | A provider's results are booked exactly, or refused as a whole. |
| `nobody_is_hired_without_…`, `a_changed_offer_is_approved_again`, `a_company_can_relax_the_hiring_rules` | Hiring needs an approved and accepted offer; a changed offer needs a new approval; each rule can be relaxed. |
| `nobody_approves_their_own_…` | Offers, time off, expenses and purchase requests are approved by somebody else. If the company allows it, the audit log says so. |
| `job_ads_have_structured_fields_…`, `applicants_state_salary_…` | Job ads keep their tasks, must-haves, nice-to-haves, benefits, contract, hours, contact and hiring steps; the careers page gets none of the internal fields. Applications are refused after the closing date. Expected salary, notice period and earliest start come with the application and are checked. |
| `the_new_employee_keeps_the_offers_bonus_…`, `a_filled_job_turns_down_…` | Hiring takes the offer's vacation days, and its signing bonus becomes a one-time pay item. When the last opening is filled, the job closes and the candidates still waiting move to *Rejected* with *Position filled*; somebody who accepted an offer is left alone. |
| `the_consent_states_the_retention_rule_…`, `interviewers_record_feedback_…`, `the_demo_recruiting_data_is_plausible` | The consent text names the period the privacy clean-up uses. An interviewer without access to recruiting records feedback on their own interview, nobody else's. The demo has placeholder profile addresses and no no-show without an interview. |
| `people_enter_only_their_own_hours`, `only_approved_hours_are_invoiced_…` | Colleagues' hours can't be changed or deleted. Approved hours are locked, and only they are invoiced. |
| `only_finance_and_the_project_manager_bill_…`, `what_a_project_costs_…` | Who may create project invoices, and change a project's customer, rate, budget and manager. |
| `large_amounts_need_…`, `whoever_…` | Amounts above the company's limits need the chosen role or two people. Payroll is run and paid, and a credit note issued and refunded, by two people. |
| `a_permission_taken_away_counts_…` | A changed role counts from the next command. |
| `an_import_dry_run_changes_nothing_…` | Checking an import file changes nothing; bad rows are named by their row number (header = row 1), and an import with a bad row imports nothing. |
| `importing_again_updates_instead_of_duplicating` | Customers and accounts imported a second time are updated or left alone, never copied. |
| `products_come_in_with_their_opening_stock_once` | Opening stock is booked once to inventory against 3900 Opening balance at the given cost; the same file again books nothing. |
| `opening_balances_post_one_balanced_entry_…` | Opening balances become one balanced journal entry with the difference on 3900; not twice, not with mixed dates, not into a closed period, and again after the entry is cancelled. |
| `open_items_become_posted_invoices_and_bills_…` | Open invoices and bills are posted with their open amount and work with reminders and payments; a number in use is refused, a known one left alone. |
| `imports_need_the_same_rights_as_entering_the_records` | Each import needs the rights for creating those records; pay fields and credit limits are read only from users who may see them. |
| `roles_only_reach_their_modules` | Each demo user tries a command outside their role. Every one is refused, and no data changes. |
| `what_each_role_sees_is_limited` | No role sees password hashes. Only admins see the audit log. Visitors who aren't signed in see no company data. |
| `undo_restores_exactly` | Undo brings back the exact data from before. |
| `a_backup_restores_to_the_same_data` | Export, clear and import give back the same company. |
| `start_fresh_keeps_only_the_administrator_…` | Start fresh removes the demo users (no *demo* password works any more), the demo company's details and bank account, and asks for the company's details, which are saved only after the administrator chose a new password. |
| `only_hr_and_payroll_see_salaries_…` | Managers, employees and sales see no salaries, bank details or payslips and cannot run payroll; a manager sees private details only of their team; saving a colleague's record keeps what the user does not see. |
| `colleagues_see_that_someone_is_absent_…` | Sick leave shows as *Absent* to colleagues, its type to HR, payroll, the employee and their manager; dates stay, and saving keeps the type. |
| `expense_claims_are_seen_by_their_owner_…` | Employees see their own claims, managers their team's, HR and finance all; managers approve only their team's; receipts follow the claim. |
| `interviewers_see_their_own_interviews_…` | An interviewer outside recruiting gets their own interviews and only the candidate's name and job, also in the changes sent to their screen. |
| `a_broken_backup_is_refused_and_nothing_changes` | A backup with broken links is refused, and the current data stays as it was. |
| `managers_decide_the_time_off_of_their_team_only` | A manager approves and rejects only the time off of their team (and sees only those requests to decide); HR and administrators decide all; the company setting lets managers decide anyone's. |
| `a_transfer_moves_stock_between_warehouses_without_a_posting` | Completing a transfer moves the goods at their average cost with no journal entry; a transfer larger than the stock is refused and moves nothing; a done transfer is locked and is undone by a counter-transfer. |
| `transfers_in_two_steps_show_goods_in_transit` | With *ship and receive* on, shipped goods are in transit (not in either warehouse) until received; a shipment can be taken back; the integrity check stays clean. |
| `documents_are_numbered_when_posted_in_the_company_format` | Drafts have no number; invoices get the next number of the company's format when posted, in the order of posting; a deleted draft uses none; a format without `{seq}` is refused; bills and vendor credit notes have their own sequences. |
| `cancelling_a_posted_invoice_issues_a_numbered_credit_note` | Cancelling a posted invoice issues a credit note with the next credit note number and date and reverses the receivable; a draft is cancelled without one. |
| `a_credit_note_without_goods_lowers_what_the_customer_owes` | A credit-only note (two hours not delivered) gets a credit note number, settles that much of the invoice, moves no stock and is issued once. |
| `vendor_credit_notes_settle_bills_and_are_refunded` | A vendor credit note settles its bill, keeps the rest on 1450 (input VAT goes down), is set against the vendor's next open bill or refunded into the bank; a used one cannot be cancelled; a bill below zero points to the credit note. |
| `approved_expense_claims_are_paid_out_separately_or_with_the_salaries` | Only approved claims are paid, once, from the bank against 2400; with the setting, salaries pay the approved claims of the month. |
| `posted_books_are_replaced_only_when_the_company_name_is_typed` | Start fresh and a backup import over posted books need the company name (any case), not for the untouched demo or when the setting allows it. |
| `documents_of_posted_records_stay_with_the_books` | A document on a draft can be deleted; once the invoice is posted nobody can delete it, unless the setting lets administrators. |

### 2. Robustness: `core/tests/robustness.rs`

Whatever a client sends, the engine either returns a result or refuses the
command. It never crashes or hangs, and it never leaves half a change.

- Random records of every kind, and random changes to existing records, are
  either saved as valid data or refused without a trace. The values include
  dates that don't exist, huge numbers, injection strings and unusual Unicode.
- Random commands decoded from the wire, sent as an administrator, a sales
  user, an employee, a visitor who isn't signed in and an unknown user.
- Every command that names a record is refused when the id doesn't exist.
- Batch commands with extreme parameters finish within 20 seconds. These are
  billing up to the year 9999, maintenance planned `u32::MAX` days ahead and a
  bank file of 10,000 lines, and checking an import of 5,000 rows (5,001 are
  refused).
- Every role's view of the data serializes and parses back.

### 3. Properties: `core/tests/properties.rs`

Random sequences of payments, returns, credits, refunds, contract billing,
contract date changes and period closing, by different roles. After every step:

- the trial balance balances;
- no invoice or bill is paid below zero or above its total;
- no return refunds more than its credit;
- all stored data passes validation;
- a refused command changes nothing.

They also check that only real calendar dates are accepted as dates, and that
syncing only the changes gives the same screen as a full download.

### 4. Engine unit tests: `cargo test -p jerp-core --lib`

About 90 focused tests next to the code (`#[cfg(test)]` modules). They cover validation
(`validation.rs`), every integrity area (`integrity/tests.rs`), returns and
contracts (`ops.rs`), sync and deltas (`sync.rs`, `store.rs`), money rounding
(`money.rs`), CRM and recruiting rules, and roles (`auth.rs`).

Three ignored speed tests use a company with 100,000 extra invoices, and both
`quick` and CI run them in a release build:

- `large_database_is_fast`: the full integrity check must finish within 5 seconds.
- `validation_is_fast_in_a_large_company`: validating one saved command must
  stay fast, because it runs on every change while other people wait.
- `a_save_is_fast_in_a_large_company`: with a million stock movements and
  10,000 employees as well, one save (the command, its validation and working
  out the rows to store) must take a few milliseconds, whatever the size of
  the company.

### 5. Data format

There are no upgrades of older data yet: nobody runs an older version, so
`Database::from_value` only refuses files from a newer version. When the
format changes once JERP is in use, raise `SCHEMA_VERSION`, upgrade older
data in `from_value`, and add a test with a file in the old format.

### 6. Company server: `server/tests/multi_user.py`

This test runs against a real PostgreSQL server. It checks:

- sign-in and what each role sees;
- two people editing the same record;
- workflow actions on a record that changed in the meantime;
- colleagues' changes reaching the screen;
- job applications with documents (CV required, wrong types and sizes
  refused, only applications accepted without signing in) and who may
  download, attach and delete documents;
- sign-out.

It also checks the reliability guarantees:

- a payment sent twice is booked once;
- a reused request id with a different command gets 409;
- a financial command without a request id gets 428;
- two managers approving the same expense gives one approval;
- only changes are sent.

And the failure cases:

- the database stops in the middle of a save (`DB_STOP_CMD`, `DB_START_CMD`);
- the browser leaves while a change waits for the database: the change is
  saved to its end, and the server shows what the database holds
  (`PSQL_CMD`);
- another writer changes the database while the connection is lost: the
  server notices and reads the data again (`PSQL_CMD`);
- a second server on the same database is refused (`SECOND_SERVER_CMD`);
- a restart (`RESTART_CMD`);
- idle sign-out (`IDLE_SECONDS`).

These run only when the variable in brackets is set. Both
`scripts/test.sh server` and CI set them all.
The docstring at the top of `multi_user.py` explains each one.

Finally, it covers the server administration API (`server/src/admin.rs`):
status, ending sessions, who may run the integrity check, creating,
verifying, downloading and restoring backups (with a *Before restore* safety
backup first), importing in the app (a *Before import* safety backup first,
and only by an administrator), path checks on backup names, events, and `/metrics`.

### 7. Real browser: `server/tests/browser.py`

Chromium with two signed-in users, and an iPhone in Safari's engine (WebKit). It covers:

- sign-in errors and conflict messages;
- colleagues' changes appearing without a reload;
- period closing;
- the server console, including making a backup;
- applying on the careers page with a CV, a fake PDF refused before sending,
  and recruiters downloading the CV from the candidate;
- approving hours, and on the iPhone: every page fits the screen, entering time, staying signed in, the home-screen icon;
- the integrity check;
- idle sign-out that hides the data;
- sign-out.

It fails if the app crashes in any browser. `scripts/test.sh browser` and CI
also check that the web files are served gzip-compressed.

### 8. Scale and upgrades: `server/tests/load.py`, `server/tests/upgrade.py`

- **Load:** 50 people work at the same time for 30 seconds on a company with
  20,000 extra invoices (`--invoices 100000` for a big company). It fails if a request
  fails or takes too long.
- **Upgrade:** a database written by the last released server keeps working
  after the update, with every change kept.
- **Benchmark (`scripts/test.sh bench`, by hand only):** restores a company
  grown to 10,000 more employees, 100,000 more invoices, a million more stock
  movements and 200,000 older audit entries (copies of the demo records; the
  audit history goes straight into PostgreSQL), restarts the server, then 50
  people work for 60 seconds. It prints the size of the backup, how long the
  import and the restart took, the server's memory (before, after growing,
  after the restart, at the end), each kind of request's median, 95th
  percentile and longest time, one save with nobody else working, how long
  changes and reads waited for the data (`jerp_lock_wait_seconds` in
  `/metrics`) and how long changes held it (`jerp_lock_held_seconds`). The
  server is capped at 8 GB (`BENCH_MEMORY_LIMIT`). It fails if a request
  fails or if 95% of a kind of request take longer than its limit: a check
  for news 0.5 s, a save or a refresh 2 s, a sign-in 15 s (it downloads the
  whole company). Smaller sizes for a quick
  try: `BENCH_EMPLOYEES`, `BENCH_INVOICES`, `BENCH_STOCK_MOVES`,
  `BENCH_AUDIT`, `BENCH_USERS`, `BENCH_SECONDS`, e.g.
  `BENCH_STOCK_MOVES=10000 BENCH_SECONDS=15 scripts/test.sh bench`. The
  results of the last full run are in
  [SERVER.md](SERVER.md#-sizing-and-performance). `load.py` measures the
  same on any server: `PSQL_CMD`, `STARTUP_CMD` and `MEMORY_CMD` (described
  at the top of the script) tell it how to reach the database, restart the
  server and read its memory.

### 9. Documentation links: `.github/scripts/wiki.py --check`

Every link in the README and in `docs/` must lead somewhere: another page, a
heading on it (`#anchor`), a picture or a file in the repository. A renamed
heading or a moved page fails the check, before it breaks the guides or the
wiki. The same script copies the docs to the wiki (see the README, *Build &
release with GitHub Actions*).

## How the tests cover the reliability goals

| Goal | Covered by |
|---|---|
| No invalid financial transaction is ever committed | Scenarios; properties (trial balance, paid amounts); robustness (random records); validation unit tests |
| A retry never creates a duplicate | `multi_user.py` (payment sent twice, reused request id 409, financial command without id 428) |
| A failure never leaves partial data | Robustness and properties ("refused changes nothing"); `failed_command_rolls_back`; database stops during a save |
| Every correction can be traced | Audit log tests in the integrity unit tests; undo test |
| Backups can be restored and are verified | `a_backup_restores_to_the_same_data`; `multi_user.py` backup verify and restore |
| Inconsistencies are found automatically | Integrity unit tests (each area finds its own kind of damage); scenarios require no critical finding |
| Imports can't break the data | `a_broken_backup_is_refused_and_nothing_changes`; validation tests |
| Reconnecting to the database is safe | `multi_user.py` (database outage; another writer while disconnected) |

## Adding a test

- **A new business rule:** add a unit test next to the rule. If the rule is
  about money or stock, also add the operation to `properties.rs` so it runs in
  random sequences.
- **A new process or workflow command:** add a scenario to `scenarios.rs`. Use
  `run` for steps that must succeed and `refused` for steps that must fail.
  `refused` also checks that nothing changed. End with `assert_sound(&db)`.
- **A new command:** add its `type` to `COMMAND_TYPES` in `robustness.rs`.
- **A new server endpoint:** add checks to `multi_user.py`.
- **A new screen:** add a step to `browser.py`.
- **A bug fix:** first write the test that fails because of the bug, then fix the bug.

## When a test fails

Don't loosen the test until you know why it fails. The failing tests have
found real bugs. For example, the scenarios found that **Start fresh**
(`ClearAll`) was refused once posted documents became immutable, and that it left users linked to
deleted employees. Both are fixed.

If a random test fails, proptest prints the smallest case that fails. Copy it
into a unit test, fix the bug, and keep the test.
