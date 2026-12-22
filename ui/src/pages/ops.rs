//! Operations pages: bank reconciliation, contracts, material planning,
//! maintenance and the approvals inbox.

use jerp_core::{Approval, Command, Database, EntityKind, Id, OfferStatus, ReqStatus, User, WoStatus};
use leptos::prelude::*;
use serde_json::json;

use crate::actions::hours;
use crate::api;
use crate::components::{on_enter, Empty, Kpi, PageHeader};
use crate::entity::EntityPage;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Page};

// ───────────────────────────── bank ─────────────────────────────

#[component]
pub fn BankPage() -> impl IntoView {
    let st = use_app();
    let show_import = RwSignal::new(false);
    let show_settle = RwSignal::new(false);
    let show_run = RwSignal::new(false);
    let show_debits = RwSignal::new(false);
    let show_dunning = RwSignal::new(false);
    let summary = Memo::new(move |_| st.db.with(|d| d.bank_summary()));
    let can = st.can(jerp_core::Module::Finance);
    let apply_rules = move |_| st.run(Command::Finance { action: jerp_core::FinanceAction::ApplyMatchRules }, |_| ());

    view! {
        <div class="page">
            <PageHeader title="Bank reconciliation" icon="landmark" subtitle="Import your bank statements, settle each line against invoices and bills, pay vendors, collect direct debits and send reminders.">
                {can.then(|| view! {
                    <button class="btn ghost" on:click=move |_| show_import.update(|v| *v = !*v)>
                        <Icon name="upload"/><span>"Import statement"</span>
                    </button>
                    <button class="btn ghost" on:click=move |_| show_settle.update(|v| *v = !*v)>
                        <Icon name="link"/><span>"Settle a line"</span>
                    </button>
                    <button class="btn ghost" on:click=move |_| show_run.update(|v| *v = !*v)>
                        <Icon name="send"/><span>"Payment run"</span>
                    </button>
                    <button class="btn ghost" on:click=move |_| show_debits.update(|v| *v = !*v)>
                        <Icon name="banknote"/><span>"Direct debits"</span>
                    </button>
                    <button class="btn ghost" on:click=move |_| show_dunning.update(|v| *v = !*v)>
                        <Icon name="bell"/><span>"Dunning run"</span>
                    </button>
                    <button class="btn ghost" disabled=move || st.busy.get() on:click=apply_rules>
                        <Icon name="filter"/><span>"Apply rules"</span>
                    </button>
                    <button class="btn primary" disabled=move || st.busy.get() on:click=move |_| st.run(Command::AutoReconcile, |_| ())>
                        <Icon name="sparkles"/><span>"Auto-match"</span>
                    </button>
                })}
            </PageHeader>
            <div class="kpi-grid">
                {move || {
                    let s = summary.get();
                    let cur = st.currency();
                    // One total per currency: lines of accounts in other currencies are never added in.
                    let mut open = format!("{} in · {} out", fmt::money(s.unmatched_in, &cur), fmt::money(s.unmatched_out, &cur));
                    for o in &s.unmatched_other {
                        open.push_str(&format!("; {} in · {} out", fmt::money(o.money_in, &o.currency), fmt::money(o.money_out, &o.currency)));
                    }
                    view! {
                        <Kpi label="Bank balance (books)" value=fmt::money(s.book_balance, &cur) icon="landmark" tone="blue"/>
                        <Kpi label="Open statement lines" value=s.unmatched.to_string() icon="alert" tone={if s.unmatched > 0 { "amber" } else { "green" }}
                            sub=open/>
                        <Kpi label="Statement lines" value=s.lines.to_string() icon="list" tone="violet"/>
                        <Kpi label="Payments not on a statement yet" value=s.open_payments.to_string() icon="wallet" tone="rose"/>
                    }
                }}
            </div>
            {move || show_import.get().then(|| view! { <super::banking::StatementImport show=show_import/> })}
            {move || show_settle.get().then(|| view! { <super::banking::SettleLine show=show_settle/> })}
            {move || show_run.get().then(|| view! { <super::banking::PaymentRun show=show_run/> })}
            {move || show_debits.get().then(|| view! { <super::banking::DirectDebits show=show_debits/> })}
            {move || show_dunning.get().then(|| view! { <super::banking::DunningRun show=show_dunning/> })}
            <p class="muted small">"Open a line to match it to a payment or book it to an account (bank charges, interest, card payments), or settle it against several invoices and bills above."</p>
            <EntityPage kind=EntityKind::BankTransaction hide_header=true/>
        </div>
    }
}

// ───────────────────────────── contracts ─────────────────────────────

#[component]
pub fn ContractsPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let t = today.clone();
    let stats = Memo::new(move |_| st.db.with(|d| d.contract_stats(&t)));
    let can = st.can(jerp_core::Module::Sales);
    let bill = move |_| st.run(Command::BillContracts { date: api::today() }, |_| ());
    view! {
        <div class="page">
            <PageHeader title="Contracts" icon="file-text" subtitle="Recurring service, subscription and support agreements. Billing creates the invoices for every period that has started.">
                {can.then(|| view! {
                    <button class="btn ghost" disabled=move || st.busy.get() on:click=bill title="Create and post invoices for all periods due today">
                        <Icon name="receipt"/><span>"Bill due periods"</span>
                    </button>
                    <button class="btn primary" on:click=move |_| st.open_new(EntityKind::Contract, json!({}))>
                        <Icon name="plus"/><span>"New contract"</span>
                    </button>
                })}
            </PageHeader>
            <div class="kpi-grid">
                {move || {
                    let s = stats.get();
                    let cur = st.currency();
                    view! {
                        <Kpi label="Active contracts" value=s.active.to_string() icon="file-text" tone="violet"/>
                        <Kpi label="Monthly recurring revenue" value=fmt::money(s.mrr, &cur) icon="trending-up" tone="green" sub=format!("{} per year", fmt::money(s.arr, &cur))/>
                        <Kpi label="Periods to bill" value=s.to_bill.to_string() icon="receipt" tone={if s.to_bill > 0 { "amber" } else { "blue" }}/>
                        <Kpi label="Ending in 30 days" value=s.expiring_30.to_string() icon="clock" tone={if s.expiring_30 > 0 { "rose" } else { "blue" }} sub="without automatic renewal"/>
                    }
                }}
            </div>
            <EntityPage kind=EntityKind::Contract hide_header=true/>
        </div>
    }
}

// ───────────────────────────── planning (MRP) ─────────────────────────────

#[component]
pub fn PlanningPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let only_needed = RwSignal::new(true);
    // One warehouse, or all of them.
    let warehouse: RwSignal<Option<u64>> = RwSignal::new(None);
    let t = today.clone();
    let rows = Memo::new(move |_| {
        let w = warehouse.get();
        st.db.with(|d| d.mrp_for(&t, w))
    });
    let warehouses = Memo::new(move |_| st.db.with(|d| d.warehouses.iter().map(|w| (w.id, w.name.clone())).collect::<Vec<_>>()));
    let can = st.can(jerp_core::Module::Manufacturing);
    let run = move |_| {
        let cmd = match warehouse.get_untracked() {
            Some(warehouse_id) => Command::RunMrpFor { warehouse_id },
            None => Command::RunMrp,
        };
        st.run(cmd, |_| ())
    };

    let table = move || {
        let only = only_needed.get();
        let list: Vec<jerp_core::MrpRow> = rows.get().into_iter().filter(|r| !only || r.suggested > 0.0).collect();
        if list.is_empty() {
            return view! {
                <Empty icon="check-circle" title="Nothing to plan" text="Stock and open orders cover all demand and reorder levels."/>
            }
            .into_any();
        }
        let body = st.db.with_untracked(|d| {
            list.into_iter()
                .map(|r| {
                    let vendor = r.vendor_id.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
                    let pid = r.product_id;
                    let action_cls = match r.action.as_str() {
                        "Buy" => "badge blue",
                        "Make" => "badge violet",
                        _ => "badge gray",
                    };
                    let short = r.projected < 0.0;
                    let unit = r.unit.clone();
                    view! {
                        <tr class="clickable" tabindex="0" on:click=move |_| st.open(EntityKind::Product, pid)
                            on:keydown=on_enter(move || st.open(EntityKind::Product, pid))>
                            <td><strong>{r.sku.clone()}</strong><div class="muted small">{r.name.clone()}</div></td>
                            <td class="num">{fmt::num(r.on_hand)}</td>
                            <td class="num">{fmt::num(r.demand)}</td>
                            <td class="num">{fmt::num(r.supply)}</td>
                            <td class={if short { "num neg" } else { "num" }}>{fmt::num(r.projected)}</td>
                            <td class="num">{fmt::num(r.reorder_level)}</td>
                            <td class="num strong">{if r.suggested > 0.0 { format!("{} {unit}", fmt::num(r.suggested)) } else { "—".into() }}</td>
                            <td>{(!r.action.is_empty()).then(|| view! { <span class=action_cls>{r.action.clone()}</span> })}</td>
                            <td>{if r.action == "Buy" && vendor.is_empty() { "No vendor — set one on the product".to_string() } else { vendor }}</td>
                            <td>{if r.suggested > 0.0 { fmt::date(&r.due) } else { String::new() }}</td>
                        </tr>
                    }
                })
                .collect_view()
        });
        view! {
            <div class="table-wrap">
                <table class="table">
                    <thead>
                        <tr>
                            <th>"Product"</th>
                            <th class="num">"On hand"</th>
                            <th class="num" title="Confirmed sales orders and components for planned production">"Demand"</th>
                            <th class="num" title="Open purchase orders and planned production">"Supply"</th>
                            <th class="num">"Projected"</th>
                            <th class="num">"Reorder level"</th>
                            <th class="num">"Suggested"</th>
                            <th>"Action"</th>
                            <th>"Vendor"</th>
                            <th>"Needed by"</th>
                        </tr>
                    </thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    let counts = move || {
        rows.with(|r| {
            (
                r.iter().filter(|x| x.action == "Buy").count(),
                r.iter().filter(|x| x.action == "Make").count(),
                r.iter().filter(|x| x.projected < 0.0).count(),
            )
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Material planning" icon="workflow" subtitle="MRP: compares stock, open orders and demand, and suggests what to buy or make.">
                <select aria-label="Warehouse" on:change=move |ev| warehouse.set(event_target_value(&ev).parse().ok())>
                    <option value="">"All warehouses"</option>
                    {move || warehouses.get().into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view()}
                </select>
                {can.then(|| view! {
                    <button class="btn primary" disabled=move || st.busy.get() on:click=run>
                        <Icon name="sparkles"/><span>"Create suggested orders"</span>
                    </button>
                })}
            </PageHeader>
            <div class="kpi-grid">
                {move || {
                    let (buy, make, short) = counts();
                    view! {
                        <Kpi label="To buy" value=buy.to_string() icon="cart" tone="blue" sub="draft purchase orders, grouped by vendor"/>
                        <Kpi label="To make" value=make.to_string() icon="factory" tone="violet" sub="planned work orders"/>
                        <Kpi label="Short of demand" value=short.to_string() icon="alert" tone={if short > 0 { "rose" } else { "green" }} sub="projected stock below zero"/>
                    }
                }}
            </div>
            <div class="card table-card">
                <div class="card-head">
                    <h3>"Requirements"</h3>
                    <div class="segmented">
                        <button class=move || if only_needed.get() { "active" } else { "" } on:click=move |_| only_needed.set(true)>"Needs action"</button>
                        <button class=move || if only_needed.get() { "" } else { "active" } on:click=move |_| only_needed.set(false)>"All products"</button>
                    </div>
                </div>
                {table}
            </div>
            <p class="muted small">
                "Projected = on hand + supply − demand (what is left to deliver and to receive). When it falls below the reorder level or the safety stock, planning suggests enough to reach twice the reorder level (at least the safety stock), "
                "rounded up to the product's minimum order quantity and order multiple and the vendor's minimum quantity. "
                "Finished goods with a bill of materials are made; everything else is bought from the vendor with the best price (Vendor prices), else the preferred or last vendor, due after the vendor's lead time. "
                "Purchase orders are created as drafts so you can check them before sending."
            </p>
        </div>
    }
}

// ───────────────────────────── maintenance ─────────────────────────────

#[component]
pub fn MaintenancePage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let can = st.can(jerp_core::Module::Manufacturing);
    let t = today.clone();
    let stats = Memo::new(move |_| {
        st.db.with(|d| {
            let open: Vec<&jerp_core::MaintenanceOrder> =
                d.maintenance_orders.iter().filter(|m| matches!(m.status, WoStatus::Planned | WoStatus::InProgress)).collect();
            let overdue = open.iter().filter(|m| m.planned_date.as_str() < t.as_str()).count();
            let soon = jerp_core::util::add_days(&t, 14);
            let due = d
                .equipment
                .iter()
                .filter(|e| e.interval_days > 0 && !e.next_service.is_empty() && e.next_service.as_str() <= soon.as_str())
                .count();
            let down = d.equipment.iter().filter(|e| e.status == jerp_core::EquipmentStatus::Down).count();
            (open.len(), overdue, due, down)
        })
    });
    view! {
        <div class="page">
            <PageHeader title="Maintenance orders" icon="tool" subtitle="Preventive services from each machine's interval, plus repairs. Completing an order updates the next service date.">
                {can.then(|| view! {
                    <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| st.run(Command::PlanMaintenance { days: 14 }, |_| ())
                        title="Create preventive orders for equipment due in the next 14 days">
                        <Icon name="calendar"/><span>"Plan next 14 days"</span>
                    </button>
                    <button class="btn primary" on:click=move |_| st.open_new(EntityKind::MaintenanceOrder, json!({"kind": "Corrective"}))>
                        <Icon name="plus"/><span>"Report a fault"</span>
                    </button>
                })}
            </PageHeader>
            <div class="kpi-grid">
                {move || {
                    let (open, overdue, due, down) = stats.get();
                    view! {
                        <Kpi label="Open orders" value=open.to_string() icon="tool" tone="violet"/>
                        <Kpi label="Overdue" value=overdue.to_string() icon="alert" tone={if overdue > 0 { "rose" } else { "green" }}/>
                        <Kpi label="Services due (14 days)" value=due.to_string() icon="calendar" tone="amber"/>
                        <Kpi label="Equipment down" value=down.to_string() icon="wrench" tone={if down > 0 { "rose" } else { "green" }}/>
                    }
                }}
            </div>
            <EntityPage kind=EntityKind::MaintenanceOrder hide_header=true/>
        </div>
    }
}

// ───────────────────────────── approvals ─────────────────────────────

#[derive(Clone, PartialEq)]
pub struct Pending {
    kind: EntityKind,
    id: Id,
    what: String,
    who: String,
    detail: String,
    amount: Option<f64>,
}

/// The text of a request, and what its amount asks for.
fn with_rule(d: &Database, kind: EntityKind, id: Id, text: &str) -> String {
    [Some(text.to_string()).filter(|t| !t.trim().is_empty()), d.approval_note(kind, id)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Everything waiting for a decision that `user` may take (the engine applies
/// the same rules). The navigation counts these too.
pub fn pending(d: &Database, user: &User) -> Vec<Pending> {
    let may_decide = |kind| user.role.can_approve(kind);
    let emp = |e: Option<Id>| e.map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
    let mut v: Vec<Pending> = Vec::new();
    if may_decide(EntityKind::LeaveRequest) {
        v.extend(d.leave_requests.iter().filter(|l| l.status == Approval::Pending && d.may_approve(user, EntityKind::LeaveRequest, l.id)).map(|l| Pending {
            kind: EntityKind::LeaveRequest,
            id: l.id,
            what: format!("{} · {}", jerp_core::humanize(l.kind.as_str()), fmt::days(l.days)),
            who: emp(l.employee_id),
            detail: format!("{} – {}", fmt::date(&l.start_date), fmt::date(&l.end_date)),
            amount: None,
        }));
    }
    if may_decide(EntityKind::ExpenseClaim) {
        v.extend(d.expense_claims.iter().filter(|e| e.status == Approval::Pending && d.may_approve(user, EntityKind::ExpenseClaim, e.id)).map(|e| Pending {
            kind: EntityKind::ExpenseClaim,
            id: e.id,
            what: format!("Expense {} · {}", e.number, e.category),
            who: emp(e.employee_id),
            detail: with_rule(d, EntityKind::ExpenseClaim, e.id, &e.description),
            amount: Some(e.amount),
        }));
    }
    if may_decide(EntityKind::Requisition) {
        v.extend(d.requisitions.iter().filter(|r| r.status == ReqStatus::Submitted && d.may_approve(user, EntityKind::Requisition, r.id)).map(|r| Pending {
            kind: EntityKind::Requisition,
            id: r.id,
            what: format!("Purchase request {}", r.number),
            who: r.requested_by.map(|u| d.title_of(EntityKind::User, u)).unwrap_or_default(),
            detail: with_rule(d, EntityKind::Requisition, r.id, &r.reason),
            amount: Some(jerp_core::totals(&r.lines).2),
        }));
    }
    if may_decide(EntityKind::Offer) {
        v.extend(d.offers.iter().filter(|o| o.status == OfferStatus::PendingApproval && d.may_approve(user, EntityKind::Offer, o.id)).map(|o| Pending {
            kind: EntityKind::Offer,
            id: o.id,
            what: format!("Job offer {} · {}", o.number, o.job_id.map(|j| d.title_of(EntityKind::Job, j)).unwrap_or_default()),
            who: o.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default(),
            detail: format!("Start {} · {}", fmt::date(&o.start_date), jerp_core::humanize(o.employment_type.as_str())),
            amount: Some(o.salary),
        }));
    }
    // Hours: one line per project.
    for p in d.projects.iter() {
        let waiting = d.hours_to_approve(user, p.id);
        if waiting.is_empty() {
            continue;
        }
        let mut people: Vec<String> = waiting.iter().map(|t| emp(t.employee_id)).collect();
        people.sort();
        people.dedup();
        v.push(Pending {
            kind: EntityKind::Project,
            id: p.id,
            what: format!("{} · {}", fmt::hours(hours(&waiting)), p.name),
            who: people.join(", "),
            detail: String::new(),
            amount: None,
        });
    }
    v
}

/// The approved expense claims waiting to be paid out: their ids and total.
fn claims_to_pay(d: &Database) -> (Vec<Id>, f64) {
    let claims = d.expense_claims.iter().filter(|c| c.to_pay());
    claims.fold((Vec::new(), 0.0), |(mut ids, total), c| {
        ids.push(c.id);
        (ids, jerp_core::money::add(total, c.amount))
    })
}

/// "Pay all approved claims" (Expenses and Approvals pages): shown to who may
/// pay (finance) while approved claims wait. The dialog names how many and
/// the total; exactly those claims are paid, not ones approved meanwhile.
pub fn pay_claims_button(st: crate::state::AppState) -> impl IntoView {
    let waiting = Memo::new(move |_| st.db.with(claims_to_pay));
    let click = move |_| {
        let (ids, total) = waiting.get_untracked();
        if ids.is_empty() {
            return;
        }
        let (cur, with_salaries) = st.db.with_untracked(|d| (d.settings.currency.clone(), d.settings.expense_payout == jerp_core::ExpensePayout::WithSalaries));
        let n = ids.len();
        let note = if with_salaries { " The company usually pays claims with the next salary payment; these are paid now instead." } else { "" };
        st.modal.set(Some(crate::state::Modal::Confirm {
            title: format!("Pay {}?", fmt::count(n, "approved expense claim", "approved expense claims")),
            message: format!(
                "Pays {} with {} in total to the employees from the bank account today (employee reimbursements against the bank).{note}",
                fmt::count(n, "claim", "claims"),
                fmt::money(total, &cur)
            ),
            confirm: "Pay all".into(),
            cmd: Command::PayExpenses { ids, date: String::new() },
            base: api::rev(),
            danger: false,
            then: None,
        }));
    };
    move || {
        let n = waiting.with(|(ids, _)| ids.len());
        (n > 0 && st.can(jerp_core::Module::Finance)).then(|| {
            view! {
                <button class="btn ghost" disabled=move || st.busy.get() on:click=click title="Pay every approved expense claim that is waiting, from the bank account">
                    <Icon name="wallet"/>
                    <span>{format!("Pay all approved claims ({n})")}</span>
                </button>
            }
        })
    }
}

#[component]
pub fn ApprovalsPage() -> impl IntoView {
    let st = use_app();
    let items = Memo::new(move |_| st.user.with(|u| u.as_ref().map(|u| st.db.with(|d| pending(d, u))).unwrap_or_default()));

    let decide = move |p: &Pending, approve: bool| -> Command {
        match p.kind {
            // As many hours as the line shows.
            EntityKind::Project => {
                let hours = st.user.with_untracked(|u| u.as_ref().map(|u| st.db.with_untracked(|d| hours(&d.hours_to_approve(u, p.id)))));
                Command::ApproveProjectTime { id: p.id, hours: hours.unwrap_or_default() }
            }
            EntityKind::LeaveRequest => Command::DecideLeave { id: p.id, approve },
            EntityKind::ExpenseClaim => Command::DecideExpense { id: p.id, approve },
            EntityKind::Offer => Command::DecideOffer { id: p.id, approve },
            _ => Command::DecideRequisition { id: p.id, approve },
        }
    };

    view! {
        <div class="page">
            <PageHeader title="Approvals" icon="check-circle" subtitle="Everything waiting for a decision: time off, expenses, hours, purchase requests and job offers.">
                {pay_claims_button(st)}
            </PageHeader>
            {move || {
                let list = items.get();
                if list.is_empty() {
                    return view! { <div class="card"><Empty icon="check-circle" title="All caught up" text="Nothing is waiting for approval."/></div> }.into_any();
                }
                let cur = st.currency();
                list.into_iter()
                    .map(|p| {
                        let yes = decide(&p, true);
                        let no = decide(&p, false);
                        let (k, id) = (p.kind, p.id);
                        let icon = jerp_core::meta(p.kind).icon;
                        // Declining an offer sends it back to its author as a draft.
                        let no_label = if k == EntityKind::Offer { "Return to draft" } else { "Reject" };
                        view! {
                            <div class="card approval">
                                <span class="approval-icon"><Icon name=icon/></span>
                                <button class="approval-body" on:click=move |_| st.open(k, id)>
                                    <strong>{p.what.clone()}</strong>
                                    <span class="muted small">{p.who.clone()} {(!p.detail.is_empty()).then(|| format!(" · {}", p.detail))}</span>
                                </button>
                                {p.amount.map(|a| view! { <strong class="approval-amount">{fmt::money(a, &cur)}</strong> })}
                                <div class="approval-actions">
                                    // Hours are returned one entry at a time.
                                    {(k == EntityKind::Project).then(|| view! {
                                        <button class="btn ghost" on:click=move |_| st.go(Page::Timesheets)><Icon name="clock"/><span>"Timesheets"</span></button>
                                    })}
                                    {(k != EntityKind::Project).then(|| view! {
                                        <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| st.run(no.clone(), |_| ())><Icon name="x"/><span>{no_label}</span></button>
                                    })}
                                    <button class="btn primary" disabled=move || st.busy.get() on:click=move |_| st.run(yes.clone(), |_| ())><Icon name="check"/><span>"Approve"</span></button>
                                </div>
                            </div>
                        }
                    })
                    .collect_view()
                    .into_any()
            }}
        </div>
    }
}
