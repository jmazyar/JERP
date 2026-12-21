//! My HR: the signed-in employee's own time off, expense claims, working
//! time, payslips, certificates and contact details. Every user linked to an
//! employee has it, whatever their role (self-service, Company settings →
//! People); the engine checks that every record is their own.

use jerp_core::{Command, EntityKind, Id, TimeTracking};
use leptos::prelude::*;
use serde_json::{json, Value};

use crate::components::{Empty, PageHeader};
use crate::entity::EntityPage;
use crate::fmt;
use crate::icons::Icon;
use crate::pages::people::employee_extras;
use crate::state::{can_edit_as, use_app, Modal};

#[component]
pub fn MePage() -> impl IntoView {
    let st = use_app();
    let Some(me) = st.user.with_untracked(|u| u.as_ref().and_then(|u| u.employee_id)) else {
        return view! {
            <div class="page">
                <Empty icon="user" title="No employee record" text="Your user is not linked to an employee. Ask an administrator to link it in Users & roles."/>
            </div>
        }
        .into_any();
    };
    // What this user enters for themselves: through their role, or self-service.
    let may = move |kind: EntityKind| st.user.with_untracked(|u| u.as_ref().is_some_and(|u| st.db.with_untracked(|d| can_edit_as(u, d, kind))));
    let sees_pay = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| st.db.with_untracked(|d| d.user_sees(u, EntityKind::Payslip))));
    let (leave, expenses, trainings) = (may(EntityKind::LeaveRequest), may(EntityKind::ExpenseClaim), may(EntityKind::Training));
    let tracking = st.db.with_untracked(|d| d.settings.hr.time_tracking != TimeTracking::Off);
    let time = may(EntityKind::Attendance);
    let name = st.db.with_untracked(|d| d.title_of(EntityKind::Employee, me));
    let only: Signal<Option<(&'static str, Id)>> = Signal::derive(move || Some(("employee_id", me)));
    // A new record opens in the list of this page, for the employee.
    let new = move |kind: EntityKind| {
        st.leave(move || {
            st.prefill.set(Some(json!({ "employee_id": me })));
            st.focus.set(Some((kind, 0)));
        })
    };
    let summary = move || st.db.with(|d| employee_extras(d, me));
    let section = move |title: &'static str, kind: EntityKind, label: &'static str, icon: &'static str| {
        view! {
            <div class="card">
                <div class="card-head">
                    <h3>{title}</h3>
                    <button class="btn ghost sm" on:click=move |_| new(kind)><Icon name=icon/><span>{label}</span></button>
                </div>
                <EntityPage kind=kind hide_header=true only=only/>
            </div>
        }
    };
    view! {
        <div class="page">
            <PageHeader title="My HR" icon="user" subtitle=format!("{name}: your time off, expenses, working time, payslips and certificates. Only you, HR and whoever you report to see them.")>
                {leave.then(|| view! {
                    <button class="btn primary" on:click=move |_| new(EntityKind::LeaveRequest)><Icon name="calendar"/><span>"Request time off"</span></button>
                })}
                {expenses.then(|| view! {
                    <button class="btn ghost" on:click=move |_| new(EntityKind::ExpenseClaim)><Icon name="coins"/><span>"New expense claim"</span></button>
                })}
            </PageHeader>
            <div class="card">
                <div class="card-head"><h3>"My balances"</h3></div>
                <div class="pad">{summary}</div>
            </div>
            {leave.then(|| section("My time off", EntityKind::LeaveRequest, "Request time off", "plus"))}
            {expenses.then(|| section("My expenses", EntityKind::ExpenseClaim, "New expense claim", "plus"))}
            {(time && tracking).then(|| section("My working time", EntityKind::Attendance, "Record time", "plus"))}
            {sees_pay.then(|| view! { <MyPayslips me=me/> })}
            {trainings.then(|| section("My training & certificates", EntityKind::Training, "Add training", "plus"))}
            <MyDetails me=me/>
        </div>
    }
    .into_any()
}

/// The employee's own payslips, newest first.
#[component]
fn MyPayslips(me: Id) -> impl IntoView {
    let st = use_app();
    let cur = st.db.with_untracked(|d| d.settings.currency.clone());
    let rows = move || {
        let mut list: Vec<(Id, String, f64, f64)> =
            st.db.with(|d| d.payslips.iter().filter(|p| p.employee_id == Some(me)).map(|p| (p.id, p.period.clone(), p.gross, p.net)).collect());
        if list.is_empty() {
            return view! { <p class="muted">"No payslips yet."</p> }.into_any();
        }
        list.sort_by_key(|p| std::cmp::Reverse(p.1.clone()));
        let cur = cur.clone();
        list.into_iter()
            .map(|(id, period, gross, net)| {
                let meta = format!("gross {} · net {}", fmt::money(gross, &cur), fmt::money(net, &cur));
                view! {
                    <button class="mini-row link" on:click=move |_| st.modal.set(Some(Modal::Payslip { id }))>
                        <span>{fmt::period(&period)}</span>
                        <span class="muted">{meta}</span>
                    </button>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="card">
            <div class="card-head"><h3>"My payslips"</h3></div>
            <div class="pad">{rows}</div>
        </div>
    }
}

/// The contact details employees keep themselves; the rest of their record
/// is up to HR.
#[component]
fn MyDetails(me: Id) -> impl IntoView {
    let st = use_app();
    let stored = st.db.with_untracked(|d| d.get_value(EntityKind::Employee, me)).unwrap_or(Value::Null);
    let text = |key: &str| stored.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let phone = RwSignal::new(text("phone"));
    let address = RwSignal::new(text("address"));
    let emergency = RwSignal::new(text("emergency_contact"));
    let manages = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.manages_people()));
    let may = manages || st.db.with_untracked(|d| d.settings.hr.self_service);
    let save = move |_| {
        let Some(mut record) = st.db.with_untracked(|d| d.get_value(EntityKind::Employee, me)) else { return };
        for (key, value) in [("phone", phone), ("address", address), ("emergency_contact", emergency)] {
            record[key] = value.get_untracked().trim().into();
        }
        st.run(Command::Save { kind: EntityKind::Employee, record }, |_| {});
    };
    let input = move |label: &'static str, value: RwSignal<String>| {
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" prop:value=move || value.get() disabled={!may} on:input=move |ev| value.set(event_target_value(&ev))/>
            </label>
        }
    };
    view! {
        <div class="card">
            <div class="card-head">
                <h3>"My contact details"</h3>
                {may.then(|| view! {
                    <button class="btn primary sm" disabled=move || st.busy.get() on:click=save><Icon name="check"/><span>"Save"</span></button>
                })}
            </div>
            <div class="form-grid pad">
                {input("Phone", phone)}
                {input("Address", address)}
                {input("Emergency contact", emergency)}
            </div>
            <p class="muted small pad">"Your name, job, pay and bank details are kept by HR. Ask them when something changes."</p>
        </div>
    }
}
