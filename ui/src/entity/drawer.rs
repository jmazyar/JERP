//! The drawer: one record open for editing, with its workflow actions.

use std::sync::Arc;

use jerp_core::{meta, schema, Command, EntityKind, FieldKind, Id};
use leptos::prelude::*;
use serde_json::Value;

use super::documents::{documents_view, has_documents};
use super::form::field_view;
use super::related::{comments_view, extras};
use super::vid;
use crate::actions::{self, ActKind};
use crate::api;
use crate::components::Badge;
use crate::icons::Icon;
use crate::state::{can_change, own_field, use_app, AppState, Modal};

/// Slide-in editor. Shows whenever `open` holds a record.
#[component]
pub fn RecordDrawer(kind: EntityKind, open: RwSignal<Option<Value>>) -> impl IntoView {
    let drafts = Drafts::new();
    move || match open.get() {
        Some(v) => Some(view! { <DrawerBody kind=kind v=v open=open drafts=drafts/> }),
        None => {
            drafts.keep_for(0);
            None
        }
    }
}

/// Texts typed below the form (a comment, a call to log). Kept outside the
/// panel's body, which is built again after every save.
#[derive(Clone, Copy)]
pub(super) struct Drafts {
    /// The record they belong to.
    id: StoredValue<Id>,
    pub(super) comment: RwSignal<String>,
    pub(super) log: RwSignal<String>,
    pub(super) log_kind: RwSignal<String>,
    pub(super) log_date: RwSignal<String>,
}

impl Drafts {
    fn new() -> Drafts {
        Drafts {
            id: StoredValue::new(0),
            comment: RwSignal::new(String::new()),
            log: RwSignal::new(String::new()),
            log_kind: RwSignal::new("Call".into()),
            log_date: RwSignal::new(api::today()),
        }
    }

    /// Start empty unless they belong to record `id` already.
    fn keep_for(self, id: Id) {
        if self.id.get_value() != id {
            self.id.set_value(id);
            self.comment.set(String::new());
            self.log.set(String::new());
            self.log_kind.set("Call".into());
            self.log_date.set(api::today());
        }
    }

    fn any(self) -> bool {
        [self.comment, self.log].iter().any(|t| t.try_with_untracked(|t| !t.trim().is_empty()).unwrap_or(false))
    }
}

/// The open panel: what its form, actions and related sections share.
#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub(super) st: AppState,
    open: RwSignal<Option<Value>>,
    pub(super) kind: EntityKind,
    pub(super) id: Id,
    /// The form's record, and what it was when the panel opened.
    rec: RwSignal<Value>,
    original: StoredValue<Value>,
    /// The data revision this form was opened at: the company server refuses
    /// to save or process it when a colleague changed the record since.
    base: u64,
    pub(super) drafts: Drafts,
    /// Goes up when the related sections should be drawn again.
    related: RwSignal<u32>,
}

impl Panel {
    /// Does the form differ from the stored record?
    fn form_changed(self) -> bool {
        self.original.try_with_value(|o| self.rec.try_with_untracked(|r| r != o)).flatten().unwrap_or(false)
    }

    /// Would closing the panel lose something?
    fn dirty(self) -> bool {
        self.form_changed() || self.drafts.any()
    }

    fn close(self) {
        self.st.leave(move || self.open.set(None));
    }

    /// Leave for another record, or for a new one (`id` 0).
    pub(super) fn go_to(self, kind: EntityKind, id: Id, prefill: Option<Value>) {
        self.st.leave(move || {
            self.open.set(None);
            self.st.show_record(kind, id, prefill.clone());
        });
    }

    /// Show the record as it is stored now (`id`: a new record has just got
    /// one). Not when the user has closed the panel or moved on.
    pub(super) fn reload(self, id: Id) {
        let here = |v: &Value| vid(v, "id").unwrap_or(0) == self.id;
        if self.open.try_with_untracked(|o| o.as_ref().is_some_and(here)).unwrap_or(false) {
            self.open.set(self.st.db.with_untracked(|d| d.get_value(self.kind, id)));
        }
    }

    /// Draw the related sections again; the form and its unsaved edits stay.
    pub(super) fn reload_related(self) {
        self.related.try_update(|n| *n += 1);
    }

    /// Run a command that changes this record, then show the result. The
    /// form is built again for that, so its edits have to be saved first.
    pub(super) fn run(self, cmd: Command) {
        if self.saved_first() {
            self.st.run_from(Some(self.base), cmd, move |_| self.reload(self.id));
        }
    }

    fn saved_first(self) -> bool {
        let saved = !self.form_changed();
        if !saved {
            self.st.toast(false, "Save your changes first");
        }
        saved
    }
}

#[component]
fn DrawerBody(kind: EntityKind, v: Value, open: RwSignal<Option<Value>>, drafts: Drafts) -> impl IntoView {
    let st = use_app();
    let m = meta(kind);
    let id = vid(&v, "id").unwrap_or(0);
    let is_new = id == 0;
    let user = st.user.get_untracked();
    let can_edit = match &user {
        Some(u) if !is_new => st.db.with_untracked(|d| can_change(u, d, kind, &v)),
        _ => st.can_edit(kind),
    };
    // Read-only fields of a record that can be changed otherwise.
    let mut fixed = match &user {
        Some(u) => st.db.with_untracked(|d| d.fixed_fields(u, kind, (!is_new).then_some(id))),
        None => Vec::new(),
    };
    fixed.extend(user.as_ref().and_then(|u| own_field(u, kind)).map(|(field, _)| field));
    // What the engine does not send this user (a colleague's salary, bank
    // details or private details) is left out; saving keeps it as it is.
    let hidden = match &user {
        Some(u) => st.db.with_untracked(|d| d.hidden_fields(u, kind, (!is_new).then_some(id))),
        None => Vec::new(),
    };
    let locked = !is_new && st.db.with_untracked(|d| d.is_locked(kind, id));
    let read_only = locked || !can_edit || !m.creatable;
    let rec = RwSignal::new(v.clone());
    let dialog = NodeRef::<leptos::html::Aside>::new();
    let trap = crate::focus::trap(dialog);
    drafts.keep_for(id);
    let panel = Panel {
        st,
        open,
        kind,
        id,
        rec,
        original: StoredValue::new(v.clone()),
        base: api::rev(),
        drafts,
        related: RwSignal::new(0),
    };
    st.watch_unsaved(move || panel.dirty());

    // close on Escape
    Effect::new(move |prev: Option<u32>| {
        let n = st.esc.get();
        if prev.is_some() {
            panel.close();
        }
        n
    });

    let title = if is_new {
        format!("New {}", m.singular.to_lowercase())
    } else {
        let t = st.db.with_untracked(|d| d.title_of(kind, id));
        if t.trim().is_empty() { m.singular.to_string() } else { t }
    };
    let status = ["status", "stage"].iter().find_map(|k| v.get(*k).and_then(|s| s.as_str()).map(|s| s.to_string()));
    let acts = match &user {
        Some(user) if !is_new => st.db.with_untracked(|d| actions::for_record(kind, &v, d, user)),
        _ => Vec::new(),
    };
    let waiting = matches!(status.as_deref(), Some("Pending" | "Submitted"));
    let approval = if waiting && !is_new { st.db.with_untracked(|d| d.approval_note(kind, id)) } else { None };
    let credit = if kind == EntityKind::SalesOrder && !is_new { st.db.with_untracked(|d| d.credit_note(id)) } else { None };
    let deletable = !is_new && !locked && can_edit && m.creatable;

    let save = move |_| {
        let record = rec.get_untracked();
        st.run_from(Some(panel.base), Command::Save { kind, record }, move |out| {
            if let Some(nid) = out.id {
                panel.reload(nid);
            }
        });
    };
    let delete = move |_| {
        st.modal.set(Some(Modal::Confirm {
            title: format!("Delete this {}?", m.singular.to_lowercase()),
            message: "This cannot be undone.".into(),
            confirm: "Delete".into(),
            cmd: Command::Delete { kind, id },
            base: panel.base,
            danger: true,
            then: Some(Arc::new(move || open.set(None))),
        }));
    };

    let form = schema(kind)
        .into_iter()
        .filter(|f| !(is_new && matches!(f.kind, FieldKind::Status | FieldKind::Computed)))
        .filter(|f| !hidden.contains(&f.key))
        .map(|f| {
            let read_only = read_only || fixed.contains(&f.key);
            field_view(f, rec, st, kind, read_only)
        })
        .collect_view();
    // Fields of your own, after the record's own.
    let custom_form = super::custom::custom_form(kind, rec, st, read_only);

    let related = move || {
        panel.related.track();
        st.db.with_untracked(|d| {
            let main = extras(d, panel);
            // Self-service too: receipts and sick notes of one's own requests.
            let sees = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| d.user_sees(u, kind)));
            let docs = (has_documents(kind) && sees).then(|| documents_view(d, panel));
            // Comments on one's own records through self-service too.
            let sees_it = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| d.sees_record(u, kind, id)));
            let feed = (kind != EntityKind::Comment && sees_it).then(|| comments_view(d, panel));
            view! { {main} {docs} {feed} }.into_any()
        })
    };
    let extra = (!is_new).then_some(related);

    let act_buttons = acts
        .into_iter()
        .map(|a| {
            let cls = if a.primary { "btn primary" } else { "btn ghost" };
            let label = a.label;
            let icon = a.icon;
            let kind_act = a.kind;
            view! {
                <button class=cls disabled=move || st.busy.get() on:click=move |_| do_act(panel, kind_act.clone())>
                    <Icon name=icon/>
                    <span>{label}</span>
                </button>
            }
        })
        .collect_view();

    view! {
        <div class="drawer-backdrop" on:click=move |_| panel.close()></div>
        <aside class="drawer" role="dialog" aria-modal="true" aria-label=title.clone() tabindex="-1" node_ref=dialog on:keydown=trap>
            <header class="drawer-head">
                <span class="drawer-icon"><Icon name=m.icon/></span>
                <div class="drawer-title">
                    <span class="eyebrow">{m.singular}</span>
                    <h2>{title.clone()}</h2>
                </div>
                {status.map(|s| match kind {
                    // The company's names of the pipeline stages.
                    EntityKind::Opportunity => {
                        let label = st.db.with_untracked(|d| d.stage_name(&s));
                        view! { <span class={crate::fmt::badge_class(&s)}>{label}</span> }.into_any()
                    }
                    _ => view! { <Badge status=s/> }.into_any(),
                })}
                <button class="icon-btn" title="Close (Esc)" aria-label="Close" on:click=move |_| panel.close()><Icon name="x"/></button>
            </header>
            {locked.then(|| view! {
                <div class="notice"><Icon name="lock"/>"This record has been processed and is read-only. Use the actions below to continue."</div>
            })}
            {credit.map(|text| view! { <div class="notice"><Icon name="alert"/>{text}</div> })}
            {approval.map(|text| view! { <div class="notice"><Icon name="check-circle"/>{text}</div> })}
            <div class="drawer-body">
                <div class="form-grid">{form}{custom_form}</div>
                {extra}
                {(!is_new).then(|| view! { <super::history::History kind=kind id=id/> })}
            </div>
            <footer class="drawer-foot">
                <div class="foot-left">{act_buttons}</div>
                <div class="foot-right">
                    {deletable.then(|| view! {
                        <button class="btn ghost danger" aria-label="Delete" on:click=delete><Icon name="trash"/><span class="hide-sm">"Delete"</span></button>
                    })}
                    {(!read_only).then(|| view! {
                        <button class="btn primary" on:click=save disabled=move || st.busy.get()>
                            <Icon name="check"/><span>{if is_new { "Create" } else { "Save" }}</span>
                        </button>
                    })}
                </div>
            </footer>
        </aside>
    }
}

fn do_act(panel: Panel, act: ActKind) {
    let Panel { st, open, base, id, .. } = panel;
    // These reload the panel when they are done.
    let reloads = !matches!(
        act,
        ActKind::Run(_) | ActKind::Print { .. } | ActKind::Payslip(_) | ActKind::Open { .. } | ActKind::New { .. } | ActKind::SendDocument { .. }
    );
    if reloads && !panel.saved_first() {
        return;
    }
    match act {
        ActKind::Run(cmd) => panel.run(cmd),
        ActKind::Confirm { cmd, title, message, confirm } => st.modal.set(Some(Modal::Confirm {
            title,
            message,
            confirm,
            cmd,
            base,
            danger: false,
            then: Some(Arc::new(move || panel.reload(id))),
        })),
        ActKind::Payment { direction, doc_id, number, amount } => st.modal.set(Some(Modal::Payment {
            direction,
            doc_id,
            number,
            open: amount,
            base,
            refresh: Some(open),
        })),
        ActKind::Password { user_id, name } => st.modal.set(Some(Modal::Password { user_id, name, base, refresh: Some(open) })),
        ActKind::Print { kind, id } => st.modal.set(Some(Modal::PrintDoc { kind, id })),
        ActKind::Payslip(id) => st.modal.set(Some(Modal::Payslip { id })),
        ActKind::Open { kind, id } => panel.go_to(kind, id, None),
        ActKind::New { kind, prefill } => panel.go_to(kind, 0, Some(prefill)),
        ActKind::Email { candidate } => st.modal.set(Some(Modal::Email { candidate_id: candidate, base, refresh: Some(open) })),
        ActKind::Reject { candidate, name } => {
            st.modal.set(Some(Modal::Reject { candidate_id: candidate, name, base, refresh: Some(open) }))
        }
        ActKind::Feedback { interview } => st.modal.set(Some(Modal::Feedback { interview_id: interview, base, refresh: Some(open) })),
        ActKind::SendDocument { doc, id } => st.modal.set(Some(Modal::SendDocument { doc, id })),
    }
}
