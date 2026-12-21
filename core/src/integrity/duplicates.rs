//! Suspected duplicates: partners and people entered twice, document numbers
//! used twice, vendor bills entered twice.

use std::collections::HashMap;

use super::{AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::records::Record;

pub(super) const AREA: &str = "Duplicate records";

const LEGAL_FORMS: &[&str] = &["gmbh", "ag", "kg", "ltd", "limited", "inc", "llc", "plc", "sa", "sarl", "bv", "co", "corp", "company", "ug", "ohg", "se"];

/// A name reduced to letters and digits, without legal forms.
pub(super) fn norm_name(s: &str) -> String {
    let words: Vec<String> = s
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut keep: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
    while keep.len() > 1 && keep.last().is_some_and(|w| LEGAL_FORMS.contains(w)) {
        keep.pop();
    }
    keep.concat()
}

fn norm_email(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Report every record that shares a key with an earlier one.
fn groups<'a, T: Record + 'a>(
    r: &mut AreaReport,
    items: impl Iterator<Item = (&'a T, String)>,
    severity: Severity,
    what: &str,
    fix: &str,
) {
    let mut first: HashMap<String, &T> = HashMap::new();
    for (rec, key) in items {
        if key.is_empty() {
            continue;
        }
        match first.get(&key) {
            Some(f) => {
                let mut finding = Finding::new(severity, AREA, format!("{} has the same {what} as {} — possibly entered twice.", rec.title(), f.title()))
                    .on(rec)
                    .values(format!("a {what} of its own"), f.title())
                    .fix(fix);
                if crate::customers::MERGEABLE.contains(&T::KIND) {
                    finding.duplicate_of = Some(f.id());
                }
                r.add(finding)
            }
            None => {
                first.insert(key, rec);
            }
        }
    }
}

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    r.checked = db.customers.len()
        + db.vendors.len()
        + db.contacts.len()
        + db.leads.len()
        + db.employees.len()
        + db.invoices.len()
        + db.bills.len()
        + db.journal_entries.len();
    let merge = "Check both records; if they are the same, merge them: everything of the duplicate moves to the record kept.";

    groups(&mut r, db.customers.iter().map(|c| (c, norm_name(&c.name))), Severity::Info, "name", merge);
    groups(&mut r, db.customers.iter().map(|c| (c, norm_email(&c.email))), Severity::Warning, "e-mail address", merge);
    groups(&mut r, db.vendors.iter().map(|v| (v, norm_name(&v.name))), Severity::Info, "name", merge);
    groups(&mut r, db.vendors.iter().map(|v| (v, norm_email(&v.email))), Severity::Warning, "e-mail address", merge);
    groups(
        &mut r,
        db.contacts.iter().map(|c| (c, format!("{}|{}", c.customer_id.unwrap_or(0), norm_name(&c.full_name())))).map(|(c, k)| if k.ends_with('|') { (c, String::new()) } else { (c, k) }),
        Severity::Info,
        "name at the same account",
        merge,
    );
    groups(&mut r, db.contacts.iter().map(|c| (c, norm_email(&c.email))), Severity::Warning, "e-mail address", merge);
    let open_leads = || db.leads.iter().filter(|l| l.status != LeadStatus::Converted && l.anonymized_on.is_empty());
    groups(&mut r, open_leads().map(|l| (l, norm_email(&l.email))), Severity::Info, "e-mail address", merge);
    groups(&mut r, db.employees.iter().map(|e| (e, norm_name(&e.full_name()))), Severity::Info, "name", "Check whether this is the same person; if so, terminate the duplicate record.");
    groups(&mut r, db.employees.iter().map(|e| (e, norm_email(&e.email))), Severity::Warning, "e-mail address", "Check whether this is the same person; if so, terminate the duplicate record.");
    groups(&mut r, db.employees.iter().map(|e| (e, e.employee_no.trim().to_string())), Severity::Warning, "employee number", "Give one of the employees a new employee number.");

    let renumber = "Report it: document numbers must be unique. Do not delete either document; cancel the wrong one (credit note) if it was issued in error.";
    groups(&mut r, db.invoices.iter().map(|i| (i, i.number.trim().to_string())), Severity::Warning, "invoice number", renumber);
    groups(&mut r, db.bills.iter().map(|b| (b, b.number.trim().to_string())), Severity::Warning, "bill number", renumber);
    // Credit notes: those that cancelled an invoice and those of returns share one sequence.
    let mut credit_notes: HashMap<String, String> = HashMap::new();
    for (number, owner) in db
        .invoices
        .iter()
        .map(|i| (i.credit_note.trim(), format!("cancelled invoice {}", i.number)))
        .chain(db.return_orders.iter().map(|x| (x.credit_number.trim(), format!("return {}", x.number))))
        .filter(|(n, _)| !n.is_empty())
    {
        if let Some(first) = credit_notes.insert(number.to_string(), owner.clone()) {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("Credit note number {number} is used twice: by {first} and by {owner}."))
                    .labelled(format!("Credit note {number}"))
                    .values("a number of its own", first)
                    .fix(renumber),
            );
        }
    }
    // Posted documents always have a number (drafts get theirs when posted).
    for i in db.invoices.iter().filter(|i| i.status != InvoiceStatus::Draft && i.number.trim().is_empty()) {
        r.add(Finding::new(Severity::Warning, AREA, format!("Posted invoice #{} has no number.", i.id)).on(i).fix("Report it: a posted invoice needs its number for the customer and the tax office."));
    }
    for b in db.bills.iter().filter(|b| b.status != InvoiceStatus::Draft && b.number.trim().is_empty()) {
        r.add(Finding::new(Severity::Warning, AREA, format!("Posted bill #{} has no number.", b.id)).on(b).fix("Report it: a posted bill needs its number to be found in the books."));
    }
    groups(&mut r, db.journal_entries.iter().map(|j| (j, j.number.trim().to_string())), Severity::Warning, "entry number", renumber);
    groups(
        &mut r,
        db.bills.iter().filter(|b| b.status != InvoiceStatus::Cancelled).map(|b| {
            let v = b.vendor_reference.trim().to_lowercase();
            (b, if v.is_empty() { v } else { format!("{}|{v}", b.vendor_id.unwrap_or(0)) })
        }),
        Severity::Warning,
        "vendor and vendor reference",
        "The vendor's invoice may have been entered twice: cancel the duplicate bill (ask the vendor for a credit note if it was paid twice).",
    );
    r
}
