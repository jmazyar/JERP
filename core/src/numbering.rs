//! Document numbers of invoices, credit notes and bills.
//!
//! A draft has no number yet. Its number is given when it is posted (a credit
//! note: when it is issued), from a sequence per type of document, and per
//! year when the company's sequences restart yearly. A command either
//! completes or is taken back as a whole, counters included, so the numbers
//! have no gaps. The format comes from the company settings.

use crate::db::Database;
use crate::model::*;

/// A sequence of document numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocSeq {
    Invoice,
    CreditNote,
    Bill,
    VendorCredit,
    /// Requests for quotation, numbered when first sent (a fixed format).
    Rfq,
}

impl DocSeq {
    fn key(self) -> &'static str {
        match self {
            DocSeq::Invoice => "Invoice",
            DocSeq::CreditNote => "CreditNote",
            DocSeq::Bill => "Bill",
            DocSeq::VendorCredit => "VendorCredit",
            DocSeq::Rfq => "Rfq",
        }
    }

    fn default_format(self) -> &'static str {
        match self {
            DocSeq::Invoice => DEFAULT_INVOICE_NUMBER,
            DocSeq::CreditNote => DEFAULT_CREDIT_NOTE_NUMBER,
            DocSeq::Bill => DEFAULT_BILL_NUMBER,
            DocSeq::VendorCredit => DEFAULT_VENDOR_CREDIT_NUMBER,
            DocSeq::Rfq => crate::rfq::DEFAULT_RFQ_NUMBER,
        }
    }

    fn format(self, s: &Settings) -> &str {
        let f = match self {
            DocSeq::Invoice => &s.invoice_number_format,
            DocSeq::CreditNote => &s.credit_note_number_format,
            DocSeq::Bill => &s.bill_number_format,
            DocSeq::VendorCredit => &s.vendor_credit_number_format,
            DocSeq::Rfq => return self.default_format(),
        };
        if f.trim().is_empty() {
            self.default_format()
        } else {
            f.trim()
        }
    }
}

/// A number made from `format` for a document dated `date` (`YYYY-MM-DD`).
pub fn format_number(format: &str, date: &str, seq: u64) -> String {
    let year = date.get(..4).filter(|y| y.bytes().all(|b| b.is_ascii_digit())).unwrap_or("0000");
    let month = date.get(5..7).filter(|m| m.bytes().all(|b| b.is_ascii_digit())).unwrap_or("00");
    let mut out = String::new();
    let mut rest = format;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(end) = after.find('}') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let token = &after[1..end];
        match token {
            "YYYY" => out.push_str(year),
            "YY" => out.push_str(&year[2..]),
            "MM" => out.push_str(month),
            "seq" => out.push_str(&seq.to_string()),
            t if t.starts_with("seq:") => {
                // At most 12 digits: a typing error must not make huge numbers.
                let width = t[4..].trim().parse::<usize>().unwrap_or(1).clamp(1, 12);
                out.push_str(&format!("{seq:0width$}"));
            }
            _ => out.push_str(&after[..=end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Why a number format cannot be used, if it cannot.
pub fn check_number_format(label: &str, format: &str) -> Result<(), String> {
    let f = format.trim();
    if f.is_empty() {
        return Ok(()); // the standard format
    }
    if format_number(f, "2026-01-01", 1) == format_number(f, "2026-01-01", 2) {
        return Err(format!("The {label} number format needs {{seq}} (or {{seq:5}} for 00001), so that every number is different"));
    }
    if f.chars().count() > 40 {
        return Err(format!("The {label} number format is too long (40 characters at most)"));
    }
    Ok(())
}

impl Database {
    /// Is `number` already used by a document of this sequence's kind?
    fn number_taken(&self, seq: DocSeq, number: &str) -> bool {
        match seq {
            DocSeq::Invoice => self.invoices.iter().any(|i| i.number == number),
            DocSeq::CreditNote => {
                self.invoices.iter().any(|i| i.credit_note == number) || self.return_orders.iter().any(|r| r.credit_number == number)
            }
            DocSeq::Bill | DocSeq::VendorCredit => self.bills.iter().any(|b| b.number == number),
            DocSeq::Rfq => self.rfqs.iter().any(|r| r.number == number),
        }
    }

    /// The next number of a sequence for a document dated `date`, counted.
    /// A number already in use (from a previous system, or a format changed
    /// back) is passed over.
    pub(crate) fn next_doc_number(&mut self, seq: DocSeq, date: &str) -> String {
        let year = date.get(..4).unwrap_or("0000").to_string();
        let key = if self.settings.numbers_restart_yearly { format!("seq:{}:{year}", seq.key()) } else { format!("seq:{}", seq.key()) };
        let mut format = seq.format(&self.settings).to_string();
        if format_number(&format, date, 1) == format_number(&format, date, 2) {
            // A format without a working {seq} (from an old backup, say)
            // would give one number again and again.
            format.push_str("-{seq}");
        }
        let mut n = self.next_ids.get(&key).copied().unwrap_or(0);
        loop {
            n += 1;
            let number = format_number(&format, date, n);
            if !self.number_taken(seq, &number) {
                self.next_ids.insert(key, n);
                return number;
            }
        }
    }

    /// The number a document of this sequence would get next (for the
    /// settings page), without counting it.
    pub fn preview_doc_number(&self, seq: DocSeq, date: &str) -> String {
        let mut copy = Database { settings: self.settings.clone(), next_ids: self.next_ids.clone(), ..Default::default() };
        copy.next_doc_number(seq, date)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_number("INV-{YYYY}-{seq:5}", "2026-12-13", 42), "INV-2026-00042");
        assert_eq!(format_number("{YY}{MM}/{seq}", "2027-01-05", 7), "2701/7");
        assert_eq!(format_number("R{seq:3}{unknown}", "", 1234), "R1234{unknown}");
        assert_eq!(format_number("open {seq", "2026-01-01", 1), "open {seq");
        assert!(check_number_format("invoice", "INV-{YYYY}").is_err());
        assert!(check_number_format("invoice", "").is_ok());
    }

    #[test]
    fn sequences_have_no_gaps_and_skip_numbers_in_use() {
        let mut db = Database::default();
        assert_eq!(db.next_doc_number(DocSeq::Invoice, "2026-03-01"), "INV-2026-00001");
        db.invoices.push(Invoice { id: 1, number: "INV-2026-00002".into(), ..Default::default() });
        assert_eq!(db.next_doc_number(DocSeq::Invoice, "2026-03-02"), "INV-2026-00003");
        assert_eq!(db.next_doc_number(DocSeq::Invoice, "2027-01-02"), "INV-2027-00001", "a new year starts again");
        db.settings.numbers_restart_yearly = false;
        db.settings.credit_note_number_format = "C{seq}".into();
        assert_eq!(db.next_doc_number(DocSeq::CreditNote, "2026-03-02"), "C1");
        assert_eq!(db.preview_doc_number(DocSeq::CreditNote, "2027-03-02"), "C2");
        assert_eq!(db.next_doc_number(DocSeq::CreditNote, "2027-03-02"), "C2", "the preview did not count");
    }
}
