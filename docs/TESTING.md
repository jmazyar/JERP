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
| `scripts/test.sh scale` | Load test, and upgrade from the published release | ~10 min | Before a release |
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
`server` and `browser` when code changed and the latest
commit's message ends with `[check]`, e.g. `git commit -m "payroll fixes
[check]"`. Every pull request runs the four essential ones, and every
**Build / Release** run runs them beside its builds,
on the server image it publishes, and publishes nothing if one fails.

- **Screenshots** retakes the pictures in `docs/screenshots/` and commits
  those whose pixels changed to the branch it ran on, in the name of whoever
  started the run (run `git pull --rebase` before your next push; the run says so). The browser test's own pictures are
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
| `a_request_for_quotation_to_three_vendors_…`, `approved_purchase_requests_are_put_out_for_quotes` | A request for quotation goes to three vendors; only those vendors quote, once each. The comparison picks the lowest landed cost per line, freight included; a quote that ran out can't be awarded. Awarding per line makes one draft purchase order per vendor at the quoted prices, closes the request, orders its purchase requests and can't be done twice. |
| `late_goods_lower_a_vendors_on_time_rate` | A late goods receipt lowers the vendor's on-time rate and score. |
| `portal_accounts_see_only_their_own_customer` | Sales staff invite a contact to the customer portal (one account per address, only the customer's own contacts, never from the user form). The account's data holds only its customer's records, never unshown quotations, drafts, internal records or other customers; serialized and in the changes too. |
| `a_customer_answers_its_quotations_in_the_portal` | A portal account accepts its own shown quotation with a typed signature and order number (once); staff then confirm it. Another customer's, an unshown, an outdated or a staff-signed quotation is refused; declining needs a reason. |
| `the_portal_refuses_everything_else` | A portal account cannot change settings, post invoices, save records, invite or show quotations; staff switch its access off, and then it does nothing. |
| `portal_requests_reach_the_company` | A return request from the portal is a draft return for the invoice line (not more than invoiced, not another customer's invoice); requests and changes of details become cases, and the customer record stays as it is. |
| `a_portal_account_sends_a_limited_number_of_requests_a_day` | Requests, returns and changes of details of one portal account count together against the company's daily number; one more is refused (another customer's account is not), a higher number lets it through, and the number can't be 0. |
| `the_daily_count_of_a_portal_account_survives_staff_edits_and_follows_undo` | The daily count is kept on the account. Staff changing a request's origin and contact, a return's note or the account itself do not lower it. A refused request is not counted, an undone one is taken back, and the next day starts at 0. |
| `the_supplier_portal_counts_answers_on_the_account` | A supplier account sends its 60 answers a day. Staff deleting the notes they left do not give it more. The next day it starts again. |
| `portal_accounts_per_customer_and_vendor_are_capped` | A customer and a vendor have at most 50 portal accounts; one more invitation is refused. |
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
| `only_hr_and_payroll_see_salaries_…` | Managers, employees and sales see no salaries, bank details or payslips but their own and cannot run payroll; a manager sees private details only of their team; saving a colleague's record keeps what the user does not see. |
| `colleagues_see_that_someone_is_absent_…` | Sick leave shows as *Absent* to colleagues, its type to HR, payroll, the employee and their manager; dates stay, and saving keeps the type. |
| `expense_claims_are_seen_by_their_owner_…` | Employees see their own claims, managers their team's, HR and finance all; managers approve only their team's; receipts follow the claim. |
| `a_salesperson_keeps_their_own_time_off_…` | Self-service: a role without HR or payroll requests time off, files a claim with its receipt, records hours and a certificate and sees their own payslip; a colleague's records cannot be entered, changed, deleted or given documents, decisions stay with approvers, and colleagues' sick leave stays *Absent*. |
| `employees_keep_their_own_contact_details_…` | Saving their own employee record changes only phone, address and emergency contact (not pay or job); a colleague's record is refused; documents go on their own record only; the self-service switches turn time off, expenses or all of it off for roles without HR. |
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
| `a_dated_raise_is_paid_from_its_day` | A raise from the 17th pays 15 of 31 days at the new salary; a raise still ahead leaves today's salary; a change that has started shows on the employee; editing the employee starts a history entry; only HR records history; managers see it without pay. |
| `time_off_counts_working_days_without_public_holidays` | Leave days skip weekends, the Berlin public holidays (Good Friday, Easter Monday, New Year) and count the company's half days half; half days at noon; only days off are refused; only HR enters days by hand; without a region Easter counts in full. |
| `leave_policies_carry_over_expire_accrue_and_stop_at_zero` | A joiner's share of the year, at most 5 days carried over and used first, the rest expiring after 03-31, monthly accrual, more than is left refused unless the policy allows minus days, duplicate policies refused. |
| `time_off_in_lieu_needs_overtime` | Time off in lieu is approved only while recorded overtime covers it (unless the company allows minus hours); hours are entered for oneself or one's team. |
| `a_leaver_gets_a_checklist_their_vacation_paid_and_loses_access` | Only HR records a termination: the last day goes onto the employee, the offboarding tasks are created, the status becomes Terminated and the sign-in ends after the last day; the reason notes and rehire stay with HR; the last payslip pays the vacation left; one termination per person. |
| `certificates_that_run_out_or_are_missing_are_flagged` | Expired certificates, those running out within the warning days, and those a job title requires but nobody holds are flagged until added. |
| `saves_keep_a_history_of_the_changed_fields_…` | A save records the fields it changed (old → new); the history of a record is newest first; a reader without payroll sees that the salary changed, not the amounts; a role without employees gets no history of them. |
| `documents_are_sent_by_e_mail_and_noted_on_the_record` | Drafts cannot be sent; the e-mail template's placeholders are all filled in; bad addresses, a subject with a line break, an empty subject, a role without finance and a reminder for an invoice not yet due are refused; sending notes it on the invoice and adds an e-mail activity for the customer. |
| `notifications_follow_rights_and_each_persons_choices` | Finance hears about overdue invoices and sales does not; nobody is told about a record they cannot open; *Off* hides a kind, *daily e-mail* puts it in the digest; each person's choice is their own. |
| `company_rules_for_passwords_and_two_factor_sign_in` | The shortest password and mixed characters are enforced; the date of a password is kept and it expires after the days set; *finance and HR* requires two-factor sign-in for accountants and HR, not sales; impossible settings are refused. |
| `the_server_runs_its_daily_jobs_as_the_system_user` | Depreciation runs only on the first of a month; commands of the daily jobs run without a user's permissions and are audited as `system`. |
| `travel_expenses_mileage_per_diem_receipts_and_vat` | Mileage is km × rate, per diem uses the country's rates, an unknown country is refused, a receipt above the limit must be attached before approval, reclaimed VAT is booked as input VAT, VAT above the amount is refused. |
| `vat_ids_are_checked_by_the_format_of_their_country` | VAT IDs are checked by the format of their country and written the standard way; an EU business needs a valid VAT ID of another member state; a public authority needs its buyer reference. |
| `sales_to_eu_businesses_are_tax_free_and_go_to_the_eu_sales_list` | Goods to an EU business become a tax-free intra-EU supply and services reverse charge, with no VAT owed; both land in their boxes and in the EU sales list; without the company's VAT ID such an invoice is not posted. |
| `reverse_charge_and_intra_eu_acquisitions_post_vat_owed_and_input_vat` | Services and goods bought from an EU business post the VAT owed and the same input VAT; the vendor gets the net amount; the boxes of the return and the summary agree. |
| `the_vat_return_by_box_splits_rates_and_leaves_out_settlements` | Domestic lines keep no code of their own, yet post by code: 19 % and 7 % land in their boxes; the printed VAT breakdown matches. |
| `lines_post_to_their_own_accounts_cost_centers_and_projects` | A product's revenue account, a line's expense account and cost center, a project's cost center and a vendor's default expense account are used; the cost center and project report adds them up. |
| `invoices_carry_the_legal_details_and_service_dates` | Missing legal details are listed and the footer carries them all; with the setting on, an invoice needs a service date or a whole period in order; tax settings with a code twice are refused. |
| `an_e_invoice_becomes_the_same_bill_at_the_customer` | An invoice as XRechnung, EN 16931 CII and Peppol UBL is read at the customer into a draft bill with the same vendor, number, dates, tax codes and total; it is not entered twice; the credit note of a cancellation becomes a vendor credit note for that bill; missing details are named; other XML is refused. |
| `customer_numbers_and_addresses_reach_the_invoice` | New customers get numbers from the company format and a number used twice is refused; a contact of another customer is refused on an order; the order takes the default billing and shipping addresses, the salesperson, the contact and the customer's reference, and its invoice takes them over. |
| `quotations_expire_and_are_revised` | A quotation is valid for the days of the settings; it expires only after that date and then cannot be confirmed; a revision is version 2 (`-v2`) superseding the old one, which cannot be revised again; version 3 can be confirmed. |
| `sales_analysis_shows_revenue_cost_and_margin` | A delivered and invoiced order shows its net revenue, quantity, cost and margin by customer and product; months come in order; an empty period has no rows. |
| `duplicate_customers_are_merged` | The integrity check offers the merge; merging a record with itself or a kind that cannot be merged is refused; the posted invoice and the contact move to the customer kept, its empty fields are filled, the duplicate is gone and the merge is audited. |
| `personal_data_is_exported_and_removed` | A contact's data and activities are exported as JSON and CSV; anonymizing clears the name, e-mail and activity notes, keeps the customer link, names no one in the audit log and happens once; with a retention period, the daily job's command removes a lead untouched for years. |
| `contacts_leads_and_deals_are_imported` | Contacts are imported with their customer and consent date, matched by e-mail on the next import, refused for an unknown customer; a lead's full name, status and source are read from common words; a deal finds its customer and contact and reads a German stage name and date. |
| `documents_speak_the_customers_language` | A German customer gets the German e-mail with German amounts, others the English one; an unknown language is refused; the company's own German template wins over the standard one. |
| `pipeline_stages_follow_the_settings` | A renamed stage carries its label, an unused stage is hidden, a deal moved to a stage gets the company's probability, and a probability above 100 % is refused. |
| `orders_are_delivered_and_invoiced_in_parts` | Two deliveries of one order, each invoiced on its own; the back order and the order's status follow; more than ordered is refused. |
| `a_back_order_can_be_closed` | Closing the rest of a partly delivered order makes it Delivered; nothing more can be delivered. |
| `invoicing_on_order_and_delivery_tolerance_are_settings` | *Invoice what is ordered* invoices before delivery; an over-delivery within the allowed percentage passes, beyond it is refused. |
| `receipts_in_parts_and_the_three_way_match` | A purchase order received in two parts; the draft bill takes what was received; a vendor invoice number is required; a price beyond the tolerance needs approval and the difference goes to account 5200. |
| `gr_ir_clears_exactly_however_goods_arrive` | Odd quantities and prices received and billed in parts leave GR/IR (2050) at exactly zero. |
| `over_receipt_needs_a_tolerance` | Receiving more than ordered is refused unless the setting allows it. |
| `goods_go_back_to_the_vendor_with_a_credit_note` | A return leaves stock at its received cost and makes a draft vendor credit note for billed goods. |
| `a_receipt_not_billed_can_be_reversed` | Reversing a receipt removes its stock and GR/IR value and opens the order again. |
| `stock_counts_post_their_differences_at_once` | The count snapshots the warehouse; moves are refused while it is open; a scanned quantity is the counted one; posting books the difference in one entry and goods move again. |
| `scanned_codes_are_read_as_what_is_expected`, `receiving_by_scanning_adds_up_what_arrives` | Warehouse mode reads a code as a document, product (a box barcode counts its pieces), lot or bin, as the step asks; barcodes are unique. Scanning a purchase order opens its receipt; each scan adds to the right order line, with lot and bin, up to the over-receipt tolerance. |
| `put_away_suggests_a_bin_and_moves_the_goods`, `a_wave_is_picked_along_the_bins_first_expiring_first` | Put-away suggests the bin with the product, else one with its category, and moves between bins without changing the stock value. A pick list for several orders follows the bins in natural order (A-2 before A-10) and the lots that expire first, and reports what is missing; picking makes the draft deliveries, packing refuses more than delivered, shipping keeps the tracking number. |
| `a_bin_is_counted_by_scanning`, `returns_are_inspected_into_quarantine_and_released`, `warehouse_mode_is_for_the_warehouse_and_purchasing` | A cycle count of one bin by scanning, with what was not scanned counted as none. Returned goods go into quarantine and are released into stock or scrapped. Only warehouse and purchasing roles use warehouse mode. |
| `a_delivery_line_is_split_over_several_packages` | One delivery line goes into two packages. The packages are stored as packed. Packing more than the line holds is refused, and the packages stay as they were. |
| `warehouse_transfers_carry_lots_and_bins` | A transfer in warehouse mode takes each lot from its bin and puts it into the bin of the other warehouse. A tracked product needs its lot. A lot not in that bin, quarantine, or the wrong count of serial numbers is refused. The lot keeps its expiry date. Reverse puts the goods back into their bins. In two steps the lot travels in transit and arrives in its bin. |
| `a_new_bin_is_counted_into_stock` | A bin no goods were ever in can be counted. The goods counted there go into it, and it is a known bin afterwards. A count of the whole warehouse can find goods in a new bin too. |
| `quarantined_returns_wait_until_released_once` | Returned goods go into quarantine, not the bin typed. They are not picked, put away or released into quarantine again. The credit note does not wait for them. They are released once, and the stock value matches the books. |
| `units_of_measure_convert_to_the_stock_unit` | Two boxes of 12 sold leave 24 pieces at the price per box; a box's barcode counts 12; an unknown unit is refused. |
| `reserved_stock_is_not_promised_twice` | A second order for reserved goods warns, or is refused with the setting; available = on hand − reserved. |
| `landed_costs_raise_the_cost_of_goods_still_in_stock` | Freight is shared over the receipt; the share in stock raises the average cost, the sold share goes to cost of goods sold. |
| `goods_in_quarantine_wait_for_their_inspection` | Quarantined goods cannot be delivered until their inspection passes. |
| `lots_are_required_shipped_first_expiring_first_and_traced` | A lot is required at receipt; deliveries take the lot expiring first; the trace shows vendor and customer. |
| `serial_numbers_are_unique` | One serial number per piece; a serial number in stock twice is refused. |
| `planning_buys_from_the_best_vendor_price_in_order_multiples` | Planning picks the cheapest vendor, its lead time and price, and rounds up to the order multiple. |
| `inventory_reports_agree_with_the_books` | The valuation on a date matches the inventory account; movements and stock aging add up. |
| `meetings_remind_and_go_into_calendars` | Attendees are kept once; the owner and the colleague attending are reminded from the reminder time, others not; the calendar file has the start, end (from the duration), place and an alarm. |
| `payment_terms_set_due_dates_and_book_the_early_payment_discount` | The term *2/10N30* sets the invoice's due and discount dates and is printed on it; a payment less 2 % within ten days settles the invoice and books the discount with its VAT corrected. |
| `bank_statements_are_imported_once_and_settle_open_items_by_themselves` | A CSV statement line naming an invoice and paying it exactly settles it during the import; a matching rule books the account fee; importing the same lines again is refused. |
| `camt_statements_of_another_account_are_refused` | A CAMT.053 statement whose IBAN is not the bank account's is refused; the right one is imported. |
| `one_bank_line_settles_invoices_and_a_bill_with_discount_and_fees` | One line pays two invoices (one less its discount) and a bill of the same partner; a rest that is not explained is refused, as bank fees it is booked; the line carries the three payments. |
| `money_without_an_invoice_waits_as_customer_credit` | Money from a customer without an invoice waits on customer credits (2150), is later set against an invoice, and the customer's statement shows the credit left. |
| `a_reversed_payment_opens_its_invoice_again` | Reversing a payment opens the invoice again and takes the money out of the bank; a second reversal is refused; the invoice can be paid again. |
| `small_remainders_and_bad_debts_are_written_off_with_their_vat` | A remainder within the limit is written off with its VAT corrected; a larger amount is refused as a write-off and booked as bad debt, which takes the VAT back. |
| `payment_runs_pay_bills_by_sepa_credit_transfer` | The proposal lists the bills due but not those with a payment block; the pain.001 file has the amount; recording the run pays the bill and it is not proposed again. |
| `direct_debits_collect_invoices_under_the_customers_mandate` | A mandate needs its reference; the proposal and the pain.008 file carry the mandate and the first sequence; recording pays the invoice and the mandate becomes recurring. |
| `dunning_levels_set_the_letters_fees_and_interest` | The company's levels decide the reminder's fee and the interest for the days overdue; the letter fills in the number and total; with the setting the charges are invoiced; no second reminder on the same day. |
| `closing_a_year_moves_its_result_to_retained_earnings` | Closing a year that is not over is refused; closing 2025 moves its result to retained earnings, keeps it in the year's profit and loss, closes the books and the checklist; it is not done twice and survives a settings change; reopening takes it back. |
| `recurring_entries_and_accruals_post_when_due` | A monthly entry posts its three overdue months once and moves on its next date; running again posts nothing; a manual accrual is reversed on the first day of the next month. |
| `service_periods_spread_revenue_over_their_months` | With the setting, a three-month service invoice posts the first month's revenue and defers the rest, the VAT return has the whole sale, and cancelling takes everything back. |
| `a_bill_line_becomes_an_asset_and_its_sale_books_the_loss_and_the_proceeds` | A bill line becomes an IT asset (its life from the class) once; selling it books the book value as a loss, the proceeds as income and the money in the bank. |
| `cash_accounts_pay_documents_and_bank_ledgers_can_be_locked` | A cash account pays an invoice; with the setting, a manual entry to the bank account is refused but cash stays open; a bank account with payments cannot be removed. |
| `accounts_of_roles_are_the_companys_own` | Unknown money goes to the company's own suspense account; one account for two roles of different kinds is refused. |
| `exports_for_the_tax_adviser_and_auditors` | The bookings export has its column header and the revenue against the customer's own account number; the data export starts with index.xml and has the journal. |
| `statements_of_account_and_ledger_reports_agree_with_the_books` | A customer's statement ends at the customer's balance with one open item; the general ledger of receivables ends at the account's balance; the cash flow ends at the cash received. |
| `receivables_and_payables_close_on_their_own_dates` | Closing the receivables needs the setting; then an invoice in the closed period is refused while a bill is still posted; changing the settings does not take the dates back. |
| `an_invoice_in_dollars_is_booked_in_euros_and_its_payment_books_the_exchange_gain` | An invoice in US dollars takes the rate of its date (0.90): receivables, revenue and VAT in euros, the dollars kept on the receivable's line; balances and aging in euros; paid in full at 0.92, the bank gets the euros of the day and the difference is a realized exchange gain. |
| `a_payment_in_parts_takes_its_share_of_the_booked_value` | Half of a dollar invoice takes half of its booked value off receivables, the rest takes what is left; each payment books the difference to what the bank booked as exchange gain. |
| `a_bill_in_pounds_paid_at_a_higher_rate_books_the_exchange_loss` | A vendor in pounds gives its bills its currency; the bill is booked at 1.20, paid at 1.25, and the difference is a realized exchange loss. |
| `a_document_in_another_currency_needs_its_rate` | A currency the company does not use is refused; without a rate on or before its date an invoice in dollars is not posted, with a rate entered on it it is; a rate on a document in euros is dropped; the currency of open documents cannot be removed. |
| `one_bank_line_pays_documents_of_one_currency` | A line paying documents in two currencies is refused; the euros of a line settle a dollar invoice in full with the exchange gain. |
| `sepa_files_and_customer_credit_stay_in_euros` | A bill in dollars is proposed with a problem, is not in a SEPA file and not in a payment run; customer credit in euros does not settle a dollar invoice. |
| `open_items_are_revalued_and_the_revaluation_is_reversed_the_next_day` | Open items in dollars and pounds are revalued at the rate of the day as unrealized gains and losses, reversed the next day; not twice on one day, not with nothing open, not in a closed year; payments still book the difference to the documents' rates. |
| `documents_in_the_companys_currency_stay_as_they_were` | Invoices and payments in euros store nothing new and old data loads as before; the VAT return and the sales analysis take dollar invoices at their rate. |
| `a_dollar_account_pays_dollar_documents_and_is_revalued` | A bank account in dollars receives a dollar invoice and pays a dollar bill at the rate of the day (the loss booked), keeping its balance in dollars and in euros; it refuses an invoice in euros, manual entries, being the default and a new currency; a dollar statement goes into it only; revalued today, the difference is an unrealized gain that stays (not reversed); a reversed payment gives back its dollars and its loss. |
| `dollar_statement_lines_pay_dollar_invoices_and_keep_dollar_credit` | Dollar statement lines refuse an invoice in euros, pay half and the rest of a dollar invoice with their gains, and keep the dollars left over as customer credit in dollars, which does not settle a euro invoice and settles another dollar invoice with the gain between the two rates. |
| `a_euro_line_settles_the_part_of_a_dollar_invoice_it_is_worth` | A euro line worth half a dollar invoice at the rate of its date settles half and leaves the rest open; a line worth more than the rest settles all of it with the gain. |
| `vendor_credit_notes_in_pounds_settle_at_their_rate_and_book_the_difference` | A credit note in dollars for a bill in pounds is refused; one in pounds is booked at the bill's rate, settles it and keeps the rest; set against a bill booked at a higher rate and then paid back at today's rate, each difference is a realized gain. |
| `a_company_in_dollars_pays_euro_bills_by_sepa_from_its_euro_account` | A company in dollars proposes its euro bill for SEPA and its dollar bill with a problem; the file is refused from the dollar account and made from the euro account; the payment run books the euros out of the euro account at the bill's value. |
| `a_dollar_account_takes_its_opening_balance_in_dollars_and_its_revaluation_stays` | An opening balance of the dollar account without its dollars, or with them on the other side, is refused; with them its balance is known in dollars and euros; revalued today, the gain is unrealized and stays; an earlier date is not revalued again. |
| `an_account_in_another_currency_has_a_ledger_account_of_its_own_and_is_no_transit_account` | A transit account in dollars is refused; so is a dollar account on the ledger account of the euro one. |
| `dollar_lines_settle_dollar_invoices_by_themselves_when_they_pay_them_exactly` | With settling on import, a dollar line naming a dollar invoice and paying it exactly settles it at the rate of its date, with the gain; a part payment is left; its suggestion is in dollars. |
| `the_bank_summary_never_adds_lines_of_two_currencies` | Open lines in euros and dollars are totalled per currency. |
| `sepa_files_of_an_account_in_another_currency_need_its_own_iban` | A euro account of a company in dollars without its own IBAN makes no SEPA file (the company's IBAN is not used); with one, the file names it. |
| `a_dollar_credit_note_is_refunded_into_the_account_chosen` | A vendor's refund of a dollar credit note goes into the dollar account chosen, or the first by default; a pound account is refused. |
| `a_vendor_statement_values_credit_in_pounds_as_the_books_do` | Credit in pounds set against a bill shows its pounds, the value it took off the credit and the value it settled; the statement ends at the credit left in the books. |
| `the_cash_forecast_puts_invoices_bills_and_salaries_in_their_weeks` | Thirteen weeks from Monday open with the cash in the bank; an invoice due in week 2 and a bill due in week 3 land there; December's and January's salaries, not run yet, are November's net pay on the last day of the month, also for a manager without payroll; each week closes with opening + receipts − payments and opens with the closing before, in every scenario; customers pay earliest in the optimistic and latest in the pessimistic one; orders count only when asked; a monthly loan repayment lands in weeks 2, 7 and 11; weeks below the minimum are flagged; planned items without a description or with a wrong date are refused. |
| `my_day_and_the_exceptions_follow_each_persons_work_and_rights` | A salesperson's My day has his quotation running out in three days and his customer with an overdue invoice, and the same on the data his screen holds; another salesperson does not get them. The manager gets the time off of her team to decide, and among her exceptions the invoice overdue for 75 days and the product below its reorder level; finance the invoice, not the stock; the warehouse the low stock and nothing of finance or sales; sales, the warehouse and employees have no exceptions. |
| `fields_of_your_own_are_checked_and_kept` | Only the administrator adds fields of your own, not named like a field the record has and with choices for a choice field; keys come from the labels; a salesperson saves a customer with a tier written in any case; a new customer without the required field, an emptied value, a value that is not a choice and an unknown field are refused; the change is in the history; a field with values is neither removed nor given another type; an archived field keeps its value. |
| `a_field_for_hr_only_is_seen_and_changed_only_by_hr` | HR sets an employee's HR-only value; HR and the administrator get it, the employee, the manager, sales and finance get it neither in their data nor in the history; the employee saving his own record keeps it, and what he sends for it is not taken. |
| `staff_do_not_learn_of_fields_kept_from_their_role` | The definition of an HR-only field (its label and key) is not in the data, the changes or the history of other roles, while a field for everybody is; they cannot save the settings; the administrator saving the settings from his data keeps every field; the employee saving his own record keeps the hidden value. |
| `everybody_keeps_their_own_preferences` | A person's theme, compact rows, date format and start page are kept with their account; colleagues do not get them, the administrator saving the account in the users form keeps them, and a portal account changes only its theme and date format. |
| `a_saved_choice_wins_over_the_browser` | Before the first save nothing is kept. Saved with everything as it comes, the preferences are still kept and marked as saved, so they win over what a browser remembers. The administrator's save and a backup keep the mark. |
| `an_import_fills_fields_of_your_own_by_their_label` | A column named like the field fills it, a choice in any case; a value that is not a choice and a missing required value name their rows and nothing is imported; an empty cell keeps the stored value. |

**Workflow rules: `core/tests/workflow_rules.rs`.** The company's own "when … if … then …" rules, run with the same commands and demo users.

| Test | What it proves |
|---|---|
| `a_large_export_order_gives_the_warehouse_a_todo_and_tells_the_managers` | A sales order over 50,000 confirmed for the Danish customer gives the warehouse one to-do (due in two days, linked to the customer) and the manager one notice; an order at home and a small one abroad give nothing, nor does saving the quotation; the rule log and the audit log (by *system*) name the rule and its version; saving the rule unchanged keeps version 1, changing it makes version 2. |
| `a_certificate_running_out_in_30_days_reminds_hr_and_its_holder_once` | A date rule finds a certificate running out in 20 days: HR gets a notice and the holder a to-do; run again the same day, nothing happens twice; only the administrator runs date rules. |
| `a_rule_may_not_set_money_statuses_or_numbers` | Rules that set an order's status, a credit limit, an invoice number, a salary or a journal entry are refused when the settings are saved; a plain field is accepted; only administrators change rules. |
| `a_failing_rule_never_stops_the_change_and_is_logged` | A rule that cannot do its action (no owner to notify) leaves the new product saved and a failed entry in the rule log. |
| `rules_do_not_start_rules_nor_themselves` | A rule setting a field on every changed customer does not start the rule watching that field, nor itself again: one log entry per change. |
| `what_rules_did_is_taken_back_with_the_command` | A confirmation taken back takes the rule's to-do, notice and log entry with it; a refused command runs no rule. |
| `a_rule_can_be_tried_on_a_record_without_changing_anything` | The test on a record says whether the conditions hold and what would be done, and changes nothing. |
| `others_see_neither_the_rules_nor_the_log` | A salesperson's data holds neither the rules nor the rule log; the administrator's does. |
| `a_status_trigger_waits_for_a_real_status` | A rule waiting for a status the record does not have is refused; one written in another case is saved with the real status. Leads offer Converted too, opportunities their stages, customers nothing. |
| `what_rules_do_leaves_the_settings_alone` | A rule that runs fills the rule log and notices, and the company settings stay as they were. |
| `older_data_with_the_rule_log_in_the_settings_still_loads` | Data saved with the rule log inside the settings opens, and the log is moved to its own place. |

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

A second property pays invoices and bills in US dollars in random parts, at
random rates and bank amounts, and revalues them on random days. After every
step the books balance, receivables and payables equal their documents (no
critical integrity finding), and a document paid in full has taken exactly its
booked value off them.

A third does the same with a bank account in dollars: payments from it or the
euro account, dollar statement lines settling invoices with the rest kept as
dollar credit, that credit set against invoices, vendor credit notes in dollars
posted, set against bills or refunded (into the dollar or the euro account),
reversals and revaluations. The dollar account always holds the dollars its
payments moved, no credit note takes more than its booked value, and the bank
summary totals the open dollar lines apart from the euro ones.

They also check that only real calendar dates are accepted as dates, and that
syncing only the changes gives the same screen as a full download.

### 4. Engine unit tests: `cargo test -p jerp-core --lib`

About 90 focused tests next to the code (`#[cfg(test)]` modules). They cover validation
(`validation.rs`), every integrity area (`integrity/tests.rs`), returns and
contracts (`ops.rs`), sync and deltas (`sync.rs`, `store.rs`), money rounding
(`money.rs`), CRM and recruiting rules, and roles (`auth.rs`).

The supplier portal's tests are in `supplier_portal.rs`: two vendors' accounts
each see only their own vendor's records (also serialized); a quote only for a
request the vendor was asked for, while it is open and before its due date,
updated until it is decided; a purchase order confirmed, a different delivery
date only as a proposal staff accept or decline, shipment notices within the
ordered quantities; an invoice becomes a *draft* bill staff post (never the
vendor), once per invoice number; staff commands, other vendors' records,
documents and attachments refused; and the daily number of actions.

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
- the customer portal: an invited contact chooses a password with the link,
  sees only their customer's documents and cannot reach staff commands or
  endpoints; invitation links per customer and staff member are limited
  (429 with the minutes to wait);
- portal accounts: inviting more people for one customer or vendor than
  allowed in an hour is refused (429, naming the customer or vendor);
- the daily count of a portal account: after its requests of the day, one
  more is refused, and still after staff change where a request came from;
- the supplier portal: purchasing staff (not sales) invite a person at a
  vendor, who chooses a password with the link, sees only the vendor's
  documents (of a request for quotation only its own entry), confirms an
  order and asks for a change of details, and cannot reach staff commands or
  endpoints; switched off, it does nothing more;
- a person's own preferences come back when they sign in elsewhere, also
  when saved as they come, and colleagues do not get them;
- provisioning (SCIM 2.0): only a SCIM token works, accounts are created,
  found, given the role of a group, switched off (never deleted), and
  administrators are left alone; a change in the app at the same time is
  never lost (each side is kept, or told to send again with 409 or 412);
- single sign-on (OpenID Connect, with `RESTART_CMD`): against a stand-in
  provider run by the script, the sign-in with PKCE, a ticket that works
  once in the browser that started it (a used ticket or answer reads
  "Sign-in expired, please start again"), refused ID tokens (forged signature,
  other nonce, audience, issuer, expired), foreign or unconfirmed
  addresses, new accounts with the role of their group, people found by
  their identity at the provider, switched-off accounts, and password
  sign-in for administrators only;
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

And what connects the server to people and other systems (`server/src/console.rs`,
`tokens.rs`, `webhooks.rs`, `mfa.rs`, `mail.rs`, `scheduler.rs`): API tokens
(shown once, never listed, read-only refused on changes, no server
management, revoked at once) on `/api/v1/<kind>` and `/api/execute`;
the history of a record with its changed fields; webhooks (secret shown
once, changes and a test event sent, failed calls logged for another try);
e-mail without a mail server (refused with what to set up, no password
links); the daily jobs (listed, run by hand, last run shown, administrators
only); notification choices; two-factor sign-in (QR code, wrong code
refused, password alone refused, codes and recovery codes sign in, a
recovery code works once, reset by an administrator); and sessions that
survive a restart.

The server's own unit tests (`cargo test -p jerp-server`) check the codes of
two-factor sign-in against RFC 6238 and HMAC against RFC 4231, the webhook
signature, recovery codes, API token recognition, webhook addresses, e-mail
messages with their attachment and the time of the next daily run.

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
- the cash forecast: 13 weeks in each scenario, and an invoice opened from a week;
- warehouse mode: its tasks, and an unknown code refused in large;
- idle sign-out that hides the data;
- no "Sign in with …" button when single sign-on is not set up;
- Preferences (account menu): a date format and compact rows, shown in lists and kept after a reload, then set back;
- workflow rules in the company settings: one made with the dropdowns (a sales order over 1000 notifies a role),
  switched on, tested on a record, run by changing a matching quotation and seen in the rule log, then removed;
- the supplier portal: staff invite a person from a vendor and get a link, the person chooses a password and
  signs in, every tab shows and no staff menu does, then staff switch the access off;
- sign-out.

It fails if the app crashes in any browser. `scripts/test.sh browser` and CI
also check that the web files are served gzip-compressed.

### 8. Scale and upgrades: `server/tests/load.py`, `server/tests/upgrade.py`

- **Load:** 50 people work at the same time for 30 seconds on a company with
  20,000 extra invoices (`--invoices 100000` for a big company). It fails if a request
  fails or takes too long.
- **Upgrade:** a database written by the published server (`:latest`) keeps working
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
| Sign-in stays safe | `company_rules_for_passwords_and_two_factor_sign_in`; `multi_user.py` (throttling, two-factor sign-in, API tokens, SCIM, single sign-on); server unit tests (RFC 6238 codes, ID token signatures and claims, PKCE) |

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
