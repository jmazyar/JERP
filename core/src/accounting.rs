//! Finance settings and the accounts JERP posts to by role.
//!
//! Company settings → Finance holds the company's bank, cash and card
//! accounts, payment terms with early-payment discounts, dunning levels, bank
//! matching rules and statement import profiles, the fiscal year, the
//! account of each role (so that a company with its own numbering can use
//! it), asset classes and recurring journal entries. Every field has a
//! default, so data from before these settings loads unchanged: payments and
//! statement lines without a bank account belong to the default bank account
//! on account 1000.
//!
//! The finance commands ([`FinanceAction`]) travel as one
//! [`crate::db::Command::Finance`]; they are carried out in
//! [`crate::banking`] and [`crate::ledger`].

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::records::Hooks;
use crate::util::*;

// ───────────────────────────── account roles ─────────────────────────────

/// What an account is for. JERP posts to the account of each role; the
/// company maps a role to its own account code (Company settings → Finance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AccountRole {
    #[default]
    Bank,
    Receivables,
    Inventory,
    InputVat,
    VendorCredits,
    FixedAssets,
    AccumulatedDepreciation,
    Suspense,
    Payables,
    GrIr,
    OutputVat,
    CustomerCredits,
    DeferredRevenue,
    RetainedEarnings,
    OpeningBalance,
    Revenue,
    DiscountGranted,
    AssetGain,
    DunningFees,
    CostOfGoods,
    DiscountReceived,
    Depreciation,
    BankCharges,
    WriteOff,
    AssetLoss,
    Rounding,
    Expense,
    /// Exchange differences of payments of documents in other currencies.
    FxGain,
    FxLoss,
    /// Revaluation of open items in other currencies (reversed the next day).
    FxUnrealizedGain,
    FxUnrealizedLoss,
    /// Production (see [`crate::production`]): materials and time of open
    /// work orders, the time absorbed at the work centers' rates, and the
    /// difference between actual and standard cost.
    WorkInProgress,
    ProductionAbsorbed,
    ProductionVariance,
}

/// A role, its standard account and what the account is called when JERP
/// has to add it to the chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoleInfo {
    pub role: AccountRole,
    /// The code JERP's own chart of accounts uses.
    pub standard: &'static str,
    pub label: &'static str,
    pub kind: AccountKind,
}

const fn role(role: AccountRole, standard: &'static str, label: &'static str, kind: AccountKind) -> RoleInfo {
    RoleInfo { role, standard, label, kind }
}

/// Every role, with its standard account.
pub const ROLES: [RoleInfo; 34] = [
    role(AccountRole::Bank, "1000", "Default bank account", AccountKind::Asset),
    role(AccountRole::Receivables, "1100", "Accounts receivable", AccountKind::Asset),
    role(AccountRole::Inventory, "1200", "Inventory", AccountKind::Asset),
    role(AccountRole::InputVat, "1400", "Input VAT (codes without their own account)", AccountKind::Asset),
    role(AccountRole::VendorCredits, "1450", "Vendor credits", AccountKind::Asset),
    role(AccountRole::FixedAssets, "1500", "Fixed assets", AccountKind::Asset),
    role(AccountRole::AccumulatedDepreciation, "1590", "Accumulated depreciation", AccountKind::Asset),
    role(AccountRole::Suspense, "1890", "Suspense account (money not yet identified)", AccountKind::Asset),
    role(AccountRole::Payables, "2000", "Accounts payable", AccountKind::Liability),
    role(AccountRole::GrIr, "2050", "Goods received not invoiced (GR/IR)", AccountKind::Liability),
    role(AccountRole::OutputVat, "2100", "Output VAT (codes without their own account)", AccountKind::Liability),
    role(AccountRole::CustomerCredits, "2150", "Customer credits and unapplied payments", AccountKind::Liability),
    role(AccountRole::DeferredRevenue, "2160", "Deferred revenue", AccountKind::Liability),
    role(AccountRole::RetainedEarnings, "3100", "Retained earnings", AccountKind::Equity),
    role(AccountRole::OpeningBalance, "3900", "Opening balance", AccountKind::Equity),
    role(AccountRole::Revenue, "4000", "Revenue (default)", AccountKind::Income),
    role(AccountRole::DiscountGranted, "4700", "Early-payment discounts granted", AccountKind::Income),
    role(AccountRole::AssetGain, "4800", "Gains on disposal of assets", AccountKind::Income),
    role(AccountRole::DunningFees, "4910", "Reminder fees and default interest", AccountKind::Income),
    role(AccountRole::CostOfGoods, "5000", "Cost of goods sold", AccountKind::Expense),
    role(AccountRole::DiscountReceived, "5700", "Early-payment discounts received", AccountKind::Expense),
    role(AccountRole::Depreciation, "6400", "Depreciation", AccountKind::Expense),
    role(AccountRole::BankCharges, "6800", "Bank charges", AccountKind::Expense),
    role(AccountRole::WriteOff, "6850", "Bad debts and write-offs", AccountKind::Expense),
    role(AccountRole::AssetLoss, "6880", "Losses on disposal of assets", AccountKind::Expense),
    role(AccountRole::Rounding, "6890", "Rounding and payment differences", AccountKind::Expense),
    role(AccountRole::Expense, "6900", "Expenses (default)", AccountKind::Expense),
    role(AccountRole::FxGain, "4850", "Exchange rate gains (realized)", AccountKind::Income),
    role(AccountRole::FxUnrealizedGain, "4860", "Exchange rate gains (unrealized)", AccountKind::Income),
    role(AccountRole::FxLoss, "6860", "Exchange rate losses (realized)", AccountKind::Expense),
    role(AccountRole::FxUnrealizedLoss, "6870", "Exchange rate losses (unrealized)", AccountKind::Expense),
    role(AccountRole::WorkInProgress, "1250", "Work in progress (production)", AccountKind::Asset),
    role(AccountRole::ProductionAbsorbed, "4950", "Production time absorbed (own work capitalised)", AccountKind::Income),
    role(AccountRole::ProductionVariance, "5300", "Production variances", AccountKind::Expense),
];

/// The roles whose account holds the balance of open documents: their
/// account cannot change once it has postings.
const CONTROL_ROLES: [AccountRole; 8] = [
    AccountRole::Receivables,
    AccountRole::Payables,
    AccountRole::Inventory,
    AccountRole::GrIr,
    AccountRole::CustomerCredits,
    AccountRole::VendorCredits,
    AccountRole::Bank,
    AccountRole::WorkInProgress,
];

pub fn role_info(r: AccountRole) -> RoleInfo {
    ROLES.iter().copied().find(|i| i.role == r).unwrap_or(ROLES[0])
}

/// A role mapped to the company's own account code.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleAccount {
    pub role: AccountRole,
    pub code: String,
}

/// The ready-made mappings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ChartTemplate {
    /// JERP's own chart (1000 bank, 1100 receivables …).
    #[default]
    Standard,
    /// The German standard chart for small companies (process structure:
    /// 1200 bank, 1400 receivables, 1600 payables, 8400 revenue …).
    GermanSmall,
}

impl ChartTemplate {
    pub const ALL: [ChartTemplate; 2] = [ChartTemplate::Standard, ChartTemplate::GermanSmall];

    pub fn label(self) -> &'static str {
        match self {
            ChartTemplate::Standard => "JERP standard chart",
            ChartTemplate::GermanSmall => "German standard chart for small companies",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ChartTemplate::Standard => "Standard",
            ChartTemplate::GermanSmall => "GermanSmall",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// The account code of every role under this template.
    pub fn mapping(self) -> Vec<RoleAccount> {
        use AccountRole as R;
        let codes: &[(AccountRole, &str)] = match self {
            ChartTemplate::Standard => &[],
            ChartTemplate::GermanSmall => &[
                (R::Bank, "1200"),
                (R::Receivables, "1400"),
                (R::Inventory, "3980"),
                (R::InputVat, "1576"),
                (R::VendorCredits, "1495"),
                (R::FixedAssets, "0420"),
                (R::AccumulatedDepreciation, "0499"),
                (R::Suspense, "1590"),
                (R::Payables, "1600"),
                (R::GrIr, "1610"),
                (R::OutputVat, "1776"),
                (R::CustomerCredits, "1625"),
                (R::DeferredRevenue, "0990"),
                (R::RetainedEarnings, "0860"),
                (R::OpeningBalance, "9000"),
                (R::Revenue, "8400"),
                (R::DiscountGranted, "8736"),
                (R::AssetGain, "8820"),
                (R::DunningFees, "2650"),
                (R::CostOfGoods, "3400"),
                (R::DiscountReceived, "3736"),
                (R::Depreciation, "4830"),
                (R::BankCharges, "4970"),
                (R::WriteOff, "2400"),
                (R::AssetLoss, "2310"),
                (R::Rounding, "4980"),
                (R::Expense, "4900"),
                (R::FxGain, "2660"),
                (R::FxUnrealizedGain, "2661"),
                (R::FxLoss, "2150"),
                (R::FxUnrealizedLoss, "2151"),
                (R::WorkInProgress, "7050"),
                (R::ProductionAbsorbed, "8990"),
                (R::ProductionVariance, "3960"),
            ],
        };
        codes.iter().map(|(role, code)| RoleAccount { role: *role, code: code.to_string() }).collect()
    }
}

// ───────────────────────────── master data in settings ─────────────────────────────

/// A bank, cash or card account of the company.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BankAccount {
    /// A short key (`BANK`, `CASH`, `CARD`) that payments and statement lines name.
    pub code: String,
    pub name: String,
    pub kind: BankAccountKind,
    pub iban: String,
    pub bic: String,
    /// The company's currency (empty) or one of its other currencies: its
    /// statement lines and payments are then in that one (see [`crate::fx_bank`]).
    pub currency: String,
    /// The ledger account (its code).
    pub account: String,
    /// Payments without an account named go here.
    pub default: bool,
    pub active: bool,
    /// The statement import profile used for its CSV files (its name).
    pub csv_profile: String,
}

impl Default for BankAccount {
    fn default() -> Self {
        BankAccount {
            code: "BANK".into(),
            name: "Main bank account".into(),
            kind: BankAccountKind::Bank,
            iban: String::new(),
            bic: String::new(),
            currency: String::new(),
            account: "1000".into(),
            default: true,
            active: true,
            csv_profile: String::new(),
        }
    }
}

impl BankAccount {
    pub fn label(&self) -> String {
        format!("{} · {}", self.code, self.name)
    }
}

/// When an invoice or bill is due, and the discounts for early payment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaymentTerm {
    /// A short key (`NET30`, `2/10N30`).
    pub code: String,
    pub name: String,
    /// Due this many days after the document date.
    pub net_days: u32,
    /// `discount_pct` % off if paid within `discount_days` days.
    pub discount_pct: f64,
    pub discount_days: u32,
    /// An optional second tier.
    pub discount2_pct: f64,
    pub discount2_days: u32,
    /// Printed on invoices (empty: written from the term).
    pub text: String,
}

impl PaymentTerm {
    fn new(code: &str, name: &str, net_days: u32, discount_pct: f64, discount_days: u32) -> Self {
        PaymentTerm { code: code.into(), name: name.into(), net_days, discount_pct, discount_days, ..Default::default() }
    }
}

/// One step of the dunning process.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DunningLevel {
    /// Sent once the invoice is this many days overdue.
    pub days: u32,
    /// A reminder fee.
    pub fee: f64,
    /// Default interest, % per year on the open amount for the days overdue.
    pub interest_pct: f64,
    /// The letter's title ("Payment reminder").
    pub title: String,
    /// The letter's text. `{number}`, `{amount}`, `{due}`, `{days}`, `{fee}`,
    /// `{interest}` and `{total}` are filled in.
    pub text: String,
}

/// The standard dunning levels.
pub fn default_dunning_levels() -> Vec<DunningLevel> {
    vec![
        DunningLevel {
            days: 1,
            title: "Payment reminder".into(),
            text: "Our records show that invoice {number} was due on {due} and has not been paid yet. Perhaps this has been overlooked — please transfer {amount} within 7 days. If you have already paid, please ignore this letter.".into(),
            ..Default::default()
        },
        DunningLevel {
            days: 14,
            title: "Second reminder".into(),
            text: "Despite our earlier reminder, {amount} of invoice {number} is still outstanding. Please pay {total} within 7 days to avoid further steps.".into(),
            ..Default::default()
        },
        DunningLevel {
            days: 28,
            title: "Final notice".into(),
            text: "This is our final notice. Unless {total} is received within 5 days we will hand the matter over for collection.".into(),
            ..Default::default()
        },
    ]
}

/// A bank line whose text contains `text` is booked to `account` (with the
/// tax code, if any): bank fees, rent, card payments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MatchRule {
    /// Found in the line's text, purpose, reference or counterparty (any case).
    pub text: String,
    /// `In`, `Out` or empty (both).
    pub direction: String,
    /// The account (its code).
    pub account: String,
    /// The tax code of the amount (empty: no VAT).
    pub tax_code: String,
    /// Book matching lines by itself when a statement is imported.
    pub auto: bool,
}

/// How the columns of a bank's CSV export are read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CsvProfile {
    pub name: String,
    /// `;`, `,` or `tab` (empty: found out from the file).
    pub separator: String,
    /// Lines before the first transaction (headers).
    pub skip_lines: u32,
    /// Column numbers from 1 (0: not in the file).
    pub date_col: u32,
    pub value_date_col: u32,
    /// One column with the signed amount, or a debit and a credit column.
    pub amount_col: u32,
    pub debit_col: u32,
    pub credit_col: u32,
    pub name_col: u32,
    pub iban_col: u32,
    pub purpose_col: u32,
    pub reference_col: u32,
    /// `1.234,56` (on) or `1,234.56` (off).
    pub decimal_comma: bool,
    /// Dates like `01.12.2026` and `01/12/2026` are day first (off: month first).
    pub day_first: bool,
}

impl Default for CsvProfile {
    fn default() -> Self {
        CsvProfile {
            name: "Simple".into(),
            separator: String::new(),
            skip_lines: 0,
            date_col: 1,
            value_date_col: 0,
            amount_col: 3,
            debit_col: 0,
            credit_col: 0,
            name_col: 0,
            iban_col: 0,
            purpose_col: 2,
            reference_col: 4,
            decimal_comma: true,
            day_first: true,
        }
    }
}

/// A kind of fixed asset: its accounts and default useful life.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssetClass {
    pub code: String,
    pub name: String,
    /// Codes of the asset account, its accumulated depreciation and the
    /// depreciation expense (empty: the roles' accounts).
    pub asset_account: String,
    pub depreciation_account: String,
    pub expense_account: String,
    pub useful_life_months: u32,
}

/// One line of a recurring journal entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecurringLine {
    /// The account's code.
    pub account: String,
    pub description: String,
    pub debit: f64,
    pub credit: f64,
}

/// A journal entry posted every month, quarter or year (rent accruals,
/// insurance spread over the year …).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecurringEntry {
    pub name: String,
    pub cycle: BillingCycle,
    /// The date of the next entry (`YYYY-MM-DD`); moves on after each one.
    pub next_date: String,
    /// No entries after this date (empty: no end).
    pub end_date: String,
    pub lines: Vec<RecurringLine>,
    /// An accrual: each entry is reversed on the first day of the next month.
    pub reverse_next_period: bool,
    pub active: bool,
}

/// A fiscal year that was closed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct YearEnd {
    /// The fiscal year, by the calendar year it ends in.
    pub year: i32,
    /// Its last day.
    pub end: String,
    /// The entry that moved its result to retained earnings.
    pub journal_id: Option<Id>,
}

/// Company settings for finance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinanceSettings {
    pub bank_accounts: Vec<BankAccount>,
    /// Manual journal entries may not post to bank and card accounts (their
    /// postings come from payments and statement lines). Cash accounts stay open.
    pub lock_bank_ledgers: bool,
    pub payment_terms: Vec<PaymentTerm>,
    /// The term of customers, vendors and documents without one (its code;
    /// empty: the payment terms in days).
    pub default_payment_term: String,
    /// A payment that leaves exactly the early-payment discount open settles
    /// the rest as discount (with the VAT corrected).
    pub auto_discount: bool,
    /// Open remainders up to this amount may be written off by anyone in
    /// finance; above it only managers and administrators.
    pub max_write_off: f64,
    /// Statement import: lines that name one open invoice or bill and pay
    /// it exactly (or less its discount) settle it by themselves.
    pub auto_match_open_items: bool,
    pub match_rules: Vec<MatchRule>,
    pub csv_profiles: Vec<CsvProfile>,
    /// A payment run books the payments when the file is made (off: when
    /// the bank statement shows them).
    pub payment_run_marks_paid: bool,
    /// The company's SEPA creditor identifier (direct debits).
    pub creditor_id: String,
    /// Direct debits book the payments when the file is made (off: when the
    /// bank statement shows them).
    pub direct_debit_marks_paid: bool,
    /// The steps of the dunning process (empty: the standard three).
    pub dunning_levels: Vec<DunningLevel>,
    /// Reminder fees and interest are invoiced to the customer (a posted
    /// invoice without VAT).
    pub dunning_fees_post: bool,
    /// The month the fiscal year starts (1 = January).
    pub fiscal_year_start: u32,
    pub year_ends: Vec<YearEnd>,
    /// Close receivables and payables on their own dates (Close sub-ledgers).
    pub lock_per_module: bool,
    /// Nothing for customers (invoices, their payments) on or before this date.
    pub ar_closed_until: String,
    /// Nothing for vendors (bills, their payments) on or before this date.
    pub ap_closed_until: String,
    /// The VAT returns are filed up to this date (closing checklist).
    pub vat_filed_until: String,
    /// The accounts of the roles, where the company's differ from JERP's own.
    pub account_roles: Vec<RoleAccount>,
    pub chart_template: ChartTemplate,
    /// Revenue of an invoice with a service period of more than a month is
    /// spread over its months (deferred revenue).
    pub defer_service_periods: bool,
    pub asset_classes: Vec<AssetClass>,
    pub recurring: Vec<RecurringEntry>,
    /// Bookings export for the tax adviser: account numbers of customers and
    /// vendors (sub-ledgers) start here; the number of each is added.
    pub customer_account_start: u32,
    pub vendor_account_start: u32,
    /// The tax adviser's and the company's numbers in the export's header.
    pub adviser_number: String,
    pub client_number: String,
    /// The cash forecast: minimum cash, scenarios, pay days, VAT dates and
    /// planned items (see [`crate::forecast`]).
    pub cash_forecast: crate::forecast::CashForecastSettings,
}

impl Default for FinanceSettings {
    fn default() -> Self {
        FinanceSettings {
            bank_accounts: vec![BankAccount::default()],
            lock_bank_ledgers: false,
            payment_terms: vec![
                PaymentTerm::new("NET14", "14 days net", 14, 0.0, 0),
                PaymentTerm::new("NET30", "30 days net", 30, 0.0, 0),
                PaymentTerm::new("2/10N30", "2 % discount within 10 days, 30 days net", 30, 2.0, 10),
            ],
            default_payment_term: String::new(),
            auto_discount: true,
            max_write_off: 5.0,
            auto_match_open_items: false,
            match_rules: Vec::new(),
            csv_profiles: Vec::new(),
            payment_run_marks_paid: true,
            creditor_id: String::new(),
            direct_debit_marks_paid: true,
            dunning_levels: Vec::new(),
            dunning_fees_post: false,
            fiscal_year_start: 1,
            year_ends: Vec::new(),
            lock_per_module: false,
            ar_closed_until: String::new(),
            ap_closed_until: String::new(),
            vat_filed_until: String::new(),
            account_roles: Vec::new(),
            chart_template: ChartTemplate::Standard,
            defer_service_periods: false,
            asset_classes: vec![
                AssetClass { code: "OFFICE".into(), name: "Office furniture and equipment".into(), useful_life_months: 156, ..Default::default() },
                AssetClass { code: "IT".into(), name: "Computers and IT hardware".into(), useful_life_months: 36, ..Default::default() },
                AssetClass { code: "VEHICLE".into(), name: "Vehicles".into(), useful_life_months: 72, ..Default::default() },
                AssetClass { code: "MACHINE".into(), name: "Machinery".into(), useful_life_months: 120, ..Default::default() },
            ],
            recurring: Vec::new(),
            customer_account_start: 10000,
            vendor_account_start: 70000,
            adviser_number: String::new(),
            client_number: String::new(),
            cash_forecast: Default::default(),
        }
    }
}

/// Check the finance settings before they are saved (`db`: the data as it is).
pub fn check_finance_settings(s: &FinanceSettings, db: &Database) -> Result<(), String> {
    // Bank accounts: unique codes, real ledger accounts, one default.
    if s.bank_accounts.is_empty() {
        return Err("Keep at least one bank account (Company settings → Finance)".into());
    }
    for (i, b) in s.bank_accounts.iter().enumerate() {
        let code = b.code.trim();
        if code.is_empty() {
            return Err(format!("Bank account {} needs a code", i + 1));
        }
        if s.bank_accounts.iter().filter(|x| x.code.trim().eq_ignore_ascii_case(code)).count() > 1 {
            return Err(format!("The bank account code {code} is used twice"));
        }
        if b.account.trim().is_empty() {
            return Err(format!("Bank account {code} needs its ledger account"));
        }
        if !b.iban.trim().is_empty() && crate::payroll::iban(&b.iban).is_none() {
            return Err(format!("The IBAN of bank account {code} is not valid"));
        }
        // Its currency is checked with the company's currencies (crate::fx_bank).
        let ledger = db.ledger_code(b);
        if let Some(a) = db.accounts.iter().find(|a| a.code == ledger) {
            if a.kind != AccountKind::Asset {
                return Err(format!("Bank account {code}: account {} {} is not an asset account", a.code, a.name));
            }
            if crate::finance::CONTROL_ACCOUNTS.iter().any(|(c, _)| db.mapped_code(c) == a.code) {
                return Err(format!("Bank account {code}: account {} is a control account", a.code));
            }
        }
        let others = s.bank_accounts.iter().enumerate().filter(|(j, x)| *j != i && db.ledger_code(x) == ledger).count();
        if others > 0 {
            return Err(format!("Two bank accounts post to account {ledger}: give each its own ledger account"));
        }
    }
    if s.bank_accounts.iter().filter(|b| b.default).count() > 1 {
        return Err("Only one bank account can be the default".into());
    }
    // A bank account that has payments or statement lines stays.
    for p in db.payments.iter().map(|p| &p.bank_account).chain(db.bank_transactions.iter().map(|t| &t.bank_account)) {
        if !p.is_empty() && !s.bank_accounts.iter().any(|b| b.code.trim().eq_ignore_ascii_case(p)) {
            return Err(format!("Bank account {p} has payments or statement lines: it cannot be removed. Untick Active instead."));
        }
    }
    for t in &s.payment_terms {
        if t.code.trim().is_empty() {
            return Err("Every payment term needs a code".into());
        }
        if s.payment_terms.iter().filter(|x| x.code.trim().eq_ignore_ascii_case(t.code.trim())).count() > 1 {
            return Err(format!("The payment term {} is there twice", t.code.trim()));
        }
        for (pct, days) in [(t.discount_pct, t.discount_days), (t.discount2_pct, t.discount2_days)] {
            if !(0.0..=50.0).contains(&pct) {
                return Err(format!("Payment term {}: a discount must be between 0 and 50 %", t.code));
            }
            if pct > 0.0 && days > t.net_days {
                return Err(format!("Payment term {}: the discount period cannot be longer than the payment term", t.code));
            }
        }
        if t.discount2_pct > 0.0 && t.discount2_days <= t.discount_days {
            return Err(format!("Payment term {}: the second discount needs a longer period than the first", t.code));
        }
    }
    if !s.default_payment_term.trim().is_empty() && !s.payment_terms.iter().any(|t| t.code.trim().eq_ignore_ascii_case(s.default_payment_term.trim())) {
        return Err(format!("The default payment term {} is not in the list", s.default_payment_term.trim()));
    }
    if s.max_write_off < 0.0 {
        return Err("The write-off limit cannot be negative".into());
    }
    if !(1..=12).contains(&s.fiscal_year_start) {
        return Err("The fiscal year starts in a month from 1 to 12".into());
    }
    if !s.year_ends.is_empty() && s.fiscal_year_start != db.settings.finance.fiscal_year_start {
        return Err("The fiscal year cannot change after a year was closed".into());
    }
    for (i, l) in s.dunning_levels.iter().enumerate() {
        if l.fee < 0.0 || l.interest_pct < 0.0 {
            return Err(format!("Dunning level {}: fees and interest cannot be negative", i + 1));
        }
        if i > 0 && l.days <= s.dunning_levels[i - 1].days {
            return Err(format!("Dunning level {} must come more days after the due date than level {i}", i + 1));
        }
    }
    for r in &s.match_rules {
        if r.text.trim().is_empty() {
            return Err("Every matching rule needs a text to look for".into());
        }
        if !matches!(r.direction.as_str(), "" | "In" | "Out") {
            return Err(format!("Matching rule '{}': the direction is In, Out or empty", r.text));
        }
        let acc = db.accounts.iter().find(|a| a.code == r.account.trim()).ok_or_else(|| format!("Matching rule '{}': account {} does not exist", r.text, r.account))?;
        if let Some(why) = db.manual_posting_refusal(acc, false) {
            return Err(format!("Matching rule '{}': {why}", r.text));
        }
        if !r.tax_code.trim().is_empty() && db.tax_code(&r.tax_code).is_none() {
            return Err(format!("Matching rule '{}': tax code {} does not exist", r.text, r.tax_code));
        }
    }
    for p in &s.csv_profiles {
        if p.name.trim().is_empty() {
            return Err("Every import profile needs a name".into());
        }
        if p.date_col == 0 || (p.amount_col == 0 && p.debit_col == 0 && p.credit_col == 0) {
            return Err(format!("Import profile {}: say which columns hold the date and the amount", p.name));
        }
    }
    for c in &s.asset_classes {
        if c.code.trim().is_empty() {
            return Err("Every asset class needs a code".into());
        }
        if s.asset_classes.iter().filter(|x| x.code.trim().eq_ignore_ascii_case(c.code.trim())).count() > 1 {
            return Err(format!("The asset class {} is there twice", c.code.trim()));
        }
        for code in [&c.asset_account, &c.depreciation_account, &c.expense_account] {
            if !code.trim().is_empty() && !db.accounts.iter().any(|a| a.code == code.trim()) {
                return Err(format!("Asset class {}: account {} does not exist", c.code.trim(), code.trim()));
            }
        }
        if c.useful_life_months == 0 {
            return Err(format!("Asset class {}: enter the useful life in months", c.code));
        }
    }
    for r in &s.recurring {
        if r.name.trim().is_empty() {
            return Err("Every recurring entry needs a name".into());
        }
        if r.active && parse_date(&r.next_date).is_none() {
            return Err(format!("Recurring entry {}: enter the date of the next entry", r.name));
        }
        let dr = crate::money::sum(r.lines.iter().map(|l| l.debit));
        let cr = crate::money::sum(r.lines.iter().map(|l| l.credit));
        if r.lines.len() < 2 || !same_amount(dr, cr) || dr <= 0.0 {
            return Err(format!("Recurring entry {}: needs two lines or more whose debits equal their credits", r.name));
        }
        for l in &r.lines {
            // A negative amount would make every run fail (journal amounts are never negative).
            if !l.debit.is_finite() || !l.credit.is_finite() || l.debit < 0.0 || l.credit < 0.0 {
                return Err(format!("Recurring entry {}: amounts cannot be negative (enter them on the other side)", r.name));
            }
            let acc = db.accounts.iter().find(|a| a.code == l.account.trim()).ok_or_else(|| format!("Recurring entry {}: account {} does not exist", r.name, l.account))?;
            if let Some(why) = db.manual_posting_refusal(acc, true) {
                return Err(format!("Recurring entry {}: {why}", r.name));
            }
        }
    }
    crate::forecast::check_cash_forecast_settings(&s.cash_forecast)?;
    check_role_accounts(s, db)
}

/// The accounts of the roles: one account per role, of the right type, and a
/// control account does not move once it holds postings.
fn check_role_accounts(s: &FinanceSettings, db: &Database) -> Result<(), String> {
    let effective = |list: &[RoleAccount], r: AccountRole| -> String {
        list.iter().find(|x| x.role == r && !x.code.trim().is_empty()).map(|x| x.code.trim().to_string()).unwrap_or_else(|| role_info(r).standard.to_string())
    };
    let used: std::collections::HashSet<Id> = db.journal_entries.iter().filter(|j| j.counts()).flat_map(|j| j.lines.iter().filter_map(|l| l.account_id)).collect();
    let has_postings = |code: &str| db.accounts.iter().find(|a| a.code == code).is_some_and(|a| used.contains(&a.id));
    for info in ROLES {
        let new = effective(&s.account_roles, info.role);
        if let Some(other) = ROLES.iter().find(|o| o.role != info.role && effective(&s.account_roles, o.role) == new) {
            return Err(format!("Account {new} is set for both '{}' and '{}': each role needs its own account", info.label, other.label));
        }
        if let Some(a) = db.accounts.iter().find(|a| a.code == new) {
            if a.kind != info.kind {
                return Err(format!("'{}' needs an account of the type {}, but {} {} is {}", info.label, info.kind, a.code, a.name, a.kind));
            }
        }
        let old = effective(&db.settings.finance.account_roles, info.role);
        if old != new && CONTROL_ROLES.contains(&info.role) && (has_postings(&old) || has_postings(&new)) {
            return Err(format!(
                "'{}' cannot move from account {old} to {new}: one of them already holds postings. Change the accounts of roles before you post, or keep the account.",
                info.label
            ));
        }
    }
    Ok(())
}

/// What only commands change stays as it is when the settings are saved.
pub(crate) fn keep_command_fields(new: &mut FinanceSettings, old: &FinanceSettings) {
    new.year_ends = old.year_ends.clone();
    new.ar_closed_until = old.ar_closed_until.clone();
    new.ap_closed_until = old.ap_closed_until.clone();
    new.vat_filed_until = old.vat_filed_until.clone();
    // A recurring entry never goes back to a date it was already posted for
    // (settings saved from an older copy would post it twice).
    for r in new.recurring.iter_mut() {
        if let Some(o) = old.recurring.iter().find(|o| o.name.trim() == r.name.trim()) {
            if o.next_date > r.next_date && r.lines == o.lines {
                r.next_date = o.next_date.clone();
            }
        }
    }
}

// ───────────────────────────── commands ─────────────────────────────

/// What a statement line's rest (what the chosen items do not explain) becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LineRest {
    /// Nothing may be left: the items explain the whole line.
    #[default]
    None,
    /// Bank fees (the bank charges account, or the one chosen).
    Fees,
    /// An account chosen, with an optional tax code.
    Account,
    /// Money in from a customer that is not for an invoice (yet): customer
    /// credit, to set against invoices later or to pay back.
    Unapplied,
    /// Money nobody can explain yet: the suspense account.
    Suspense,
}

/// What happens with what is left open of a document a line pays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ItemRest {
    /// It stays open (a partial payment).
    #[default]
    Open,
    /// An early-payment discount, with the VAT corrected.
    Discount,
    /// Written off (bad debt, with the VAT corrected; for bills: a payment difference).
    WriteOff,
}

/// An invoice or bill a statement line pays, and how much of the line goes to it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettleItem {
    pub invoice_id: Option<Id>,
    pub bill_id: Option<Id>,
    /// The money of the line for this document (positive).
    pub amount: f64,
    pub rest: ItemRest,
}

/// The finance commands (inside [`crate::db::Command::Finance`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum FinanceAction {
    /// A bank statement: CAMT.053 or MT940 as the bank sends it, or CSV read
    /// with `profile` (none: the bank account's profile, else the simple
    /// layout `date, description, amount, reference`).
    ImportStatement {
        #[serde(default)]
        bank_account: String,
        format: StatementFormat,
        content: String,
        #[serde(default)]
        profile: Option<CsvProfile>,
    },
    /// Settle a statement line: the invoices and bills it pays, and what
    /// becomes of the rest.
    SettleBankLine {
        id: Id,
        #[serde(default)]
        items: Vec<SettleItem>,
        #[serde(default)]
        rest: LineRest,
        /// For `Fees` and `Account`: the account (its code).
        #[serde(default)]
        account: String,
        #[serde(default)]
        tax_code: String,
        /// For `Unapplied`: the customer.
        #[serde(default)]
        customer_id: Option<Id>,
    },
    /// Book every open statement line that a matching rule names.
    ApplyMatchRules,
    /// Pay an invoice or bill from a bank, cash or card account, optionally
    /// taking the early-payment discount.
    PayDocument {
        #[serde(default)]
        invoice_id: Option<Id>,
        #[serde(default)]
        bill_id: Option<Id>,
        amount: f64,
        #[serde(default)]
        date: String,
        #[serde(default)]
        bank_account: String,
        #[serde(default)]
        reference: String,
        #[serde(default)]
        rest: ItemRest,
        /// Of a document in another currency: what the bank booked in the
        /// company's currency (0: the amount at the rate of the date).
        #[serde(default)]
        amount_company: f64,
    },
    /// Set an unapplied customer payment against an invoice of the customer.
    ApplyCustomerCredit {
        payment_id: Id,
        invoice_id: Id,
        /// 0: as much as both allow.
        #[serde(default)]
        amount: f64,
    },
    /// Take a payment back: its mirror image is posted and the document is
    /// open again (an unapplied payment: paid back).
    ReversePayment {
        id: Id,
        #[serde(default)]
        date: String,
    },
    /// Write off what is open of an invoice (`bad_debt`: an invoice the
    /// customer will never pay), with the VAT corrected.
    WriteOffInvoice {
        id: Id,
        #[serde(default)]
        date: String,
        #[serde(default)]
        bad_debt: bool,
    },
    /// Bills put into a payment file (SEPA credit transfer).
    RecordPaymentRun {
        bill_ids: Vec<Id>,
        date: String,
        #[serde(default)]
        bank_account: String,
    },
    /// Invoices put into a direct debit file (SEPA direct debit).
    RecordDirectDebits {
        invoice_ids: Vec<Id>,
        date: String,
        #[serde(default)]
        bank_account: String,
    },
    /// Send the next payment reminder for each of these invoices.
    RunDunning { invoice_ids: Vec<Id> },
    /// Close the receivables and payables (sub-ledgers) up to dates of their own.
    CloseSubledgers {
        #[serde(default)]
        ar_until: String,
        #[serde(default)]
        ap_until: String,
    },
    /// The VAT returns are filed up to this date.
    MarkVatFiled { until: String },
    /// Post the result of a fiscal year to retained earnings.
    CloseYear { year: i32 },
    /// Take a year-end closing back (administrators).
    ReopenYear { year: i32 },
    /// Post the recurring entries due up to `date` (empty: today) and release
    /// deferred revenue of the months up to it.
    RunRecurring {
        #[serde(default)]
        date: String,
    },
    /// Make a fixed asset of a line of a posted bill.
    CapitalizeBillLine {
        bill_id: Id,
        line: u32,
        #[serde(default)]
        asset_class: String,
        #[serde(default)]
        name: String,
    },
    /// Value the open invoices and bills in other currencies at the rate of
    /// `date` (empty: today): the difference is booked as unrealized
    /// exchange gains and losses, and reversed on the next day.
    RevalueOpenItems {
        #[serde(default)]
        date: String,
    },
    /// Sell (`proceeds` > 0, paid into a bank account) or scrap an asset.
    DisposeAsset {
        id: Id,
        date: String,
        #[serde(default)]
        proceeds: f64,
        #[serde(default)]
        tax_code: String,
        #[serde(default)]
        bank_account: String,
    },
}

impl FinanceAction {
    pub fn label(&self) -> String {
        use FinanceAction as F;
        match self {
            F::ImportStatement { .. } => "Import bank statement",
            F::SettleBankLine { .. } => "Settle bank line",
            F::ApplyMatchRules => "Apply bank matching rules",
            F::PayDocument { .. } => "Register payment",
            F::ApplyCustomerCredit { .. } => "Use customer credit",
            F::ReversePayment { .. } => "Reverse payment",
            F::WriteOffInvoice { bad_debt: true, .. } => "Write off bad debt",
            F::WriteOffInvoice { .. } => "Write off open remainder",
            F::RecordPaymentRun { .. } => "Payment run",
            F::RecordDirectDebits { .. } => "Direct debit run",
            F::RunDunning { .. } => "Dunning run",
            F::CloseSubledgers { .. } => "Close sub-ledgers",
            F::MarkVatFiled { .. } => "VAT return filed",
            F::CloseYear { .. } => "Close fiscal year",
            F::ReopenYear { .. } => "Reopen fiscal year",
            F::RunRecurring { .. } => "Post recurring entries",
            F::CapitalizeBillLine { .. } => "Capitalize bill line",
            F::DisposeAsset { .. } => "Dispose of asset",
            F::RevalueOpenItems { .. } => "Revalue open items in other currencies",
        }
        .into()
    }

    /// The record it works on (see [`crate::db::Command::target`]).
    pub fn target(&self) -> Option<(EntityKind, Id)> {
        use FinanceAction as F;
        match self {
            F::SettleBankLine { id, .. } => Some((EntityKind::BankTransaction, *id)),
            F::PayDocument { invoice_id: Some(id), .. } | F::WriteOffInvoice { id, .. } | F::ApplyCustomerCredit { invoice_id: id, .. } => {
                Some((EntityKind::Invoice, *id))
            }
            F::PayDocument { bill_id: Some(id), .. } => Some((EntityKind::Bill, *id)),
            F::ReversePayment { id, .. } => Some((EntityKind::Payment, *id)),
            F::CapitalizeBillLine { bill_id, .. } => Some((EntityKind::Bill, *bill_id)),
            F::DisposeAsset { id, .. } => Some((EntityKind::Asset, *id)),
            _ => None,
        }
    }

    /// The module whose permission is needed.
    pub fn module(&self) -> Module {
        match self {
            FinanceAction::CapitalizeBillLine { .. } | FinanceAction::DisposeAsset { .. } => Module::Assets,
            _ => Module::Finance,
        }
    }

    /// Whether it books money (and so needs a request id on a server).
    pub fn books_money(&self) -> bool {
        !matches!(self, FinanceAction::MarkVatFiled { .. })
    }
}

impl Database {
    /// Carry out a finance command.
    pub(crate) fn apply_finance(&mut self, ctx: &Ctx, action: FinanceAction) -> Result<Outcome, String> {
        use FinanceAction as F;
        match action {
            F::ImportStatement { bank_account, format, content, profile } => self.import_statement(ctx, &bank_account, format, &content, profile),
            F::SettleBankLine { id, items, rest, account, tax_code, customer_id } => self.settle_bank_line(ctx, id, &items, rest, &account, &tax_code, customer_id),
            F::ApplyMatchRules => self.apply_match_rules(false),
            F::PayDocument { invoice_id, bill_id, amount, date, bank_account, reference, rest, amount_company } => {
                self.pay_document(ctx, invoice_id, bill_id, amount, amount_company, &date, &bank_account, &reference, rest)
            }
            F::ApplyCustomerCredit { payment_id, invoice_id, amount } => self.apply_customer_credit(ctx, payment_id, invoice_id, amount),
            F::ReversePayment { id, date } => self.reverse_payment(ctx, id, &date),
            F::WriteOffInvoice { id, date, bad_debt } => self.write_off_invoice(ctx, id, &date, bad_debt),
            F::RecordPaymentRun { bill_ids, date, bank_account } => self.record_payment_run(ctx, &bill_ids, &date, &bank_account),
            F::RecordDirectDebits { invoice_ids, date, bank_account } => self.record_direct_debits(ctx, &invoice_ids, &date, &bank_account),
            F::RunDunning { invoice_ids } => self.run_dunning(ctx, &invoice_ids),
            F::CloseSubledgers { ar_until, ap_until } => self.close_subledgers(ctx, &ar_until, &ap_until),
            F::MarkVatFiled { until } => {
                let until = match until.trim() {
                    "" => String::new(),
                    d => canonical_date(d).ok_or("Enter the date like 2026-11-30")?,
                };
                self.settings.finance.vat_filed_until = until.clone();
                Ok(Outcome::new(if until.is_empty() { "No VAT return marked as filed".to_string() } else { format!("VAT returns filed up to {until}") }, None, None))
            }
            F::CloseYear { year } => self.close_year(ctx, year),
            F::ReopenYear { year } => self.reopen_year(ctx, year),
            F::RunRecurring { date } => self.run_recurring(ctx, &date),
            F::CapitalizeBillLine { bill_id, line, asset_class, name } => self.capitalize_bill_line(ctx, bill_id, line, &asset_class, &name),
            F::DisposeAsset { id, date, proceeds, tax_code, bank_account } => self.dispose_asset(ctx, id, &date, proceeds, &tax_code, &bank_account),
            F::RevalueOpenItems { date } => self.revalue_open_items(ctx, &date),
        }
    }

    // ───────────────────────── roles and accounts ─────────────────────────

    /// The company's account code for a standard code JERP posts to (its
    /// role's account, when the company set one). Other codes stay as they are.
    pub fn mapped_code<'a>(&'a self, standard: &'a str) -> &'a str {
        let Some(info) = ROLES.iter().find(|i| i.standard == standard) else { return standard };
        self.settings
            .finance
            .account_roles
            .iter()
            .find(|r| r.role == info.role && !r.code.trim().is_empty())
            .map(|r| r.code.trim())
            .unwrap_or(standard)
    }

    /// The account code of a role.
    pub fn role_code(&self, r: AccountRole) -> String {
        self.mapped_code(role_info(r).standard).to_string()
    }

    /// The account of a role, added to the chart when it is missing.
    pub(crate) fn role_acct(&mut self, r: AccountRole) -> Result<Id, String> {
        self.standard_acct(role_info(r).standard)
    }

    /// Why an account cannot be posted to by a journal entry by hand
    /// (`manual`) or by a bank booking: a control account, or (as the
    /// company chose) a bank or card account.
    pub(crate) fn manual_posting_refusal(&self, acc: &Account, manual: bool) -> Option<String> {
        if let Some((standard, _)) = crate::finance::CONTROL_ACCOUNTS.iter().find(|(c, _)| self.mapped_code(c) == acc.code) {
            let as_standard = Account { code: standard.to_string(), ..acc.clone() };
            return crate::finance::control_account_refusal(&as_standard).map(|m| m.replacen(&format!("{standard} "), &format!("{} ", acc.code), 1));
        }
        if let Some(why) = self.foreign_bank_refusal(acc) {
            return Some(why);
        }
        if manual && self.settings.finance.lock_bank_ledgers {
            let bank = self
                .settings
                .finance
                .bank_accounts
                .iter()
                .find(|b| matches!(b.kind, BankAccountKind::Bank | BankAccountKind::Card) && self.ledger_code(b) == acc.code);
            if let Some(b) = bank {
                return Some(format!(
                    "{} {} is the account of {}: its postings come from payments and bank statement lines. An administrator can allow entries by hand in Company settings → Finance.",
                    acc.code,
                    acc.name,
                    b.label()
                ));
            }
        }
        None
    }

    // ───────────────────────── bank accounts ─────────────────────────

    /// The bank account with this code (any case); else the default one.
    pub fn bank_account(&self, code: &str) -> BankAccount {
        let list = &self.settings.finance.bank_accounts;
        let code = code.trim();
        list.iter()
            .find(|b| !code.is_empty() && b.code.trim().eq_ignore_ascii_case(code))
            .or_else(|| list.iter().find(|b| b.default))
            .or_else(|| list.first())
            .cloned()
            .unwrap_or_default()
    }

    /// The code of a bank account as stored on payments (empty: the default one).
    pub(crate) fn bank_key(&self, code: &str) -> Result<String, String> {
        let code = code.trim();
        if code.is_empty() {
            return Ok(String::new());
        }
        let b = self
            .settings
            .finance
            .bank_accounts
            .iter()
            .find(|b| b.code.trim().eq_ignore_ascii_case(code))
            .ok_or_else(|| format!("There is no bank account {code}. Choose one from Company settings → Finance"))?;
        if !b.active {
            return Err(format!("Bank account {} is not active", b.label()));
        }
        let default = self.bank_account("");
        Ok(if default.code == b.code { String::new() } else { b.code.trim().to_string() })
    }

    /// The ledger account of a bank account (added from the standard chart
    /// when it is the standard bank account and missing).
    pub(crate) fn bank_ledger(&self, code: &str) -> Result<Id, String> {
        let b = self.bank_account(code);
        self.code_acct(&self.ledger_code(&b)).map_err(|_| format!("The ledger account {} of bank account {} is missing from the chart of accounts", b.account, b.label()))
    }

    /// The code of a bank account's ledger account. The standard bank
    /// account (1000) stands for the account of the bank role; any other code
    /// is the account with exactly that code.
    pub fn ledger_code(&self, b: &BankAccount) -> String {
        let code = b.account.trim();
        if code == role_info(AccountRole::Bank).standard {
            self.mapped_code(code).to_string()
        } else {
            code.to_string()
        }
    }

    /// The ledger accounts of all bank, cash, card and transit accounts.
    pub fn bank_ledger_ids(&self) -> Vec<Id> {
        let mut ids: Vec<Id> = self.settings.finance.bank_accounts.iter().filter_map(|b| self.code_acct(&self.ledger_code(b)).ok()).collect();
        if ids.is_empty() {
            ids.extend(self.acct("1000").ok());
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Money in all bank, cash and card accounts, in the books.
    pub fn cash_balance(&self) -> f64 {
        crate::money::sum(self.bank_ledger_ids().into_iter().map(|a| self.account_balance(a, None)))
    }

    // ───────────────────────── payment terms ─────────────────────────

    /// The payment term with this code (any case).
    pub fn payment_term(&self, code: &str) -> Option<&PaymentTerm> {
        let code = code.trim();
        if code.is_empty() {
            return None;
        }
        self.settings.finance.payment_terms.iter().find(|t| t.code.trim().eq_ignore_ascii_case(code))
    }

    /// The term a document gets: its own, else the partner's, else the company's default.
    fn term_for(&self, own: &str, partner: &str) -> Result<Option<PaymentTerm>, String> {
        for code in [own, partner, self.settings.finance.default_payment_term.as_str()] {
            if code.trim().is_empty() {
                continue;
            }
            return match self.payment_term(code) {
                Some(t) => Ok(Some(t.clone())),
                None => Err(format!("Payment term '{}' does not exist. Choose one from Company settings → Finance", code.trim())),
            };
        }
        Ok(None)
    }

    /// Fill in a document's payment term, due date and discount dates when
    /// it is saved. `base`: the date the term counts from. A due date
    /// entered by hand (other than the one the form suggests) is kept.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_term(
        &self,
        own: &mut String,
        partner: &str,
        base: &str,
        doc_date: &str,
        due: &mut String,
        (pct1, until1): (&mut f64, &mut String),
        (pct2, until2): (&mut f64, &mut String),
    ) -> Result<(), String> {
        let Some(t) = self.term_for(own, partner)? else {
            *pct1 = 0.0;
            until1.clear();
            *pct2 = 0.0;
            until2.clear();
            return Ok(());
        };
        if own.trim().is_empty() {
            own.clear();
        } else {
            *own = t.code.trim().to_string();
        }
        let base = if parse_date(base).is_some() { base } else { doc_date };
        let suggested = add_days(doc_date, i64::from(self.settings.payment_terms_days));
        if due.trim().is_empty() || *due == suggested {
            *due = add_days(base, i64::from(t.net_days));
        }
        let tier = |pct: f64, days: u32| if pct > 0.0 { (pct, add_days(base, i64::from(days))) } else { (0.0, String::new()) };
        (*pct1, *until1) = tier(t.discount_pct, t.discount_days);
        (*pct2, *until2) = tier(t.discount2_pct, t.discount2_days);
        Ok(())
    }

    /// The discount allowed on a document of `total` when paid on `date`.
    pub fn early_discount(total: f64, tiers: [(f64, &str); 2], date: &str) -> f64 {
        for (pct, until) in tiers {
            if pct > 0.0 && !until.is_empty() && date <= until {
                return crate::money::percent_of(total, pct);
            }
        }
        0.0
    }

    /// The discount an invoice allows when paid on `date`.
    pub fn invoice_discount(inv: &Invoice, date: &str) -> f64 {
        Self::early_discount(inv.total(), [(inv.early_pct, inv.early_until.as_str()), (inv.early2_pct, inv.early2_until.as_str())], date)
    }

    /// The discount a bill allows when paid on `date`.
    pub fn bill_discount(bill: &Bill, date: &str) -> f64 {
        Self::early_discount(bill.total(), [(bill.early_pct, bill.early_until.as_str()), (bill.early2_pct, bill.early2_until.as_str())], date)
    }

    /// The payment term as printed on an invoice: "2 % discount (12.34) if
    /// paid by 2026-12-20, net by 2027-01-09".
    pub fn payment_term_note(&self, inv: &Invoice) -> Option<String> {
        let term = self.payment_term(&inv.payment_term).cloned().or_else(|| {
            let partner = inv.customer_id.and_then(|c| self.get::<Customer>(c)).map(|c| c.payment_term.clone()).unwrap_or_default();
            self.payment_term(&partner).or_else(|| self.payment_term(&self.settings.finance.default_payment_term)).cloned()
        })?;
        if !term.text.trim().is_empty() {
            return Some(term.text.trim().to_string());
        }
        let cur = self.currency_of(&inv.currency);
        let mut parts = Vec::new();
        for (pct, until) in [(inv.early_pct, &inv.early_until), (inv.early2_pct, &inv.early2_until)] {
            if pct > 0.0 && !until.is_empty() {
                let amount = crate::money::percent_of(inv.total(), pct);
                parts.push(format!("{pct} % discount ({amount:.2} {cur}) if paid by {until}, you pay {:.2} {cur}", round2(inv.total() - amount)));
            }
        }
        if !inv.due_date.is_empty() {
            parts.push(format!("net by {}", inv.due_date));
        }
        (!parts.is_empty()).then(|| format!("Payment terms: {}.", parts.join("; ")))
    }

    // ───────────────────────── sub-ledger locks ─────────────────────────

    /// Refuse a customer (`receivables`) or vendor posting dated in a period
    /// the company closed for it (Close sub-ledgers).
    pub(crate) fn check_subledger_open(&self, receivables: bool, date: &str) -> Result<(), String> {
        let f = &self.settings.finance;
        if !f.lock_per_module {
            return Ok(());
        }
        let (until, what) = if receivables { (&f.ar_closed_until, "Receivables") } else { (&f.ap_closed_until, "Payables") };
        match (parse_date(until), parse_date(date)) {
            (Some(u), Some(d)) if d <= u => Err(format!("{what} are closed up to {until}. Use a later date, or ask an administrator to reopen them.")),
            _ => Ok(()),
        }
    }

    pub(crate) fn close_subledgers(&mut self, ctx: &Ctx, ar_until: &str, ap_until: &str) -> Result<Outcome, String> {
        if !self.settings.finance.lock_per_module {
            return Err("Switch on closing receivables and payables on their own in Company settings → Finance first".into());
        }
        let norm = |d: &str| -> Result<String, String> {
            match d.trim() {
                "" => Ok(String::new()),
                d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a valid date; enter it like 2026-11-30")),
            }
        };
        let (ar, ap) = (norm(ar_until)?, norm(ap_until)?);
        for d in [&ar, &ap] {
            if !d.is_empty() && d.as_str() >= ctx.today.as_str() {
                return Err("Receivables and payables can only be closed up to yesterday".into());
            }
        }
        let f = &self.settings.finance;
        let reopening = ar.as_str() < f.ar_closed_until.as_str() || ap.as_str() < f.ap_closed_until.as_str();
        if reopening && !self.user_by_name(&ctx.user).is_some_and(|u| u.role == Role::Admin) {
            return Err("Only an administrator can reopen a closed period".into());
        }
        if !ar.is_empty() {
            if let Some(i) = self.invoices.iter().find(|i| i.status == InvoiceStatus::Draft && !i.date.is_empty() && i.date.as_str() <= ar.as_str()) {
                return Err(format!("Draft invoice {} is dated on or before {ar}: post it or change its date first", i.title()));
            }
        }
        if !ap.is_empty() {
            if let Some(b) = self.bills.iter().find(|b| b.status == InvoiceStatus::Draft && !b.date.is_empty() && b.date.as_str() <= ap.as_str()) {
                return Err(format!("Draft bill {} is dated on or before {ap}: post it or change its date first", b.title()));
            }
        }
        self.settings.finance.ar_closed_until = ar.clone();
        self.settings.finance.ap_closed_until = ap.clone();
        let show = |d: &str| if d.is_empty() { "open".to_string() } else { format!("closed up to {d}") };
        Ok(Outcome::new(format!("Receivables {}, payables {}", show(&ar), show(&ap)), None, None))
    }

    // ───────────────────────── fiscal year ─────────────────────────

    /// The fiscal year `year` (by the calendar year it ends in): first and last day.
    pub fn fiscal_year(&self, year: i32) -> (String, String) {
        let start = self.settings.finance.fiscal_year_start.clamp(1, 12) as i32;
        let first_year = if start == 1 { year } else { year - 1 };
        let first = format!("{first_year:04}-{start:02}-01");
        let last = add_days(&add_months(&first, 12), -1);
        (first, last)
    }

    /// The fiscal year a date falls in.
    pub fn fiscal_year_of(&self, date: &str) -> i32 {
        let year: i32 = date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(1970);
        let month: u32 = date.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
        let start = self.settings.finance.fiscal_year_start.clamp(1, 12);
        if start == 1 || month < start {
            year
        } else {
            year + 1
        }
    }
}
