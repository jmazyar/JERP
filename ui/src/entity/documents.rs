//! The documents attached to a record (a CV, a signed contract, a scanned
//! bill): list, download, upload and delete, for every role that may.

use std::sync::Arc;

use jerp_core::files;
use jerp_core::{Command, Database, DocCategory, EntityKind, NewFile};
use leptos::prelude::*;

use super::drawer::Panel;
use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::Modal;

/// Records whose drawer has a Documents section.
pub(super) fn has_documents(kind: EntityKind) -> bool {
    use EntityKind as E;
    matches!(
        kind,
        E::Candidate
            | E::Employee
            | E::Invoice
            | E::Bill
            | E::PurchaseOrder
            | E::SalesOrder
            | E::Contract
            | E::Project
            | E::Customer
            | E::Vendor
            | E::ExpenseClaim
            | E::LeaveRequest
            | E::Offer
            | E::Asset
            | E::Employment
            | E::Termination
            | E::Training
    )
}

/// What a new document of a record usually is.
fn usual_category(kind: EntityKind) -> DocCategory {
    match kind {
        EntityKind::Candidate => DocCategory::Resume,
        EntityKind::Contract | EntityKind::Offer | EntityKind::Employment | EntityKind::Termination => DocCategory::Contract,
        EntityKind::Training => DocCategory::Certificate,
        EntityKind::Bill | EntityKind::ExpenseClaim => DocCategory::Receipt,
        _ => DocCategory::Other,
    }
}

/// The Documents section of a drawer.
pub(super) fn documents_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    let Some(user) = st.user.get_untracked() else {
        return ().into_any();
    };
    let seen = api::rev(); // the revision of the documents shown here
    let items = d.attachments_for(kind, id);
    let n = items.len();
    let may_add = d.may_attach(&user, kind, id);
    let rows = items
        .into_iter()
        .map(|a| {
            let by = d.user_by_name(&a.uploaded_by).map(|u| u.full_name.clone()).filter(|n| !n.is_empty()).unwrap_or(a.uploaded_by.clone());
            let meta = format!("{} · {} · {} · {by}", fmt::humanize(a.category.as_str()), files::size_text(a.size), fmt::date(&a.uploaded_on));
            let name = a.name.clone();
            let aid = a.id;
            // Documents of posted records stay with the books.
            let removable = d.may_delete_document(&user, a);
            let doc = a.clone();
            let download = move |_: leptos::ev::MouseEvent| {
                let doc = doc.clone();
                leptos::task::spawn_local(async move {
                    match api::download_document(&doc).await {
                        Ok(msg) => st.toast(true, msg),
                        Err(e) => st.toast(false, e),
                    }
                });
            };
            let label = format!("Download {name}");
            view! {
                <div class="doc-row">
                    <Icon name="file-text"/>
                    <div class="doc-name">
                        <button class="link-btn" title=label.clone() on:click=download.clone()>{name}</button>
                        <span class="muted small">{meta}</span>
                    </div>
                    <button class="icon-btn sm" title=label.clone() aria-label=label on:click=download>
                        <Icon name="download"/>
                    </button>
                    {removable.then(|| view! {
                        <button class="icon-btn sm" title="Delete document" aria-label="Delete document"
                            on:click=move |_| st.modal.set(Some(Modal::Confirm {
                                title: "Delete this document?".into(),
                                message: "The file is removed for everyone. This cannot be undone.".into(),
                                confirm: "Delete".into(),
                                cmd: Command::Delete { kind: EntityKind::Attachment, id: aid },
                                base: seen,
                                danger: true,
                                then: Some(Arc::new(move || panel.reload_related())),
                            }))>
                            <Icon name="trash"/>
                        </button>
                    })}
                </div>
            }
        })
        .collect_view();
    let empty = (n == 0).then(|| view! { <p class="muted small">"No documents yet."</p> });
    let upload = may_add.then(|| upload_view(panel));
    let note = api::documents_note().map(|t| view! { <p class="muted small">{t}</p> });
    view! {
        <section class="extra documents">
            <h4>"Documents"<span class="muted">{format!(" · {n}")}</span></h4>
            <div class="doc-list">{rows}</div>
            {empty}
            {upload}
            {note}
        </section>
    }
    .into_any()
}

/// Pick what the document is, then the file.
fn upload_view(panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    let category = RwSignal::new(usual_category(kind).as_str().to_string());
    let hint = RwSignal::new(files::FileLimits::default().hint());
    leptos::task::spawn_local(async move {
        let limits = api::upload_limits().await;
        let _ = hint.try_set(limits.hint());
    });
    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        input.set_value("");
        let name = file.name();
        let category = DocCategory::parse(&category.get_untracked()).unwrap_or_default();
        leptos::task::spawn_local(async move {
            let limits = api::upload_limits().await;
            let size = file.size() as u64;
            if size > limits.per_file {
                st.toast(false, format!("{name} is {}: files may be up to {}", files::size_text(size), files::size_text(limits.per_file)));
                return;
            }
            let bytes = match api::read_bytes(&file).await {
                Ok(b) => b,
                Err(e) => return st.toast(false, e),
            };
            if let Err(e) = files::file_type(&name, &bytes) {
                st.toast(false, e);
                return;
            }
            let cmd = Command::Attach { kind, id, file: NewFile { name, category, ..NewFile::default() } };
            st.run_files(None, cmd, vec![bytes], move |_| panel.reload_related());
        });
    };
    let options = DocCategory::ALL
        .iter()
        .map(|c| view! { <option value=*c selected=move || category.get() == *c>{fmt::humanize(c)}</option> })
        .collect_view();
    view! {
        <div class="doc-upload">
            <select aria-label="What the document is" on:change=move |ev| category.set(event_target_value(&ev))>
                {options}
            </select>
            <label class="btn ghost sm file-btn">
                <Icon name="upload"/><span>"Upload file"</span>
                <input type="file" accept=files::ACCEPT disabled=move || st.busy.get() on:change=pick/>
            </label>
        </div>
        <p class="muted small">{move || hint.get()}</p>
    }
    .into_any()
}
