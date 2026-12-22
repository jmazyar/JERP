//! Money in and out: bank statements (CAMT.053, MT940, CSV), matching them
//! to open invoices and bills, settling documents (with early-payment
//! discounts, write-offs and customer credit), reversing payments, vendor
//! payment runs (SEPA credit transfer, pain.001), customer direct debits
//! (SEPA direct debit, pain.008) and the dunning run.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::accounting::{AccountRole, CsvProfile, DunningLevel, ItemRest, LineRest, MatchRule, SettleItem};
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, SumExact};
use crate::ops::{parse_amount, split_csv};
use crate::payroll::{checked_bic, iban, sepa_company, sepa_text};
use crate::records::Hooks;
use crate::tax::{Part, TaxRole, TaxTag};
use crate::util::*;

/// The journal source of discounts and write-offs (their VAT corrections are
/// checked with the documents' VAT).
pub const DISCOUNT_SOURCE: &str = "Discounts";

// ───────────────────────────── statement files ─────────────────────────────

/// One transaction of a bank statement file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatementLine {
    pub date: String,
    pub value_date: String,
    /// Positive: money in.
    pub amount: f64,
    pub counterparty: String,
    pub iban: String,
    pub purpose: String,
    pub reference: String,
}

/// `&amp;` and the other XML entities in a text.
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The tags of an XML document without their namespace prefix (`<ns2:Ntry>`
/// becomes `<Ntry>`), so that files of every bank read alike.
fn strip_prefixes(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        let tag = &rest[..end];
        let (open, body) = match tag.strip_prefix("</") {
            Some(b) => ("</", b),
            None => ("<", &tag[1..]),
        };
        let name_end = body.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(body.len());
        let name = &body[..name_end];
        match name.rfind(':') {
            Some(c) if !name.starts_with('?') && !name.starts_with('!') => {
                out.push_str(open);
                out.push_str(&body[c + 1..]);
            }
            _ => out.push_str(tag),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The contents of each `<tag>…</tag>` in `xml`, in order.
fn blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        if !matches!(after.chars().next(), Some('>' | ' ' | '\t' | '\n' | '\r' | '/')) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        if after[..gt].ends_with('/') {
            out.push("");
            rest = &after[gt + 1..];
            continue;
        }
        let body = &after[gt + 1..];
        let Some(end) = body.find(&close) else { break };
        out.push(&body[..end]);
        rest = &body[end + close.len()..];
    }
    out
}

fn first<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    blocks(xml, tag).into_iter().next()
}

/// The text at a path of tags (`["BookgDt", "Dt"]`), trimmed; empty when missing.
fn text_at(xml: &str, path: &[&str]) -> String {
    let mut cur = xml;
    for tag in path {
        match first(cur, tag) {
            Some(x) => cur = x,
            None => return String::new(),
        }
    }
    unescape(cur.trim())
}

/// A date of a CAMT file: `<Dt>` or the date of `<DtTm>`.
fn camt_date(xml: &str, tag: &str) -> String {
    let Some(b) = first(xml, tag) else { return String::new() };
    let d = text_at(b, &["Dt"]);
    let d = if d.is_empty() { text_at(b, &["DtTm"]) } else { d };
    canonical_date(&d).unwrap_or_default()
}

/// The entries of a CAMT.053 bank statement (also a CAMT.052 report), and
/// the IBAN the statement is for. Pending entries are left out.
pub fn parse_camt053(xml: &str) -> Result<(String, Vec<StatementLine>), String> {
    let doc = strip_prefixes(xml);
    let mut statements = blocks(&doc, "Stmt");
    if statements.is_empty() {
        statements = blocks(&doc, "Rpt");
    }
    if statements.is_empty() {
        return Err("This is not a CAMT.053 bank statement: it has no <Stmt> element".into());
    }
    let mut account = String::new();
    let mut out = Vec::new();
    for stmt in statements {
        // One account per file: the lines of every statement go into the
        // bank account chosen for the import.
        let own = text_at(stmt, &["Acct", "Id", "IBAN"]);
        if account.is_empty() {
            account = own;
        } else if !own.is_empty() && plain_iban(&own) != plain_iban(&account) {
            return Err(format!("The file holds statements of the accounts {account} and {own}: import each account's statement on its own"));
        }
        for ntry in blocks(stmt, "Ntry") {
            let status = first(ntry, "Sts").unwrap_or("");
            if status.contains("PDNG") || status.contains("INFO") {
                continue;
            }
            let Some(amount) = text_at(ntry, &["Amt"]).parse::<f64>().ok().map(round2) else { continue };
            // The indicator is the side of this entry, also of a reversal
            // (`RvslInd`): a returned direct debit is a debit (DBIT).
            let credit = text_at(ntry, &["CdtDbtInd"]) == "CRDT";
            let date = match camt_date(ntry, "BookgDt") {
                d if d.is_empty() => camt_date(ntry, "ValDt"),
                d => d,
            };
            if date.is_empty() || amount == 0.0 {
                continue;
            }
            let tx = first(ntry, "TxDtls").unwrap_or(ntry);
            let parties = first(tx, "RltdPties").unwrap_or("");
            let (party, account_tag) = if credit { ("Dbtr", "DbtrAcct") } else { ("Cdtr", "CdtrAcct") };
            let counterparty = first(parties, party).map(|p| text_at(p, &["Nm"])).unwrap_or_default();
            let iban = first(parties, account_tag).map(|a| text_at(a, &["Id", "IBAN"])).unwrap_or_default();
            let mut purpose: Vec<String> = first(tx, "RmtInf").map(|r| blocks(r, "Ustrd").into_iter().map(|u| unescape(u.trim())).collect()).unwrap_or_default();
            let structured = first(tx, "RmtInf").map(|r| text_at(r, &["Strd", "CdtrRefInf", "Ref"])).unwrap_or_default();
            if !structured.is_empty() {
                purpose.push(structured);
            }
            if purpose.is_empty() {
                purpose.push(text_at(ntry, &["AddtlNtryInf"]));
            }
            let end_to_end = text_at(tx, &["Refs", "EndToEndId"]);
            let reference = if end_to_end.is_empty() || end_to_end == "NOTPROVIDED" { text_at(ntry, &["AcctSvcrRef"]) } else { end_to_end };
            out.push(StatementLine {
                date,
                value_date: camt_date(ntry, "ValDt"),
                amount: if credit { amount } else { -amount },
                counterparty,
                iban,
                purpose: purpose.join(" ").trim().to_string(),
                reference,
            });
        }
    }
    Ok((account, out))
}

/// The transactions of an MT940 statement, and the account it is for (an
/// IBAN, when the file gives one).
pub fn parse_mt940(text: &str) -> Result<(String, Vec<StatementLine>), String> {
    // Fields start with `:NN:` or `:NNA:` at the start of a line; the lines
    // after one belong to it.
    let mut fields: Vec<(String, String)> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(':') {
            if let Some(end) = rest.find(':') {
                let tag = &rest[..end];
                if (2..=3).contains(&tag.len()) && tag.chars().all(|c| c.is_ascii_alphanumeric()) {
                    fields.push((tag.to_string(), rest[end + 1..].to_string()));
                    continue;
                }
            }
        }
        if line.trim() == "-" || line.starts_with('{') {
            continue;
        }
        if let Some(last) = fields.last_mut() {
            last.1.push('\n');
            last.1.push_str(line);
        }
    }
    if !fields.iter().any(|(t, _)| t == "61") {
        return Err("This is not an MT940 statement: it has no :61: lines".into());
    }
    let mut account = String::new();
    let mut out: Vec<StatementLine> = Vec::new();
    let mut last_tag = String::new();
    for (tag, value) in &fields {
        match tag.as_str() {
            "25" => {
                let v = value.trim();
                if let Some(i) = iban(v) {
                    if !account.is_empty() && account != i {
                        return Err(format!("The file holds statements of the accounts {account} and {i}: import each account's statement on its own"));
                    }
                    account = i;
                }
            }
            "61" => {
                if let Some(l) = parse_61(value) {
                    out.push(l);
                }
            }
            "86" if last_tag == "61" => {
                if let Some(l) = out.last_mut() {
                    apply_86(l, value);
                }
            }
            _ => {}
        }
        last_tag = tag.clone();
    }
    Ok((account, out))
}

/// `:61:` – `YYMMDD[MMDD]C|D|RC|RD[funds code]amount N… reference//bank reference`.
fn parse_61(v: &str) -> Option<StatementLine> {
    let line = v.lines().next()?.trim();
    let b = line.as_bytes();
    if b.len() < 7 || !b[..6].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let date = canonical_date(&format!("20{}-{}-{}", &line[0..2], &line[2..4], &line[4..6]))?;
    let mut i = 6;
    if b.len() >= i + 4 && b[i..i + 4].iter().all(u8::is_ascii_digit) {
        i += 4;
    }
    let rest = line.get(i..)?;
    let (money_in, mark) = if rest.starts_with("RC") {
        (false, 2)
    } else if rest.starts_with("RD") {
        (true, 2)
    } else if rest.starts_with('C') {
        (true, 1)
    } else if rest.starts_with('D') {
        (false, 1)
    } else {
        return None;
    };
    i += mark;
    if b.get(i).is_some_and(u8::is_ascii_alphabetic) {
        i += 1; // the third letter of the currency
    }
    let start = i;
    while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b',') {
        i += 1;
    }
    let amount: f64 = line.get(start..i)?.replace(',', ".").parse().ok()?;
    // The transaction type (N + 3 characters), then the reference up to `//`.
    let reference = line.get(i + 4..).unwrap_or("").split("//").next().unwrap_or("").trim().to_string();
    Some(StatementLine {
        date,
        amount: if money_in { round2(amount) } else { -round2(amount) },
        reference: if reference.eq_ignore_ascii_case("NONREF") { String::new() } else { reference },
        ..Default::default()
    })
}

/// `:86:` – the purpose, structured with `?20`…`?29` (purpose), `?31`
/// (account), `?32`/`?33` (name) where the bank does so.
fn apply_86(l: &mut StatementLine, v: &str) {
    let joined: String = v.lines().map(str::trim_end).collect::<Vec<_>>().join("");
    let Some(start) = joined.find('?') else {
        l.purpose = joined.trim().to_string();
        return;
    };
    let (mut purpose, mut name) = (Vec::new(), Vec::new());
    for part in joined[start..].split('?').skip(1) {
        let (code, text) = (part.get(..2).unwrap_or(""), part.get(2..).unwrap_or(""));
        match code {
            "20" | "21" | "22" | "23" | "24" | "25" | "26" | "27" | "28" | "29" | "60" | "61" | "62" | "63" => purpose.push(text.to_string()),
            "32" | "33" => name.push(text.to_string()),
            "31" => {
                if let Some(i) = iban(text) {
                    l.iban = i;
                }
            }
            _ => {}
        }
    }
    l.purpose = purpose.join("").trim().to_string();
    l.counterparty = name.join("").trim().to_string();
}

/// A date of a CSV statement: `2026-12-01`, `20261201`, `01.12.2026`,
/// `01.12.26`, `01/12/2026` (day first) or `12/01/2026` (month first).
fn statement_date(s: &str, day_first: bool) -> Option<String> {
    let s = s.trim().trim_matches('"');
    if let Some(d) = canonical_date(s) {
        return Some(d);
    }
    if s.len() == 8 && s.bytes().all(|c| c.is_ascii_digit()) {
        return canonical_date(&format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]));
    }
    let parts: Vec<&str> = s.split(['.', '/', '-']).collect();
    if parts.len() != 3 {
        return None;
    }
    let year = match parts[2].trim() {
        y if y.len() == 2 => format!("20{y}"),
        y => y.to_string(),
    };
    let (day, month) = if day_first || s.contains('.') { (parts[0], parts[1]) } else { (parts[1], parts[0]) };
    canonical_date(&format!("{year}-{:0>2}-{:0>2}", month.trim(), day.trim()))
}

/// An amount of a CSV statement, written as the profile says.
fn statement_amount(s: &str, decimal_comma: bool) -> Option<f64> {
    // `-12,00`, `12,00-`, `(12,00)`, also with a currency: `EUR -12,00`.
    let signs: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '(' | ')')).collect();
    let negative = signs.ends_with('-') || signs.starts_with('-') || (signs.starts_with('(') && signs.ends_with(')'));
    let t: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',')).collect();
    if t.is_empty() {
        return None;
    }
    let t = if decimal_comma { t.replace('.', "").replace(',', ".") } else { t.replace(',', "") };
    let x: f64 = t.parse().ok()?;
    Some(round2(if negative { -x } else { x }))
}

/// The dunning level of a reminder at `level` (from 1): a reminder past the
/// company's last level (fewer levels set up since) is one of the last level,
/// for its letter as for its fee and interest.
fn dunning_level(levels: &[DunningLevel], level: u32) -> Option<&DunningLevel> {
    levels.get((level.max(1) as usize).min(levels.len()).max(1) - 1)
}

/// The cell in column `c` (from 1; 0: none).
fn cell(f: &[String], c: u32) -> &str {
    if c == 0 {
        return "";
    }
    f.get(c as usize - 1).map(String::as_str).unwrap_or("")
}

/// The transactions of a bank's CSV export, read with a column profile;
/// also how many lines could not be read (headers count).
pub fn parse_csv_statement(text: &str, p: &CsvProfile) -> (Vec<StatementLine>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    let fixed = match p.separator.trim() {
        ";" => Some(';'),
        "," => Some(','),
        "tab" | "\\t" | "\t" => Some('\t'),
        "|" => Some('|'),
        _ => None,
    };
    for (n, raw) in text.lines().enumerate() {
        if n < p.skip_lines as usize {
            continue;
        }
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        let sep = fixed.unwrap_or(if line.contains(';') {
            ';'
        } else if line.contains('\t') {
            '\t'
        } else {
            ','
        });
        let f = split_csv(line, sep);
        let Some(date) = statement_date(cell(&f, p.date_col), p.day_first) else {
            bad += 1;
            continue;
        };
        let amount = if p.amount_col > 0 {
            if p.name == CsvProfile::default().name {
                parse_amount(cell(&f, p.amount_col))
            } else {
                statement_amount(cell(&f, p.amount_col), p.decimal_comma)
            }
        } else {
            let debit = statement_amount(cell(&f, p.debit_col), p.decimal_comma).unwrap_or(0.0).abs();
            let credit = statement_amount(cell(&f, p.credit_col), p.decimal_comma).unwrap_or(0.0).abs();
            Some(round2(credit - debit))
        };
        let Some(amount) = amount.filter(|a| *a != 0.0) else {
            bad += 1;
            continue;
        };
        out.push(StatementLine {
            date,
            value_date: statement_date(cell(&f, p.value_date_col), p.day_first).unwrap_or_default(),
            amount,
            counterparty: cell(&f, p.name_col).to_string(),
            iban: iban(cell(&f, p.iban_col)).unwrap_or_default(),
            purpose: cell(&f, p.purpose_col).to_string(),
            reference: cell(&f, p.reference_col).to_string(),
        });
    }
    (out, bad)
}

// ───────────────────────────── matching ─────────────────────────────

/// An open invoice or bill a statement line could pay.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchSuggestion {
    pub invoice_id: Option<Id>,
    pub bill_id: Option<Id>,
    pub number: String,
    pub partner: String,
    pub due_date: String,
    pub open: f64,
    /// The early-payment discount allowed on the line's date.
    pub discount: f64,
    pub score: u32,
    /// Why it is suggested.
    pub reason: String,
    /// The document's currency when it is not the company's (`open` and
    /// `discount` are in it), and what is open in the line's currency: the
    /// company's at the rate of the line's date, or of a line of a bank
    /// account in another currency, the document's (then the same as `open`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub currency: String,
    #[serde(default)]
    pub open_company: f64,
}

/// An invoice or a bill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Doc {
    Invoice(Id),
    Bill(Id),
}

/// What settling needs to know of a document.
struct DocInfo {
    number: String,
    open: f64,
    incoming: bool,
    /// Of a document in another currency (booked at `rate` > 0): its
    /// currency, total, and booked values in the company's currency.
    currency: String,
    rate: f64,
    total: f64,
    company_total: f64,
    paid_company: f64,
}

impl DocInfo {
    /// The value in the company's currency that settling `amount` takes off
    /// the receivable or payable: the rest of the booked value when it
    /// settles all that is open, else its share.
    fn settled_value(&self, amount: f64) -> f64 {
        if same_amount(amount, self.open) {
            money::add(self.company_total, -self.paid_company)
        } else {
            money::prorate(self.company_total, amount, self.total)
        }
    }
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4).map(str::to_string).collect()
}

fn plain_iban(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_uppercase()
}

/// An id of a SEPA file (end-to-end id): at most 35 characters a bank
/// accepts, never empty.
fn sepa_id(s: &str) -> String {
    match sepa_text(s).chars().take(35).collect::<String>().trim() {
        "" => "NOTPROVIDED".to_string(),
        t => t.to_string(),
    }
}

/// The execution or collection date of a SEPA file, as `2026-12-31`.
fn sepa_date(d: &str, what: &str) -> Result<String, String> {
    canonical_date(d.trim()).ok_or_else(|| format!("Enter the {what} date of the payment file like 2026-12-31"))
}

/// A document chosen twice would be paid or collected twice.
fn no_twice(ids: &[Id], what: &str) -> Result<(), String> {
    match ids.iter().enumerate().find(|(i, id)| ids[..*i].contains(*id)) {
        Some((_, id)) => Err(format!("The same {what} (#{id}) is chosen twice")),
        None => Ok(()),
    }
}

/// A summary of a bank import.
#[derive(Default)]
struct ImportCount {
    added: usize,
    skipped: usize,
    bad: usize,
}

impl Database {
    // ───────────────────────── statement import ─────────────────────────

    pub(crate) fn import_statement(&mut self, ctx: &Ctx, bank: &str, format: StatementFormat, content: &str, profile: Option<CsvProfile>) -> Result<Outcome, String> {
        let key = self.bank_key(bank)?;
        let account = self.bank_account(&key);
        let (file_iban, lines, bad) = match format {
            StatementFormat::Camt053 => {
                let (iban, lines) = parse_camt053(content)?;
                (iban, lines, 0)
            }
            StatementFormat::Mt940 => {
                let (iban, lines) = parse_mt940(content)?;
                (iban, lines, 0)
            }
            StatementFormat::Csv => {
                let profile = profile
                    .or_else(|| self.settings.finance.csv_profiles.iter().find(|p| !account.csv_profile.is_empty() && p.name == account.csv_profile).cloned())
                    .unwrap_or_default();
                let (lines, bad) = parse_csv_statement(content, &profile);
                (String::new(), lines, bad)
            }
        };
        if !file_iban.is_empty() && !account.iban.trim().is_empty() && plain_iban(&file_iban) != plain_iban(&account.iban) {
            return Err(format!("This statement is for the account {file_iban}, but {} has the IBAN {}. Choose the right bank account.", account.label(), account.iban));
        }
        // Its amounts are in the account's currency: a file in another of the company's currencies is of another account.
        if let Some(c) = crate::fx_bank::statement_currency(format, content) {
            let own = self.currency_of(&account.currency).to_uppercase();
            if c != own && (!self.bank_currency(&key).is_empty() || self.settings.currencies.currencies.contains(&c)) {
                return Err(format!("This statement is in {c}, but {} is in {own}. Choose the bank account in {c}.", account.label()));
            }
        }
        let mut count = ImportCount { bad, ..Default::default() };
        // Lines imported before, counted (two equal lines in one file are two transactions).
        let same_key = |t: &BankTransaction| (t.date.clone(), money::cents(t.amount), t.reference.trim().to_string(), t.description.trim().to_string());
        let mut known: HashMap<_, usize> = HashMap::new();
        for t in self.bank_transactions.iter().filter(|t| self.same_bank(&t.bank_account, &key)) {
            *known.entry(same_key(t)).or_default() += 1;
        }
        let mut new_ids = Vec::new();
        for l in lines {
            let description = match (l.counterparty.trim(), l.purpose.trim()) {
                ("", "") => String::new(),
                ("", p) => p.to_string(),
                (c, "") => c.to_string(),
                (c, p) => format!("{c} · {p}"),
            };
            let t = BankTransaction {
                date: l.date,
                value_date: l.value_date,
                description,
                reference: l.reference.trim().to_string(),
                amount: l.amount,
                counterparty: l.counterparty.trim().to_string(),
                counterparty_iban: plain_iban(&l.iban),
                bank_account: key.clone(),
                ..Default::default()
            };
            if let Some(left) = known.get_mut(&same_key(&t)).filter(|n| **n > 0) {
                *left -= 1;
                count.skipped += 1;
                continue;
            }
            let mut t = t;
            // The same checks as a line entered by hand.
            t.check(self)?;
            new_ids.push(self.add(t));
            count.added += 1;
        }
        if count.added == 0 {
            return Err(if count.skipped > 0 { format!("All {} lines were imported before", count.skipped) } else { "No transactions found in the file".into() });
        }
        let matched = self.reconcile_all();
        let settled = if self.settings.finance.auto_match_open_items { self.auto_settle(ctx, &new_ids)? } else { 0 };
        let booked = self.apply_rules_to(&new_ids, true)?;
        let mut msg = format!("{} statement lines imported into {}, {matched} matched to payments", count.added, account.label());
        if settled > 0 {
            msg.push_str(&format!(", {settled} paid open invoices or bills"));
        }
        if booked > 0 {
            msg.push_str(&format!(", {booked} booked by matching rules"));
        }
        if count.skipped > 0 {
            msg.push_str(&format!(", {} duplicates skipped", count.skipped));
        }
        if count.bad > 0 {
            msg.push_str(&format!(", {} lines ignored", count.bad));
        }
        Ok(Outcome::new(msg, Some(EntityKind::BankTransaction), None))
    }

    /// Settle new lines that name exactly one open document and pay it
    /// exactly (or less its discount). Returns how many.
    fn auto_settle(&mut self, ctx: &Ctx, ids: &[Id]) -> Result<usize, String> {
        let mut n = 0;
        for &id in ids {
            if self.get::<BankTransaction>(id).is_none_or(|t| t.status != BankStatus::Unmatched) {
                continue;
            }
            let amount = self.get::<BankTransaction>(id).map_or(0.0, |t| t.amount.abs());
            let sure: Vec<MatchSuggestion> = self.open_item_suggestions(id).into_iter().filter(|s| s.score >= 80).collect();
            let [s] = sure.as_slice() else { continue };
            // A document in another currency: by a line of an account in that
            // currency, for exactly what is open (valued at the rate of the
            // line's date). From an account in the company's currency it is
            // settled by hand (what the bank booked, the exchange difference).
            let line_currency = self.get::<BankTransaction>(id).map(|t| self.bank_currency(&t.bank_account)).unwrap_or_default();
            if !s.currency.is_empty() && (!s.currency.eq_ignore_ascii_case(&line_currency) || !same_amount(amount, s.open)) {
                continue;
            }
            // A line of a closed period (or of closed receivables or
            // payables, or without the exchange rate of its date) is left to
            // settle by hand, without failing the import.
            let date = self.get::<BankTransaction>(id).map(|t| t.date.clone()).unwrap_or_default();
            if self.check_open(&date).is_err() || self.check_subledger_open(s.invoice_id.is_some(), &date).is_err() || self.rate_on(&line_currency, &date).is_err() {
                continue;
            }
            let exact = same_amount(amount, s.open);
            let less_discount = s.discount > 0.0 && same_amount(amount, s.open - s.discount);
            if !exact && !less_discount {
                continue;
            }
            let item = SettleItem { invoice_id: s.invoice_id, bill_id: s.bill_id, amount, rest: if less_discount { ItemRest::Discount } else { ItemRest::Open } };
            self.settle_bank_line(ctx, id, &[item], LineRest::None, "", "", None)?;
            n += 1;
        }
        Ok(n)
    }

    // ───────────────────────── matching rules ─────────────────────────

    /// The first matching rule for a statement line.
    pub fn rule_for(&self, t: &BankTransaction) -> Option<&MatchRule> {
        let text = format!("{} {} {}", t.description, t.reference, t.counterparty).to_lowercase();
        self.settings.finance.match_rules.iter().find(|r| {
            let direction = match r.direction.as_str() {
                "In" => t.amount > 0.0,
                "Out" => t.amount < 0.0,
                _ => true,
            };
            direction && !r.text.trim().is_empty() && text.contains(&r.text.trim().to_lowercase())
        })
    }

    /// Book open lines by the matching rules (`only_auto`: the rules marked
    /// to book by themselves). Returns how many.
    fn apply_rules_to(&mut self, ids: &[Id], only_auto: bool) -> Result<usize, String> {
        let mut n = 0;
        for &id in ids {
            let Some(t) = self.get::<BankTransaction>(id).filter(|t| t.status == BankStatus::Unmatched).cloned() else { continue };
            // Lines of a closed period are booked by hand (a later date).
            if self.check_open(&t.date).is_err() || self.bank_to_company(&t.bank_account, t.amount, &t.date).is_err() {
                continue;
            }
            let Some(rule) = self.rule_for(&t).filter(|r| r.auto || !only_auto).cloned() else { continue };
            let acc = self.code_acct(rule.account.trim())?;
            let je = self.book_line_amount(&t, t.amount, acc, &rule.tax_code)?;
            if let Some(x) = self.get_mut::<BankTransaction>(id) {
                x.status = BankStatus::Booked;
                x.account_id = Some(acc);
                x.journal_id = je;
            }
            n += 1;
        }
        Ok(n)
    }

    pub(crate) fn apply_match_rules(&mut self, only_auto: bool) -> Result<Outcome, String> {
        if self.settings.finance.match_rules.is_empty() {
            return Err("There are no matching rules yet. Add them in Company settings → Finance.".into());
        }
        let open: Vec<Id> = self.bank_transactions.iter().filter(|t| t.status == BankStatus::Unmatched).map(|t| t.id).collect();
        let n = self.apply_rules_to(&open, only_auto)?;
        if n == 0 {
            return Err("No open statement line matches a rule".into());
        }
        Ok(Outcome::new(format!("{n} statement lines booked by matching rules"), Some(EntityKind::BankTransaction), None))
    }

    /// Post `amount` of a statement line (positive: money in) against an
    /// account, with the VAT of `tax_code` split off.
    fn book_line_amount(&mut self, t: &BankTransaction, amount: f64, account: Id, tax_code: &str) -> Result<Option<Id>, String> {
        let bank = self.bank_ledger(&t.bank_account)?;
        if account == bank {
            return Err("Choose the counter account, not the bank account itself".into());
        }
        let acc = self.get::<Account>(account).cloned().ok_or("Account not found")?;
        if let Some(why) = self.manual_posting_refusal(&acc, false) {
            return Err(format!("{why} Money for an invoice or bill settles the invoice or bill instead."));
        }
        let money_in = amount > 0.0;
        // In the company's currency (a line of an account in another one at the rate of its date).
        let gross = self.bank_to_company(&t.bank_account, amount.abs(), &t.date)?;
        let mut parts = Vec::new();
        match self.tax_code(tax_code).cloned() {
            Some(code) if code.charged_rate() > 0.0 => {
                let net = money::prorate(gross, 100.0, 100.0 + code.charged_rate());
                let vat = round2(gross - net);
                let (vat_account, standard) = if money_in { (code.output_account.trim(), "2100") } else { (code.input_account.trim(), "1400") };
                let vat_acct = self.acct(if vat_account.is_empty() { standard } else { vat_account })?;
                let tag = |role| Some(TaxTag { code: code.code.clone(), role });
                let (base_role, vat_role) = if money_in { (TaxRole::SaleBase, TaxRole::SaleTax) } else { (TaxRole::PurchaseBase, TaxRole::Input) };
                let sign = if money_in { -1.0 } else { 1.0 };
                parts.push(Part { account, amount: sign * net, cost_center: None, project: None, tax: tag(base_role) });
                parts.push(Part { account: vat_acct, amount: sign * vat, cost_center: None, project: None, tax: tag(vat_role) });
            }
            _ => parts.push(Part::plain(account, if money_in { -gross } else { gross })),
        }
        parts.push(Part::plain(bank, if money_in { gross } else { -gross }));
        let source = if parts.iter().any(|p| p.tax.is_some()) { "Bank (VAT)" } else { "Bank" };
        let je = self.post_parts(&t.date, &t.description, source, &format!("BANK-{}", t.id), parts)?;
        self.tag_bank(je, &t.bank_account, round2(amount));
        Ok(je)
    }

    /// Open invoices and bills a statement line could pay, the likeliest first.
    pub fn open_item_suggestions(&self, line_id: Id) -> Vec<MatchSuggestion> {
        let Some(t) = self.get::<BankTransaction>(line_id) else { return Vec::new() };
        let text = format!("{} {} {}", t.description, t.reference, t.counterparty).to_lowercase();
        let compact: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
        let names = words(&t.counterparty);
        let line_iban = plain_iban(&t.counterparty_iban);
        let amount = t.amount.abs();
        // A line of an account in another currency pays documents in that one.
        let line_currency = self.bank_currency(&t.bank_account);
        let fits = |foreign: bool, currency: &str| line_currency.is_empty() || (foreign && currency.eq_ignore_ascii_case(&line_currency));
        let mentions = |number: &str| -> bool {
            let n = number.trim().to_lowercase();
            if n.len() < 3 {
                return false;
            }
            let c: String = n.chars().filter(|c| c.is_alphanumeric()).collect();
            text.contains(&n) || (c.len() >= 4 && compact.contains(&c))
        };
        let mut out: Vec<MatchSuggestion> = Vec::new();
        // `open` and `discount` in the company's currency; `near`: of a
        // document in another currency, whose value moves with the rate.
        let score = |number: &str, other_ref: &str, partner: &str, partner_iban: &str, open: f64, discount: f64, near: bool| -> (u32, Vec<&'static str>) {
            let mut s = 0;
            let mut why = Vec::new();
            if mentions(number) || (!other_ref.trim().is_empty() && mentions(other_ref)) {
                s += 50;
                why.push("number in the text");
            }
            if near && open > 0.0 && (amount - open).abs() <= open * 0.02 {
                s += 30;
                why.push("about the amount at today's rate");
            } else if same_amount(amount, open) {
                s += 30;
                why.push("same amount");
            } else if discount > 0.0 && same_amount(amount, open - discount) {
                s += 30;
                why.push("amount less discount");
            }
            if !line_iban.is_empty() && !partner_iban.is_empty() && plain_iban(partner_iban) == line_iban {
                s += 25;
                why.push("same IBAN");
            } else if !names.is_empty() && names.iter().any(|w| partner.to_lowercase().contains(w.as_str())) {
                s += 15;
                why.push("same name");
            }
            (s, why)
        };
        if t.amount > 0.0 {
            for inv in self.invoices.iter().filter(|i| i.open_amount() > 0.0 && fits(i.at_rate(), &i.currency)) {
                let customer = inv.customer_id.and_then(|c| self.get::<Customer>(c));
                let (name, iban) = customer.map(|c| (c.name.clone(), c.mandate_iban.clone())).unwrap_or_default();
                let discount = Self::invoice_discount(inv, &t.date).min(inv.open_amount());
                let foreign = inv.at_rate();
                let converts = foreign && line_currency.is_empty();
                let at = |x: f64| if converts { self.to_company(&inv.currency, 0.0, x, &t.date) } else { x };
                let open_company = at(inv.open_amount());
                let (s, why) = score(&inv.number, &inv.customer_reference, &name, &iban, open_company, at(discount), converts);
                if s > 0 {
                    out.push(MatchSuggestion {
                        invoice_id: Some(inv.id),
                        number: inv.number.clone(),
                        partner: name,
                        due_date: inv.due_date.clone(),
                        open: inv.open_amount(),
                        discount,
                        score: s,
                        reason: why.join(", "),
                        currency: if foreign { inv.currency.clone() } else { String::new() },
                        open_company,
                        ..Default::default()
                    });
                }
            }
        } else {
            for b in self.bills.iter().filter(|b| b.open_amount() > 0.0 && fits(b.at_rate(), &b.currency)) {
                let vendor = b.vendor_id.and_then(|v| self.get::<Vendor>(v));
                let (name, iban) = vendor.map(|v| (v.name.clone(), v.iban.clone())).unwrap_or_default();
                let discount = Self::bill_discount(b, &t.date).min(b.open_amount());
                let foreign = b.at_rate();
                let converts = foreign && line_currency.is_empty();
                let at = |x: f64| if converts { self.to_company(&b.currency, 0.0, x, &t.date) } else { x };
                let open_company = at(b.open_amount());
                let (s, why) = score(&b.number, &b.vendor_reference, &name, &iban, open_company, at(discount), converts);
                if s > 0 {
                    out.push(MatchSuggestion {
                        bill_id: Some(b.id),
                        number: b.number.clone(),
                        partner: name,
                        due_date: b.due_date.clone(),
                        open: b.open_amount(),
                        discount,
                        score: s,
                        reason: why.join(", "),
                        currency: if foreign { b.currency.clone() } else { String::new() },
                        open_company,
                        ..Default::default()
                    });
                }
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.due_date.cmp(&b.due_date)));
        out.truncate(12);
        out
    }

    // ───────────────────────── settling documents ─────────────────────────

    fn doc_info(&self, d: Doc) -> Result<DocInfo, String> {
        Ok(match d {
            Doc::Invoice(id) => {
                let i = self.get::<Invoice>(id).ok_or("Invoice not found")?;
                DocInfo {
                    number: i.title(),
                    open: i.open_amount(),
                    incoming: true,
                    currency: i.currency.clone(),
                    rate: i.exchange_rate,
                    total: i.total(),
                    company_total: i.total_company(),
                    paid_company: i.paid_company,
                }
            }
            Doc::Bill(id) => {
                let b = self.get::<Bill>(id).ok_or("Bill not found")?;
                if b.credit_note {
                    return Err(format!("{} is a vendor credit note: use it against bills or record the vendor's refund", b.title()));
                }
                DocInfo {
                    number: b.title(),
                    open: b.open_amount(),
                    incoming: false,
                    currency: b.currency.clone(),
                    rate: b.exchange_rate,
                    total: b.total(),
                    company_total: b.total_company(),
                    paid_company: b.paid_company,
                }
            }
        })
    }

    fn doc_of(invoice_id: Option<Id>, bill_id: Option<Id>) -> Result<Doc, String> {
        match (invoice_id, bill_id) {
            (Some(i), None) => Ok(Doc::Invoice(i)),
            (None, Some(b)) => Ok(Doc::Bill(b)),
            _ => Err("Choose an invoice or a bill".into()),
        }
    }

    /// The postings that settle `amount` of a document without money: an
    /// early-payment discount or a write-off, with the VAT corrected in the
    /// proportion of the document's lines.
    fn correction_parts(&mut self, d: Doc, amount: f64, kind: PaymentKind) -> Result<Vec<Part>, String> {
        let is_vat = |p: &Part| p.tax.as_ref().is_some_and(|t| matches!(t.role, TaxRole::SaleTax | TaxRole::Input | TaxRole::PurchaseDue));
        let (mut parts, target, control, sign) = match d {
            Doc::Invoice(id) => {
                let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
                let target = self.role_acct(if kind == PaymentKind::Discount { AccountRole::DiscountGranted } else { AccountRole::WriteOff })?;
                let total = inv.total();
                // The sale's postings (credits), taken back in proportion.
                let parts: Vec<Part> = self
                    .sale_parts(&inv.lines, inv.project_id)?
                    .into_iter()
                    .map(|p| {
                        let account = if is_vat(&p) { p.account } else { target };
                        Part { account, amount: money::prorate(-p.amount, amount, total), ..p }
                    })
                    .collect();
                (parts, target, self.acct("1100")?, 1.0)
            }
            Doc::Bill(id) => {
                let bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
                let target = self.role_acct(if kind == PaymentKind::Discount { AccountRole::DiscountReceived } else { AccountRole::Rounding })?;
                let total = bill.total();
                let fixed = if bill.purchase_order_id.is_some() { Some(self.acct("2050")?) } else { None };
                let parts: Vec<Part> = self
                    .purchase_parts(&bill.lines, fixed, bill.expense_account_id, bill.vendor_id)?
                    .into_iter()
                    .map(|p| {
                        let account = if is_vat(&p) { p.account } else { target };
                        Part { account, amount: -money::prorate(p.amount, amount, total), ..p }
                    })
                    .collect();
                (parts, target, self.acct("2000")?, -1.0)
            }
        };
        parts.retain(|p| money::cents(p.amount) != 0);
        // Rounding: the parts add up to the amount exactly; the cents go to
        // the largest part that is not VAT.
        let sum = money::sum(parts.iter().map(|p| p.amount));
        let diff = money::add(sign * amount, -sum);
        if money::cents(diff) != 0 {
            match parts.iter_mut().filter(|p| !is_vat(p)).max_by(|a, b| a.amount.abs().partial_cmp(&b.amount.abs()).unwrap_or(std::cmp::Ordering::Equal)) {
                Some(p) => p.amount = money::add(p.amount, diff),
                None => parts.push(Part::plain(target, diff)),
            }
        }
        parts.push(Part::plain(control, -sign * amount));
        Ok(parts)
    }

    /// Settle `amount` of an invoice or bill: with money from a bank
    /// account (`bank`), customer credit, a discount or a write-off. Returns
    /// the payment.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settle_document(&mut self, d: Doc, amount: f64, kind: PaymentKind, date: &str, bank: &str, reference: &str, method: &str) -> Result<Id, String> {
        self.settle_document_at(d, amount, None, kind, date, bank, reference, method)
    }

    /// The currency of a document when it is booked at a rate (another than
    /// the company's), else empty.
    pub(crate) fn doc_currency(&self, d: Doc) -> String {
        match d {
            Doc::Invoice(id) => self.get::<Invoice>(id).filter(|i| i.at_rate()).map(|i| i.currency.clone()),
            Doc::Bill(id) => self.get::<Bill>(id).filter(|b| b.at_rate()).map(|b| b.currency.clone()),
        }
        .unwrap_or_default()
    }

    /// The exchange difference a payment booked, for its message.
    pub(crate) fn fx_note(&self, payment: Id) -> String {
        let Some(p) = self.get::<Payment>(payment).filter(|p| !p.currency.is_empty()) else { return String::new() };
        let incoming = p.direction == PaymentDirection::Incoming;
        let diff = if incoming { money::add(p.amount_company, -p.settled_company) } else { money::add(p.settled_company, -p.amount_company) };
        let own = self.company_currency();
        match money::cents(diff) {
            0 => format!(" ({:.2} {own})", p.amount_company),
            c if c > 0 => format!(" ({:.2} {own}; exchange gain {diff:.2} {own})", p.amount_company),
            _ => format!(" ({:.2} {own}; exchange loss {:.2} {own})", p.amount_company, -diff),
        }
    }

    /// [`Self::settle_document`]; of a document in another currency with
    /// money (`Bank`), `company` is what the bank booked in the company's
    /// currency (none: `amount` at the rate of `date`). What it settles is
    /// taken off the receivable or payable at the value booked, and the
    /// difference is a realized exchange gain or loss. Customer credit
    /// (`Credit`) in the document's currency comes with `company`, the value
    /// it is booked at. A bank account in another currency pays documents in
    /// that currency only.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settle_document_at(
        &mut self,
        d: Doc,
        amount: f64,
        company: Option<f64>,
        kind: PaymentKind,
        date: &str,
        bank: &str,
        reference: &str,
        method: &str,
    ) -> Result<Id, String> {
        let amount = round2(amount);
        if amount <= 0.0 {
            return Err("Amount must be greater than zero".into());
        }
        let info = self.doc_info(d)?;
        if info.open <= 0.0 {
            return Err(format!("{} has no open amount (is it posted?)", info.number));
        }
        if amount > info.open + 0.005 {
            return Err(format!("{amount:.2} is more than the {:.2} open on {}", info.open, info.number));
        }
        self.check_subledger_open(info.incoming, date)?;
        let foreign = info.rate > 0.0;
        // Customer credit in the document's currency comes with its booked value.
        if foreign && kind == PaymentKind::Credit && company.is_none() {
            return Err(format!(
                "Customer credit is kept in {}: it cannot settle {}, which is in {}. Register the customer's payment instead",
                self.company_currency(),
                info.number,
                info.currency
            ));
        }
        let bank_key = if kind == PaymentKind::Bank { self.bank_key(bank)? } else { String::new() };
        // A bank account in another currency pays documents in its currency only.
        let bank_currency = self.bank_currency(&bank_key);
        if !bank_currency.is_empty() && !(foreign && info.currency.eq_ignore_ascii_case(&bank_currency)) {
            let doc = if foreign { info.currency.to_uppercase() } else { self.company_currency().to_string() };
            return Err(format!(
                "{} is in {doc}, but bank account {} is in {bank_currency}: it pays and receives documents in {bank_currency} only. Choose an account in {doc}",
                info.number,
                self.bank_account(&bank_key).label()
            ));
        }
        let control = if info.incoming { self.acct("1100")? } else { self.acct("2000")? };
        let (mut parts, source) = match kind {
            PaymentKind::Bank => {
                let b = self.bank_ledger(&bank_key)?;
                let p = if info.incoming { vec![Part::plain(b, amount), Part::plain(control, -amount)] } else { vec![Part::plain(control, amount), Part::plain(b, -amount)] };
                (p, "Payments")
            }
            PaymentKind::Credit => {
                if !info.incoming {
                    return Err("Customer credit settles invoices only".into());
                }
                let credits = self.role_acct(AccountRole::CustomerCredits)?;
                (vec![Part::plain(credits, amount), Part::plain(control, -amount)], "Payments")
            }
            PaymentKind::Discount | PaymentKind::WriteOff => (self.correction_parts(d, amount, kind)?, DISCOUNT_SOURCE),
        };
        // In another currency: the parts above are in the document's currency.
        let (mut amount_company, mut settled_company) = (0.0, 0.0);
        if foreign {
            settled_company = info.settled_value(amount);
            if matches!(kind, PaymentKind::Bank | PaymentKind::Credit) {
                amount_company = match company {
                    Some(c) if c.is_finite() && money::cents(c) > 0 => round2(c),
                    Some(_) if kind == PaymentKind::Credit => return Err(format!("{amount:.2} {} is too little to set against {}", info.currency, info.number)),
                    Some(_) => return Err(format!("Enter what the bank booked in {} (more than zero)", self.company_currency())),
                    None => {
                        let rate = self.rate_on(&info.currency, date).map_err(|_| {
                            format!(
                                "There is no exchange rate of {} for {date}: enter the amount the bank booked in {}, or add the rate in Company settings → Currencies",
                                info.currency,
                                self.company_currency()
                            )
                        })?;
                        money::convert(amount, rate)
                    }
                };
                // The money: the bank, or the customer's credit it was booked at.
                let b = if kind == PaymentKind::Bank { self.bank_ledger(&bank_key)? } else { self.role_acct(AccountRole::CustomerCredits)? };
                // Positive: a gain (more came in, or less went out, than booked).
                let diff = if info.incoming { money::add(amount_company, -settled_company) } else { money::add(settled_company, -amount_company) };
                parts = if info.incoming {
                    vec![Part::plain(b, amount_company), Part::plain(control, -settled_company)]
                } else {
                    vec![Part::plain(control, settled_company), Part::plain(b, -amount_company)]
                };
                if money::cents(diff) != 0 {
                    let fx = self.role_acct(if diff > 0.0 { AccountRole::FxGain } else { AccountRole::FxLoss })?;
                    parts.push(Part::plain(fx, -diff));
                }
            } else {
                // A discount or write-off takes back part of the document at its own rate.
                let value = if info.incoming { -settled_company } else { settled_company };
                crate::currency::convert_parts(&mut parts, info.rate, control, Some(value));
                amount_company = settled_company;
            }
        }
        let (invoice_id, bill_id) = match d {
            Doc::Invoice(i) => (Some(i), None),
            Doc::Bill(b) => (None, Some(b)),
        };
        let payment = Payment {
            date: date.to_string(),
            direction: if info.incoming { PaymentDirection::Incoming } else { PaymentDirection::Outgoing },
            invoice_id,
            bill_id,
            amount,
            method: method.to_string(),
            reference: reference.to_string(),
            kind,
            bank_account: bank_key.clone(),
            currency: if foreign { info.currency.clone() } else { String::new() },
            amount_company,
            settled_company,
            ..Default::default()
        };
        let pid = self.add(payment);
        let number = self.get::<Payment>(pid).map(|p| p.number.clone()).unwrap_or_default();
        let what = match kind {
            PaymentKind::Bank if info.incoming => "Customer payment for",
            PaymentKind::Bank => "Vendor payment for",
            PaymentKind::Credit => "Customer credit used for",
            PaymentKind::Discount => "Early-payment discount on",
            PaymentKind::WriteOff => "Written off of",
        };
        let je = self.post_parts(date, &format!("{what} {}", info.number), source, &number, parts)?;
        if foreign {
            self.tag_currency(je, control, &info.currency, if info.incoming { -amount } else { amount });
            if kind == PaymentKind::Credit {
                let credits = self.role_acct(AccountRole::CustomerCredits)?;
                self.tag_currency(je, credits, &info.currency, amount);
            }
        }
        // Money of an account in another currency (the document's).
        if kind == PaymentKind::Bank {
            self.tag_bank(je, &bank_key, if info.incoming { amount } else { -amount });
        }
        if let Some(p) = self.get_mut::<Payment>(pid) {
            p.journal_id = je;
        }
        self.add_paid(d, amount);
        if foreign {
            self.add_paid_company(d, settled_company);
        }
        Ok(pid)
    }

    /// Add to (or, negative, take from) the booked value settled of a
    /// document in another currency.
    fn add_paid_company(&mut self, d: Doc, value: f64) {
        match d {
            Doc::Invoice(id) => {
                if let Some(i) = self.get_mut::<Invoice>(id) {
                    i.paid_company = money::add(i.paid_company, value);
                }
            }
            Doc::Bill(id) => {
                if let Some(b) = self.get_mut::<Bill>(id) {
                    b.paid_company = money::add(b.paid_company, value);
                }
            }
        }
    }

    /// Add to (or, negative, take from) what was paid on a document.
    fn add_paid(&mut self, d: Doc, amount: f64) {
        let settle = |paid: &mut f64, status: &mut InvoiceStatus, total: f64| {
            *paid = round2(*paid + amount);
            *status = if money::cents(*paid) <= 0 {
                InvoiceStatus::Posted
            } else if same_amount(*paid, total) {
                InvoiceStatus::Paid
            } else {
                InvoiceStatus::Partial
            };
        };
        match d {
            Doc::Invoice(id) => {
                if let Some(i) = self.get_mut::<Invoice>(id) {
                    let total = i.total();
                    settle(&mut i.paid, &mut i.status, total);
                }
            }
            Doc::Bill(id) => {
                if let Some(b) = self.get_mut::<Bill>(id) {
                    let total = b.total();
                    settle(&mut b.paid, &mut b.status, total);
                }
            }
        }
    }

    /// May the user go beyond the write-off limit?
    fn manages(&self, ctx: &Ctx) -> bool {
        self.user_by_name(&ctx.user).is_some_and(|u| matches!(u.role, Role::Admin | Role::Manager))
    }

    /// Close what is left of a document after a payment on `date`: as
    /// discount (up to what the term allows, or the write-off limit) or
    /// written off (up to the limit; above it managers and administrators).
    fn close_rest(&mut self, ctx: &Ctx, d: Doc, rest: ItemRest, date: &str) -> Result<String, String> {
        let info = self.doc_info(d)?;
        let left = info.open;
        if rest == ItemRest::Open || left <= 0.0 {
            return Ok(String::new());
        }
        let limit = self.settings.finance.max_write_off;
        let allowed = match d {
            Doc::Invoice(id) => self.get::<Invoice>(id).map_or(0.0, |i| Self::invoice_discount(i, date)),
            Doc::Bill(id) => self.get::<Bill>(id).map_or(0.0, |b| Self::bill_discount(b, date)),
        };
        let (kind, cap) = match rest {
            ItemRest::Discount => (PaymentKind::Discount, allowed.max(limit)),
            _ => (PaymentKind::WriteOff, limit),
        };
        if left > cap + 0.005 && !self.manages(ctx) {
            return Err(format!(
                "{left:.2} left open on {} is more than may be {} without approval ({cap:.2}). A manager or administrator can do it, or leave it open.",
                info.number,
                if kind == PaymentKind::Discount { "given as discount" } else { "written off" }
            ));
        }
        let method = if kind == PaymentKind::Discount { "Discount" } else { "Write-off" };
        self.settle_document(d, left, kind, date, "", &info.number, method)?;
        Ok(format!("; {left:.2} {} on {}", if kind == PaymentKind::Discount { "discount" } else { "written off" }, info.number))
    }

    /// After a payment of a document on `date`: what is left is the
    /// early-payment discount exactly, so it is settled as discount (when the
    /// company settings say so).
    pub(crate) fn auto_discount_after(&mut self, d: Doc, date: &str) -> Result<String, String> {
        if !self.settings.finance.auto_discount {
            return Ok(String::new());
        }
        let (open, allowed) = match d {
            Doc::Invoice(id) => self.get::<Invoice>(id).map_or((0.0, 0.0), |i| (i.open_amount(), Self::invoice_discount(i, date))),
            Doc::Bill(id) => self.get::<Bill>(id).map_or((0.0, 0.0), |b| (b.open_amount(), Self::bill_discount(b, date))),
        };
        if open <= 0.0 || allowed <= 0.0 || !same_amount(open, allowed) {
            return Ok(String::new());
        }
        let number = self.doc_info(d)?.number;
        self.settle_document(d, open, PaymentKind::Discount, date, "", &number, "Discount")?;
        Ok(format!("; early-payment discount of {open:.2} booked"))
    }

    /// [`Database::register_payment`]'s check: a payment on a document in a
    /// closed sub-ledger, and the discount after it.
    pub(crate) fn after_registered_payment(&mut self, incoming: bool, doc_id: Id, date: &str) -> Result<String, String> {
        self.check_subledger_open(incoming, date)?;
        self.auto_discount_after(if incoming { Doc::Invoice(doc_id) } else { Doc::Bill(doc_id) }, date)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pay_document(
        &mut self,
        ctx: &Ctx,
        invoice_id: Option<Id>,
        bill_id: Option<Id>,
        amount: f64,
        amount_company: f64,
        date: &str,
        bank: &str,
        reference: &str,
        rest: ItemRest,
    ) -> Result<Outcome, String> {
        let d = Self::doc_of(invoice_id, bill_id)?;
        let date = match date.trim() {
            "" => ctx.today.clone(),
            x => canonical_date(x).ok_or_else(|| format!("'{x}' is not a valid payment date; enter it like 2026-12-31"))?,
        };
        let method = match self.bank_account(bank).kind {
            BankAccountKind::Cash => "Cash",
            BankAccountKind::Card => "Card",
            _ => "Bank transfer",
        };
        let number = self.doc_info(d)?.number;
        // What the bank booked in the company's currency: of an account in
        // it; an account in another currency is valued at the rate of the day.
        let company = (amount_company > 0.0 && self.bank_currency(bank).is_empty()).then_some(amount_company);
        let pid = self.settle_document_at(d, amount, company, PaymentKind::Bank, &date, bank, reference, method)?;
        let fx = self.fx_note(pid);
        let note = match rest {
            ItemRest::Open => self.auto_discount_after(d, &date)?,
            r => self.close_rest(ctx, d, r, &date)?,
        };
        let (kind, id) = match d {
            Doc::Invoice(i) => (EntityKind::Invoice, i),
            Doc::Bill(b) => (EntityKind::Bill, b),
        };
        Ok(Outcome::new(format!("Payment of {:.2} recorded for {number} ({}){fx}{note}", round2(amount), self.bank_account(bank).label()), Some(kind), Some(id)))
    }

    // ───────────────────────── settling statement lines ─────────────────────────

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settle_bank_line(
        &mut self,
        ctx: &Ctx,
        id: Id,
        items: &[SettleItem],
        rest: LineRest,
        account: &str,
        tax_code: &str,
        customer_id: Option<Id>,
    ) -> Result<Outcome, String> {
        let t = self.get::<BankTransaction>(id).cloned().ok_or("Statement line not found")?;
        if t.status != BankStatus::Unmatched {
            return Err("This line is already reconciled".into());
        }
        if items.is_empty() && rest == LineRest::None {
            return Err("Choose the invoices or bills the line pays, or what its amount is (bank fees, an account, customer credit, suspense)".into());
        }
        let reference = if t.reference.trim().is_empty() { format!("BANK-{id}") } else { t.reference.clone() };
        let mut payments = Vec::new();
        let mut explained = 0.0;
        let mut notes = String::new();
        // One payment is in one currency.
        let mut currencies: Vec<String> = Vec::new();
        for it in items {
            let c = self.doc_currency(Self::doc_of(it.invoice_id, it.bill_id)?);
            if !currencies.contains(&c) {
                currencies.push(c);
            }
        }
        if currencies.len() > 1 {
            let own = self.company_currency().to_string();
            let names: Vec<&str> = currencies.iter().map(|c| if c.is_empty() { own.as_str() } else { c.as_str() }).collect();
            return Err(format!("One payment cannot mix currencies ({}): settle the documents of each currency with a line of their own", names.join(", ")));
        }
        // The line is in the currency of its bank account.
        let line_currency = self.bank_currency(&t.bank_account);
        for (n, it) in items.iter().enumerate() {
            let d = Self::doc_of(it.invoice_id, it.bill_id)?;
            if items[..n].iter().any(|o| o.invoice_id == it.invoice_id && o.bill_id == it.bill_id) {
                return Err("A document is chosen twice".into());
            }
            let amount = round2(it.amount);
            let doc_currency = self.doc_currency(d);
            if amount > 0.0 && !doc_currency.is_empty() && line_currency.is_empty() {
                // In another currency, from an account in the company's: the
                // line's money settles what it is worth at the rate of the
                // line's date, all that is open when that is as much or more
                // (or when the rest is closed anyway, or there is no rate).
                let open = self.doc_info(d)?.open;
                let part = match self.rate_on(&doc_currency, &t.date) {
                    Ok(rate) if it.rest == ItemRest::Open && money::cents(amount) < money::cents(money::convert(open, rate)) => money::prorate(amount, 1.0, rate).min(open),
                    _ => open,
                };
                let pid = self.settle_document_at(d, part, Some(amount), PaymentKind::Bank, &t.date, &t.bank_account, &reference, "Bank transfer (statement)")?;
                notes.push_str(self.fx_note(pid).replacen(" (", "; ", 1).trim_end_matches(')'));
                payments.push(pid);
                explained = money::add(explained, if matches!(d, Doc::Invoice(_)) { amount } else { -amount });
            } else if amount > 0.0 {
                payments.push(self.settle_document(d, amount, PaymentKind::Bank, &t.date, &t.bank_account, &reference, "Bank transfer (statement)")?);
                explained = money::add(explained, if matches!(d, Doc::Invoice(_)) { amount } else { -amount });
            } else if it.rest == ItemRest::Open {
                return Err("Enter the amount of the line that pays each document".into());
            }
            notes.push_str(&self.close_rest(ctx, d, it.rest, &t.date)?);
        }
        let diff = money::add(t.amount, -explained);
        let (mut journal, mut booked) = (None, None);
        if money::cents(diff) != 0 {
            match rest {
                LineRest::None => {
                    return Err(format!(
                        "The chosen documents come to {explained:.2}, the line to {:.2}: {diff:.2} is not explained. Change the amounts, or say what the rest is (bank fees, another account, customer credit, suspense).",
                        t.amount
                    ))
                }
                LineRest::Unapplied => {
                    if diff < 0.0 {
                        return Err("Only money that came in can be kept as customer credit".into());
                    }
                    let customer = customer_id.and_then(|c| self.get::<Customer>(c)).cloned().ok_or("Choose the customer the money is from")?;
                    payments.push(self.unapplied_payment(&t, diff, customer.id)?);
                    notes.push_str(&format!("; {diff:.2} kept as credit of {}", customer.name));
                }
                LineRest::Fees | LineRest::Account | LineRest::Suspense => {
                    let acc = match (rest, account.trim()) {
                        (LineRest::Suspense, _) => self.role_acct(AccountRole::Suspense)?,
                        (LineRest::Fees, "") => self.role_acct(AccountRole::BankCharges)?,
                        (LineRest::Account, "") => return Err("Choose the account for the rest of the line".into()),
                        (_, code) => self.code_acct(code)?,
                    };
                    journal = self.book_line_amount(&t, diff, acc, tax_code)?;
                    booked = Some(acc);
                    let a = self.get::<Account>(acc).map(|a| format!("{} {}", a.code, a.name)).unwrap_or_default();
                    notes.push_str(&format!("; {diff:.2} booked to {a}"));
                }
            }
        }
        if let Some(x) = self.get_mut::<BankTransaction>(id) {
            x.status = if payments.is_empty() { BankStatus::Booked } else { BankStatus::Matched };
            x.payment_id = payments.first().copied();
            x.payment_ids = if payments.len() > 1 { payments.clone() } else { Vec::new() };
            x.journal_id = journal;
            x.account_id = booked;
        }
        let what = match payments.len() {
            0 => "Line booked".to_string(),
            1 => "Line settled with 1 payment".to_string(),
            n => format!("Line settled with {n} payments"),
        };
        Ok(Outcome::new(format!("{what}{notes}"), Some(EntityKind::BankTransaction), Some(id)))
    }

    /// Money from a customer that is not for an invoice (yet): kept as the
    /// customer's credit (account 2150) until it is set against invoices or
    /// paid back. Money of an account in another currency is credit in that
    /// currency, booked at the rate of the line's date.
    fn unapplied_payment(&mut self, t: &BankTransaction, amount: f64, customer: Id) -> Result<Id, String> {
        self.check_subledger_open(true, &t.date)?;
        let bank = self.bank_ledger(&t.bank_account)?;
        let credits = self.role_acct(AccountRole::CustomerCredits)?;
        let currency = self.bank_currency(&t.bank_account);
        let value = self.bank_to_company(&t.bank_account, amount, &t.date)?;
        let pid = self.add(Payment {
            date: t.date.clone(),
            direction: PaymentDirection::Incoming,
            amount: round2(amount),
            method: "Bank transfer (unapplied)".into(),
            reference: if t.reference.is_empty() { t.description.clone() } else { t.reference.clone() },
            kind: PaymentKind::Bank,
            bank_account: t.bank_account.clone(),
            customer_id: Some(customer),
            amount_company: if currency.is_empty() { 0.0 } else { value },
            currency: currency.clone(),
            ..Default::default()
        });
        let number = self.get::<Payment>(pid).map(|p| p.number.clone()).unwrap_or_default();
        let name = self.title_of(EntityKind::Customer, customer);
        let je = self.post_je(&t.date, &format!("Unapplied payment · {name}"), "Payments", &number, vec![(bank, value, 0.0), (credits, 0.0, value)])?;
        self.tag_bank(je, &t.bank_account, round2(amount));
        self.tag_currency(je, credits, &currency, -round2(amount));
        if let Some(p) = self.get_mut::<Payment>(pid) {
            p.journal_id = je;
        }
        Ok(pid)
    }

    /// What is left of an unapplied customer payment.
    pub fn unapplied_left(p: &Payment) -> f64 {
        if p.invoice_id.is_some() || p.bill_id.is_some() || p.customer_id.is_none() || p.reverses_payment.is_some() || !p.settles() || !p.is_bank() || p.direction != PaymentDirection::Incoming {
            return 0.0;
        }
        round2(p.amount - p.applied)
    }

    /// Unapplied payments of a customer with something left.
    pub fn customer_credit_payments(&self, customer: Id) -> Vec<&Payment> {
        self.payments.iter().filter(|p| p.customer_id == Some(customer) && Self::unapplied_left(p) > 0.0).collect()
    }

    pub(crate) fn apply_customer_credit(&mut self, ctx: &Ctx, payment_id: Id, invoice_id: Id, amount: f64) -> Result<Outcome, String> {
        let p = self.get::<Payment>(payment_id).cloned().ok_or("Payment not found")?;
        let left = Self::unapplied_left(&p);
        if left <= 0.0 {
            return Err(format!("{} is not an unapplied customer payment with credit left", p.number));
        }
        let inv = self.get::<Invoice>(invoice_id).cloned().ok_or("Invoice not found")?;
        // Credit settles invoices in its own currency (the company's, or that of the account the money came into).
        let (credit_currency, invoice_currency) = (p.currency.trim().to_uppercase(), self.doc_currency(Doc::Invoice(invoice_id)).to_uppercase());
        if credit_currency != invoice_currency || (invoice_currency.is_empty() && self.is_foreign(&inv.currency)) {
            return Err(format!(
                "Invoice {} is in {}: customer credit in {} cannot settle it",
                inv.title(),
                self.currency_of(&inv.currency).to_uppercase(),
                self.currency_of(&credit_currency).to_uppercase()
            ));
        }
        if inv.customer_id != p.customer_id {
            return Err(format!("Invoice {} is of another customer", inv.title()));
        }
        let open = inv.open_amount();
        if open <= 0.0 {
            return Err(format!("Invoice {} has nothing open", inv.title()));
        }
        let amount = if amount <= 0.0 { left.min(open) } else { round2(amount) };
        if amount > left + 0.005 {
            return Err(format!("Only {left:.2} of {} is left", p.number));
        }
        // In another currency: the part of the value the credit is booked at.
        let value = (!credit_currency.is_empty()).then(|| money::add(crate::fx_bank::credit_value_used(&p, round2(p.applied + amount)), -crate::fx_bank::credit_value_used(&p, p.applied)));
        let pid = self.settle_document_at(Doc::Invoice(invoice_id), amount, value, PaymentKind::Credit, &ctx.today, "", &p.number, "Customer credit")?;
        let fx = if value.is_some() { self.fx_note(pid) } else { String::new() };
        if let Some(x) = self.get_mut::<Payment>(payment_id) {
            x.applied = round2(x.applied + amount);
        }
        Ok(Outcome::new(format!("{amount:.2} of {} set against invoice {}{fx}", p.number, inv.number), Some(EntityKind::Invoice), Some(invoice_id)))
    }

    // ───────────────────────── reversing and writing off ─────────────────────────

    pub(crate) fn reverse_payment(&mut self, ctx: &Ctx, id: Id, date: &str) -> Result<Outcome, String> {
        let p = self.get::<Payment>(id).cloned().ok_or("Payment not found")?;
        if p.reversed_by_payment.is_some() {
            return Err(format!("{} has already been reversed", p.number));
        }
        if p.reverses_payment.is_some() {
            return Err(format!("{} is itself a reversal", p.number));
        }
        if p.kind == PaymentKind::Credit {
            return Err(format!("{} set customer credit against an invoice: it cannot be reversed on its own", p.number));
        }
        if p.applied > 0.0 {
            return Err(format!("{:.2} of {} was already set against invoices", p.applied, p.number));
        }
        if p.invoice_id.is_none() && p.bill_id.is_none() && p.customer_id.is_none() {
            return Err(format!("{} is not for an invoice or bill: reverse its journal entry instead", p.number));
        }
        let date = match date.trim() {
            "" => ctx.today.clone(),
            x => canonical_date(x).ok_or_else(|| format!("'{x}' is not a valid date; enter it like 2026-12-31"))?,
        };
        if date < p.date {
            return Err(format!("A reversal cannot be dated before the payment ({})", p.date));
        }
        let je = p.journal_id.and_then(|j| self.get::<JournalEntry>(j)).cloned().ok_or_else(|| format!("{} has no journal entry", p.number))?;
        let incoming = p.direction == PaymentDirection::Incoming;
        self.check_subledger_open(p.bill_id.is_none(), &date)?;
        let lines: Vec<JournalLine> = je.lines.iter().map(|l| JournalLine { debit: l.credit, credit: l.debit, amount_currency: -l.amount_currency, ..l.clone() }).collect();
        let customer = p.customer_id.or_else(|| p.invoice_id.and_then(|i| self.get::<Invoice>(i)).and_then(|i| i.customer_id));
        let vendor = p.vendor_id.or_else(|| p.bill_id.and_then(|b| self.get::<Bill>(b)).and_then(|b| b.vendor_id));
        let rid = self.add(Payment {
            date: date.clone(),
            direction: if incoming { PaymentDirection::Outgoing } else { PaymentDirection::Incoming },
            amount: p.amount,
            method: "Reversal".into(),
            reference: p.number.clone(),
            kind: p.kind,
            bank_account: p.bank_account.clone(),
            customer_id: customer,
            vendor_id: vendor,
            reverses_payment: Some(p.id),
            currency: p.currency.clone(),
            amount_company: p.amount_company,
            settled_company: p.settled_company,
            ..Default::default()
        });
        let source = if je.source.is_empty() { "Payments".to_string() } else { je.source.clone() };
        let mirror = self.post_je_lines(&date, &format!("Reversal of payment {}", p.number), &source, &p.number, lines)?;
        if let Some(r) = self.get_mut::<Payment>(rid) {
            r.journal_id = mirror;
        }
        if let Some(x) = self.get_mut::<Payment>(id) {
            x.reversed_by_payment = Some(rid);
        }
        let line_note = self.reopen_statement_lines(id, &date)?;
        let doc = match (p.invoice_id, p.bill_id) {
            (Some(i), _) => Some(Doc::Invoice(i)),
            (None, Some(b)) => Some(Doc::Bill(b)),
            _ => None,
        };
        let msg = match doc {
            Some(d) => {
                self.add_paid(d, -p.amount);
                if !p.currency.is_empty() {
                    self.add_paid_company(d, -p.settled_company);
                }
                format!("{} reversed: {:.2} is open again on {}", p.number, p.amount, self.doc_info(d).map(|i| i.number).unwrap_or_default())
            }
            None => format!("{} reversed: {:.2} paid back", p.number, p.amount),
        };
        Ok(Outcome::new(format!("{msg}{line_note}"), Some(EntityKind::Payment), Some(id)))
    }

    /// After payment `id` was reversed: the statement lines it settled are
    /// open again (Unmatched, without links), to be settled anew, once none
    /// of their payments is left; an amount the line booked besides (bank
    /// fees, an account) is reversed with them. Returns a note for the user.
    fn reopen_statement_lines(&mut self, id: Id, date: &str) -> Result<String, String> {
        let lines: Vec<BankTransaction> = self
            .bank_transactions
            .iter()
            .filter(|t| t.status == BankStatus::Matched && (t.payment_id == Some(id) || t.payment_ids.contains(&id)))
            .cloned()
            .collect();
        let mut note = String::new();
        for t in lines {
            let left = t
                .payment_ids
                .iter()
                .copied()
                .chain(t.payment_id)
                .filter(|p| self.get::<Payment>(*p).is_some_and(|p| p.reversed_by_payment.is_none()))
                .count();
            if left > 0 {
                note = format!("; the statement line of {} stays settled until its other payments are reversed too", t.date);
                continue;
            }
            let reference = if t.reference.trim().is_empty() { format!("BANK-{}", t.id) } else { t.reference.clone() };
            self.reverse_je(t.journal_id, date, &format!("Reversal of statement line {reference}"))?;
            if let Some(x) = self.get_mut::<BankTransaction>(t.id) {
                x.status = BankStatus::Unmatched;
                x.payment_id = None;
                x.payment_ids = Vec::new();
                x.journal_id = None;
                x.account_id = None;
            }
            note = format!("; the statement line of {} is open again", t.date);
        }
        Ok(note)
    }

    pub(crate) fn write_off_invoice(&mut self, ctx: &Ctx, id: Id, date: &str, bad_debt: bool) -> Result<Outcome, String> {
        let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
        let open = inv.open_amount();
        if open <= 0.0 {
            return Err(format!("Invoice {} has nothing open", inv.title()));
        }
        let date = match date.trim() {
            "" => ctx.today.clone(),
            x => canonical_date(x).ok_or_else(|| format!("'{x}' is not a valid date; enter it like 2026-12-31"))?,
        };
        let limit = self.settings.finance.max_write_off;
        if open > limit + 0.005 && !self.manages(ctx) {
            return Err(format!("{open:.2} is more than may be written off without approval ({limit:.2}). A manager or administrator can write it off."));
        }
        if !bad_debt && same_amount(open, inv.total()) {
            return Err(format!("Nothing of invoice {} was paid: to write it off as a whole, choose bad debt", inv.number));
        }
        let method = if bad_debt { "Bad debt" } else { "Write-off" };
        self.settle_document(Doc::Invoice(id), open, PaymentKind::WriteOff, &date, "", &inv.number, method)?;
        Ok(Outcome::new(format!("{open:.2} of invoice {} written off, with the VAT corrected", inv.number), Some(EntityKind::Invoice), Some(id)))
    }

    // ───────────────────────── vendor payment run ─────────────────────────

    /// The bills to pay on `pay_date`: those due by `until`, and those whose
    /// discount ends by then (paid less the discount).
    pub fn payment_proposal(&self, pay_date: &str, until: &str) -> Vec<PaymentProposal> {
        let mut out: Vec<PaymentProposal> = self
            .bills
            .iter()
            .filter(|b| !b.credit_note && b.open_amount() > 0.0 && !b.payment_block && b.payment_run.is_empty())
            .filter_map(|b| {
                let discount = if same_amount(b.paid, 0.0) { Self::bill_discount(b, pay_date) } else { 0.0 };
                let discount_ends = [&b.early_until, &b.early2_until].into_iter().filter(|d| !d.is_empty() && d.as_str() >= pay_date).min().cloned().unwrap_or_default();
                let due = !b.due_date.is_empty() && b.due_date.as_str() <= until;
                let take_discount = discount > 0.0 && !discount_ends.is_empty() && discount_ends.as_str() <= until;
                if !due && !take_discount {
                    return None;
                }
                let vendor = b.vendor_id.and_then(|v| self.get::<Vendor>(v));
                let problem = match vendor {
                    None => "No vendor".to_string(),
                    // SEPA is in euros: a bill in euros, also of a company in another currency.
                    _ if !self.is_euro(&b.currency) => format!("In {}: SEPA transfers are in euros only; pay it with Register payment", self.currency_of(&b.currency).to_uppercase()),
                    Some(v) if iban(&v.iban).is_none() => format!("Enter the IBAN of {}", v.name),
                    _ => String::new(),
                };
                Some(PaymentProposal {
                    bill_id: b.id,
                    number: b.number.clone(),
                    vendor: vendor.map(|v| v.name.clone()).unwrap_or_default(),
                    vendor_reference: b.vendor_reference.clone(),
                    due_date: b.due_date.clone(),
                    discount_until: discount_ends,
                    open: b.open_amount(),
                    discount,
                    pay: round2(b.open_amount() - discount),
                    problem,
                })
            })
            .collect();
        out.sort_by(|a, b| a.vendor.cmp(&b.vendor).then_with(|| a.due_date.cmp(&b.due_date)));
        out
    }

    /// The SEPA credit transfer (ISO 20022 pain.001.001.09) paying the bills
    /// on `pay_date` from the bank account `bank`. `now`: when it is made.
    pub fn sepa_vendor_payments(&self, bill_ids: &[Id], pay_date: &str, bank: &str, now: &str) -> Result<String, String> {
        let company = sepa_company(&self.settings.company_name)?;
        // In euros, from an account in euros (of a company in another currency too).
        self.sepa_bank(bank, "transfers")?;
        let account = self.bank_account(bank);
        // Its own IBAN; an account in another currency never takes the company's.
        let (from, bic) = self.sepa_iban(&account)?;
        let pay_date = sepa_date(pay_date, "execution")?;
        let pay_date = pay_date.as_str();
        let rows = self.payment_proposal(pay_date, "9999-12-31");
        let mut chosen = Vec::new();
        no_twice(bill_ids, "bill")?;
        for id in bill_ids {
            let r = rows.iter().find(|r| r.bill_id == *id).ok_or_else(|| {
                let n = self.get::<Bill>(*id).map(|b| b.title()).unwrap_or_else(|| format!("#{id}"));
                format!("Bill {n} is not open for payment (paid, blocked or already in a payment file)")
            })?;
            if !r.problem.is_empty() {
                return Err(format!("{}: {}", r.number, r.problem));
            }
            if money::cents(r.pay) <= 0 {
                return Err(format!("{}: nothing is left to transfer after the discount", r.number));
            }
            chosen.push(r.clone());
        }
        if chosen.is_empty() {
            return Err("Choose the bills to pay".into());
        }
        let now = now.get(..19).ok_or("The time is not valid")?;
        let stamp: String = now.chars().filter(char::is_ascii_digit).collect();
        let total = chosen.iter().map(|r| r.pay).sum_exact();
        let head = format!("<NbOfTxs>{}</NbOfTxs><CtrlSum>{total:.2}</CtrlSum>", chosen.len());
        let agent = |tag: &str, bic: &str| match bic.split_whitespace().collect::<String>().to_uppercase() {
            b if b.is_empty() => String::new(),
            b => format!("<{tag}><FinInstnId><BICFI>{b}</BICFI></FinInstnId></{tag}>"),
        };
        let debtor_agent = match agent("DbtrAgt", checked_bic(&bic, "the company")?) {
            a if a.is_empty() => "<DbtrAgt><FinInstnId><Othr><Id>NOTPROVIDED</Id></Othr></FinInstnId></DbtrAgt>".into(),
            a => a,
        };
        let mut payments = String::new();
        for r in &chosen {
            let b = self.get::<Bill>(r.bill_id).ok_or("Bill not found")?;
            let v = b.vendor_id.and_then(|v| self.get::<Vendor>(v)).ok_or("Vendor not found")?;
            let to = iban(&v.iban).ok_or_else(|| format!("The IBAN of {} is not valid", v.name))?;
            let purpose = if b.vendor_reference.trim().is_empty() { b.number.clone() } else { format!("{} {}", b.vendor_reference.trim(), b.number) };
            payments += &format!(
                "<CdtTrfTxInf><PmtId><EndToEndId>{}</EndToEndId></PmtId><Amt><InstdAmt Ccy=\"EUR\">{:.2}</InstdAmt></Amt>{}<Cdtr><Nm>{}</Nm></Cdtr><CdtrAcct><Id><IBAN>{to}</IBAN></Id></CdtrAcct><RmtInf><Ustrd>{}</Ustrd></RmtInf></CdtTrfTxInf>\n",
                sepa_id(&b.number),
                r.pay,
                agent("CdtrAgt", checked_bic(&v.bic, &v.name)?),
                sepa_text(&v.name),
                sepa_text(&purpose),
            );
        }
        Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Document xmlns=\"urn:iso:std:iso:20022:tech:xsd:pain.001.001.09\"><CstmrCdtTrfInitn>\n\
<GrpHdr><MsgId>PAY-{stamp}</MsgId><CreDtTm>{now}</CreDtTm>{head}<InitgPty><Nm>{company}</Nm></InitgPty></GrpHdr>\n\
<PmtInf><PmtInfId>PAY-{pay_date}-{stamp}</PmtInfId><PmtMtd>TRF</PmtMtd>{head}<PmtTpInf><SvcLvl><Cd>SEPA</Cd></SvcLvl><CtgyPurp><Cd>SUPP</Cd></CtgyPurp></PmtTpInf>\
<ReqdExctnDt><Dt>{pay_date}</Dt></ReqdExctnDt><Dbtr><Nm>{company}</Nm></Dbtr><DbtrAcct><Id><IBAN>{from}</IBAN></Id></DbtrAcct>{debtor_agent}<ChrgBr>SLEV</ChrgBr>\n{payments}</PmtInf>\n\
</CstmrCdtTrfInitn></Document>\n"
        ))
    }

    pub(crate) fn record_payment_run(&mut self, ctx: &Ctx, bill_ids: &[Id], date: &str, bank: &str) -> Result<Outcome, String> {
        let date = match date.trim() {
            "" => ctx.today.clone(),
            x => canonical_date(x).ok_or_else(|| format!("'{x}' is not a valid date; enter it like 2026-12-31"))?,
        };
        let key = self.bank_key(bank)?;
        self.sepa_bank(&key, "transfers")?;
        no_twice(bill_ids, "bill")?;
        let rows = self.payment_proposal(&date, "9999-12-31");
        let book = self.settings.finance.payment_run_marks_paid;
        let mut total = 0.0;
        for id in bill_ids {
            let r = rows.iter().find(|r| r.bill_id == *id).cloned().ok_or_else(|| format!("Bill #{id} is not open for payment (paid, blocked or already in a payment file)"))?;
            if let Some(b) = self.get::<Bill>(r.bill_id).filter(|b| !self.is_euro(&b.currency)) {
                return Err(format!("{}: SEPA transfers are in euros only, and the bill is in {}. Pay it with Register payment", r.number, self.currency_of(&b.currency).to_uppercase()));
            }
            if book {
                self.settle_document(Doc::Bill(r.bill_id), r.pay, PaymentKind::Bank, &date, &key, &r.number, "SEPA credit transfer")?;
                if r.discount > 0.0 {
                    self.settle_document(Doc::Bill(r.bill_id), r.discount, PaymentKind::Discount, &date, "", &r.number, "Discount")?;
                }
            }
            if let Some(b) = self.get_mut::<Bill>(r.bill_id) {
                b.payment_run = date.clone();
            }
            total = money::add(total, r.pay);
        }
        if bill_ids.is_empty() {
            return Err("Choose the bills to pay".into());
        }
        let how = if book { "payments booked" } else { "they are settled when the bank statement shows the payments" };
        Ok(Outcome::new(format!("Payment run of {date}: {} bills, {total:.2}; {how}", bill_ids.len()), Some(EntityKind::Bill), None))
    }

    // ───────────────────────── direct debits ─────────────────────────

    /// Invoices of customers with an active SEPA mandate, due by `until`
    /// and not collected yet.
    pub fn direct_debit_proposal(&self, until: &str) -> Vec<DebitProposal> {
        let mut out: Vec<DebitProposal> = self
            .invoices
            .iter()
            .filter(|i| i.open_amount() > 0.0 && i.collected_on.is_empty() && !i.due_date.is_empty() && i.due_date.as_str() <= until)
            .filter_map(|i| {
                let c = i.customer_id.and_then(|c| self.get::<Customer>(c))?;
                if !c.mandate_active {
                    return None;
                }
                let m = c.mandate();
                let problem = if !self.is_euro(&i.currency) {
                    format!("In {}: SEPA direct debits are in euros only", self.currency_of(&i.currency).to_uppercase())
                } else if iban(&m.iban).is_none() {
                    "The mandate has no valid IBAN".to_string()
                } else if m.reference.trim().is_empty() || parse_date(&m.signed_on).is_none() {
                    "Enter the mandate reference and the date it was signed".to_string()
                } else {
                    String::new()
                };
                Some(DebitProposal {
                    invoice_id: i.id,
                    number: i.number.clone(),
                    customer: c.name.clone(),
                    due_date: i.due_date.clone(),
                    open: i.open_amount(),
                    mandate: m.reference.clone(),
                    scheme: m.scheme,
                    sequence: m.sequence,
                    problem,
                })
            })
            .collect();
        out.sort_by(|a, b| a.customer.cmp(&b.customer).then_with(|| a.due_date.cmp(&b.due_date)));
        out
    }

    /// The SEPA direct debit (ISO 20022 pain.008.001.08) collecting the
    /// invoices on `collect_date` into the bank account `bank`.
    pub fn sepa_direct_debits(&self, invoice_ids: &[Id], collect_date: &str, bank: &str, now: &str) -> Result<String, String> {
        let company = sepa_company(&self.settings.company_name)?;
        self.sepa_bank(bank, "direct debits")?;
        let creditor_id: String = self.settings.finance.creditor_id.split_whitespace().collect::<String>().to_uppercase();
        if creditor_id.len() < 8 || !creditor_id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("Enter your SEPA creditor identifier in Company settings → Finance".into());
        }
        let account = self.bank_account(bank);
        // Its own IBAN; an account in another currency never takes the company's.
        let (to, bic) = self.sepa_iban(&account)?;
        let collect_date = sepa_date(collect_date, "collection")?;
        let collect_date = collect_date.as_str();
        let rows = self.direct_debit_proposal("9999-12-31");
        let mut chosen: Vec<DebitProposal> = Vec::new();
        no_twice(invoice_ids, "invoice")?;
        for id in invoice_ids {
            let r = rows.iter().find(|r| r.invoice_id == *id).ok_or_else(|| {
                let n = self.get::<Invoice>(*id).map(|i| i.title()).unwrap_or_else(|| format!("#{id}"));
                format!("Invoice {n} cannot be collected (no active mandate, paid or already collected)")
            })?;
            if !r.problem.is_empty() {
                return Err(format!("{} ({}): {}", r.number, r.customer, r.problem));
            }
            chosen.push(r.clone());
        }
        if chosen.is_empty() {
            return Err("Choose the invoices to collect".into());
        }
        let now = now.get(..19).ok_or("The time is not valid")?;
        let stamp: String = now.chars().filter(char::is_ascii_digit).collect();
        let total = chosen.iter().map(|r| r.open).sum_exact();
        let creditor_agent = match bic.split_whitespace().collect::<String>().to_uppercase() {
            b if b.is_empty() => "<CdtrAgt><FinInstnId><Othr><Id>NOTPROVIDED</Id></Othr></FinInstnId></CdtrAgt>".to_string(),
            b => format!("<CdtrAgt><FinInstnId><BICFI>{}</BICFI></FinInstnId></CdtrAgt>", checked_bic(&b, "the company")?),
        };
        // One payment information block per scheme and sequence.
        let mut groups: Vec<((MandateScheme, MandateSequence), Vec<&DebitProposal>)> = Vec::new();
        for r in &chosen {
            match groups.iter_mut().find(|(k, _)| *k == (r.scheme, r.sequence)) {
                Some((_, list)) => list.push(r),
                None => groups.push(((r.scheme, r.sequence), vec![r])),
            }
        }
        let mut blocks_xml = String::new();
        for (n, ((scheme, sequence), list)) in groups.iter().enumerate() {
            let sum = list.iter().map(|r| r.open).sum_exact();
            let instrument = if *scheme == MandateScheme::B2b { "B2B" } else { "CORE" };
            let seq = if *sequence == MandateSequence::First { "FRST" } else { "RCUR" };
            let mut tx = String::new();
            for r in list {
                let inv = self.get::<Invoice>(r.invoice_id).ok_or("Invoice not found")?;
                let c = inv.customer_id.and_then(|c| self.get::<Customer>(c)).ok_or("Customer not found")?;
                let m = c.mandate();
                let debtor_agent = match m.bic.split_whitespace().collect::<String>().to_uppercase() {
                    b if b.is_empty() => "<DbtrAgt><FinInstnId><Othr><Id>NOTPROVIDED</Id></Othr></FinInstnId></DbtrAgt>".to_string(),
                    b => format!("<DbtrAgt><FinInstnId><BICFI>{}</BICFI></FinInstnId></DbtrAgt>", checked_bic(&b, &c.name)?),
                };
                let holder = if m.holder.trim().is_empty() { &c.name } else { &m.holder };
                tx += &format!(
                    "<DrctDbtTxInf><PmtId><EndToEndId>{}</EndToEndId></PmtId><InstdAmt Ccy=\"EUR\">{:.2}</InstdAmt><DrctDbtTx><MndtRltdInf><MndtId>{}</MndtId><DtOfSgntr>{}</DtOfSgntr></MndtRltdInf></DrctDbtTx>{debtor_agent}<Dbtr><Nm>{}</Nm></Dbtr><DbtrAcct><Id><IBAN>{}</IBAN></Id></DbtrAcct><RmtInf><Ustrd>{}</Ustrd></RmtInf></DrctDbtTxInf>\n",
                    sepa_id(&inv.number),
                    r.open,
                    sepa_text(&m.reference),
                    canonical_date(&m.signed_on).unwrap_or_default(),
                    sepa_text(holder),
                    iban(&m.iban).unwrap_or_default(),
                    sepa_text(&format!("Invoice {}", inv.number)),
                );
            }
            blocks_xml += &format!(
                "<PmtInf><PmtInfId>DD-{stamp}-{}</PmtInfId><PmtMtd>DD</PmtMtd><NbOfTxs>{}</NbOfTxs><CtrlSum>{sum:.2}</CtrlSum><PmtTpInf><SvcLvl><Cd>SEPA</Cd></SvcLvl><LclInstrm><Cd>{instrument}</Cd></LclInstrm><SeqTp>{seq}</SeqTp></PmtTpInf>\
<ReqdColltnDt>{collect_date}</ReqdColltnDt><Cdtr><Nm>{company}</Nm></Cdtr><CdtrAcct><Id><IBAN>{to}</IBAN></Id></CdtrAcct>{creditor_agent}<ChrgBr>SLEV</ChrgBr>\
<CdtrSchmeId><Id><PrvtId><Othr><Id>{creditor_id}</Id><SchmeNm><Prtry>SEPA</Prtry></SchmeNm></Othr></PrvtId></Id></CdtrSchmeId>\n{tx}</PmtInf>\n",
                n + 1,
                list.len(),
            );
        }
        Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Document xmlns=\"urn:iso:std:iso:20022:tech:xsd:pain.008.001.08\"><CstmrDrctDbtInitn>\n\
<GrpHdr><MsgId>DD-{stamp}</MsgId><CreDtTm>{now}</CreDtTm><NbOfTxs>{}</NbOfTxs><CtrlSum>{total:.2}</CtrlSum><InitgPty><Nm>{company}</Nm></InitgPty></GrpHdr>\n\
{blocks_xml}</CstmrDrctDbtInitn></Document>\n",
            chosen.len()
        ))
    }

    pub(crate) fn record_direct_debits(&mut self, ctx: &Ctx, invoice_ids: &[Id], date: &str, bank: &str) -> Result<Outcome, String> {
        let date = match date.trim() {
            "" => ctx.today.clone(),
            x => canonical_date(x).ok_or_else(|| format!("'{x}' is not a valid date; enter it like 2026-12-31"))?,
        };
        if invoice_ids.is_empty() {
            return Err("Choose the invoices to collect".into());
        }
        let key = self.bank_key(bank)?;
        self.sepa_bank(&key, "direct debits")?;
        no_twice(invoice_ids, "invoice")?;
        let rows = self.direct_debit_proposal("9999-12-31");
        let book = self.settings.finance.direct_debit_marks_paid;
        let mut total = 0.0;
        for id in invoice_ids {
            let r = rows.iter().find(|r| r.invoice_id == *id).cloned().ok_or_else(|| format!("Invoice #{id} cannot be collected (no active mandate, paid or already collected)"))?;
            if !r.problem.is_empty() {
                return Err(format!("{}: {}", r.number, r.problem));
            }
            if book {
                self.settle_document(Doc::Invoice(r.invoice_id), r.open, PaymentKind::Bank, &date, &key, &r.number, "SEPA direct debit")?;
            }
            let customer = self.get::<Invoice>(r.invoice_id).and_then(|i| i.customer_id);
            if let Some(i) = self.get_mut::<Invoice>(r.invoice_id) {
                i.collected_on = date.clone();
            }
            // After the first collection the mandate is a recurring one.
            if let Some(c) = customer.and_then(|c| self.get_mut::<Customer>(c)) {
                c.mandate_sequence = MandateSequence::Recurring;
            }
            total = money::add(total, r.open);
        }
        let how = if book { "payments booked" } else { "they are settled when the bank statement shows the money" };
        Ok(Outcome::new(format!("Direct debits of {date}: {} invoices, {total:.2}; {how}", invoice_ids.len()), Some(EntityKind::Invoice), None))
    }

    // ───────────────────────── dunning ─────────────────────────

    /// The company's dunning levels (the standard three when none are set).
    pub fn dunning_levels(&self) -> Vec<DunningLevel> {
        match &self.settings.finance.dunning_levels {
            l if l.is_empty() => crate::accounting::default_dunning_levels(),
            l => l.clone(),
        }
    }

    /// The fee and the default interest of a reminder at `level` (from 1)
    /// for an invoice on `today`, in the invoice's currency (a fee set in
    /// the company's currency is converted at the rate of `today`).
    pub fn reminder_cost(&self, inv: &Invoice, level: u32, today: &str) -> (f64, f64) {
        let levels = self.dunning_levels();
        let Some(l) = dunning_level(&levels, level) else { return (0.0, 0.0) };
        let days = days_between(&inv.due_date, today).max(0) as f64;
        let interest = money::prorate(inv.open_amount(), l.interest_pct * days, 36_500.0);
        (self.from_company(&inv.currency, round2(l.fee), today), interest)
    }

    /// The reminder letter of an invoice at its current level: its title and text.
    pub fn reminder_letter(&self, inv: &Invoice, today: &str) -> Option<(String, String)> {
        let level = inv.reminder_level;
        if level == 0 {
            return None;
        }
        let levels = self.dunning_levels();
        let l = dunning_level(&levels, level)?;
        let (fee, interest) = self.reminder_cost(inv, level, today);
        let cur = self.currency_of(&inv.currency);
        let open = inv.open_amount();
        let at = if inv.last_reminder.is_empty() { today } else { inv.last_reminder.as_str() };
        let text = l
            .text
            .replace("{number}", &inv.number)
            .replace("{amount}", &format!("{open:.2} {cur}"))
            .replace("{due}", &inv.due_date)
            .replace("{days}", &days_between(&inv.due_date, at).max(0).to_string())
            .replace("{fee}", &format!("{fee:.2} {cur}"))
            .replace("{interest}", &format!("{interest:.2} {cur}"))
            .replace("{total}", &format!("{:.2} {cur}", round2(open + fee + interest)));
        Some((l.title.clone(), text))
    }

    /// Invoices due for their next reminder on `today`, by the dunning levels.
    pub fn dunning_proposal(&self, today: &str) -> Vec<DunningRow> {
        let levels = self.dunning_levels();
        let mut out: Vec<DunningRow> = self
            .invoices
            .iter()
            .filter(|i| i.open_amount() > 0.0 && !i.due_date.is_empty() && i.due_date.as_str() < today && i.last_reminder.as_str() != today)
            .filter_map(|i| {
                let next = i.reminder_level as usize + 1;
                let l = levels.get(next - 1)?;
                let overdue = days_between(&i.due_date, today);
                if overdue < i64::from(l.days) {
                    return None;
                }
                let (fee, interest) = self.reminder_cost(i, next as u32, today);
                Some(DunningRow {
                    invoice_id: i.id,
                    number: i.number.clone(),
                    customer: i.customer_id.map(|c| self.title_of(EntityKind::Customer, c)).unwrap_or_default(),
                    due_date: i.due_date.clone(),
                    days_overdue: overdue,
                    open: i.open_amount(),
                    level: next as u32,
                    title: l.title.clone(),
                    fee,
                    interest,
                    currency: if self.is_foreign(&i.currency) { i.currency.clone() } else { String::new() },
                })
            })
            .collect();
        out.sort_by(|a, b| a.customer.cmp(&b.customer).then_with(|| a.due_date.cmp(&b.due_date)));
        out
    }

    pub(crate) fn run_dunning(&mut self, ctx: &Ctx, ids: &[Id]) -> Result<Outcome, String> {
        if ids.is_empty() {
            return Err("Choose the invoices to remind".into());
        }
        let mut done = Vec::new();
        for id in ids {
            self.remind_invoice(ctx, *id)?;
            done.push(self.get::<Invoice>(*id).map(|i| i.number.clone()).unwrap_or_default());
        }
        Ok(Outcome::new(
            format!("{} reminders recorded ({}). Print or e-mail each from its invoice.", done.len(), done.join(", ")),
            Some(EntityKind::Invoice),
            None,
        ))
    }

    /// The reminder's fee and interest, invoiced to the customer when the
    /// company settings say so. Returns a note for the message.
    pub(crate) fn reminder_charges(&mut self, invoice_id: Id, today: &str) -> Result<String, String> {
        let Some(inv) = self.get::<Invoice>(invoice_id).cloned() else { return Ok(String::new()) };
        let (fee, interest) = self.reminder_cost(&inv, inv.reminder_level, today);
        if !self.settings.finance.dunning_fees_post || money::cents(fee + interest) <= 0 {
            return Ok(String::new());
        }
        let account = self.role_acct(AccountRole::DunningFees)?;
        let mut lines = Vec::new();
        for (what, amount) in [("Reminder fee", fee), ("Default interest", interest)] {
            if amount > 0.0 {
                lines.push(DocLine {
                    description: format!("{what} for invoice {}", inv.number),
                    quantity: 1.0,
                    unit_price: amount,
                    account_id: Some(account),
                    ..Default::default()
                });
            }
        }
        let charge = self.insert(Invoice {
            customer_id: inv.customer_id,
            // In the invoice's currency, at the rate of today.
            currency: self.inherited_currency(&inv.currency, &self.customer_currency(inv.customer_id)),
            date: today.to_string(),
            due_date: add_days(today, 7),
            service_date: today.to_string(),
            lines,
            notes: format!("Charges of the payment reminder for invoice {}", inv.number),
            ..Default::default()
        })?;
        self.post_invoice(charge)?;
        let number = self.get::<Invoice>(charge).map(|i| i.number.clone()).unwrap_or_default();
        Ok(format!(", charges of {:.2} invoiced as {number}", round2(fee + interest)))
    }
}

/// A bill to pay in a payment run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaymentProposal {
    pub bill_id: Id,
    pub number: String,
    pub vendor: String,
    pub vendor_reference: String,
    pub due_date: String,
    /// The last day of the discount still possible.
    pub discount_until: String,
    pub open: f64,
    pub discount: f64,
    /// What is paid: the open amount less the discount.
    pub pay: f64,
    /// Why it cannot be paid by transfer yet (no IBAN …).
    pub problem: String,
}

/// An invoice to collect by direct debit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DebitProposal {
    pub invoice_id: Id,
    pub number: String,
    pub customer: String,
    pub due_date: String,
    pub open: f64,
    pub mandate: String,
    pub scheme: MandateScheme,
    pub sequence: MandateSequence,
    pub problem: String,
}

/// An invoice due for its next payment reminder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DunningRow {
    pub invoice_id: Id,
    pub number: String,
    pub customer: String,
    pub due_date: String,
    pub days_overdue: i64,
    pub open: f64,
    /// The level the next reminder has.
    pub level: u32,
    pub title: String,
    pub fee: f64,
    pub interest: f64,
    /// The invoice's currency when it is not the company's (the amounts
    /// above are in it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camt_entries_are_read_with_any_prefix() {
        let xml = r#"<?xml version="1.0"?><Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.02"><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>
<Ntry><Amt Ccy="EUR">119.00</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts>BOOK</Sts><BookgDt><Dt>2026-12-01</Dt></BookgDt><ValDt><Dt>2026-12-02</Dt></ValDt>
<NtryDtls><TxDtls><Refs><EndToEndId>E2E-1</EndToEndId></Refs><RltdPties><Dbtr><Nm>Northwind &amp; Co</Nm></Dbtr><DbtrAcct><Id><IBAN>DE02120300000000202051</IBAN></Id></DbtrAcct></RltdPties><RmtInf><Ustrd>INV-2026-00001</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>
<ns:Ntry><ns:Amt Ccy="EUR">5.00</ns:Amt><ns:CdtDbtInd>DBIT</ns:CdtDbtInd><ns:BookgDt><ns:DtTm>2026-12-03T10:00:00</ns:DtTm></ns:BookgDt><ns:AddtlNtryInf>Account fee</ns:AddtlNtryInf></ns:Ntry>
</Stmt></BkToCstmrStmt></Document>"#;
        let (account, lines) = parse_camt053(xml).unwrap();
        assert_eq!(account, "DE89370400440532013000");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].amount, 119.0);
        assert_eq!(lines[0].counterparty, "Northwind & Co");
        assert_eq!(lines[0].reference, "E2E-1");
        assert_eq!(lines[0].value_date, "2026-12-02");
        assert_eq!(lines[1].amount, -5.0);
        assert_eq!(lines[1].date, "2026-12-03");
        assert_eq!(lines[1].purpose, "Account fee");
    }

    #[test]
    fn mt940_lines_and_purpose() {
        let text = ":20:STARTUMS\n:25:DE89370400440532013000\n:28C:00001/001\n:60F:C261130EUR1000,00\n:61:2612011201C119,00NTRFNONREF//BANKREF\n:86:166?00GUTSCHRIFT?20INV-2026-00001?21 thanks?32NORTHWIND CO\n:61:261202D5,50NCHGFEE\n:86:Account fee\n:62F:C261202EUR1113,50\n-";
        let (account, lines) = parse_mt940(text).unwrap();
        assert_eq!(account, "DE89370400440532013000");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].date, "2026-12-01");
        assert_eq!(lines[0].amount, 119.0);
        assert_eq!(lines[0].purpose, "INV-2026-00001 thanks");
        assert_eq!(lines[0].counterparty, "NORTHWIND CO");
        assert_eq!(lines[1].amount, -5.5);
        assert_eq!(lines[1].purpose, "Account fee");
    }

    #[test]
    fn csv_with_debit_and_credit_columns() {
        let p = CsvProfile {
            name: "Bank".into(),
            separator: ";".into(),
            skip_lines: 1,
            date_col: 1,
            value_date_col: 2,
            amount_col: 0,
            debit_col: 5,
            credit_col: 6,
            name_col: 3,
            iban_col: 0,
            purpose_col: 4,
            reference_col: 0,
            decimal_comma: true,
            day_first: true,
        };
        let text = "Date;Value;Name;Purpose;Debit;Credit\n01.12.2026;02.12.2026;Northwind;INV-1;;1.190,00\n03.12.26;03.12.26;Bank;Fee;4,50;\n";
        let (lines, bad) = parse_csv_statement(text, &p);
        assert_eq!(bad, 0, "the header is skipped");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].amount, 1190.0);
        assert_eq!(lines[0].value_date, "2026-12-02");
        assert_eq!(lines[1].amount, -4.5);
        assert_eq!(lines[1].date, "2026-12-03");
    }
}
