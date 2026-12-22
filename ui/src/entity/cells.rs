//! What a list shows for each record: cells, sort keys and computed columns.

use std::collections::HashMap;

use jerp_core::money::{add, round2, SumExact};
use jerp_core::{totals, Database, DocLine, EntityKind, Field, FieldKind, Id};
use leptos::prelude::*;
use serde_json::Value;

use crate::fmt;

#[derive(Clone, PartialEq, Debug)]
pub enum SortKey {
    Num(f64),
    Text(String),
}

impl SortKey {
    pub(super) fn cmp_key(&self, other: &SortKey) -> std::cmp::Ordering {
        match (self, other) {
            (SortKey::Num(a), SortKey::Num(b)) => a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal),
            (SortKey::Text(a), SortKey::Text(b)) => a.cmp(b),
            (SortKey::Num(_), SortKey::Text(_)) => std::cmp::Ordering::Less,
            (SortKey::Text(_), SortKey::Num(_)) => std::cmp::Ordering::Greater,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Cell {
    pub text: String,
    pub raw: String,
    pub sort: SortKey,
    pub numeric: bool,
}

impl Cell {
    fn text(t: String) -> Cell {
        Cell { raw: t.clone(), sort: SortKey::Text(t.to_lowercase()), text: t, numeric: false }
    }
    fn num(t: String, x: f64) -> Cell {
        Cell { raw: t.clone(), text: t, sort: SortKey::Num(x), numeric: true }
    }
    /// A number that this record does not have; sorts before all others.
    fn none() -> Cell {
        Cell::num("—".into(), f64::MIN)
    }
    /// The number behind the text, when there is one.
    pub fn number(&self) -> Option<f64> {
        match self.sort {
            SortKey::Num(x) if x.is_finite() && x > f64::MIN => Some(x),
            _ => None,
        }
    }
    /// The cell in a CSV file: numbers and dates in plain form, not as shown.
    pub(super) fn csv(&self, f: &Field) -> String {
        match (self.numeric, &f.kind) {
            (true, _) => self.number().map(fmt::csv_num).unwrap_or_default(),
            (false, FieldKind::Date) => fmt::csv_text(&self.raw),
            _ => fmt::csv_text(&self.text),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub id: Id,
    pub value: Value,
    pub cells: Vec<Cell>,
    /// The cell texts in lower case, one per line: what the list search
    /// looks in (made once per data change, not on every key press).
    pub search: String,
}

pub fn vstr(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

pub fn vnum(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

pub fn vid(v: &Value, key: &str) -> Option<Id> {
    v.get(key).and_then(|x| x.as_u64())
}

fn doc_total(v: &Value) -> f64 {
    let lines: Vec<DocLine> = serde_json::from_value(v.get("lines").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    totals(&lines).2
}

/// Figures that come from other records (balances, stock), added up
/// in one pass for a whole list instead of once per row.
#[derive(Clone, PartialEq, Default)]
/// Per record: a sum (balance, stock on hand …) and, for products, the stock available.
pub struct Sums(HashMap<Id, f64>, HashMap<Id, f64>);

impl Sums {
    pub fn new(d: &Database, kind: EntityKind) -> Sums {
        use EntityKind as E;
        fn total(items: impl Iterator<Item = (Option<Id>, f64)>) -> HashMap<Id, f64> {
            let mut m = HashMap::new();
            for (id, x) in items {
                if let Some(id) = id {
                    let sum = m.entry(id).or_insert(0.0);
                    *sum = add(*sum, x);
                }
            }
            m
        }
        let levels = if kind == E::Product { d.stock_levels() } else { Vec::new() };
        let available = levels.iter().map(|r| (r.product_id, r.available)).collect();
        let sums = match kind {
            // In the company's currency (documents in another one at their rate).
            E::Customer => total(d.invoices.iter().map(|i| (i.customer_id, i.open_company()))),
            E::Vendor => total(d.bills.iter().map(|b| (b.vendor_id, b.open_company()))),
            E::Account => d.trial_balance(None, None).iter().map(|r| (r.account_id, r.balance())).collect(),
            E::Product => levels.iter().map(|r| (r.product_id, r.total)).collect(),
            // What each quota's owner won in its period (once per year, not once per row).
            E::Quota => {
                let mut years: Vec<&str> = d.quotas.iter().map(|q| q.year.as_str()).collect();
                years.sort_unstable();
                years.dedup();
                years.into_iter().flat_map(|y| d.quota_rows(y)).map(|r| (r.quota_id, r.won)).collect()
            }
            _ => HashMap::new(),
        };
        Sums(sums, available)
    }

    fn of(&self, id: Id) -> f64 {
        self.0.get(&id).copied().unwrap_or(0.0)
    }

    fn available(&self, id: Id) -> f64 {
        self.1.get(&id).copied().unwrap_or(0.0)
    }
}

/// The currency of a record's amounts: a document's own, else the
/// company's (a customer's or vendor's balance is in the company's).
fn currency_of<'a>(d: &'a Database, kind: EntityKind, v: &'a Value) -> &'a str {
    use EntityKind as E;
    let own = match kind {
        E::Invoice | E::Bill | E::SalesOrder | E::PurchaseOrder | E::ReturnOrder | E::VendorQuote | E::Contract | E::PriceList | E::Payment => {
            v.get("currency").and_then(Value::as_str).unwrap_or("")
        }
        _ => "",
    };
    d.currency_of(own)
}

/// Display text and sort key of one cell. `sums`: [`Sums::new`] for `kind`.
pub fn cell(d: &Database, sums: &Sums, kind: EntityKind, f: &Field, v: &Value) -> Cell {
    let cur = currency_of(d, kind, v);
    let id = vid(v, "id").unwrap_or(0);
    match &f.kind {
        FieldKind::Money => {
            let x = vnum(v, f.key);
            Cell::num(fmt::money(x, cur), x)
        }
        FieldKind::Number | FieldKind::Integer => {
            let x = vnum(v, f.key);
            Cell::num(fmt::num(x), x)
        }
        FieldKind::Percent => {
            let x = vnum(v, f.key);
            Cell::num(format!("{}%", fmt::num(x)), x)
        }
        FieldKind::Date => {
            let s = vstr(v, f.key);
            Cell { text: if s.is_empty() { "—".into() } else { fmt::date(&s) }, raw: s.clone(), sort: SortKey::Text(s), numeric: false }
        }
        FieldKind::Bool => {
            let b = v.get(f.key).and_then(|x| x.as_bool()).unwrap_or(false);
            Cell::text(if b { "Yes".into() } else { "No".into() })
        }
        FieldKind::Ref(k) => match vid(v, f.key) {
            Some(rid) => Cell::text(d.title_of(*k, rid)),
            None => Cell::text(String::new()),
        },
        // An approved claim that was paid out shows so.
        FieldKind::Status if kind == EntityKind::ExpenseClaim && !vstr(v, "paid_on").is_empty() => Cell::text("Paid".into()),
        // The company's names of the pipeline stages (lists and their CSV export).
        FieldKind::Select(_) | FieldKind::Status if kind == EntityKind::Opportunity && f.key == "stage" => {
            let raw = vstr(v, f.key);
            Cell { text: d.stage_name(&raw), sort: SortKey::Text(raw.clone()), raw, numeric: false }
        }
        FieldKind::Select(_) | FieldKind::Status => {
            let raw = vstr(v, f.key);
            Cell { text: fmt::humanize(&raw), sort: SortKey::Text(raw.clone()), raw, numeric: false }
        }
        // Invoices and bills are numbered when they are posted.
        FieldKind::ReadOnly if f.key == "number" && matches!(kind, EntityKind::Invoice | EntityKind::Bill | EntityKind::Rfq) && vstr(v, "number").is_empty() => {
            Cell::text("Draft".into())
        }
        FieldKind::Computed => computed(d, sums, kind, f.key, v, id),
        FieldKind::Lines(_) => Cell::text(fmt::count(v.get(f.key).and_then(|a| a.as_array()).map_or(0, |a| a.len()), "line", "lines")),
        _ => Cell::text(vstr(v, f.key)),
    }
}

fn computed(d: &Database, sums: &Sums, kind: EntityKind, key: &str, v: &Value, id: Id) -> Cell {
    let cur = currency_of(d, kind, v);
    let money = |x: f64| Cell::num(fmt::money(x, cur), x);
    use EntityKind as E;
    match (kind, key) {
        (E::JournalEntry, "total") => {
            let x: f64 = v.get("lines").and_then(|l| l.as_array()).map(|a| a.iter().map(|l| vnum(l, "debit")).sum_exact()).unwrap_or(0.0);
            money(x)
        }
        // A vendor's quote: its goods, freight and other costs.
        (E::VendorQuote, "total") => {
            let goods: f64 = v.get("lines").and_then(|l| l.as_array()).map(|a| a.iter().map(|l| round2(vnum(l, "quantity") * vnum(l, "unit_price"))).sum_exact()).unwrap_or(0.0);
            money(round2(goods + vnum(v, "freight") + vnum(v, "other_costs")))
        }
        (_, "total") => money(doc_total(v)),
        (E::Rfq, "quotes") => {
            let n = d.vendor_quotes.iter().filter(|q| q.rfq_id == Some(id)).count();
            Cell::num(n.to_string(), n as f64)
        }
        // Same rule as `Invoice::open_amount` / `Bill::open_amount`, read from
        // the fields: a list of 100,000 invoices need not copy each record.
        (E::Invoice | E::Bill, "open") => {
            let open = matches!(v.get("status").and_then(Value::as_str), Some("Posted" | "Partial"));
            let left = if open { round2(doc_total(v) - vnum(v, "paid")) } else { 0.0 };
            // What is left of a vendor's credit note is owed to the company.
            let credit = v.get("credit_note").and_then(Value::as_bool).unwrap_or(false);
            money(if credit { -left } else { left })
        }
        (E::Customer | E::Vendor | E::Account, "balance") => money(sums.of(id)),
        (E::Product, "on_hand") => {
            if vstr(v, "kind") == "Service" {
                Cell::none()
            } else {
                let q = sums.of(id);
                Cell::num(format!("{} {}", fmt::num(q), vstr(v, "unit")), q)
            }
        }
        (E::Asset, "book_value") => money(vnum(v, "cost") - vnum(v, "accumulated_depreciation")),
        (E::Department, "headcount") => {
            let n = d.employees.iter().filter(|e| e.department_id == Some(id) && e.status != jerp_core::EmployeeStatus::Terminated).count();
            Cell::num(n.to_string(), n as f64)
        }
        (E::Job, "applicants") => {
            let n = d.candidates.iter().filter(|c| c.job_id == Some(id)).count();
            Cell::num(n.to_string(), n as f64)
        }
        (E::Lead, "score") => {
            let score = serde_json::from_value::<jerp_core::Lead>(v.clone()).map(|l| d.lead_score(&l)).unwrap_or(0);
            Cell::num(score.to_string(), score as f64)
        }
        (E::Opportunity, "won") => money(d.get::<jerp_core::Opportunity>(id).filter(|o| o.stage == jerp_core::OppStage::ClosedWon).map_or(0.0, |o| o.value())),
        (E::Opportunity, "weighted") => money(vnum(v, "amount") * vnum(v, "probability") / 100.0),
        (E::Campaign, "leads") => {
            let r = d.campaign_results(id);
            Cell::num(format!("{} · {} converted", r.leads, r.converted), r.leads as f64)
        }
        (E::Campaign, "won") => money(d.campaign_results(id).won),
        (E::Campaign, "roi") => match d.campaign_results(id).roi {
            Some(r) => Cell::num(format!("{r:+.0}%"), r),
            None => Cell::none(),
        },
        (E::Project, "progress") => {
            let (hours, pct) = d.project_progress(id);
            Cell::num(format!("{pct}% · {} h", fmt::num(hours)), pct)
        }
        (E::Project, "unbilled") => {
            let h = d.unbilled_hours(id);
            Cell::num(format!("{} h · {}", fmt::num(h), fmt::money(h * vnum(v, "hourly_rate"), cur)), h)
        }
        (E::TimeEntry, "billed") => Cell::text(match vid(v, "invoice_id") {
            Some(inv) => d.title_of(E::Invoice, inv),
            None => String::new(),
        }),
        (E::BankTransaction, "matched") => {
            if let Some(p) = vid(v, "payment_id") {
                Cell::text(d.title_of(E::Payment, p))
            } else if let Some(a) = vid(v, "account_id") {
                Cell::text(d.title_of(E::Account, a))
            } else {
                Cell::text(String::new())
            }
        }
        (E::Budget, "actual") => {
            let b: jerp_core::Budget = serde_json::from_value(v.clone()).unwrap_or_default();
            money(d.budget_actual(&b))
        }
        (E::Budget, "used") => {
            let b: jerp_core::Budget = serde_json::from_value(v.clone()).unwrap_or_default();
            let pct = if b.amount > 0.0 { d.budget_actual(&b) / b.amount * 100.0 } else { 0.0 };
            Cell::num(format!("{pct:.0}%"), pct)
        }
        (E::PriceList, "customers") => {
            let n = d.customers.iter().filter(|c| c.price_list_id == Some(id)).count();
            Cell::num(n.to_string(), n as f64)
        }
        (E::Contract, "mrr") => money(serde_json::from_value::<jerp_core::Contract>(v.clone()).map(|c| c.mrr()).unwrap_or(0.0)),
        (E::Quota, "won") => money(sums.of(id)),
        (E::Quota, "attainment") => {
            // As `Database::quota_rows` works it out.
            let target = vnum(v, "amount");
            let pct = if target > 0.0 { round2(sums.of(id) / target * 100.0) } else { 0.0 };
            Cell::num(format!("{pct:.0}%"), pct)
        }
        (E::Candidate, "interview_score") => {
            let sc = d.scorecard(id);
            if sc.interviews == 0 || sc.avg_score == 0.0 {
                Cell::none()
            } else {
                Cell::num(format!("{:.1} ★ · {}", sc.avg_score, sc.interviews), sc.avg_score)
            }
        }
        // Delivered (received) and invoiced (billed) of what was ordered, in percent.
        (E::SalesOrder | E::PurchaseOrder, "progress") => {
            let progress = if kind == E::SalesOrder {
                d.get::<jerp_core::SalesOrder>(id).map(|o| d.so_progress(o)).unwrap_or_default()
            } else {
                d.get::<jerp_core::PurchaseOrder>(id).map(|o| d.po_progress(o)).unwrap_or_default()
            };
            let ordered: f64 = progress.iter().map(|p| p.ordered).sum_exact();
            if ordered <= 0.0 {
                return Cell::none();
            }
            let done: f64 = progress.iter().map(|p| p.done.min(p.ordered)).sum_exact();
            let invoiced: f64 = progress.iter().map(|p| p.invoiced.min(p.ordered.max(p.done))).sum_exact();
            let (a, b) = (done / ordered * 100.0, invoiced / ordered * 100.0);
            Cell::num(format!("{a:.0}% / {b:.0}%"), a)
        }
        (E::Product, "available") => {
            if vstr(v, "kind") == "Service" {
                Cell::none()
            } else {
                let q = sums.available(id);
                Cell::num(format!("{} {}", fmt::num(q), vstr(v, "unit")), q)
            }
        }
        (E::Inspection, "defect_rate") => {
            let r = serde_json::from_value::<jerp_core::Inspection>(v.clone()).map(|i| i.defect_rate()).unwrap_or(0.0);
            Cell::num(format!("{r:.1}%"), r)
        }
        _ => Cell::text(String::new()),
    }
}

pub(super) fn cell_view(c: Cell, f: &Field) -> AnyView {
    let badge = matches!(f.kind, FieldKind::Status | FieldKind::Select(_))
        && matches!(f.key, "status" | "stage" | "kind" | "priority" | "direction" | "role" | "rating");
    if badge {
        let cls = fmt::badge_class(&c.raw);
        return view! { <td><span class=cls>{c.text}</span></td> }.into_any();
    }
    if matches!(f.kind, FieldKind::Bool) {
        let yes = c.raw == "Yes";
        return view! { <td class="center">{if yes { "✓" } else { "" }}</td> }.into_any();
    }
    if c.numeric {
        view! { <td class="num">{c.text}</td> }.into_any()
    } else {
        view! { <td>{c.text}</td> }.into_any()
    }
}
