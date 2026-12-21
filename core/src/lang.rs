//! Languages of the documents and e-mails a customer gets: printed quotes,
//! order confirmations, invoices, credit notes, delivery notes and payment
//! reminders, with dates and amounts written the way the language does.
//!
//! The texts are kept in a small table per language, by their English text.
//! To add a language: add it to [`LANGUAGES`], give it a table like [`DE`]
//! and its date and number style in [`date`] and [`money`]. A text missing
//! from a table stays English.

use crate::automation::DocMail;

/// The languages documents can be written in: `(code, name)`.
pub const LANGUAGES: &[(&str, &str)] = &[("en", "English"), ("de", "Deutsch")];

/// The name of a language code (`de` → `Deutsch`), if JERP knows it.
pub fn language_name(code: &str) -> Option<&'static str> {
    let c = code.trim().to_lowercase();
    LANGUAGES.iter().find(|(k, _)| *k == c).map(|(_, n)| *n)
}

/// A known language code, or `en`.
pub fn code(s: &str) -> &'static str {
    let c = s.trim().to_lowercase();
    LANGUAGES.iter().find(|(k, _)| *k == c).map_or("en", |(k, _)| *k)
}

/// German texts of documents, by their English text.
const DE: &[(&str, &str)] = &[
    ("Quotation", "Angebot"),
    ("Order confirmation", "Auftragsbestätigung"),
    ("Invoice", "Rechnung"),
    ("Credit note", "Gutschrift"),
    ("Payment reminder", "Zahlungserinnerung"),
    ("Second reminder", "Zweite Mahnung"),
    ("Final notice", "Letzte Mahnung"),
    ("Return authorisation", "Rücksendebestätigung"),
    ("Delivery note", "Lieferschein"),
    ("Bill to", "Rechnungsadresse"),
    ("Ship to", "Lieferadresse"),
    ("Customer", "Kunde"),
    ("Customer no.", "Kundennummer"),
    ("Your reference", "Ihre Referenz"),
    ("Your contact", "Ihr Ansprechpartner"),
    ("Attention", "z. Hd."),
    ("Date", "Datum"),
    ("Due date", "Fällig am"),
    ("Delivery", "Lieferung"),
    ("Delivery date", "Lieferdatum"),
    ("Delivery / service date", "Liefer-/Leistungsdatum"),
    ("Service period", "Leistungszeitraum"),
    ("Valid until", "Gültig bis"),
    ("Reason", "Grund"),
    ("Buyer reference", "Käuferreferenz"),
    ("Description", "Beschreibung"),
    ("Qty", "Menge"),
    ("Unit price", "Einzelpreis"),
    ("Discount", "Rabatt"),
    ("Tax", "USt."),
    ("Amount", "Betrag"),
    ("Subtotal", "Zwischensumme"),
    ("Total", "Gesamtbetrag"),
    ("Paid", "Bezahlt"),
    ("Amount due", "Offener Betrag"),
    ("VAT ID", "USt-IdNr."),
    ("Page", "Seite"),
    ("Version", "Version"),
];

/// The text in `lang` (English when the table has none).
pub fn tr(lang: &str, text: &'static str) -> &'static str {
    match code(lang) {
        "de" => DE.iter().find(|(en, _)| *en == text).map_or(text, |(_, t)| *t),
        _ => text,
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A date as the language writes it: `13 Dec 2026`, `13.12.2026`.
pub fn date(lang: &str, iso: &str) -> String {
    let parts: Vec<&str> = iso.get(..10).unwrap_or(iso).split('-').collect();
    if parts.len() != 3 {
        return iso.to_string();
    }
    let m: usize = parts[1].parse().unwrap_or(0);
    let d: u32 = parts[2].parse().unwrap_or(0);
    if m == 0 || m > 12 {
        return iso.to_string();
    }
    match code(lang) {
        "de" => format!("{d:02}.{m:02}.{}", parts[0]),
        _ => format!("{d} {} {}", MONTHS[m - 1], parts[0]),
    }
}

/// Digits grouped by thousands: `1,234.50` (English) or `1.234,50` (German).
pub fn number(lang: &str, x: f64, decimals: usize) -> String {
    let (thousands, point) = match code(lang) {
        "de" => ('.', ','),
        _ => (',', '.'),
    };
    let s = format!("{:.*}", decimals, x.abs());
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s.clone(), None),
    };
    let mut out = String::new();
    let n = int.len();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(thousands);
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push(point);
        out.push_str(&f);
    }
    if x < 0.0 && (x.abs() * 10f64.powi(decimals as i32)).round() > 0.0 {
        format!("-{out}")
    } else {
        out
    }
}

fn symbol(currency: &str) -> &'static str {
    match currency {
        "EUR" => "€",
        "USD" | "CAD" | "AUD" => "$",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "INR" => "₹",
        "TRY" => "₺",
        "IRR" => "﷼",
        _ => "",
    }
}

/// An amount as the language writes it: `€1,234.50`, `1.234,50 €`.
pub fn money(lang: &str, x: f64, currency: &str) -> String {
    let sym = symbol(currency);
    let sign = if x < -0.004 { "−" } else { "" };
    let body = number(lang, x.abs(), 2);
    let unit = if sym.is_empty() { currency } else { sym };
    match code(lang) {
        "de" => format!("{sign}{body} {unit}"),
        _ if sym.is_empty() => format!("{sign}{body} {currency}"),
        _ => format!("{sign}{sym}{body}"),
    }
}

/// A quantity without needless decimals: `3`, `2.5` (`2,5`).
pub fn quantity(lang: &str, x: f64) -> String {
    if (x - x.round()).abs() < 1e-9 {
        number(lang, x, 0)
    } else {
        let s = format!("{x:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if code(lang) == "de" { s.replace('.', ",") } else { s.to_string() }
    }
}

/// The payment terms printed on an invoice.
pub fn payment_terms(lang: &str, days: i64, due: &str) -> String {
    match (code(lang), days) {
        ("de", d) if d <= 0 => "Zahlbar sofort ohne Abzug.".into(),
        ("de", d) => format!("Zahlbar innerhalb von {d} Tagen ohne Abzug, bis zum {}.", date(lang, due)),
        (_, d) if d <= 0 => "Payable immediately without deduction.".into(),
        (_, d) => format!("Payable within {d} days without deduction, by {}.", date(lang, due)),
    }
}

/// Where to pay an invoice.
pub fn bank_details(lang: &str, iban: &str, bic: &str, number: &str) -> String {
    let bic = if bic.trim().is_empty() { String::new() } else { format!(" · BIC {}", bic.trim()) };
    match code(lang) {
        "de" => format!("Bitte überweisen Sie auf IBAN {}{bic} unter Angabe von {number}.", iban.trim()),
        _ => format!("Please transfer to IBAN {}{bic}, quoting {number}.", iban.trim()),
    }
}

/// The letter of a payment reminder (level 1, 2, 3 and more).
pub fn reminder_letter(lang: &str, level: u64, due: &str, open: &str) -> String {
    match (code(lang), level) {
        ("de", 1) => format!(
            "Laut unseren Unterlagen war der unten stehende Betrag am {} fällig und ist noch nicht bezahlt. Vielleicht ist Ihnen das entgangen — bitte überweisen Sie {open} innerhalb von 7 Tagen. Falls Sie bereits bezahlt haben, betrachten Sie dieses Schreiben bitte als gegenstandslos.",
            date(lang, due)
        ),
        ("de", 2) => format!("Trotz unserer Erinnerung ist der Betrag von {open} noch offen. Bitte zahlen Sie innerhalb von 7 Tagen, um weitere Schritte zu vermeiden."),
        ("de", _) => format!("Dies ist unsere letzte Mahnung. Geht der Betrag von {open} nicht innerhalb von 5 Tagen ein, übergeben wir die Forderung dem Inkasso."),
        (_, 1) => format!(
            "Our records show that the amount below was due on {} and has not been paid yet. Perhaps this has been overlooked — please transfer {open} within 7 days. If you have already paid, please ignore this letter.",
            date(lang, due)
        ),
        (_, 2) => format!("Despite our earlier reminder, {open} is still outstanding. Please pay within 7 days to avoid further steps."),
        _ => format!("This is our final notice. Unless {open} is received within 5 days we will hand the matter over for collection."),
    }
}

/// What a credit note refers to.
pub fn credit_reference(lang: &str, what: CreditOf<'_>) -> String {
    match (code(lang), what) {
        ("de", CreditOf::Cancels { invoice, date: d }) => format!("Storniert die Rechnung {invoice} vom {} vollständig.", date(lang, d)),
        ("de", CreditOf::Return { invoice: Some(i), ret }) => format!("Gutschrift zur Rechnung {i} (Rücksendung {ret})."),
        ("de", CreditOf::Return { invoice: None, ret }) => format!("Gutschrift zur Rücksendung {ret}."),
        (_, CreditOf::Cancels { invoice, date: d }) => format!("Cancels invoice {invoice} of {} in full.", date(lang, d)),
        (_, CreditOf::Return { invoice: Some(i), ret }) => format!("Credit for invoice {i} (return {ret})."),
        (_, CreditOf::Return { invoice: None, ret }) => format!("Credit for return {ret}."),
    }
}

/// What a credit note credits, for [`credit_reference`].
#[derive(Debug, Clone, Copy)]
pub enum CreditOf<'a> {
    /// A posted invoice cancelled in full.
    Cancels { invoice: &'a str, date: &'a str },
    /// A customer return, of an invoice or without one.
    Return { invoice: Option<&'a str>, ret: &'a str },
}

/// The standard e-mail text of a document in a language other than
/// English, if JERP has one (`(subject, body)`, with the placeholders of
/// [`DocMail::default_template`]).
pub fn default_mail_template(doc: DocMail, lang: &str) -> Option<(&'static str, &'static str)> {
    if code(lang) != "de" {
        return None;
    }
    Some(match doc {
        DocMail::Quote => (
            "Angebot {number} von {company}",
            "Guten Tag {name},\n\nvielen Dank für Ihr Interesse. Anbei erhalten Sie unser Angebot {number} vom {date} über {total}.\n\nWir freuen uns auf Ihre Rückmeldung.\n\nMit freundlichen Grüßen\n{sender}\n{company}",
        ),
        DocMail::Order => (
            "Auftragsbestätigung {number}",
            "Guten Tag {name},\n\nvielen Dank für Ihren Auftrag. Wir bestätigen den Auftrag {number} vom {date} über {total}. Der geplante Liefertermin ist der {delivery_date}.\n\nMit freundlichen Grüßen\n{sender}\n{company}",
        ),
        DocMail::Invoice => (
            "Rechnung {number} von {company}",
            "Guten Tag {name},\n\nanbei erhalten Sie die Rechnung {number} vom {date}. Der Betrag von {total} ist fällig am {due_date}.\n\nVielen Dank für Ihren Auftrag.\n\nMit freundlichen Grüßen\n{sender}\n{company}",
        ),
        DocMail::CreditNote => (
            "Gutschrift {credit_note} zur Rechnung {number}",
            "Guten Tag {name},\n\nanbei erhalten Sie die Gutschrift {credit_note}. Sie storniert die Rechnung {number} vollständig ({total}).\n\nMit freundlichen Grüßen\n{sender}\n{company}",
        ),
        DocMail::Reminder => (
            "Zahlungserinnerung: Rechnung {number}",
            "Guten Tag {name},\n\nlaut unseren Unterlagen war die Rechnung {number} vom {date} über {total} am {due_date} fällig. Offen sind noch {open_amount}.\n\nFalls Sie inzwischen bezahlt haben, betrachten Sie diese Nachricht bitte als gegenstandslos. Andernfalls bitten wir Sie, den offenen Betrag in den nächsten Tagen zu überweisen.\n\nMit freundlichen Grüßen\n{sender}\n{company}",
        ),
        DocMail::PurchaseOrder => (
            "Bestellung {number} von {company}",
            "Guten Tag {name},\n\nanbei erhalten Sie unsere Bestellung {number} vom {date}. Wir erwarten die Lieferung bis zum {delivery_date}.\n\nBitte bestätigen Sie die Bestellung.\n\nMit freundlichen Grüßen\n{sender}\n{company}",
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        assert_eq!(code("DE"), "de");
        assert_eq!(code("fr"), "en");
        assert_eq!(tr("de", "Invoice"), "Rechnung");
        assert_eq!(tr("en", "Invoice"), "Invoice");
        assert_eq!(tr("de", "Something new"), "Something new");
        assert_eq!(date("en", "2026-12-03"), "3 Dec 2026");
        assert_eq!(date("de", "2026-12-03"), "03.12.2026");
        assert_eq!(money("en", 1234.5, "EUR"), "€1,234.50");
        assert_eq!(money("de", 1234.5, "EUR"), "1.234,50 €");
        assert_eq!(money("de", -3.0, "CHF"), "−3,00 CHF");
        assert_eq!(quantity("de", 2.5), "2,5");
        assert!(default_mail_template(DocMail::Invoice, "de").is_some());
        assert!(default_mail_template(DocMail::Invoice, "en").is_none());
    }
}
