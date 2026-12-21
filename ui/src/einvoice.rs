//! Incoming e-invoices: a vendor's XML file (XRechnung, ZUGFeRD / Factur-X
//! XML, Peppol UBL) read into a draft bill, with the file attached to it.

use jerp_core::{files, Command, DocCategory, EntityKind, NewFile};
use leptos::prelude::*;

use crate::api;
use crate::icons::Icon;
use crate::state::AppState;

/// The button on the bills list.
pub fn import_button(st: AppState) -> impl IntoView {
    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        input.set_value("");
        let name = file.name();
        leptos::task::spawn_local(async move {
            let limits = api::upload_limits().await;
            let size = file.size() as u64;
            if size > limits.per_file {
                st.toast(false, format!("{name} is {}: files may be up to {}", files::size_text(size), files::size_text(limits.per_file)));
                return;
            }
            match api::read_bytes(&file).await {
                Ok(bytes) => import(st, name, bytes),
                Err(e) => st.toast(false, e),
            }
        });
    };
    view! {
        <label class="btn ghost file-btn" title="Read a vendor's e-invoice (XRechnung, ZUGFeRD / Factur-X XML or Peppol UBL) into a draft bill">
            <Icon name="inbox"/>
            <span class="hide-sm">"Import e-invoice"</span>
            <input type="file" accept=".xml" disabled=move || st.busy.get() on:change=pick/>
        </label>
    }
}

/// Create the vendor (if it is new) and the draft bill, then attach the file.
fn import(st: AppState, name: String, bytes: Vec<u8>) {
    let Ok(xml) = std::str::from_utf8(&bytes) else {
        return st.toast(false, format!("{name} is not an XML e-invoice"));
    };
    let got = st.db.with_untracked(|d| d.bill_from_einvoice(xml));
    let imp = match got {
        Ok(i) => i,
        Err(e) => return st.toast(false, format!("{name}: {e}")),
    };
    let file_name = if name.to_lowercase().ends_with(".xml") { name } else { format!("{name}.xml") };
    // A file the document store does not take is not attached; the bill is still made.
    let attach = files::file_type(&file_name, &bytes).is_ok();
    let (bill, new_vendor, warnings, summary) = (imp.bill, imp.new_vendor, imp.warnings, imp.summary);
    let save_bill = move |vendor: Option<u64>| {
        let mut bill = bill;
        if vendor.is_some() {
            bill.vendor_id = vendor;
        }
        let record = match serde_json::to_value(&bill) {
            Ok(v) => v,
            Err(e) => return st.toast(false, e.to_string()),
        };
        st.run(Command::Save { kind: EntityKind::Bill, record }, move |o| {
            let Some(id) = o.id else { return };
            if attach {
                let file = NewFile { name: file_name, category: DocCategory::Receipt, ..NewFile::default() };
                st.run_files(None, Command::Attach { kind: EntityKind::Bill, id, file }, vec![bytes], |_| {});
            }
            let mut text = format!("Draft bill created from {summary}. Check it, then post it.");
            for w in &warnings {
                text.push(' ');
                text.push_str(w);
            }
            st.toast(warnings.is_empty(), text);
            st.open(EntityKind::Bill, id);
        });
    };
    match new_vendor {
        Some(v) => {
            let record = match serde_json::to_value(&v) {
                Ok(r) => r,
                Err(e) => return st.toast(false, e.to_string()),
            };
            st.run(Command::Save { kind: EntityKind::Vendor, record }, move |o| save_bill(o.id));
        }
        None => save_bill(None),
    }
}
