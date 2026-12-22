//! Read-only analytics: financial statements, aging, stock and KPIs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::model::*;
use crate::stock::r4;
use crate::util::*;
use crate::money::{self, SumExact};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TrialRow {
    pub account_id: Id,
    pub code: String,
    pub name: String,
    pub kind: AccountKind,
    pub debit: f64,
    pub credit: f64,
}

impl TrialRow {
    /// Balance in the account's natural direction.
    pub fn balance(&self) -> f64 {
        match self.kind {
            AccountKind::Asset | AccountKind::Expense => round2(self.debit - self.credit),
            _ => round2(self.credit - self.debit),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<(String, f64)>,
    pub total: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Statement {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<Section>,
    pub result_label: String,
    pub result: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgingRow {
    pub partner: String,
    pub current: f64,
    pub d30: f64,
    pub d60: f64,
    pub d90: f64,
    pub older: f64,
    pub total: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StockRow {
    pub product_id: Id,
    pub sku: String,
    pub name: String,
    pub category: String,
    pub unit: String,
    pub per_warehouse: Vec<f64>,
    /// On its way between warehouses (shipped, not received yet).
    pub in_transit: f64,
    /// All of it: every warehouse and in transit.
    pub total: f64,
    pub reorder_level: f64,
    pub unit_cost: f64,
    pub value: f64,
    /// Reserved by confirmed sales orders not delivered yet.
    pub reserved: f64,
    /// Received, waiting in quarantine for its inspection.
    pub quarantined: f64,
    /// In the warehouses, out of quarantine and not reserved: what can
    /// still be promised.
    pub available: f64,
}

impl StockRow {
    pub fn low(&self) -> bool {
        self.reorder_level > 0.0 && self.total <= self.reorder_level
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kpis {
    /// Revenue of this month so far.
    pub revenue_month: f64,
    /// Revenue of last month up to the same day, so a month that has only
    /// begun is not compared with a whole one.
    pub revenue_prev_month: f64,
    pub revenue_ytd: f64,
    pub expenses_ytd: f64,
    pub profit_ytd: f64,
    pub cash: f64,
    pub receivables: f64,
    pub overdue_receivables: f64,
    pub payables: f64,
    pub inventory_value: f64,
    pub low_stock: usize,
    pub open_sales_orders: usize,
    pub open_purchase_orders: usize,
    pub pipeline_value: f64,
    pub headcount: usize,
    pub open_positions: u32,
    pub active_candidates: usize,
    pub pending_approvals: usize,
    pub active_projects: usize,
    pub open_tasks: usize,
}

impl Database {
    /// Debit/credit totals per account from posted entries in a date range.
    pub fn trial_balance(&self, from: Option<&str>, to: Option<&str>) -> Vec<TrialRow> {
        // Stored dates are plain dates; compare the bounds in the same form.
        let (from, to) = (from.map(range_bound), to.map(range_bound));
        let (from, to) = (from.as_deref(), to.as_deref());
        // Exact running totals per account (no float after every line).
        let mut sums: BTreeMap<Id, (money::Total, money::Total)> = BTreeMap::new();
        for l in self.ledger_lines(from, to) {
            if let Some(a) = l.account_id {
                let e = sums.entry(a).or_default();
                e.0.push(l.debit);
                e.1.push(l.credit);
            }
        }
        let mut rows: Vec<TrialRow> = self
            .accounts
            .iter()
            .filter_map(|a| {
                sums.get(&a.id).map(|(d, c)| TrialRow {
                    account_id: a.id,
                    code: a.code.clone(),
                    name: a.name.clone(),
                    kind: a.kind,
                    debit: round2(d.value()),
                    credit: round2(c.value()),
                })
            })
            .collect();
        rows.sort_by(|a, b| a.code.cmp(&b.code));
        rows
    }

    /// The lines of the entries that count in the books, dated within the
    /// bounds (plain dates, see [`range_bound`]).
    /// A period's figures (`from` given) leave out the year-end closing
    /// entries, so that a closed year still shows its result.
    fn ledger_lines<'a>(&'a self, from: Option<&'a str>, to: Option<&'a str>) -> impl Iterator<Item = &'a JournalLine> + 'a {
        self.journal_entries
            .iter()
            .filter(move |je| je.counts() && (from.is_none() || je.source != crate::ledger::YEAR_END_SOURCE))
            .filter(move |je| from.is_none_or(|f| je.date.as_str() >= f) && to.is_none_or(|t| je.date.as_str() <= t))
            .flat_map(|je| &je.lines)
    }

    /// Balance of one account up to a date, in its natural direction: its row
    /// of [`trial_balance`](Self::trial_balance), without adding up the others.
    pub fn account_balance(&self, account_id: Id, to: Option<&str>) -> f64 {
        let Some(a) = self.get::<Account>(account_id) else { return 0.0 };
        let to = to.map(range_bound);
        let (mut debit, mut credit) = (money::Total::default(), money::Total::default());
        for l in self.ledger_lines(None, to.as_deref()).filter(|l| l.account_id == Some(account_id)) {
            debit.push(l.debit);
            credit.push(l.credit);
        }
        TrialRow { kind: a.kind, debit: round2(debit.value()), credit: round2(credit.value()), ..Default::default() }.balance()
    }

    pub fn balance_of_code(&self, code: &str, to: Option<&str>) -> f64 {
        self.acct(code).map(|id| self.account_balance(id, to)).unwrap_or(0.0)
    }

    fn section(rows: &[TrialRow], kind: AccountKind, title: &str) -> Section {
        let rows: Vec<(String, f64)> = rows
            .iter()
            .filter(|r| r.kind == kind && r.balance().abs() > 0.004)
            .map(|r| (format!("{} {}", r.code, r.name), r.balance()))
            .collect();
        let total = round2(rows.iter().map(|r| r.1).sum_exact());
        Section { title: title.to_string(), rows, total }
    }

    pub fn profit_and_loss(&self, from: &str, to: &str) -> Statement {
        let tb = self.trial_balance(Some(from), Some(to));
        let income = Self::section(&tb, AccountKind::Income, "Income");
        let expense = Self::section(&tb, AccountKind::Expense, "Expenses");
        let result = round2(income.total - expense.total);
        Statement {
            title: "Profit & loss".into(),
            subtitle: format!("{from} – {to}"),
            sections: vec![income, expense],
            result_label: if result >= 0.0 { "Net profit".into() } else { "Net loss".into() },
            result,
        }
    }

    pub fn balance_sheet(&self, as_of: &str) -> Statement {
        let tb = self.trial_balance(None, Some(as_of));
        let assets = Self::section(&tb, AccountKind::Asset, "Assets");
        let liabilities = Self::section(&tb, AccountKind::Liability, "Liabilities");
        let mut equity = Self::section(&tb, AccountKind::Equity, "Equity");
        let earnings: f64 = tb
            .iter()
            .map(|r| match r.kind {
                AccountKind::Income => r.balance(),
                AccountKind::Expense => -r.balance(),
                _ => 0.0,
            })
            .sum_exact();
        if earnings.abs() > 0.004 {
            equity.rows.push(("Current earnings".into(), round2(earnings)));
            equity.total = round2(equity.total + earnings);
        }
        let check = round2(assets.total - liabilities.total - equity.total);
        Statement {
            title: "Balance sheet".into(),
            subtitle: format!("As of {as_of}"),
            result_label: if check.abs() < 0.01 { "Balanced ✓".into() } else { "Out of balance".into() },
            result: check,
            sections: vec![assets, liabilities, equity],
        }
    }

    /// Open receivables (`true`) or payables (`false`) by age bucket.
    pub fn aging(&self, receivable: bool, today: &str) -> Vec<AgingRow> {
        let mut map: BTreeMap<String, AgingRow> = BTreeMap::new();
        let mut put = |partner: String, due: &str, open: f64| {
            if open <= 0.004 {
                return;
            }
            let row = map.entry(partner.clone()).or_insert_with(|| AgingRow { partner, ..Default::default() });
            let late = days_between(due, today);
            let bucket = match late {
                i64::MIN..=0 => &mut row.current,
                1..=30 => &mut row.d30,
                31..=60 => &mut row.d60,
                61..=90 => &mut row.d90,
                _ => &mut row.older,
            };
            *bucket = money::add(*bucket, open);
            row.total = money::add(row.total, open);
        };
        if receivable {
            for i in &self.invoices {
                let name = i.customer_id.map(|c| self.title_of(EntityKind::Customer, c)).unwrap_or_default();
                put(name, &i.due_date, i.open_company());
            }
        } else {
            for b in &self.bills {
                let name = b.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
                put(name, &b.due_date, b.open_company());
            }
        }
        let mut rows: Vec<AgingRow> = map.into_values().collect();
        for r in rows.iter_mut() {
            r.current = round2(r.current);
            r.d30 = round2(r.d30);
            r.d60 = round2(r.d60);
            r.d90 = round2(r.d90);
            r.older = round2(r.older);
            r.total = round2(r.total);
        }
        rows.sort_by(|a, b| b.total.partial_cmp(&a.total).unwrap_or(std::cmp::Ordering::Equal));
        rows
    }

    pub fn stock_levels(&self) -> Vec<StockRow> {
        // One pass over the stock moves instead of one per product and warehouse.
        let mut qty: std::collections::BTreeMap<(Id, Option<Id>), f64> = std::collections::BTreeMap::new();
        for m in &self.stock_moves {
            if let Some(pid) = m.product_id {
                *qty.entry((pid, m.warehouse_id)).or_insert(0.0) += m.quantity;
            }
        }
        let q = |pid: Id, w: Option<Id>| (qty.get(&(pid, w)).copied().unwrap_or(0.0) * 10_000.0).round() / 10_000.0;
        let reservations = self.reservations();
        let mut reserved: std::collections::HashMap<Id, f64> = std::collections::HashMap::new();
        for ((pid, _), r) in &reservations {
            *reserved.entry(*pid).or_default() += r;
        }
        let mut rows: Vec<StockRow> = self
            .products
            .iter()
            .filter(|p| p.kind != ProductKind::Service)
            .map(|p| {
                let per_warehouse: Vec<f64> = self.warehouses.iter().map(|w| q(p.id, Some(w.id))).collect();
                let all: f64 = qty.range((p.id, None)..=(p.id, Some(Id::MAX))).map(|(_, v)| *v).sum_exact();
                let total = (all * 10_000.0).round() / 10_000.0;
                StockRow {
                    product_id: p.id,
                    sku: p.sku.clone(),
                    name: p.name.clone(),
                    category: p.category.clone(),
                    unit: p.unit.clone(),
                    per_warehouse,
                    in_transit: q(p.id, None),
                    total,
                    reorder_level: p.reorder_level,
                    unit_cost: p.cost_price,
                    value: round2(total * p.cost_price),
                    reserved: r4(reserved.get(&p.id).copied().unwrap_or(0.0)),
                    quarantined: self.quarantined(p.id, None),
                    available: r4(self.usable(p.id, None) - reserved.get(&p.id).copied().unwrap_or(0.0)),
                }
            })
            .collect();
        rows.sort_by(|a, b| a.sku.cmp(&b.sku));
        rows
    }

    /// `(period, income, expenses)` for the last `months` months.
    pub fn monthly_series(&self, months: i32, today: &str) -> Vec<(String, f64, f64)> {
        (0..months)
            .rev()
            .map(|back| {
                let p = period_of(&add_months(&month_start(today), -back));
                let tb = self.trial_balance(Some(&format!("{p}-01")), Some(&period_end(&p)));
                let inc: f64 = tb.iter().filter(|r| r.kind == AccountKind::Income).map(|r| r.balance()).sum_exact();
                let exp: f64 = tb.iter().filter(|r| r.kind == AccountKind::Expense).map(|r| r.balance()).sum_exact();
                (p, round2(inc), round2(exp))
            })
            .collect()
    }

    pub fn kpis(&self, today: &str) -> Kpis {
        let month = month_start(today);
        let prev_start = add_months(&month, -1);
        // The same day last month (31 March → 28 February).
        let prev_end = add_months(today, -1);
        let ys = year_start(today);
        let income = |from: &str, to: &str| -> f64 {
            self.trial_balance(Some(from), Some(to))
                .iter()
                .filter(|r| r.kind == AccountKind::Income)
                .map(|r| r.balance())
                .sum_exact()
        };
        let ytd = self.profit_and_loss(&ys, today);
        let expenses_ytd = ytd.sections.get(1).map(|s| s.total).unwrap_or(0.0);
        let stock = self.stock_levels();
        Kpis {
            revenue_month: round2(income(&month, today)),
            revenue_prev_month: round2(income(&prev_start, &prev_end)),
            revenue_ytd: ytd.sections.first().map(|s| s.total).unwrap_or(0.0),
            expenses_ytd,
            profit_ytd: ytd.result,
            cash: self.cash_balance(),
            receivables: round2(self.invoices.iter().map(|i| i.open_company()).sum_exact()),
            overdue_receivables: round2(
                self.invoices.iter().filter(|i| i.due_date.as_str() < today).map(|i| i.open_company()).sum_exact(),
            ),
            payables: round2(self.bills.iter().map(|b| b.open_company()).sum_exact()),
            inventory_value: round2(stock.iter().map(|s| s.value).sum_exact()),
            low_stock: stock.iter().filter(|s| s.low()).count(),
            open_sales_orders: self
                .sales_orders
                .iter()
                .filter(|o| matches!(o.status, OrderStatus::Confirmed | OrderStatus::Delivered))
                .count(),
            open_purchase_orders: self
                .purchase_orders
                .iter()
                .filter(|o| matches!(o.status, PoStatus::Ordered | PoStatus::Received))
                .count(),
            pipeline_value: round2(
                self.opportunities.iter().filter(|o| !o.stage.is_closed()).map(|o| o.weighted()).sum_exact(),
            ),
            headcount: self.employees.iter().filter(|e| e.status != EmployeeStatus::Terminated).count(),
            open_positions: self.jobs.iter().filter(|j| j.status == JobStatus::Published).map(|j| j.openings).sum(),
            active_candidates: self
                .candidates
                .iter()
                .filter(|c| !matches!(c.stage, Stage::Hired | Stage::Rejected))
                .count(),
            pending_approvals: self.pending_approvals(),
            active_projects: self.projects.iter().filter(|p| p.status == ProjectStatus::Active).count(),
            open_tasks: self.tasks.iter().filter(|t| t.status != TaskStatus::Done).count(),
        }
    }

    pub fn headcount_by_department(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = self
            .departments
            .iter()
            .map(|d| {
                let n = self
                    .employees
                    .iter()
                    .filter(|e| e.department_id == Some(d.id) && e.status != EmployeeStatus::Terminated)
                    .count();
                (d.name.clone(), n)
            })
            .filter(|(_, n)| *n > 0)
            .collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1));
        v
    }

    pub fn recruiting_funnel(&self) -> Vec<(String, usize)> {
        Stage::ALL
            .iter()
            .map(|s| (s.to_string(), self.candidates.iter().filter(|c| c.stage.as_str() == *s).count()))
            .collect()
    }

    /// Hours logged and share of tasks done for a project.
    pub fn project_progress(&self, project_id: Id) -> (f64, f64) {
        let hours: f64 = self.time_entries.iter().filter(|t| t.project_id == Some(project_id)).map(|t| t.hours).sum_exact();
        let tasks: Vec<&Task> = self.tasks.iter().filter(|t| t.project_id == Some(project_id)).collect();
        let done = tasks.iter().filter(|t| t.status == TaskStatus::Done).count();
        let pct = if tasks.is_empty() { 0.0 } else { done as f64 * 100.0 / tasks.len() as f64 };
        (round2(hours), pct.round())
    }

    /// Open balance of a customer (`true`) or vendor (`false`).
    pub fn partner_balance(&self, customer: bool, id: Id) -> f64 {
        if customer {
            round2(self.invoices.iter().filter(|i| i.customer_id == Some(id)).map(|i| i.open_company()).sum_exact())
        } else {
            round2(self.bills.iter().filter(|b| b.vendor_id == Some(id)).map(|b| b.open_company()).sum_exact())
        }
    }

    /// Net amount an invoice or bill adds to a period, as the ledger has it: all
    /// of it on its date and, when it was cancelled, minus the same on the date
    /// of the reversal.
    pub(crate) fn booked_net(&self, status: InvoiceStatus, date: &str, journal: Option<Id>, lines: &[DocLine], (from, to): (&str, &str)) -> f64 {
        let within = |d: &str| d >= from && d <= to;
        let reversed = match status {
            InvoiceStatus::Draft => return 0.0,
            InvoiceStatus::Cancelled => {
                // A draft that was cancelled never reached the books.
                let reversal = journal.and_then(|j| self.get::<JournalEntry>(j)).and_then(|j| j.reversed_by);
                let Some(r) = reversal.and_then(|r| self.get::<JournalEntry>(r)) else { return 0.0 };
                within(&r.date)
            }
            _ => false,
        };
        let net = totals(lines).0;
        match (within(date), reversed) {
            (true, false) => net,
            (false, true) => -net,
            _ => 0.0,
        }
    }

    /// Net sales per customer within a range: invoices minus credit notes.
    pub fn sales_by_customer(&self, from: &str, to: &str) -> Vec<(String, f64)> {
        let (from, to) = (range_bound(from), range_bound(to));
        let (from, to) = (from.as_str(), to.as_str());
        let mut map: BTreeMap<String, f64> = BTreeMap::new();
        let name = |c: Option<Id>| c.map(|c| self.title_of(EntityKind::Customer, c)).unwrap_or_default();
        let mut put = |customer: Option<Id>, net: f64| {
            if net != 0.0 {
                let sum = map.entry(name(customer)).or_insert(0.0);
                *sum = money::add(*sum, net);
            }
        };
        for i in &self.invoices {
            put(i.customer_id, i.in_company(self.booked_net(i.status, &i.date, i.journal_id, &i.lines, (from, to))));
        }
        for r in self.return_orders.iter().filter(|r| r.status == ReturnStatus::Credited) {
            // Credited on the day of the credit note, not of the return.
            let date = r.journal_id.and_then(|j| self.get::<JournalEntry>(j)).map_or(r.date.as_str(), |j| j.date.as_str());
            if date >= from && date <= to {
                put(r.customer_id, -self.to_company(&r.currency, r.exchange_rate, self.credited_amounts(r).0, date));
            }
        }
        let mut v: Vec<(String, f64)> = map.into_iter().filter(|(_, v)| *v != 0.0).collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v
    }
}

/// A report's date bound as a plain date (`2026-11-30T12:00` → `2026-11-30`).
pub(crate) fn range_bound(s: &str) -> String {
    canonical_date(s).unwrap_or_else(|| s.to_string())
}
