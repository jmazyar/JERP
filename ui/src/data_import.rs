//! Bringing data over from a previous system: a template to fill in, the
//! file checked row by row (a dry run: nothing changes yet), then all rows
//! imported at once. The engine reads and checks everything (see
//! `jerp_core::import`); this is only the dialog around it.

use jerp_core::{read_csv, Command, CsvTable, ImportKind, ImportReport, RowAction, RowResult, MAX_IMPORT_ROWS};
use leptos::prelude::*;

use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// Rows shown in the preview, those with errors first.
const SHOWN: usize = 200;

/// The import dialog, opened on `kind`. The user can switch to anything else
/// their role may import.
pub fn import_view(kind: ImportKind) -> AnyView {
    let st = use_app();
    let role = st.user.with_untracked(|u| u.as_ref().map(|u| u.role));
    let kinds: Vec<ImportKind> = ImportKind::ALL.into_iter().filter(|k| role.is_some_and(|r| k.allowed(r))).collect();
    let current = RwSignal::new(kind);
    let table: RwSignal<Option<CsvTable>> = RwSignal::new(None);
    let file_name = RwSignal::new(String::new());
    let report: RwSignal<Option<ImportReport>> = RwSignal::new(None);
    let date = RwSignal::new(api::today());

    // The command for the file on screen.
    let command = move |dry_run: bool| -> Option<Command> {
        let what = current.get_untracked();
        let on = if what.uses_date() { date.get_untracked() } else { String::new() };
        table.with_untracked(|t| {
            t.as_ref().map(|t| Command::ImportRecords {
                kind: what,
                columns: t.columns.clone(),
                rows: t.rows.clone(),
                decimal_comma: t.decimal_comma,
                date: on,
                dry_run,
            })
        })
    };

    // Check every row: the engine says what it would do and changes nothing.
    let check = move || {
        let _ = report.try_set(None);
        if let Some(cmd) = command(true) {
            st.run(cmd, move |out| {
                let _ = report.try_set(out.import);
            });
        }
    };

    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        input.set_value("");
        let name = file.name();
        leptos::task::spawn_local(async move {
            let text = match api::read_file(file).await {
                Ok(text) => text,
                Err(e) => return st.toast(false, e),
            };
            match read_csv(&text) {
                Err(e) => st.toast(false, e),
                Ok(t) if t.filled() > MAX_IMPORT_ROWS => st.toast(
                    false,
                    format!(
                        "The file has {} rows; JERP imports up to {MAX_IMPORT_ROWS} rows at a time. Split it into smaller files and import them one after the other.",
                        t.filled()
                    ),
                ),
                // The dialog may have been closed in the meantime.
                Ok(t) => {
                    if file_name.try_set(name).is_none() && table.try_set(Some(t)).is_none() {
                        check();
                    }
                }
            }
        });
    };

    let template = move |_| {
        let Some(role) = role else { return };
        let what = current.get_untracked();
        let header: Vec<String> = what.template(role).into_iter().map(fmt::csv_text).collect();
        let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
        let csv = fmt::csv(&header, std::iter::empty::<Vec<String>>(), semicolon);
        st.save_file(format!("jerp-{}-template.csv", what.slug()), csv, "text/csv");
    };

    let import = move |_| {
        if let Some(cmd) = command(false) {
            st.run(cmd, move |_| st.modal.set(None));
        }
    };

    let choose = move |ev: leptos::ev::Event| {
        if let Some(k) = ImportKind::from_slug(&event_target_value(&ev)) {
            current.set(k);
            table.set(None);
            report.set(None);
        }
    };
    let options = kinds
        .iter()
        .map(|k| view! { <option value=k.slug() selected={*k == kind}>{k.label()}</option> })
        .collect_view();
    let chooser = (kinds.len() > 1).then(move || {
        view! {
            <label class="field">
                <span class="label">"What to import"</span>
                <select on:change=choose>{options}</select>
            </label>
        }
    });

    let date_field = move || {
        current.get().uses_date().then(move || {
            let label = if current.get_untracked() == ImportKind::Products { "Opening stock as of" } else { "Balances as of" };
            view! {
                <label class="field">
                    <span class="label">{label}</span>
                    <input type="date" prop:value=move || date.get() on:change=move |ev| {
                        date.set(event_target_value(&ev));
                        if table.with_untracked(Option::is_some) {
                            check();
                        }
                    }/>
                </label>
            }
        })
    };

    let file_info = move || {
        table.with(|t| {
            t.as_ref().map(|t| {
                let separator = match t.separator {
                    ';' => "semicolons",
                    '\t' => "tabs",
                    _ => "commas",
                };
                let decimal = if t.decimal_comma { "decimal comma" } else { "decimal point" };
                format!("{} · {} · {separator} · {decimal}", file_name.get(), fmt::count(t.filled(), "row", "rows"))
            })
        })
    };

    let ready = move || report.with(|r| r.as_ref().is_some_and(ImportReport::ready));
    let import_label = move || {
        report.with(|r| match r {
            Some(r) if r.ready() => format!("Import {}", fmt::count(r.created + r.updated, "row", "rows")),
            _ => "Import".to_string(),
        })
    };

    view! {
        <div class="modal-body">
            <div class="modal-icon"><Icon name="upload"/></div>
            <h3>"Import data"</h3>
            {chooser}
            <p class="muted">{move || current.get().hint()}</p>
            <div class="import-actions">
                <button type="button" class="btn ghost" on:click=template>
                    <Icon name="download"/><span>"Download template"</span>
                </button>
                <label class="btn ghost">
                    <Icon name="file"/><span>"Choose CSV file"</span>
                    <input type="file" accept=".csv,.txt,text/csv" class="hidden" on:change=pick/>
                </label>
            </div>
            {date_field}
            <p class="muted">{file_info}</p>
            {move || report.with(|r| r.as_ref().map(report_view))}
        </div>
        <div class="modal-foot">
            <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
            <button type="button" class="btn primary" disabled=move || st.busy.get() || !ready() on:click=import>
                <Icon name="check"/><span>{import_label}</span>
            </button>
        </div>
    }
    .into_any()
}

/// The badge of a row's status.
fn status(action: RowAction) -> (&'static str, &'static str) {
    match action {
        RowAction::Create => ("badge blue", "New"),
        RowAction::Update => ("badge amber", "Update"),
        RowAction::Unchanged => ("badge gray", "Up to date"),
        RowAction::Error => ("badge red", "Error"),
    }
}

/// What the dry run found: the counts, the columns read and left out, and
/// every row (errors first).
fn report_view(r: &ImportReport) -> AnyView {
    let mut rows: Vec<&RowResult> = r.rows.iter().collect();
    rows.sort_by_key(|x| (x.action != RowAction::Error, x.row));
    let more = rows.len().saturating_sub(SHOWN);
    let body = rows
        .into_iter()
        .take(SHOWN)
        .map(|x| {
            let (class, text) = status(x.action);
            view! {
                <tr>
                    <td class="num">{x.row.to_string()}</td>
                    <td><span class=class>{text}</span></td>
                    <td>{x.title.clone()}</td>
                    <td class="muted">{x.message.clone()}</td>
                </tr>
            }
        })
        .collect_view();
    let read: Vec<String> = r
        .columns
        .iter()
        .filter(|c| !c.field.is_empty())
        .map(|c| if c.column == c.field { c.field.clone() } else { format!("{} → {}", c.column, c.field) })
        .collect();
    let left_out: Vec<String> = r.columns.iter().filter(|c| c.field.is_empty()).map(|c| format!("{} ({})", c.column, c.note)).collect();
    let summary = format!("{} new · {} to update · {} up to date · {} with errors", r.created, r.updated, r.unchanged, r.errors);
    let errors = (r.errors > 0).then(|| {
        view! {
            <div class="notice flush">
                <Icon name="alert"/>
                "Correct the rows with errors in your file and choose it again. Nothing is imported while a row has an error."
            </div>
        }
    });
    let notes = r.notes.iter().map(|n| view! { <div class="notice flush info"><Icon name="info"/>{n.clone()}</div> }).collect_view();
    let left_out = (!left_out.is_empty()).then(|| view! { <p class="muted">"Left out: " {left_out.join(", ")}</p> });
    let more = (more > 0).then(|| view! { <p class="muted">{format!("{more} more rows are not shown.")}</p> });
    view! {
        <p><strong>{summary}</strong></p>
        {errors}
        {notes}
        <p class="muted">"Read: " {read.join(", ")}</p>
        {left_out}
        <div class="table-wrap import-preview">
            <table class="table">
                <thead><tr><th class="num">"Row"</th><th>"Status"</th><th>"Record"</th><th>"Details"</th></tr></thead>
                <tbody>{body}</tbody>
            </table>
        </div>
        {more}
    }
    .into_any()
}
