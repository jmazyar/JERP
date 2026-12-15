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
| `scripts/test.sh screenshots` | Retakes the pictures in `docs/screenshots/` from the demo company (`server/tests/screenshots.py`) | ~5 min | After a visible change to the app |

The script prints a summary and exits with an error if any test failed. It uses
port 18080 (`JERP_TEST_PORT`) and the Docker project `jerp-test`. `scale`
skips the upgrade test when the repository has no release tag yet.

**In GitHub,** the **Check** workflow (`.github/workflows/check.yml`) runs the
same tests on every pull request and every push to `main`. You can also start
it by hand from Actions → Check (untick *slow* to skip the load and upgrade
tests). Every **Build / Release** run (including *Build only*) passes it first and builds nothing if it fails.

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
| `unbalanced_journal_entries_cannot_be_posted` | Debits must equal credits before an entry is posted. |
| `lead_to_quote` | A lead becomes an opportunity, then a quote. The same lead can't be converted twice. |
| `hire_to_payroll` | Hiring creates the employee. Payroll creates payslips and never creates them twice for a period. |
| `roles_only_reach_their_modules` | Each demo user tries a command outside their role. Every one is refused, and no data changes. |
| `what_each_role_sees_is_limited` | No role sees password hashes. Only admins see the audit log. Visitors who aren't signed in see no company data. |
| `undo_restores_exactly` | Undo brings back the exact data from before. |
| `a_backup_restores_to_the_same_data` | Export, clear and import give back the same company. |
| `a_broken_backup_is_refused_and_nothing_changes` | A backup with broken links is refused, and the current data stays as it was. |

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
  bank file of 10,000 lines.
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

Two ignored speed tests use a company with 100,000 extra invoices, and both
`quick` and CI run them in a release build:

- `large_database_is_fast`: the full integrity check must finish within 5 seconds.
- `validation_is_fast_in_a_large_company`: validating one saved command must
  stay fast, because it runs on every change while other people wait.

### 5. Backup upgrades: `core/tests/upgrade.rs`

Backups from every earlier version, including `core/tests/fixtures/backup-1.0.0.json`,
are upgraded with every value kept and can then be used.

**When you change the data format,** add a fixture of the old format here.

### 6. Company server: `server/tests/multi_user.py`

This test runs against a real PostgreSQL server. It checks:

- sign-in and what each role sees;
- two people editing the same record;
- workflow actions on a record that changed in the meantime;
- colleagues' changes reaching the screen;
- sign-out.

It also checks the reliability guarantees:

- a payment sent twice is booked once;
- a reused request id with a different command gets 409;
- a financial command without a request id gets 428;
- two managers approving the same expense gives one approval;
- only changes are sent.

And the failure cases:

- the database stops in the middle of a save (`DB_STOP_CMD`, `DB_START_CMD`);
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
backup first), path checks on backup names, events, and `/metrics`.

### 7. Real browser: `server/tests/browser.py`

Chromium with two signed-in users. It covers:

- sign-in errors and conflict messages;
- colleagues' changes appearing without a reload;
- period closing;
- the server console, including making a backup;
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
| Backups can be restored and are verified | `a_backup_restores_to_the_same_data`; upgrade tests; `multi_user.py` backup verify and restore |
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
