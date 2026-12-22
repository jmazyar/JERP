//! Electronic invoices by EN 16931: writing invoices and credit notes as
//! XML in the CII syntax (the XRechnung profile, which tools for ZUGFeRD /
//! Factur-X also read, or the plain EN 16931 profile) or the UBL syntax
//! (Peppol BIS Billing 3.0), and reading such XML from vendors into a draft
//! bill.
//!
//! Both directions go through [`EInvoiceData`], the content of an invoice as
//! the standard sees it. The XML is written and read by hand (no external
//! crate): the writer produces exactly the elements below, in the order the
//! schemas require; the reader is tolerant: it looks elements up by their
//! local name and ignores everything it does not need. A document type
//! declaration (DTD) is refused, so no entity can be expanded.

use rust_decimal::Decimal;

use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::records::Hooks;
use crate::tax::{check_vat_id, country_iso, normalize_vat_id, vat_id_country, EInvoiceFormat, TaxCode, TaxKind, TaxPosition};

const NS_RSM: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const NS_RAM: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const NS_UDT: &str = "urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100";
const NS_QDT: &str = "urn:un:unece:uncefact:data:standard:QualifiedDataType:100";
const NS_CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const NS_CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";
const XRECHNUNG: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
const EN16931: &str = "urn:cen.eu:en16931:2017";
const PEPPOL: &str = "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0";
const PEPPOL_PROCESS: &str = "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0";

/// Largest XML file read (bytes) and deepest nesting.
const MAX_XML: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

// ───────────────────────────── the content ─────────────────────────────

/// A seller or buyer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Party {
    pub name: String,
    pub street: String,
    pub postcode: String,
    pub city: String,
    /// ISO 3166 code.
    pub country: String,
    pub vat_id: String,
    pub tax_number: String,
    /// Commercial register (court and number).
    pub register_id: String,
    pub legal_form: String,
    /// Electronic address (e-mail).
    pub email: String,
    pub contact: String,
    pub phone: String,
}

/// A line of the invoice.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub id: String,
    pub name: String,
    pub sku: String,
    pub quantity: f64,
    /// UN/ECE recommendation 20 (C62 = piece, HUR = hour).
    pub unit: String,
    /// Net price per unit, discounts taken off.
    pub price: f64,
    pub net: f64,
    /// VAT category (S, Z, E, AE, K, G, O) and rate.
    pub category: String,
    pub rate: f64,
}

/// The VAT of one category and rate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaxGroup {
    pub category: String,
    pub rate: f64,
    pub basis: f64,
    pub tax: f64,
    /// Why no VAT is charged (exempt, reverse charge …).
    pub reason: String,
}

/// An allowance or charge on the whole document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Allowance {
    pub charge: bool,
    pub amount: f64,
    pub reason: String,
    pub category: String,
    pub rate: f64,
}

/// An invoice or credit note as EN 16931 sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EInvoiceData {
    /// "CII" or "UBL".
    pub syntax: String,
    /// The specification identifier (BT-24).
    pub guideline: String,
    pub number: String,
    /// 380 invoice, 381 credit note (UNTDID 1001).
    pub type_code: String,
    pub issue_date: String,
    pub due_date: String,
    pub currency: String,
    /// When the invoice is in another currency than the books: the
    /// company's currency (BT-6) and the VAT total in it (BT-111).
    pub tax_currency: String,
    pub tax_total_company: f64,
    pub buyer_reference: String,
    pub notes: Vec<String>,
    pub seller: Party,
    pub buyer: Party,
    pub lines: Vec<Line>,
    pub allowances: Vec<Allowance>,
    pub taxes: Vec<TaxGroup>,
    pub line_total: f64,
    pub tax_total: f64,
    pub grand_total: f64,
    pub payable: f64,
    pub service_date: String,
    pub service_from: String,
    pub service_to: String,
    /// The invoice a credit note corrects.
    pub preceding: String,
    pub preceding_date: String,
    pub iban: String,
    pub bic: String,
    pub payment_terms: String,
    pub payment_reference: String,
    pub delivery_country: String,
}

impl EInvoiceData {
    /// A credit note (by its type code).
    pub fn is_credit_note(&self) -> bool {
        matches!(self.type_code.as_str(), "381" | "261" | "262" | "296" | "308" | "396" | "420" | "458" | "532")
    }
}

/// The unit code of a product's unit.
fn unit_code(unit: &str) -> &'static str {
    match unit.trim().to_lowercase().trim_end_matches('.') {
        "h" | "hr" | "hrs" | "hour" | "hours" | "std" | "stunde" | "stunden" => "HUR",
        "d" | "day" | "days" | "tag" | "tage" => "DAY",
        "month" | "months" | "mo" | "monat" => "MON",
        "kg" => "KGM",
        "g" => "GRM",
        "t" => "TNE",
        "m" => "MTR",
        "km" => "KMT",
        "m2" | "m²" | "sqm" => "MTK",
        "m3" | "m³" => "MTQ",
        "l" | "ltr" | "litre" | "liter" => "LTR",
        "set" | "sets" => "SET",
        "pair" | "pairs" => "PR",
        "kwh" => "KWH",
        _ => "C62",
    }
}

/// `10115 Berlin` → (`10115`, `Berlin`); a city without a postcode stays as it is.
fn split_city(s: &str) -> (String, String) {
    let s = s.trim();
    match s.split_once(' ') {
        Some((first, rest)) if first.chars().any(|c| c.is_ascii_digit()) => (first.to_string(), rest.trim().to_string()),
        _ => (String::new(), s.to_string()),
    }
}

/// An amount with two decimals.
fn amt(x: f64) -> String {
    let s = format!("{:.2}", money::round2(x));
    if s == "-0.00" { "0.00".into() } else { s }
}

/// A quantity, price or rate as its exact decimal.
fn num(x: f64) -> String {
    let d = money::dec(x).normalize();
    if d.is_zero() { "0".into() } else { d.to_string() }
}

/// `2026-12-31` → `20261231` (CII date format 102).
fn d102(d: &str) -> String {
    d.replace('-', "")
}

/// `20261231` or `2026-12-31` → `2026-12-31`.
fn iso_date(d: &str) -> String {
    let d = d.trim();
    if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])
    } else {
        d.get(..10).unwrap_or(d).to_string()
    }
}

// ───────────────────────────── from the books ─────────────────────────────

impl Database {
    /// The company as seller.
    fn seller_party(&self) -> Party {
        let s = &self.settings;
        let (postcode, city) = split_city(&s.city);
        let register = format!("{} {}", s.legal.register_court.trim(), s.legal.register_number.trim()).trim().to_string();
        Party {
            name: s.company_name.trim().to_string(),
            street: s.address.trim().to_string(),
            postcode,
            city,
            country: country_iso(&s.country).unwrap_or_default(),
            vat_id: normalize_vat_id(&s.tax_id),
            tax_number: s.legal.tax_number.trim().to_string(),
            register_id: register,
            legal_form: s.legal.legal_form.trim().to_string(),
            email: s.email.trim().to_string(),
            contact: match s.legal.invoice_contact.trim() {
                "" => s.company_name.trim().to_string(),
                c => c.to_string(),
            },
            phone: s.phone.trim().to_string(),
        }
    }

    fn buyer_party(&self, customer: Option<&Customer>) -> Party {
        let Some(c) = customer else { return Party::default() };
        let (postcode, city) = split_city(&c.city);
        let vat_id = check_vat_id(&c.tax_id).unwrap_or_default();
        let country = country_iso(&c.country).or_else(|| vat_id_country(&vat_id).map(str::to_string)).unwrap_or_default();
        Party {
            name: c.name.trim().to_string(),
            street: c.address.trim().to_string(),
            postcode,
            city,
            country,
            vat_id,
            email: c.email.trim().to_string(),
            contact: c.contact_person.trim().to_string(),
            phone: c.phone.trim().to_string(),
            ..Default::default()
        }
    }

    /// The e-invoice content of a posted invoice (type 380), of a cancelled
    /// invoice's credit note or of a credited return (381).
    pub fn einvoice_data(&self, kind: EntityKind, id: Id, format: EInvoiceFormat) -> Result<EInvoiceData, Vec<String>> {
        let (inv, lines, number, date, preceding, credit) = match kind {
            EntityKind::Invoice => {
                let inv = self.get::<Invoice>(id).ok_or_else(|| vec!["Invoice not found".to_string()])?;
                match inv.status {
                    InvoiceStatus::Draft => return Err(vec!["Post the invoice first: a draft has no number yet".into()]),
                    InvoiceStatus::Cancelled if inv.credit_note.is_empty() => {
                        return Err(vec!["The invoice was cancelled before it was posted: there is nothing to send".into()])
                    }
                    InvoiceStatus::Cancelled => {
                        (inv.clone(), inv.lines.clone(), inv.credit_note.clone(), inv.credit_note_date.clone(), Some((inv.number.clone(), inv.date.clone())), true)
                    }
                    _ => (inv.clone(), inv.lines.clone(), inv.number.clone(), inv.date.clone(), None, false),
                }
            }
            EntityKind::ReturnOrder => {
                let r = self.get::<ReturnOrder>(id).ok_or_else(|| vec!["Return not found".to_string()])?;
                if r.status != ReturnStatus::Credited {
                    return Err(vec!["Issue the credit note first".into()]);
                }
                let inv = r.invoice_id.and_then(|i| self.get::<Invoice>(i)).cloned().unwrap_or_else(|| Invoice {
                    customer_id: r.customer_id,
                    currency: r.currency.clone(),
                    exchange_rate: r.exchange_rate,
                    ..Default::default()
                });
                let date = r.journal_id.and_then(|j| self.get::<JournalEntry>(j)).map_or_else(|| r.date.clone(), |j| j.date.clone());
                let preceding = (!inv.number.is_empty()).then(|| (inv.number.clone(), inv.date.clone()));
                (inv, r.lines.clone(), r.credit_number.clone(), date, preceding, true)
            }
            _ => return Err(vec!["Only invoices and credit notes can be sent as e-invoices".into()]),
        };
        let customer = inv.customer_id.and_then(|c| self.get::<Customer>(c));
        let mut d = EInvoiceData {
            syntax: if format == EInvoiceFormat::PeppolUbl { "UBL".into() } else { "CII".into() },
            guideline: match format {
                EInvoiceFormat::XRechnungCii => XRECHNUNG.into(),
                EInvoiceFormat::En16931Cii => EN16931.into(),
                EInvoiceFormat::PeppolUbl => PEPPOL.into(),
            },
            number: number.clone(),
            type_code: if credit { "381".into() } else { "380".into() },
            issue_date: date.clone(),
            due_date: if credit { String::new() } else { inv.due_date.clone() },
            currency: self.currency_of(&inv.currency).to_uppercase(),
            seller: self.seller_party(),
            buyer: self.buyer_party(customer),
            payment_reference: number.clone(),
            iban: self.settings.bank_iban.split_whitespace().collect(),
            bic: self.settings.bank_bic.trim().to_string(),
            ..Default::default()
        };
        // The buyer's reference: the invoice's or the customer's; otherwise
        // the order number or the invoice's own number.
        d.buyer_reference = [inv.buyer_reference.trim(), customer.map_or("", |c| c.buyer_reference.trim())]
            .into_iter()
            .find(|r| !r.is_empty())
            .map(str::to_string)
            .unwrap_or_default();
        let public = customer.is_some_and(|c| c.public_sector);
        if d.buyer_reference.is_empty() && !public {
            let order = inv.sales_order_id.and_then(|o| self.get::<SalesOrder>(o)).map(|o| o.number.clone());
            d.buyer_reference = order.unwrap_or_else(|| number.clone());
        }
        if let Some((n, dt)) = preceding {
            d.preceding = n;
            d.preceding_date = dt;
        }
        d.service_date = match inv.service_date.trim() {
            "" if inv.service_from.trim().is_empty() => self.delivery_date_of(&inv).unwrap_or_default(),
            s => s.to_string(),
        };
        d.service_from = inv.service_from.trim().to_string();
        d.service_to = inv.service_to.trim().to_string();
        if !d.due_date.is_empty() {
            let days = crate::util::days_between(&d.issue_date, &d.due_date);
            d.payment_terms = if days <= 0 { "Payable immediately without deduction".into() } else { format!("Payable within {days} days without deduction") };
        }
        if !inv.notes.trim().is_empty() && kind == EntityKind::Invoice && !credit {
            d.notes.push(inv.notes.trim().to_string());
        }
        if !d.preceding.is_empty() {
            let note = format!("Credit note for invoice {}", d.preceding);
            d.notes.push(note);
        }
        let mut codes: Vec<TaxCode> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let code = self.line_tax(l);
            let product = l.product_id.and_then(|p| self.get::<Product>(p));
            let price = money::dec(l.unit_price) * (Decimal::ONE_HUNDRED - money::dec(l.discount_pct)) / Decimal::ONE_HUNDRED;
            let category = code.kind.category(l.tax_rate).to_string();
            let rate = if category == "S" { l.tax_rate } else { 0.0 };
            d.lines.push(Line {
                id: (i + 1).to_string(),
                name: match l.description.trim() {
                    "" => product.map(|p| p.name.clone()).unwrap_or_default(),
                    t => t.to_string(),
                },
                sku: product.map(|p| p.sku.clone()).unwrap_or_default(),
                quantity: l.quantity,
                unit: unit_code(product.map_or("", |p| p.unit.as_str())).to_string(),
                price: money::num(price.normalize()),
                net: l.subtotal(),
                category: category.clone(),
                rate,
            });
            match d.taxes.iter_mut().find(|t| t.category == category && money::same(t.rate, rate)) {
                Some(t) => {
                    t.basis = money::add(t.basis, l.subtotal());
                    t.tax = money::add(t.tax, l.tax());
                }
                None => d.taxes.push(TaxGroup {
                    reason: if matches!(category.as_str(), "S" | "Z") { String::new() } else { code.invoice_note() },
                    category,
                    rate,
                    basis: l.subtotal(),
                    tax: l.tax(),
                }),
            }
            if !codes.iter().any(|c| c.code == code.code) {
                codes.push(code);
            }
        }
        let (sub, tax, total) = totals(&lines);
        (d.line_total, d.tax_total, d.grand_total, d.payable) = (sub, tax, total, total);
        // In another currency: the VAT also in the company's, as booked (line by line).
        if inv.at_rate() && self.is_foreign(&inv.currency) {
            d.tax_currency = self.company_currency().to_uppercase();
            d.tax_total_company = crate::money::sum(lines.iter().map(|l| inv.in_company(l.tax())));
        }
        if d.taxes.iter().any(|t| t.category == "K") {
            d.delivery_country = d.buyer.country.clone();
        }
        let problems = self.einvoice_problems(&d, format, public, &codes);
        if problems.is_empty() {
            Ok(d)
        } else {
            Err(problems)
        }
    }

    /// What an e-invoice still lacks, in words people can act on.
    fn einvoice_problems(&self, d: &EInvoiceData, format: EInvoiceFormat, public: bool, codes: &[TaxCode]) -> Vec<String> {
        let mut out = Vec::new();
        let xrechnung = format == EInvoiceFormat::XRechnungCii;
        let settings = "Company settings";
        let s = &d.seller;
        if s.name.is_empty() {
            out.push(format!("Enter the company name ({settings})"));
        }
        if s.street.is_empty() || s.city.is_empty() {
            out.push(format!("Enter the company's street and city ({settings})"));
        }
        if xrechnung && s.postcode.is_empty() {
            out.push(format!("Enter the company's postcode in front of the city, like 10115 Berlin ({settings})"));
        }
        if s.country.is_empty() {
            out.push(format!("Enter the company's country, like Germany or DE ({settings})"));
        }
        if s.vat_id.is_empty() && s.tax_number.is_empty() {
            out.push(format!("Enter the company's VAT ID or tax number ({settings})"));
        } else if !s.vat_id.is_empty() {
            if let Err(e) = check_vat_id(&s.vat_id) {
                out.push(format!("Company VAT ID: {e}"));
            }
        }
        if s.email.is_empty() {
            out.push(format!("Enter the company's e-mail address: it is the seller's electronic address ({settings})"));
        }
        if xrechnung && s.phone.is_empty() {
            out.push(format!("Enter the company's phone number: XRechnung needs a contact with phone and e-mail ({settings})"));
        }
        if xrechnung && d.iban.is_empty() {
            out.push(format!("Enter the company's IBAN for the payment instructions ({settings})"));
        }
        let b = &d.buyer;
        if b.name.is_empty() {
            out.push("The invoice has no customer".into());
        }
        if b.country.is_empty() {
            out.push("Enter the customer's country, like France or FR".into());
        }
        if b.city.is_empty() {
            out.push("Enter the customer's city".into());
        }
        if xrechnung && b.postcode.is_empty() {
            out.push("Enter the customer's postcode in front of the city, like 75001 Paris".into());
        }
        if matches!(format, EInvoiceFormat::XRechnungCii | EInvoiceFormat::PeppolUbl) && b.email.is_empty() {
            out.push("Enter the customer's e-mail address: it is the buyer's electronic address".into());
        }
        if public && d.buyer_reference.is_empty() {
            out.push("The customer is a public authority: enter its buyer reference (routing ID) on the customer or the invoice".into());
        }
        if codes.iter().any(|c| c.kind.needs_vat_ids()) {
            if b.vat_id.is_empty() {
                out.push("Tax-free intra-EU supplies and reverse charge need the customer's valid VAT ID".into());
            }
            if s.vat_id.is_empty() {
                out.push(format!("Tax-free intra-EU supplies and reverse charge need the company's VAT ID ({settings})"));
            }
        }
        if d.lines.is_empty() {
            out.push("The invoice has no lines".into());
        }
        if d.lines.iter().any(|l| l.name.is_empty()) {
            out.push("Every line needs a description".into());
        }
        if d.currency.len() != 3 {
            out.push(format!("The currency must be a 3-letter code such as EUR ({settings})"));
        }
        if d.number.is_empty() {
            out.push("The document has no number yet".into());
        }
        out
    }

    /// The e-invoice of an invoice or credit note as XML, with a file name,
    /// in the format of the settings (or `format`). Refused with everything
    /// that is missing.
    pub fn einvoice_xml(&self, kind: EntityKind, id: Id, format: Option<EInvoiceFormat>) -> Result<(String, String), Vec<String>> {
        let format = format.unwrap_or(self.settings.tax.einvoice_format);
        let d = self.einvoice_data(kind, id, format)?;
        let xml = match format {
            EInvoiceFormat::PeppolUbl => write_ubl(&d),
            _ => write_cii(&d, format == EInvoiceFormat::XRechnungCii),
        };
        let base: String = d.number.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
        let suffix = match format {
            EInvoiceFormat::XRechnungCii => "xrechnung",
            EInvoiceFormat::En16931Cii => "cii",
            EInvoiceFormat::PeppolUbl => "ubl",
        };
        Ok((format!("{base}-{suffix}.xml"), xml))
    }
}

// ───────────────────────────── writing XML ─────────────────────────────

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

/// A small XML writer, indented by two spaces.
struct Xml {
    out: String,
    depth: usize,
}

impl Xml {
    fn new() -> Self {
        Xml { out: String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"), depth: 0 }
    }
    fn indent(&mut self) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
    }
    fn attrs(attrs: &[(&str, &str)]) -> String {
        attrs.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!(" {k}=\"{}\"", escape(v))).collect()
    }
    fn open(&mut self, tag: &str) {
        self.open_with(tag, &[]);
    }
    fn open_with(&mut self, tag: &str, attrs: &[(&str, &str)]) {
        self.indent();
        self.out.push_str(&format!("<{tag}{}>\n", Self::attrs(attrs)));
        self.depth += 1;
    }
    fn close(&mut self, tag: &str) {
        self.depth = self.depth.saturating_sub(1);
        self.indent();
        self.out.push_str(&format!("</{tag}>\n"));
    }
    /// An element with text; nothing when the text is empty.
    fn leaf(&mut self, tag: &str, text: &str) {
        self.leaf_with(tag, &[], text);
    }
    fn leaf_with(&mut self, tag: &str, attrs: &[(&str, &str)], text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.indent();
        self.out.push_str(&format!("<{tag}{}>{}</{tag}>\n", Self::attrs(attrs), escape(text.trim())));
    }
    /// `<a><b>text</b></a>`, nothing when the text is empty.
    fn wrapped(&mut self, outer: &str, inner: &str, attrs: &[(&str, &str)], text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.open(outer);
        self.leaf_with(inner, attrs, text);
        self.close(outer);
    }
}

fn cii_date(x: &mut Xml, outer: &str, date: &str) {
    x.wrapped(outer, "udt:DateTimeString", &[("format", "102")], &d102(date));
}

fn cii_party(x: &mut Xml, tag: &str, p: &Party, seller: bool) {
    x.open(tag);
    x.leaf("ram:Name", &p.name);
    if seller {
        x.leaf("ram:Description", &p.legal_form);
        x.wrapped("ram:SpecifiedLegalOrganization", "ram:ID", &[], &p.register_id);
        if !(p.contact.is_empty() && p.phone.is_empty() && p.email.is_empty()) {
            x.open("ram:DefinedTradeContact");
            x.leaf("ram:PersonName", &p.contact);
            x.wrapped("ram:TelephoneUniversalCommunication", "ram:CompleteNumber", &[], &p.phone);
            x.wrapped("ram:EmailURIUniversalCommunication", "ram:URIID", &[], &p.email);
            x.close("ram:DefinedTradeContact");
        }
    }
    x.open("ram:PostalTradeAddress");
    x.leaf("ram:PostcodeCode", &p.postcode);
    x.leaf("ram:LineOne", &p.street);
    x.leaf("ram:CityName", &p.city);
    x.leaf("ram:CountryID", &p.country);
    x.close("ram:PostalTradeAddress");
    x.wrapped("ram:URIUniversalCommunication", "ram:URIID", &[("schemeID", "EM")], &p.email);
    x.wrapped("ram:SpecifiedTaxRegistration", "ram:ID", &[("schemeID", "VA")], &p.vat_id);
    if seller {
        x.wrapped("ram:SpecifiedTaxRegistration", "ram:ID", &[("schemeID", "FC")], &p.tax_number);
    }
    x.close(tag);
}

fn cii_tax(x: &mut Xml, category: &str, rate: f64) {
    x.leaf("ram:CategoryCode", category);
    if category != "O" {
        x.leaf("ram:RateApplicablePercent", &num(rate));
    }
}

/// CII (UN/CEFACT Cross Industry Invoice), the XRechnung profile or plain EN 16931.
pub fn write_cii(d: &EInvoiceData, xrechnung: bool) -> String {
    let mut x = Xml::new();
    let root = "rsm:CrossIndustryInvoice";
    x.open_with(root, &[("xmlns:rsm", NS_RSM), ("xmlns:ram", NS_RAM), ("xmlns:udt", NS_UDT), ("xmlns:qdt", NS_QDT)]);
    x.open("rsm:ExchangedDocumentContext");
    if xrechnung {
        x.wrapped("ram:BusinessProcessSpecifiedDocumentContextParameter", "ram:ID", &[], PEPPOL_PROCESS);
    }
    x.wrapped("ram:GuidelineSpecifiedDocumentContextParameter", "ram:ID", &[], if xrechnung { XRECHNUNG } else { EN16931 });
    x.close("rsm:ExchangedDocumentContext");
    x.open("rsm:ExchangedDocument");
    x.leaf("ram:ID", &d.number);
    x.leaf("ram:TypeCode", &d.type_code);
    cii_date(&mut x, "ram:IssueDateTime", &d.issue_date);
    for n in &d.notes {
        x.wrapped("ram:IncludedNote", "ram:Content", &[], n);
    }
    x.close("rsm:ExchangedDocument");
    x.open("rsm:SupplyChainTradeTransaction");
    for l in &d.lines {
        x.open("ram:IncludedSupplyChainTradeLineItem");
        x.wrapped("ram:AssociatedDocumentLineDocument", "ram:LineID", &[], &l.id);
        x.open("ram:SpecifiedTradeProduct");
        x.leaf("ram:SellerAssignedID", &l.sku);
        x.leaf("ram:Name", &l.name);
        x.close("ram:SpecifiedTradeProduct");
        x.open("ram:SpecifiedLineTradeAgreement");
        x.wrapped("ram:NetPriceProductTradePrice", "ram:ChargeAmount", &[], &num(l.price));
        x.close("ram:SpecifiedLineTradeAgreement");
        x.wrapped("ram:SpecifiedLineTradeDelivery", "ram:BilledQuantity", &[("unitCode", l.unit.as_str())], &num(l.quantity));
        x.open("ram:SpecifiedLineTradeSettlement");
        x.open("ram:ApplicableTradeTax");
        x.leaf("ram:TypeCode", "VAT");
        cii_tax(&mut x, &l.category, l.rate);
        x.close("ram:ApplicableTradeTax");
        x.wrapped("ram:SpecifiedTradeSettlementLineMonetarySummation", "ram:LineTotalAmount", &[], &amt(l.net));
        x.close("ram:SpecifiedLineTradeSettlement");
        x.close("ram:IncludedSupplyChainTradeLineItem");
    }
    x.open("ram:ApplicableHeaderTradeAgreement");
    x.leaf("ram:BuyerReference", &d.buyer_reference);
    cii_party(&mut x, "ram:SellerTradeParty", &d.seller, true);
    cii_party(&mut x, "ram:BuyerTradeParty", &d.buyer, false);
    x.close("ram:ApplicableHeaderTradeAgreement");
    x.open("ram:ApplicableHeaderTradeDelivery");
    if !d.delivery_country.is_empty() {
        x.open("ram:ShipToTradeParty");
        x.leaf("ram:Name", &d.buyer.name);
        x.wrapped("ram:PostalTradeAddress", "ram:CountryID", &[], &d.delivery_country);
        x.close("ram:ShipToTradeParty");
    }
    if !d.service_date.is_empty() {
        x.open("ram:ActualDeliverySupplyChainEvent");
        cii_date(&mut x, "ram:OccurrenceDateTime", &d.service_date);
        x.close("ram:ActualDeliverySupplyChainEvent");
    }
    x.close("ram:ApplicableHeaderTradeDelivery");
    x.open("ram:ApplicableHeaderTradeSettlement");
    x.leaf("ram:PaymentReference", &d.payment_reference);
    if !d.tax_currency.is_empty() {
        x.leaf("ram:TaxCurrencyCode", &d.tax_currency);
    }
    x.leaf("ram:InvoiceCurrencyCode", &d.currency);
    if !d.iban.is_empty() {
        x.open("ram:SpecifiedTradeSettlementPaymentMeans");
        x.leaf("ram:TypeCode", "58");
        x.wrapped("ram:PayeePartyCreditorFinancialAccount", "ram:IBANID", &[], &d.iban);
        x.wrapped("ram:PayeeSpecifiedCreditorFinancialInstitution", "ram:BICID", &[], &d.bic);
        x.close("ram:SpecifiedTradeSettlementPaymentMeans");
    }
    for t in &d.taxes {
        x.open("ram:ApplicableTradeTax");
        x.leaf("ram:CalculatedAmount", &amt(t.tax));
        x.leaf("ram:TypeCode", "VAT");
        x.leaf("ram:ExemptionReason", &t.reason);
        x.leaf("ram:BasisAmount", &amt(t.basis));
        cii_tax(&mut x, &t.category, t.rate);
        x.close("ram:ApplicableTradeTax");
    }
    if !d.service_from.is_empty() && !d.service_to.is_empty() {
        x.open("ram:BillingSpecifiedPeriod");
        cii_date(&mut x, "ram:StartDateTime", &d.service_from);
        cii_date(&mut x, "ram:EndDateTime", &d.service_to);
        x.close("ram:BillingSpecifiedPeriod");
    }
    for a in &d.allowances {
        x.open("ram:SpecifiedTradeAllowanceCharge");
        x.wrapped("ram:ChargeIndicator", "udt:Indicator", &[], if a.charge { "true" } else { "false" });
        x.leaf("ram:ActualAmount", &amt(a.amount));
        x.leaf("ram:Reason", &a.reason);
        x.open("ram:CategoryTradeTax");
        x.leaf("ram:TypeCode", "VAT");
        cii_tax(&mut x, &a.category, a.rate);
        x.close("ram:CategoryTradeTax");
        x.close("ram:SpecifiedTradeAllowanceCharge");
    }
    if !d.payment_terms.is_empty() || !d.due_date.is_empty() {
        x.open("ram:SpecifiedTradePaymentTerms");
        x.leaf("ram:Description", &d.payment_terms);
        if !d.due_date.is_empty() {
            cii_date(&mut x, "ram:DueDateDateTime", &d.due_date);
        }
        x.close("ram:SpecifiedTradePaymentTerms");
    }
    let (allowances, charges) = allowance_totals(d);
    x.open("ram:SpecifiedTradeSettlementHeaderMonetarySummation");
    x.leaf("ram:LineTotalAmount", &amt(d.line_total));
    if !d.allowances.is_empty() {
        x.leaf("ram:ChargeTotalAmount", &amt(charges));
        x.leaf("ram:AllowanceTotalAmount", &amt(allowances));
    }
    x.leaf("ram:TaxBasisTotalAmount", &amt(d.line_total - allowances + charges));
    x.leaf_with("ram:TaxTotalAmount", &[("currencyID", d.currency.as_str())], &amt(d.tax_total));
    if !d.tax_currency.is_empty() {
        x.leaf_with("ram:TaxTotalAmount", &[("currencyID", d.tax_currency.as_str())], &amt(d.tax_total_company));
    }
    x.leaf("ram:GrandTotalAmount", &amt(d.grand_total));
    x.leaf("ram:DuePayableAmount", &amt(d.payable));
    x.close("ram:SpecifiedTradeSettlementHeaderMonetarySummation");
    if !d.preceding.is_empty() {
        x.open("ram:InvoiceReferencedDocument");
        x.leaf("ram:IssuerAssignedID", &d.preceding);
        if !d.preceding_date.is_empty() {
            x.wrapped("ram:FormattedIssueDateTime", "qdt:DateTimeString", &[("format", "102")], &d102(&d.preceding_date));
        }
        x.close("ram:InvoiceReferencedDocument");
    }
    x.close("ram:ApplicableHeaderTradeSettlement");
    x.close("rsm:SupplyChainTradeTransaction");
    x.close(root);
    x.out
}

fn allowance_totals(d: &EInvoiceData) -> (f64, f64) {
    let sum = |charge: bool| money::sum(d.allowances.iter().filter(|a| a.charge == charge).map(|a| a.amount));
    (sum(false), sum(true))
}

fn ubl_party(x: &mut Xml, tag: &str, p: &Party, seller: bool) {
    x.open(tag);
    x.open("cac:Party");
    x.leaf_with("cbc:EndpointID", &[("schemeID", "EM")], &p.email);
    x.wrapped("cac:PartyName", "cbc:Name", &[], &p.name);
    x.open("cac:PostalAddress");
    x.leaf("cbc:StreetName", &p.street);
    x.leaf("cbc:CityName", &p.city);
    x.leaf("cbc:PostalZone", &p.postcode);
    x.wrapped("cac:Country", "cbc:IdentificationCode", &[], &p.country);
    x.close("cac:PostalAddress");
    for (id, scheme) in [(&p.vat_id, "VAT"), (&p.tax_number, "TAX")] {
        if !id.is_empty() && (seller || scheme == "VAT") {
            x.open("cac:PartyTaxScheme");
            x.leaf("cbc:CompanyID", id);
            x.wrapped("cac:TaxScheme", "cbc:ID", &[], scheme);
            x.close("cac:PartyTaxScheme");
        }
    }
    x.open("cac:PartyLegalEntity");
    x.leaf("cbc:RegistrationName", &p.name);
    if seller {
        x.leaf("cbc:CompanyID", &p.register_id);
        x.leaf("cbc:CompanyLegalForm", &p.legal_form);
    }
    x.close("cac:PartyLegalEntity");
    if seller && !(p.contact.is_empty() && p.phone.is_empty() && p.email.is_empty()) {
        x.open("cac:Contact");
        x.leaf("cbc:Name", &p.contact);
        x.leaf("cbc:Telephone", &p.phone);
        x.leaf("cbc:ElectronicMail", &p.email);
        x.close("cac:Contact");
    }
    x.close("cac:Party");
    x.close(tag);
}

fn ubl_category(x: &mut Xml, tag: &str, category: &str, rate: f64, reason: &str) {
    x.open(tag);
    x.leaf("cbc:ID", category);
    if category != "O" {
        x.leaf("cbc:Percent", &num(rate));
    }
    x.leaf("cbc:TaxExemptionReason", reason);
    x.wrapped("cac:TaxScheme", "cbc:ID", &[], "VAT");
    x.close(tag);
}

/// UBL 2.1 in the Peppol BIS Billing 3.0 profile.
pub fn write_ubl(d: &EInvoiceData) -> String {
    let credit = d.is_credit_note();
    let root = if credit { "CreditNote" } else { "Invoice" };
    let ns = format!("urn:oasis:names:specification:ubl:schema:xsd:{root}-2");
    let cur = [("currencyID", d.currency.as_str())];
    let mut x = Xml::new();
    x.open_with(root, &[("xmlns", ns.as_str()), ("xmlns:cac", NS_CAC), ("xmlns:cbc", NS_CBC)]);
    x.leaf("cbc:CustomizationID", PEPPOL);
    x.leaf("cbc:ProfileID", PEPPOL_PROCESS);
    x.leaf("cbc:ID", &d.number);
    x.leaf("cbc:IssueDate", &d.issue_date);
    if !credit {
        x.leaf("cbc:DueDate", &d.due_date);
    }
    x.leaf(if credit { "cbc:CreditNoteTypeCode" } else { "cbc:InvoiceTypeCode" }, &d.type_code);
    for n in &d.notes {
        x.leaf("cbc:Note", n);
    }
    x.leaf("cbc:DocumentCurrencyCode", &d.currency);
    if !d.tax_currency.is_empty() {
        x.leaf("cbc:TaxCurrencyCode", &d.tax_currency);
    }
    x.leaf("cbc:BuyerReference", &d.buyer_reference);
    if !d.service_from.is_empty() && !d.service_to.is_empty() {
        x.open("cac:InvoicePeriod");
        x.leaf("cbc:StartDate", &d.service_from);
        x.leaf("cbc:EndDate", &d.service_to);
        x.close("cac:InvoicePeriod");
    }
    if !d.preceding.is_empty() {
        x.open("cac:BillingReference");
        x.open("cac:InvoiceDocumentReference");
        x.leaf("cbc:ID", &d.preceding);
        x.leaf("cbc:IssueDate", &d.preceding_date);
        x.close("cac:InvoiceDocumentReference");
        x.close("cac:BillingReference");
    }
    ubl_party(&mut x, "cac:AccountingSupplierParty", &d.seller, true);
    ubl_party(&mut x, "cac:AccountingCustomerParty", &d.buyer, false);
    if !d.service_date.is_empty() || !d.delivery_country.is_empty() {
        x.open("cac:Delivery");
        x.leaf("cbc:ActualDeliveryDate", &d.service_date);
        if !d.delivery_country.is_empty() {
            x.open("cac:DeliveryLocation");
            x.open("cac:Address");
            x.wrapped("cac:Country", "cbc:IdentificationCode", &[], &d.delivery_country);
            x.close("cac:Address");
            x.close("cac:DeliveryLocation");
        }
        x.close("cac:Delivery");
    }
    if !d.iban.is_empty() {
        x.open("cac:PaymentMeans");
        x.leaf("cbc:PaymentMeansCode", "58");
        x.leaf("cbc:PaymentID", &d.payment_reference);
        x.open("cac:PayeeFinancialAccount");
        x.leaf("cbc:ID", &d.iban);
        x.wrapped("cac:FinancialInstitutionBranch", "cbc:ID", &[], &d.bic);
        x.close("cac:PayeeFinancialAccount");
        x.close("cac:PaymentMeans");
    }
    x.wrapped("cac:PaymentTerms", "cbc:Note", &[], &d.payment_terms);
    for a in &d.allowances {
        x.open("cac:AllowanceCharge");
        x.leaf("cbc:ChargeIndicator", if a.charge { "true" } else { "false" });
        x.leaf("cbc:AllowanceChargeReason", &a.reason);
        x.leaf_with("cbc:Amount", &cur, &amt(a.amount));
        ubl_category(&mut x, "cac:TaxCategory", &a.category, a.rate, "");
        x.close("cac:AllowanceCharge");
    }
    x.open("cac:TaxTotal");
    x.leaf_with("cbc:TaxAmount", &cur, &amt(d.tax_total));
    for t in &d.taxes {
        x.open("cac:TaxSubtotal");
        x.leaf_with("cbc:TaxableAmount", &cur, &amt(t.basis));
        x.leaf_with("cbc:TaxAmount", &cur, &amt(t.tax));
        ubl_category(&mut x, "cac:TaxCategory", &t.category, t.rate, &t.reason);
        x.close("cac:TaxSubtotal");
    }
    x.close("cac:TaxTotal");
    if !d.tax_currency.is_empty() {
        x.open("cac:TaxTotal");
        x.leaf_with("cbc:TaxAmount", &[("currencyID", d.tax_currency.as_str())], &amt(d.tax_total_company));
        x.close("cac:TaxTotal");
    }
    let (allowances, charges) = allowance_totals(d);
    let exclusive = d.line_total - allowances + charges;
    x.open("cac:LegalMonetaryTotal");
    x.leaf_with("cbc:LineExtensionAmount", &cur, &amt(d.line_total));
    x.leaf_with("cbc:TaxExclusiveAmount", &cur, &amt(exclusive));
    x.leaf_with("cbc:TaxInclusiveAmount", &cur, &amt(d.grand_total));
    if !d.allowances.is_empty() {
        x.leaf_with("cbc:AllowanceTotalAmount", &cur, &amt(allowances));
        x.leaf_with("cbc:ChargeTotalAmount", &cur, &amt(charges));
    }
    x.leaf_with("cbc:PayableAmount", &cur, &amt(d.payable));
    x.close("cac:LegalMonetaryTotal");
    let (line_tag, qty_tag) = if credit { ("cac:CreditNoteLine", "cbc:CreditedQuantity") } else { ("cac:InvoiceLine", "cbc:InvoicedQuantity") };
    for l in &d.lines {
        x.open(line_tag);
        x.leaf("cbc:ID", &l.id);
        x.leaf_with(qty_tag, &[("unitCode", l.unit.as_str())], &num(l.quantity));
        x.leaf_with("cbc:LineExtensionAmount", &cur, &amt(l.net));
        x.open("cac:Item");
        x.leaf("cbc:Name", &l.name);
        x.wrapped("cac:SellersItemIdentification", "cbc:ID", &[], &l.sku);
        ubl_category(&mut x, "cac:ClassifiedTaxCategory", &l.category, l.rate, "");
        x.close("cac:Item");
        x.wrapped("cac:Price", "cbc:PriceAmount", &cur, &num(l.price));
        x.close(line_tag);
    }
    x.close(root);
    x.out
}

// ───────────────────────────── reading XML ─────────────────────────────

/// An element of a parsed XML document, by its local name (without prefix).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    /// The element at a path of local names.
    pub fn at(&self, path: &[&str]) -> Option<&Node> {
        path.iter().try_fold(self, |n, p| n.child(p))
    }
    /// The text at a path ("" when absent).
    pub fn text_at(&self, path: &[&str]) -> String {
        self.at(path).map(|n| n.text.trim().to_string()).unwrap_or_default()
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_string()
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let hex = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X"));
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => match (hex, entity.strip_prefix('#')) {
                (Some(h), _) => u32::from_str_radix(h, 16).ok().and_then(char::from_u32),
                (None, Some(d)) => d.parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            },
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse an XML document into its tree of elements (tolerant: namespaces
/// are dropped, comments and processing instructions skipped). A document
/// type declaration is refused.
pub fn parse_xml(xml: &str) -> Result<Node, String> {
    if xml.len() > MAX_XML {
        return Err("The XML file is too large".into());
    }
    let s = xml.trim_start_matches('\u{feff}');
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut i = 0;
    let bytes = s.as_bytes();
    let bad = || "The file is not well-formed XML".to_string();
    while i < s.len() {
        if bytes[i] == b'<' {
            let rest = &s[i..];
            if rest.starts_with("<?") {
                i += rest.find("?>").ok_or_else(bad)? + 2;
            } else if rest.starts_with("<!--") {
                i += rest.find("-->").ok_or_else(bad)? + 3;
            } else if rest.starts_with("<![CDATA[") {
                let end = rest.find("]]>").ok_or_else(bad)?;
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&rest[9..end]);
                }
                i += end + 3;
            } else if rest.starts_with("<!") {
                return Err("XML with a document type declaration (DTD) is not accepted".into());
            } else if rest.starts_with("</") {
                let end = rest.find('>').ok_or_else(bad)?;
                let name = local(rest[2..end].trim());
                let node = stack.pop().ok_or_else(bad)?;
                if node.name != name {
                    return Err(format!("The XML is not well-formed: <{}> is closed by </{name}>", node.name));
                }
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => root = Some(node),
                }
                i += end + 1;
            } else {
                // A start tag: name, attributes, and whether it closes itself.
                let mut j = 1;
                let mut quote: Option<u8> = None;
                while i + j < s.len() {
                    let b = bytes[i + j];
                    match quote {
                        Some(q) if b == q => quote = None,
                        Some(_) => {}
                        None if b == b'"' || b == b'\'' => quote = Some(b),
                        None if b == b'>' => break,
                        None => {}
                    }
                    j += 1;
                }
                if i + j >= s.len() {
                    return Err(bad());
                }
                let inner = &s[i + 1..i + j];
                let closed = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
                let mut node = Node { name: local(&inner[..name_end]), ..Default::default() };
                let mut a = inner[name_end..].trim();
                while let Some(eq) = a.find('=') {
                    let key = a[..eq].trim();
                    let after = a[eq + 1..].trim_start();
                    let q = after.chars().next().ok_or_else(bad)?;
                    if q != '"' && q != '\'' {
                        return Err(bad());
                    }
                    let close = after[1..].find(q).ok_or_else(bad)?;
                    if !key.starts_with("xmlns") {
                        node.attrs.push((local(key), unescape(&after[1..1 + close])));
                    }
                    a = after[close + 2..].trim_start();
                }
                if closed {
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(node),
                        None => root = Some(node),
                    }
                } else {
                    if stack.len() >= MAX_DEPTH {
                        return Err("The XML is nested too deeply".into());
                    }
                    stack.push(node);
                }
                i += j + 1;
            }
        } else {
            let end = s[i..].find('<').map_or(s.len(), |e| i + e);
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&unescape(&s[i..end]));
            }
            i = end;
        }
    }
    if !stack.is_empty() {
        return Err(bad());
    }
    root.ok_or_else(|| "The file contains no XML element".to_string())
}

fn number(n: &Node, path: &[&str]) -> f64 {
    n.text_at(path).replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

/// Read an e-invoice (CII or UBL, invoice or credit note).
pub fn read_einvoice(xml: &str) -> Result<EInvoiceData, String> {
    let root = parse_xml(xml)?;
    match root.name.as_str() {
        "CrossIndustryInvoice" => Ok(read_cii(&root)),
        "Invoice" | "CreditNote" => Ok(read_ubl(&root)),
        other => Err(format!(
            "This is not an e-invoice: its root element is <{other}>. JERP reads invoices and credit notes in the CII (XRechnung, ZUGFeRD / Factur-X XML) and UBL (Peppol) formats"
        )),
    }
}

fn cii_party_of(n: Option<&Node>) -> Party {
    let Some(n) = n else { return Party::default() };
    let mut p = Party {
        name: n.text_at(&["Name"]),
        street: n.text_at(&["PostalTradeAddress", "LineOne"]),
        postcode: n.text_at(&["PostalTradeAddress", "PostcodeCode"]),
        city: n.text_at(&["PostalTradeAddress", "CityName"]),
        country: n.text_at(&["PostalTradeAddress", "CountryID"]),
        register_id: n.text_at(&["SpecifiedLegalOrganization", "ID"]),
        legal_form: n.text_at(&["Description"]),
        email: n.text_at(&["URIUniversalCommunication", "URIID"]),
        contact: n.text_at(&["DefinedTradeContact", "PersonName"]),
        phone: n.text_at(&["DefinedTradeContact", "TelephoneUniversalCommunication", "CompleteNumber"]),
        ..Default::default()
    };
    if p.email.is_empty() {
        p.email = n.text_at(&["DefinedTradeContact", "EmailURIUniversalCommunication", "URIID"]);
    }
    for reg in n.all("SpecifiedTaxRegistration") {
        let Some(id) = reg.child("ID") else { continue };
        match id.attr("schemeID") {
            Some("VA") => p.vat_id = normalize_vat_id(&id.text),
            _ => p.tax_number = id.text.trim().to_string(),
        }
    }
    p
}

fn read_cii(root: &Node) -> EInvoiceData {
    let doc = root.child("ExchangedDocument");
    let tx = root.child("SupplyChainTradeTransaction");
    let agreement = tx.and_then(|t| t.child("ApplicableHeaderTradeAgreement"));
    let settlement = tx.and_then(|t| t.child("ApplicableHeaderTradeSettlement"));
    let empty = Node::default();
    let st = settlement.unwrap_or(&empty);
    let date = |n: Option<&Node>| n.map(|n| iso_date(&n.text_at(&["DateTimeString"]))).unwrap_or_default();
    let mut d = EInvoiceData {
        syntax: "CII".into(),
        guideline: root.text_at(&["ExchangedDocumentContext", "GuidelineSpecifiedDocumentContextParameter", "ID"]),
        number: doc.map(|n| n.text_at(&["ID"])).unwrap_or_default(),
        type_code: doc.map(|n| n.text_at(&["TypeCode"])).unwrap_or_default(),
        issue_date: date(doc.and_then(|n| n.child("IssueDateTime"))),
        notes: doc.map(|n| n.all("IncludedNote").map(|x| x.text_at(&["Content"])).filter(|t| !t.is_empty()).collect()).unwrap_or_default(),
        buyer_reference: agreement.map(|a| a.text_at(&["BuyerReference"])).unwrap_or_default(),
        seller: cii_party_of(agreement.and_then(|a| a.child("SellerTradeParty"))),
        buyer: cii_party_of(agreement.and_then(|a| a.child("BuyerTradeParty"))),
        currency: st.text_at(&["InvoiceCurrencyCode"]),
        payment_reference: st.text_at(&["PaymentReference"]),
        iban: st.text_at(&["SpecifiedTradeSettlementPaymentMeans", "PayeePartyCreditorFinancialAccount", "IBANID"]),
        bic: st.text_at(&["SpecifiedTradeSettlementPaymentMeans", "PayeeSpecifiedCreditorFinancialInstitution", "BICID"]),
        payment_terms: st.text_at(&["SpecifiedTradePaymentTerms", "Description"]),
        due_date: date(st.at(&["SpecifiedTradePaymentTerms", "DueDateDateTime"])),
        service_from: date(st.at(&["BillingSpecifiedPeriod", "StartDateTime"])),
        service_to: date(st.at(&["BillingSpecifiedPeriod", "EndDateTime"])),
        service_date: date(tx.and_then(|t| t.at(&["ApplicableHeaderTradeDelivery", "ActualDeliverySupplyChainEvent", "OccurrenceDateTime"]))),
        preceding: st.text_at(&["InvoiceReferencedDocument", "IssuerAssignedID"]),
        line_total: number(st, &["SpecifiedTradeSettlementHeaderMonetarySummation", "LineTotalAmount"]),
        tax_total: number(st, &["SpecifiedTradeSettlementHeaderMonetarySummation", "TaxTotalAmount"]),
        grand_total: number(st, &["SpecifiedTradeSettlementHeaderMonetarySummation", "GrandTotalAmount"]),
        payable: number(st, &["SpecifiedTradeSettlementHeaderMonetarySummation", "DuePayableAmount"]),
        ..Default::default()
    };
    for t in st.all("ApplicableTradeTax") {
        d.taxes.push(TaxGroup {
            category: t.text_at(&["CategoryCode"]),
            rate: number(t, &["RateApplicablePercent"]),
            basis: number(t, &["BasisAmount"]),
            tax: number(t, &["CalculatedAmount"]),
            reason: t.text_at(&["ExemptionReason"]),
        });
    }
    for a in st.all("SpecifiedTradeAllowanceCharge") {
        d.allowances.push(Allowance {
            charge: a.text_at(&["ChargeIndicator", "Indicator"]).eq_ignore_ascii_case("true"),
            amount: number(a, &["ActualAmount"]),
            reason: a.text_at(&["Reason"]),
            category: a.text_at(&["CategoryTradeTax", "CategoryCode"]),
            rate: number(a, &["CategoryTradeTax", "RateApplicablePercent"]),
        });
    }
    for (i, item) in tx.map(|t| t.all("IncludedSupplyChainTradeLineItem").collect::<Vec<_>>()).unwrap_or_default().into_iter().enumerate() {
        let settle = item.child("SpecifiedLineTradeSettlement");
        let qty_node = item.at(&["SpecifiedLineTradeDelivery", "BilledQuantity"]);
        let basis = number(item, &["SpecifiedLineTradeAgreement", "NetPriceProductTradePrice", "BasisQuantity"]);
        let mut price = number(item, &["SpecifiedLineTradeAgreement", "NetPriceProductTradePrice", "ChargeAmount"]);
        if basis > 0.0 && basis != 1.0 {
            price /= basis;
        }
        d.lines.push(Line {
            id: match item.text_at(&["AssociatedDocumentLineDocument", "LineID"]) {
                id if id.is_empty() => (i + 1).to_string(),
                id => id,
            },
            name: item.text_at(&["SpecifiedTradeProduct", "Name"]),
            sku: item.text_at(&["SpecifiedTradeProduct", "SellerAssignedID"]),
            quantity: qty_node.map(|q| q.text.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)).unwrap_or(0.0),
            unit: qty_node.and_then(|q| q.attr("unitCode")).unwrap_or("C62").to_string(),
            price,
            net: settle.map(|s| number(s, &["SpecifiedTradeSettlementLineMonetarySummation", "LineTotalAmount"])).unwrap_or(0.0),
            category: settle.map(|s| s.text_at(&["ApplicableTradeTax", "CategoryCode"])).unwrap_or_default(),
            rate: settle.map(|s| number(s, &["ApplicableTradeTax", "RateApplicablePercent"])).unwrap_or(0.0),
        });
    }
    d
}

fn ubl_party_of(n: Option<&Node>) -> Party {
    let Some(n) = n.and_then(|n| n.child("Party")) else { return Party::default() };
    let mut p = Party {
        name: n.text_at(&["PartyLegalEntity", "RegistrationName"]),
        street: n.text_at(&["PostalAddress", "StreetName"]),
        postcode: n.text_at(&["PostalAddress", "PostalZone"]),
        city: n.text_at(&["PostalAddress", "CityName"]),
        country: n.text_at(&["PostalAddress", "Country", "IdentificationCode"]),
        register_id: n.text_at(&["PartyLegalEntity", "CompanyID"]),
        legal_form: n.text_at(&["PartyLegalEntity", "CompanyLegalForm"]),
        email: n.text_at(&["Contact", "ElectronicMail"]),
        contact: n.text_at(&["Contact", "Name"]),
        phone: n.text_at(&["Contact", "Telephone"]),
        ..Default::default()
    };
    if p.name.is_empty() {
        p.name = n.text_at(&["PartyName", "Name"]);
    }
    if let Some(e) = n.child("EndpointID").filter(|e| e.attr("schemeID") == Some("EM")) {
        p.email = e.text.trim().to_string();
    }
    for scheme in n.all("PartyTaxScheme") {
        let id = scheme.text_at(&["CompanyID"]);
        if scheme.text_at(&["TaxScheme", "ID"]).eq_ignore_ascii_case("VAT") {
            p.vat_id = normalize_vat_id(&id);
        } else {
            p.tax_number = id;
        }
    }
    p
}

fn read_ubl(root: &Node) -> EInvoiceData {
    let credit = root.name == "CreditNote";
    let total = root.child("LegalMonetaryTotal");
    let money_at = |path: &[&str]| total.map(|t| number(t, path)).unwrap_or(0.0);
    let mut d = EInvoiceData {
        syntax: "UBL".into(),
        guideline: root.text_at(&["CustomizationID"]),
        number: root.text_at(&["ID"]),
        type_code: root.text_at(&[if credit { "CreditNoteTypeCode" } else { "InvoiceTypeCode" }]),
        issue_date: root.text_at(&["IssueDate"]),
        due_date: match root.text_at(&["DueDate"]) {
            d if d.is_empty() => root.text_at(&["PaymentMeans", "PaymentDueDate"]),
            d => d,
        },
        notes: root.all("Note").map(|n| n.text.trim().to_string()).filter(|t| !t.is_empty()).collect(),
        currency: root.text_at(&["DocumentCurrencyCode"]),
        buyer_reference: root.text_at(&["BuyerReference"]),
        service_from: root.text_at(&["InvoicePeriod", "StartDate"]),
        service_to: root.text_at(&["InvoicePeriod", "EndDate"]),
        service_date: root.text_at(&["Delivery", "ActualDeliveryDate"]),
        preceding: root.text_at(&["BillingReference", "InvoiceDocumentReference", "ID"]),
        preceding_date: root.text_at(&["BillingReference", "InvoiceDocumentReference", "IssueDate"]),
        seller: ubl_party_of(root.child("AccountingSupplierParty")),
        buyer: ubl_party_of(root.child("AccountingCustomerParty")),
        iban: root.text_at(&["PaymentMeans", "PayeeFinancialAccount", "ID"]),
        bic: root.text_at(&["PaymentMeans", "PayeeFinancialAccount", "FinancialInstitutionBranch", "ID"]),
        payment_reference: root.text_at(&["PaymentMeans", "PaymentID"]),
        payment_terms: root.text_at(&["PaymentTerms", "Note"]),
        line_total: money_at(&["LineExtensionAmount"]),
        grand_total: money_at(&["TaxInclusiveAmount"]),
        payable: money_at(&["PayableAmount"]),
        tax_total: root.all("TaxTotal").map(|t| number(t, &["TaxAmount"])).next().unwrap_or(0.0),
        ..Default::default()
    };
    if d.type_code.is_empty() && credit {
        d.type_code = "381".into();
    }
    for t in root.all("TaxTotal").flat_map(|t| t.all("TaxSubtotal")) {
        d.taxes.push(TaxGroup {
            category: t.text_at(&["TaxCategory", "ID"]),
            rate: number(t, &["TaxCategory", "Percent"]),
            basis: number(t, &["TaxableAmount"]),
            tax: number(t, &["TaxAmount"]),
            reason: t.text_at(&["TaxCategory", "TaxExemptionReason"]),
        });
    }
    for a in root.all("AllowanceCharge") {
        d.allowances.push(Allowance {
            charge: a.text_at(&["ChargeIndicator"]).eq_ignore_ascii_case("true"),
            amount: number(a, &["Amount"]),
            reason: a.text_at(&["AllowanceChargeReason"]),
            category: a.text_at(&["TaxCategory", "ID"]),
            rate: number(a, &["TaxCategory", "Percent"]),
        });
    }
    let (line_tag, qty_tag) = if credit { ("CreditNoteLine", "CreditedQuantity") } else { ("InvoiceLine", "InvoicedQuantity") };
    for (i, l) in root.all(line_tag).enumerate() {
        let qty = l.child(qty_tag);
        let basis = number(l, &["Price", "BaseQuantity"]);
        let mut price = number(l, &["Price", "PriceAmount"]);
        if basis > 0.0 && basis != 1.0 {
            price /= basis;
        }
        d.lines.push(Line {
            id: match l.text_at(&["ID"]) {
                id if id.is_empty() => (i + 1).to_string(),
                id => id,
            },
            name: match l.text_at(&["Item", "Name"]) {
                n if n.is_empty() => l.text_at(&["Item", "Description"]),
                n => n,
            },
            sku: l.text_at(&["Item", "SellersItemIdentification", "ID"]),
            quantity: qty.map(|q| q.text.trim().parse::<f64>().unwrap_or(0.0)).unwrap_or(0.0),
            unit: qty.and_then(|q| q.attr("unitCode")).unwrap_or("C62").to_string(),
            price,
            net: number(l, &["LineExtensionAmount"]),
            category: l.text_at(&["Item", "ClassifiedTaxCategory", "ID"]),
            rate: number(l, &["Item", "ClassifiedTaxCategory", "Percent"]),
        });
    }
    d
}

// ───────────────────────────── into a draft bill ─────────────────────────────

/// A vendor's e-invoice read into a draft bill.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EInvoiceImport {
    /// The draft bill (its vendor is set when the vendor exists).
    pub bill: Bill,
    /// A vendor to create first (none of the vendors has its VAT ID or name).
    pub new_vendor: Option<Vendor>,
    /// What to check before posting (totals that differ, another buyer …).
    pub warnings: Vec<String>,
    /// What was read, for people: "XRechnung (CII) invoice 2026-118".
    pub summary: String,
}

impl Database {
    /// The purchase tax code for an e-invoice's VAT category and rate.
    fn purchase_code(&self, category: &str, rate: f64, position: TaxPosition) -> Option<TaxCode> {
        let codes = &self.settings.tax.codes;
        let of_kind = |k: TaxKind| codes.iter().find(|c| c.active && c.kind == k).cloned();
        let standard = codes.iter().find(|c| c.active && c.kind == TaxKind::Standard).cloned();
        // The code the domestic standard rate maps to for the vendor's position.
        let mapped = |service: bool| -> Option<TaxCode> {
            let base = standard.as_ref()?;
            let m = self.settings.tax.mappings.iter().find(|m| m.purchases && m.position == position && m.code.eq_ignore_ascii_case(&base.code))?;
            let to = if service && !m.services.trim().is_empty() { &m.services } else { &m.goods };
            self.tax_code(to).cloned()
        };
        match category {
            "S" => codes.iter().find(|c| c.active && c.kind.charged() && money::same(c.rate, rate)).cloned(),
            "Z" | "G" => of_kind(TaxKind::Zero),
            "E" => of_kind(TaxKind::Exempt),
            "O" => of_kind(TaxKind::OutOfScope).or_else(|| of_kind(TaxKind::Zero)),
            "K" => mapped(false).filter(|c| c.kind == TaxKind::IntraEuAcquisition).or_else(|| of_kind(TaxKind::IntraEuAcquisition)),
            "AE" => mapped(true).filter(|c| c.kind == TaxKind::ReverseChargeReceived).or_else(|| of_kind(TaxKind::ReverseChargeReceived)),
            _ => None,
        }
    }

    /// Read a vendor's e-invoice (CII or UBL) into a draft bill: the vendor
    /// found by VAT ID or name (or a new one), the lines with tax codes, the
    /// due date and the vendor's number. Totals that differ from the file are
    /// reported as warnings; nothing is saved.
    pub fn bill_from_einvoice(&self, xml: &str) -> Result<EInvoiceImport, String> {
        let d = read_einvoice(xml)?;
        if d.number.is_empty() {
            return Err("The e-invoice has no invoice number".into());
        }
        if d.lines.is_empty() {
            return Err("The e-invoice has no lines".into());
        }
        let mut warnings = Vec::new();
        let currency = self.settings.currency.trim().to_uppercase();
        // Another currency of the company's: the bill is in it.
        let bill_currency = d.currency.trim().to_uppercase();
        if !bill_currency.is_empty() && bill_currency != currency && !self.settings.currencies.currencies.contains(&bill_currency) {
            return Err(format!(
                "The e-invoice is in {}, the books are kept in {currency}. Add {} in Company settings → Currencies to enter it",
                d.currency, bill_currency
            ));
        }
        // Is it for us?
        let ours = normalize_vat_id(&self.settings.tax_id);
        if !d.buyer.vat_id.is_empty() && !ours.is_empty() && d.buyer.vat_id != ours {
            warnings.push(format!("The e-invoice is addressed to VAT ID {} ({}), not to yours ({ours})", d.buyer.vat_id, d.buyer.name));
        }
        // The vendor: by VAT ID, else by name.
        let same_name = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let vendor = self
            .vendors
            .iter()
            .find(|v| !d.seller.vat_id.is_empty() && normalize_vat_id(&v.tax_id) == d.seller.vat_id)
            .or_else(|| self.vendors.iter().find(|v| !d.seller.name.is_empty() && same_name(&v.name, &d.seller.name)));
        if let Some(v) = vendor {
            if let Some(b) = self.bills.iter().find(|b| b.vendor_id == Some(v.id) && same_name(&b.vendor_reference, &d.number) && b.status != InvoiceStatus::Cancelled) {
                return Err(format!("Invoice {} of {} is already entered as bill {}", d.number, v.name, b.title()));
            }
        }
        let own_country = country_iso(&self.settings.country);
        let seller_country = if d.seller.country.is_empty() { vat_id_country(&d.seller.vat_id).map(str::to_string) } else { Some(d.seller.country.to_uppercase()) };
        let position = match vendor {
            Some(v) => v.tax_position,
            None => match (&seller_country, &own_country) {
                (Some(c), Some(o)) if c == o => TaxPosition::Domestic,
                (Some(c), _) if crate::tax::is_eu_country(c) && !d.seller.vat_id.is_empty() => TaxPosition::EuBusiness,
                (Some(_), Some(_)) => TaxPosition::NonEu,
                _ => TaxPosition::Domestic,
            },
        };
        let new_vendor = vendor.is_none().then(|| {
            let city = format!("{} {}", d.seller.postcode, d.seller.city).trim().to_string();
            Vendor {
                name: if d.seller.name.is_empty() { format!("Vendor of e-invoice {}", d.number) } else { d.seller.name.clone() },
                contact_person: d.seller.contact.clone(),
                email: if crate::util::is_email(&d.seller.email) { d.seller.email.clone() } else { String::new() },
                phone: d.seller.phone.clone(),
                address: d.seller.street.clone(),
                city,
                country: seller_country.clone().unwrap_or_default(),
                tax_id: if d.seller.vat_id.is_empty() { d.seller.tax_number.clone() } else { d.seller.vat_id.clone() },
                tax_position: position,
                notes: if d.iban.is_empty() { String::new() } else { format!("IBAN {} {}", d.iban, d.bic).trim().to_string() },
                ..Default::default()
            }
        });
        // A negative invoice is a credit note.
        let negative = d.payable < 0.0 || (d.payable == 0.0 && d.grand_total < 0.0);
        let credit = d.is_credit_note() || negative;
        let sign = if negative { -1.0 } else { 1.0 };
        let mut lines = Vec::new();
        for l in &d.lines {
            let code = self.purchase_code(&l.category, l.rate, position);
            let (mut qty, mut price) = (l.quantity, l.price * sign);
            if qty < 0.0 {
                qty = -qty;
                price = -price;
            }
            let net = l.net * sign;
            let mut description = l.name.clone();
            // Prices the lines do not explain (allowances on the line, a base
            // quantity): the line's net amount as one unit.
            if qty == 0.0 || !money::same(money::line_net(qty, price, 0.0), net) {
                if qty != 0.0 {
                    description = format!("{description} ({} × {})", num(qty), num(price));
                }
                qty = 1.0;
                price = net;
            }
            if code.is_none() && !l.category.is_empty() {
                warnings.push(format!("Line {}: no tax code for VAT category {} at {} %; check its tax", l.id, l.category, num(l.rate)));
            }
            let product = (!l.sku.is_empty()).then(|| self.products.iter().find(|p| same_name(&p.sku, &l.sku))).flatten();
            lines.push(DocLine {
                product_id: product.map(|p| p.id),
                description,
                quantity: qty,
                unit_price: price,
                tax_rate: code.as_ref().map_or(l.rate, |c| c.charged_rate()),
                tax_code: code.map(|c| c.code).unwrap_or_default(),
                ..Default::default()
            });
        }
        for a in &d.allowances {
            let code = self.purchase_code(&a.category, a.rate, position);
            let amount = (if a.charge { a.amount } else { -a.amount }) * sign;
            lines.push(DocLine {
                description: format!("{}{}", if a.charge { "Charge" } else { "Allowance" }, if a.reason.is_empty() { String::new() } else { format!(": {}", a.reason) }),
                quantity: 1.0,
                unit_price: amount,
                tax_rate: code.as_ref().map_or(a.rate, |c| c.charged_rate()),
                tax_code: code.map(|c| c.code).unwrap_or_default(),
                ..Default::default()
            });
        }
        let (_, tax, total) = totals(&lines);
        let (file_tax, file_total) = (d.tax_total * sign, d.grand_total * sign);
        if (d.tax_total != 0.0 || d.grand_total != 0.0) && !money::same(tax, file_tax) {
            warnings.push(format!("The VAT of the lines is {tax:.2}, the e-invoice states {file_tax:.2}: check the tax codes before posting"));
        }
        if d.grand_total != 0.0 && !money::same(total, file_total) {
            warnings.push(format!("The lines total {total:.2}, the e-invoice states {file_total:.2}: check the lines before posting"));
        }
        let credits_bill_id = if credit && !d.preceding.is_empty() {
            vendor.and_then(|v| self.bills.iter().find(|b| b.vendor_id == Some(v.id) && !b.credit_note && same_name(&b.vendor_reference, &d.preceding)).map(|b| b.id))
        } else {
            None
        };
        let profile = if d.guideline.contains("xrechnung") {
            "XRechnung"
        } else if d.guideline.contains("peppol") {
            "Peppol"
        } else {
            "EN 16931"
        };
        let summary = format!("{profile} ({}) {} {} of {}", d.syntax, if credit { "credit note" } else { "invoice" }, d.number, d.seller.name);
        let mut notes = vec![format!("From e-invoice: {summary}")];
        notes.extend(d.notes.iter().take(5).map(|n| n.chars().take(500).collect::<String>()));
        let bill = Bill {
            vendor_id: vendor.map(|v| v.id),
            currency: if bill_currency == currency { String::new() } else { bill_currency },
            vendor_reference: d.number.clone(),
            date: if d.issue_date.is_empty() { String::new() } else { iso_date(&d.issue_date) },
            due_date: if d.due_date.is_empty() { String::new() } else { iso_date(&d.due_date) },
            lines,
            notes: notes.join("\n"),
            credit_note: credit,
            credits_bill_id,
            service_date: d.service_date.clone(),
            service_from: d.service_from.clone(),
            service_to: d.service_to.clone(),
            ..Default::default()
        };
        Ok(EInvoiceImport { bill, new_vendor, warnings, summary })
    }
}
