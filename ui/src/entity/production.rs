//! Work orders and routings in the record drawer: the operations with their
//! start and report buttons, standard against actual cost, and revisions.

use jerp_core::{Database, EntityKind, Id, Module, Routing, WoStatus, WorkOrder};
use leptos::prelude::*;

use super::drawer::Panel;
use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::pages::production::{costs_view, operations_view, routing_note};

/// What the drawer of a work order shows under the form.
pub(super) fn work_order_extras(d: &Database, panel: Panel) -> AnyView {
    let Some(wo) = d.get::<WorkOrder>(panel.id) else {
        return view! { <span></span> }.into_any();
    };
    if wo.is_routed() {
        let can = wo.status == WoStatus::InProgress && panel.st.can(Module::Manufacturing);
        let ops = operations_view(d, wo, can, move |cmd| panel.run(cmd));
        let costs = costs_view(d, wo.id);
        return view! {
            <section class="extra">
                <h4>"Operations"</h4>
                {ops}
            </section>
            <section class="extra">
                <h4>"Standard and actual cost"</h4>
                {costs}
            </section>
        }
        .into_any();
    }
    if wo.status != WoStatus::Planned {
        return view! { <span></span> }.into_any();
    }
    match routing_note(d, wo, &api::today()) {
        Some((rid, title, meta)) => view! {
            <section class="extra">
                <h4>"Routing"</h4>
                <button class="mini-row link" on:click=move |_| panel.go_to(EntityKind::Routing, rid, None)>
                    <span>{title}</span>
                    <span class="muted small">{meta}</span>
                </button>
                <p class="muted small">"Its operations are copied to the work order when it starts, and planned against the capacity of the work centers."</p>
            </section>
        }
        .into_any(),
        None => view! { <span></span> }.into_any(),
    }
}

/// What the drawer of a routing shows under the form.
pub(super) fn routing_extras(d: &Database, panel: Panel) -> AnyView {
    let Some(r) = d.get::<Routing>(panel.id) else {
        return view! { <span></span> }.into_any();
    };
    let cur = d.settings.currency.clone();
    let cost = d.routing_cost(r).map(|c| {
        view! {
            <div class="mini-row"><span>"Materials"</span><span>{fmt::money(c.material, &cur)}</span></div>
            <div class="mini-row"><span>"Machine and labour time"</span><span>{fmt::money(c.conversion, &cur)}</span></div>
            <div class="mini-row"><strong>"A unit"</strong><strong>{fmt::money(c.unit, &cur)}</strong></div>
        }
    });
    let used: Vec<(Id, String, WoStatus)> = d.work_orders.iter().filter(|w| w.routing_id == Some(r.id)).map(|w| (w.id, w.number.clone(), w.status)).collect();
    let in_use = d.work_orders.iter().any(|w| w.routing_id == Some(r.id) && w.is_routed());
    let newer = d.routings.iter().any(|x| x.id != r.id && x.product_id == r.product_id && x.bom_id == r.bom_id && x.revision > r.revision);
    let orders = (!used.is_empty()).then(|| {
        let rows = used
            .into_iter()
            .map(|(id, number, status)| {
                view! {
                    <button class="mini-row link" on:click=move |_| panel.go_to(EntityKind::WorkOrder, id, None)>
                        <span>{number}</span>
                        <span class={fmt::badge_class(status.as_str())}>{fmt::humanize(status.as_str())}</span>
                    </button>
                }
            })
            .collect_view();
        view! {
            <section class="extra">
                <h4>"Work orders"</h4>
                {rows}
            </section>
        }
    });
    // A new revision: the same operations, valid from today.
    let mut copy = serde_json::to_value(r).unwrap_or_default();
    if let Some(o) = copy.as_object_mut() {
        o.insert("id".into(), 0.into());
        o.insert("revision".into(), 0.into());
        o.insert("valid_from".into(), api::today().into());
    }
    let note = match (in_use, newer) {
        (_, true) => "A newer revision exists: new work orders take that one from its valid date.",
        (true, false) => "Work orders use this revision, so its operations stay as they are. Make a new revision to change them.",
        (false, false) => "New work orders of this product take the newest revision valid on their start date.",
    };
    let can = panel.st.can(Module::Manufacturing);
    view! {
        <section class="extra">
            <h4>"Standard cost"</h4>
            {cost}
            <p class="muted small">{note}</p>
            {can.then(|| view! {
                <button class="btn sm" on:click=move |_| panel.go_to(EntityKind::Routing, 0, Some(copy.clone()))>
                    <Icon name="plus"/><span>"New revision"</span>
                </button>
            })}
        </section>
        {orders}
    }
    .into_any()
}
