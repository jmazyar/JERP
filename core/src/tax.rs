//! VAT: tax codes and what they post where, the tax position of customers
//! and vendors, VAT ID checks, the VAT return by box, the EU sales list
//! (recapitulative statement), income and costs per cost center and project,
//! and the legal details the company prints on its invoices.
//!
//! * A [`TaxCode`] says what a line is taxed by: its rate, its kind (standard,
//!   intra-EU supply, reverse charge …), the VAT accounts it posts to, the
//!   boxes of the VAT return its amounts go to and the note printed on the
//!   invoice. Templates for some countries fill them in ([`template`]); the
//!   company can change every code in its settings.
//! * A line without a code is taxed by its rate: the company's domestic code
//!   with that rate, or else a plain rate on the standard VAT accounts. So
//!   documents from before tax codes keep their figures.
//! * Customers and vendors have a [`TaxPosition`]. The mapping table in the
//!   settings turns a product's (domestic) code into the code for that
//!   position, e.g. 19 % into a tax-free intra-EU supply.
//! * Postings from documents carry their tax code ([`TaxTag`] on the journal
//!   line), so the VAT return by box comes straight from the ledger.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::reports::range_bound;

/// A choice stored by its variant name, with a label for people.
macro_rules! choice {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident => $label:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vm])* $v),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            /// The stored names, for choice lists.
            pub const NAMES: &'static [&'static str] = &[$(stringify!($v)),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$v => stringify!($v)),+
                }
            }

            /// What people read.
            pub fn label(self) -> &'static str {
                match self {
                    $($name::$v => $label),+
                }
            }

            pub fn parse(s: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|x| x.as_str() == s)
            }
        }
    };
}

choice!(
    /// What a tax code is for. It decides what the code posts, whether VAT
    /// is shown on the document and what an e-invoice says about it.
    TaxKind {
        #[default]
        Standard => "Standard rate",
        Reduced => "Reduced rate",
        Zero => "Zero rate",
        Exempt => "Exempt",
        OutOfScope => "Not taxable here (place of supply abroad)",
        IntraEuSupply => "Intra-EU supply of goods (tax-free)",
        IntraEuAcquisition => "Intra-EU acquisition (VAT self-assessed)",
        ReverseChargeReceived => "Reverse charge received (VAT self-assessed)",
        ReverseChargeIssued => "Reverse charge supplied (the customer accounts for the VAT)",
        Export => "Export outside the EU (tax-free)",
        ImportVat => "Import VAT paid (the line amount is the VAT)",
    }
);

choice!(
    /// How sales to a customer, or purchases from a vendor, are taxed.
    TaxPosition {
        #[default]
        Domestic => "Domestic",
        EuBusiness => "EU business (with VAT ID)",
        EuConsumer => "EU consumer (no VAT ID)",
        NonEu => "Outside the EU",
    }
);

choice!(
    /// Ready-made tax codes and mappings.
    TaxTemplate {
        #[default]
        Germany => "Germany (19 % / 7 %, advance return boxes)",
        Austria => "Austria (20 % / 10 % / 13 %, advance return boxes)",
        GenericEu => "Other EU country (20 % / 10 %, generic boxes)",
        UnitedKingdom => "United Kingdom (20 % / 5 %, VAT return boxes 1–9)",
        NoVat => "No VAT (sales tax as a rate per line)",
    }
);

choice!(
    /// The XML format of e-invoices (EN 16931).
    EInvoiceFormat {
        #[default]
        XRechnungCii => "XRechnung (CII syntax), also read as ZUGFeRD / Factur-X XML",
        En16931Cii => "EN 16931 (CII syntax), the ZUGFeRD / Factur-X EN 16931 profile",
        PeppolUbl => "Peppol BIS Billing 3.0 (UBL syntax)",
    }
);

choice!(
    /// What a journal line is for its tax code.
    TaxRole {
        #[default]
        SaleBase => "Sales, net",
        SaleTax => "Output VAT",
        PurchaseBase => "Purchases, net",
        PurchaseDue => "VAT due on purchases (self-assessed)",
        Input => "Input VAT",
    }
);

impl TaxKind {
    /// VAT shown and charged on the document.
    pub fn charged(self) -> bool {
        matches!(self, TaxKind::Standard | TaxKind::Reduced | TaxKind::Zero)
    }
    /// The buyer accounts for the VAT: it is posted as owed and as input VAT.
    pub fn self_assessed(self) -> bool {
        matches!(self, TaxKind::IntraEuAcquisition | TaxKind::ReverseChargeReceived)
    }
    /// Sales of these name the VAT IDs of both sides and go to the EU sales list.
    pub fn needs_vat_ids(self) -> bool {
        matches!(self, TaxKind::IntraEuSupply | TaxKind::ReverseChargeIssued)
    }
    /// The VAT category of EN 16931 (UNTDID 5305).
    pub fn category(self, rate: f64) -> &'static str {
        match self {
            TaxKind::Standard | TaxKind::Reduced if rate > 0.0 => "S",
            TaxKind::Exempt => "E",
            TaxKind::OutOfScope => "O",
            TaxKind::IntraEuSupply => "K",
            TaxKind::ReverseChargeIssued => "AE",
            TaxKind::Export => "G",
            _ => "Z",
        }
    }
    /// The note an invoice needs when the code has none of its own.
    pub fn default_note(self) -> &'static str {
        match self {
            TaxKind::Exempt => "Exempt from VAT",
            TaxKind::OutOfScope => "Not subject to VAT here: the place of supply is abroad",
            TaxKind::IntraEuSupply => "Tax-free intra-Community supply",
            TaxKind::ReverseChargeIssued => "Reverse charge: tax liability of the recipient",
            TaxKind::Export => "Tax-free export outside the EU",
            _ => "",
        }
    }
}

/// A tax code of the company.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaxCode {
    /// Short and unique, such as `S19`.
    pub code: String,
    pub name: String,
    /// The VAT rate in %. Of a self-assessed code, the rate it is assessed at
    /// (the vendor's bill shows none).
    pub rate: f64,
    pub kind: TaxKind,
    /// Account codes: VAT owed (sales and self-assessed) and input VAT.
    pub output_account: String,
    pub input_account: String,
    /// Boxes of the VAT return. A sale's net amount and VAT, a purchase's net
    /// amount and the VAT owed on it (self-assessed), and its input VAT. Net
    /// amount and VAT may go to the same box. Empty: not reported.
    pub sales_net_box: String,
    pub sales_tax_box: String,
    pub purchase_net_box: String,
    pub purchase_tax_box: String,
    pub input_box: String,
    /// Printed on invoices with lines of this code (the reason it is tax-free).
    pub note: String,
    /// Offered for new lines.
    pub active: bool,
}

impl TaxCode {
    /// The rate the document shows (and charges).
    pub fn charged_rate(&self) -> f64 {
        if self.kind.charged() {
            self.rate
        } else {
            0.0
        }
    }

    /// `S19 · Standard rate 19 %`
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.code.clone()
        } else {
            format!("{} · {}", self.code, self.name)
        }
    }

    /// The note on an invoice: its own, or the usual one for its kind.
    pub fn invoice_note(&self) -> String {
        match self.note.trim() {
            "" => self.kind.default_note().to_string(),
            n => n.to_string(),
        }
    }

    /// A line taxed by its rate alone: no box, the standard VAT accounts.
    pub fn plain(rate: f64, code: &str) -> TaxCode {
        let code = match code.trim() {
            "" => format!("{}%", money::dec(rate).normalize()),
            c => c.to_string(),
        };
        TaxCode {
            name: format!("VAT {}%", money::dec(rate).normalize()),
            code,
            rate,
            kind: if rate == 0.0 { TaxKind::Zero } else { TaxKind::Standard },
            output_account: "2100".into(),
            input_account: "1400".into(),
            active: true,
            ..Default::default()
        }
    }
}

/// The tax code and role of a journal line posted from a document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaxTag {
    pub code: String,
    pub role: TaxRole,
}

/// Which code a code becomes for customers or vendors in a tax position.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaxMapping {
    pub position: TaxPosition,
    /// For purchases (else for sales).
    pub purchases: bool,
    /// The (domestic) code of the product or line.
    pub code: String,
    /// What it becomes for goods (and lines without a product).
    pub goods: String,
    /// What it becomes for services (empty: as for goods).
    pub services: String,
}

/// VAT settings of the company.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaxSettings {
    /// The template the codes came from.
    pub template: TaxTemplate,
    pub codes: Vec<TaxCode>,
    pub mappings: Vec<TaxMapping>,
    /// Input VAT is reclaimed from the tax office (on: posted to the input
    /// VAT account). Off (sales tax as in the US): it is part of the cost.
    pub input_tax_deductible: bool,
    /// Customers and vendors taxed as EU businesses need a valid VAT ID.
    pub vat_id_required_for_eu: bool,
    /// Invoices are posted only with a delivery or service date or period
    /// (or a delivery of their sales order).
    pub service_date_required: bool,
    /// The format of e-invoices.
    pub einvoice_format: EInvoiceFormat,
}

impl Default for TaxSettings {
    fn default() -> Self {
        template(TaxTemplate::Germany)
    }
}

/// The company's legal details for invoices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegalSettings {
    /// GmbH, Ltd, SARL …
    pub legal_form: String,
    pub register_court: String,
    pub register_number: String,
    /// Managing directors (or the owner), separated by commas.
    pub managing_directors: String,
    /// The tax number at the tax office, besides the VAT ID.
    pub tax_number: String,
    pub bank_name: String,
    /// Print the legal details in the footer of invoices and credit notes.
    pub print_footer: bool,
    /// Who answers questions about invoices (e-invoices need a contact).
    pub invoice_contact: String,
}

impl Default for LegalSettings {
    fn default() -> Self {
        LegalSettings {
            legal_form: String::new(),
            register_court: String::new(),
            register_number: String::new(),
            managing_directors: String::new(),
            tax_number: String::new(),
            bank_name: String::new(),
            print_footer: true,
            invoice_contact: String::new(),
        }
    }
}

// ───────────────────────────── templates ─────────────────────────────

/// A code of a template: boxes are sales net, sales VAT, purchases net, VAT
/// owed on purchases, input VAT.
fn code(code: &str, name: &str, rate: f64, kind: TaxKind, boxes: [&str; 5], note: &str) -> TaxCode {
    TaxCode {
        code: code.into(),
        name: name.into(),
        rate,
        kind,
        output_account: "2100".into(),
        input_account: "1400".into(),
        sales_net_box: boxes[0].into(),
        sales_tax_box: boxes[1].into(),
        purchase_net_box: boxes[2].into(),
        purchase_tax_box: boxes[3].into(),
        input_box: boxes[4].into(),
        note: note.into(),
        active: true,
    }
}

fn map(position: TaxPosition, purchases: bool, from: &str, goods: &str, services: &str) -> TaxMapping {
    TaxMapping { position, purchases, code: from.into(), goods: goods.into(), services: services.into() }
}

/// Mappings for the usual cross-border cases: sales to EU businesses are
/// tax-free supplies (goods) or reverse charge (services), sales outside
/// the EU exports or not taxable here; purchases from EU businesses are
/// acquisitions or reverse charge, from outside the EU imports or reverse charge.
fn cross_border(domestic: &[&str], eu: (&str, &str), non_eu: (&str, &str), buy_eu: &[(&str, &str)], buy_non_eu: (&str, &str)) -> Vec<TaxMapping> {
    use TaxPosition::*;
    let mut out = Vec::new();
    for d in domestic {
        out.push(map(EuBusiness, false, d, eu.0, eu.1));
        out.push(map(NonEu, false, d, non_eu.0, non_eu.1));
        out.push(map(NonEu, true, d, buy_non_eu.0, buy_non_eu.1));
    }
    for (d, (goods, services)) in domestic.iter().zip(buy_eu) {
        out.push(map(EuBusiness, true, d, goods, services));
    }
    out
}

/// The tax codes and mappings of a template.
pub fn template(t: TaxTemplate) -> TaxSettings {
    use TaxKind::*;
    let (codes, mappings, deductible) = match t {
        TaxTemplate::Germany => (
            vec![
                code("S19", "Standard rate 19 %", 19.0, Standard, ["81", "81", "", "", "66"], ""),
                code("R7", "Reduced rate 7 %", 7.0, Reduced, ["86", "86", "", "", "66"], ""),
                code("Z0", "Zero rate 0 %", 0.0, Zero, ["87", "", "", "", ""], ""),
                code("EX", "Tax-exempt, without input VAT", 0.0, Exempt, ["48", "", "", "", ""], "Exempt from VAT"),
                code("OOS", "Not taxable in Germany (place of supply abroad)", 0.0, OutOfScope, ["45", "", "", "", ""], ""),
                code("IGL", "Intra-EU supply of goods", 0.0, IntraEuSupply, ["41", "", "", "", ""], "Tax-free intra-Community supply"),
                code("EUS", "Services to EU businesses (reverse charge)", 0.0, ReverseChargeIssued, ["21", "", "", "", ""], "Reverse charge: tax liability of the recipient"),
                code("RCS", "Domestic reverse charge supplied", 0.0, ReverseChargeIssued, ["60", "", "", "", ""], "Tax liability of the recipient (reverse charge)"),
                code("EXP", "Export outside the EU", 0.0, Export, ["43", "", "", "", ""], "Tax-free export delivery"),
                code("IGE19", "Intra-EU acquisition 19 %", 19.0, IntraEuAcquisition, ["", "", "89", "89", "61"], ""),
                code("IGE7", "Intra-EU acquisition 7 %", 7.0, IntraEuAcquisition, ["", "", "93", "93", "61"], ""),
                code("RCE19", "Services from EU businesses, reverse charge 19 %", 19.0, ReverseChargeReceived, ["", "", "46", "46", "67"], ""),
                code("RCN19", "Services from outside the EU, reverse charge 19 %", 19.0, ReverseChargeReceived, ["", "", "52", "52", "67"], ""),
                code("RCD19", "Domestic reverse charge received 19 %", 19.0, ReverseChargeReceived, ["", "", "84", "84", "67"], ""),
                code("EUST", "Import VAT paid", 0.0, ImportVat, ["", "", "", "", "62"], ""),
            ],
            cross_border(&["S19", "R7", "Z0"], ("IGL", "EUS"), ("EXP", "OOS"), &[("IGE19", "RCE19"), ("IGE7", "RCE19"), ("Z0", "RCE19")], ("Z0", "RCN19")),
            true,
        ),
        TaxTemplate::Austria => (
            vec![
                code("S20", "Standard rate 20 %", 20.0, Standard, ["022", "022", "", "", "060"], ""),
                code("R10", "Reduced rate 10 %", 10.0, Reduced, ["029", "029", "", "", "060"], ""),
                code("R13", "Reduced rate 13 %", 13.0, Reduced, ["006", "006", "", "", "060"], ""),
                code("Z0", "Zero rate 0 %", 0.0, Zero, ["", "", "", "", ""], ""),
                code("EX", "Tax-exempt, without input VAT", 0.0, Exempt, ["020", "", "", "", ""], "Exempt from VAT"),
                code("OOS", "Not taxable in Austria (place of supply abroad)", 0.0, OutOfScope, ["", "", "", "", ""], ""),
                code("IGL", "Intra-EU supply of goods", 0.0, IntraEuSupply, ["017", "", "", "", ""], "Tax-free intra-Community supply"),
                code("EUS", "Services to EU businesses (reverse charge)", 0.0, ReverseChargeIssued, ["", "", "", "", ""], "Reverse charge: tax liability of the recipient"),
                code("RCS", "Domestic reverse charge supplied", 0.0, ReverseChargeIssued, ["021", "", "", "", ""], "Tax liability of the recipient (reverse charge)"),
                code("EXP", "Export outside the EU", 0.0, Export, ["011", "", "", "", ""], "Tax-free export delivery"),
                code("IGE20", "Intra-EU acquisition 20 %", 20.0, IntraEuAcquisition, ["", "", "072", "072", "065"], ""),
                code("IGE10", "Intra-EU acquisition 10 %", 10.0, IntraEuAcquisition, ["", "", "073", "073", "065"], ""),
                code("RCE20", "Services from EU businesses, reverse charge 20 %", 20.0, ReverseChargeReceived, ["", "", "048", "048", "066"], ""),
                code("RCN20", "Services from outside the EU, reverse charge 20 %", 20.0, ReverseChargeReceived, ["", "", "048", "048", "066"], ""),
                code("RCD20", "Domestic reverse charge received 20 %", 20.0, ReverseChargeReceived, ["", "", "044", "044", "082"], ""),
                code("EUST", "Import VAT paid", 0.0, ImportVat, ["", "", "", "", "061"], ""),
            ],
            cross_border(&["S20", "R10", "R13"], ("IGL", "EUS"), ("EXP", "OOS"), &[("IGE20", "RCE20"), ("IGE10", "RCE20"), ("IGE10", "RCE20")], ("Z0", "RCN20")),
            true,
        ),
        TaxTemplate::GenericEu => {
            let (sales, sales_r, buy, input) = ("Sales at standard rate", "Sales at reduced rate", "Purchases", "Input VAT");
            (
                vec![
                    code("S20", "Standard rate 20 %", 20.0, Standard, [sales, sales, buy, "", input], ""),
                    code("R10", "Reduced rate 10 %", 10.0, Reduced, [sales_r, sales_r, buy, "", input], ""),
                    code("Z0", "Zero rate 0 %", 0.0, Zero, ["Zero-rated sales", "", buy, "", ""], ""),
                    code("EX", "Tax-exempt", 0.0, Exempt, ["Exempt sales", "", buy, "", ""], "Exempt from VAT"),
                    code("OOS", "Not taxable here (place of supply abroad)", 0.0, OutOfScope, ["Supplies taxable abroad", "", "", "", ""], ""),
                    code("IGL", "Intra-EU supply of goods", 0.0, IntraEuSupply, ["Intra-EU supplies of goods", "", "", "", ""], "Tax-free intra-Community supply"),
                    code("EUS", "Services to EU businesses (reverse charge)", 0.0, ReverseChargeIssued, ["Intra-EU services", "", "", "", ""], "Reverse charge: tax liability of the recipient"),
                    code("EXP", "Export outside the EU", 0.0, Export, ["Exports", "", "", "", ""], "Tax-free export delivery"),
                    code("IGE20", "Intra-EU acquisition 20 %", 20.0, IntraEuAcquisition, ["", "", "Intra-EU acquisitions", "Intra-EU acquisitions", input], ""),
                    code("RCE20", "Services from EU businesses, reverse charge 20 %", 20.0, ReverseChargeReceived, ["", "", "Reverse charge received", "Reverse charge received", input], ""),
                    code("RCN20", "Services from outside the EU, reverse charge 20 %", 20.0, ReverseChargeReceived, ["", "", "Reverse charge received", "Reverse charge received", input], ""),
                    code("IMP", "Import VAT paid", 0.0, ImportVat, ["", "", "", "", "Import VAT"], ""),
                ],
                cross_border(&["S20", "R10"], ("IGL", "EUS"), ("EXP", "OOS"), &[("IGE20", "RCE20"), ("IGE20", "RCE20")], ("Z0", "RCN20")),
                true,
            )
        }
        TaxTemplate::UnitedKingdom => {
            use TaxPosition::*;
            let mut mappings = Vec::new();
            for position in [EuBusiness, NonEu] {
                for d in ["S20", "R5"] {
                    mappings.push(map(position, false, d, "EXP", "OOS"));
                    mappings.push(map(position, true, d, "PVA20", "RCN20"));
                }
            }
            (
                vec![
                    code("S20", "Standard rate 20 %", 20.0, Standard, ["6", "1", "7", "", "4"], ""),
                    code("R5", "Reduced rate 5 %", 5.0, Reduced, ["6", "1", "7", "", "4"], ""),
                    code("Z0", "Zero rate 0 %", 0.0, Zero, ["6", "", "7", "", ""], ""),
                    code("EX", "Exempt", 0.0, Exempt, ["6", "", "7", "", ""], "Exempt from VAT"),
                    code("OOS", "Outside the scope of UK VAT", 0.0, OutOfScope, ["", "", "", "", ""], ""),
                    code("EXP", "Export of goods", 0.0, Export, ["6", "", "", "", ""], "Zero-rated export of goods"),
                    code("RCS", "Domestic reverse charge supplied", 0.0, ReverseChargeIssued, ["6", "", "", "", ""], "Reverse charge: customer to account for the VAT"),
                    code("RCN20", "Services from abroad, reverse charge 20 %", 20.0, ReverseChargeReceived, ["", "", "7", "1", "4"], ""),
                    code("RCD20", "Domestic reverse charge received 20 %", 20.0, ReverseChargeReceived, ["", "", "7", "1", "4"], ""),
                    code("PVA20", "Imports, postponed VAT accounting 20 %", 20.0, ReverseChargeReceived, ["", "", "7", "1", "4"], ""),
                ],
                mappings,
                true,
            )
        }
        TaxTemplate::NoVat => (
            vec![
                code("EXEMPT", "Exempt from sales tax", 0.0, Exempt, ["Exempt sales", "", "", "", ""], "Exempt from sales tax"),
                code("NT", "Not taxable", 0.0, OutOfScope, ["Non-taxable sales", "", "", "", ""], ""),
            ],
            Vec::new(),
            false,
        ),
    };
    TaxSettings {
        template: t,
        codes,
        mappings,
        input_tax_deductible: deductible,
        vat_id_required_for_eu: true,
        service_date_required: false,
        einvoice_format: EInvoiceFormat::XRechnungCii,
    }
}

/// Check the tax settings before they are saved.
pub fn check_tax_settings(s: &TaxSettings, db: &Database) -> Result<(), String> {
    let mut seen: Vec<String> = Vec::new();
    for c in &s.codes {
        let code = c.code.trim();
        if code.is_empty() {
            return Err("Every tax code needs a code (such as S19)".into());
        }
        if code.len() > 12 || !code.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch)) {
            return Err(format!("Tax code '{code}': use up to 12 letters, digits, - _ or ."));
        }
        if seen.iter().any(|x| x.eq_ignore_ascii_case(code)) {
            return Err(format!("There are two tax codes {code}"));
        }
        seen.push(code.to_string());
        if !c.rate.is_finite() || !(0.0..=100.0).contains(&c.rate) {
            return Err(format!("The rate of tax code {code} must be between 0 and 100 %"));
        }
        if c.kind.self_assessed() && c.rate <= 0.0 {
            return Err(format!("Tax code {code} assesses VAT on purchases: give it the rate to assess (such as 19 %)"));
        }
        for account in [&c.output_account, &c.input_account] {
            let account = account.trim();
            if !account.is_empty() && db.acct(account).is_err() {
                return Err(format!("Account {account} of tax code {code} is not in the chart of accounts"));
            }
        }
    }
    let known = |c: &str| c.trim().is_empty() || seen.iter().any(|x| x.eq_ignore_ascii_case(c.trim()));
    for m in &s.mappings {
        let side = if m.purchases { "purchases" } else { "sales" };
        if m.code.trim().is_empty() || m.goods.trim().is_empty() {
            return Err(format!("A mapping for {side} ({}) needs the code it maps and the code for goods", m.position.label()));
        }
        for c in [&m.code, &m.goods, &m.services] {
            if !known(c) {
                return Err(format!("The mapping for {side} of {} names tax code {}, which does not exist", m.position.label(), c.trim()));
            }
        }
    }
    Ok(())
}

// ───────────────────────────── VAT IDs and countries ─────────────────────────────

/// EU member states by the prefix of their VAT IDs (Greece: EL).
const EU_PREFIXES: [&str; 27] = [
    "AT", "BE", "BG", "CY", "CZ", "DE", "DK", "EE", "EL", "ES", "FI", "FR", "HR", "HU", "IE", "IT", "LT", "LU", "LV", "MT", "NL", "PL", "PT", "RO", "SE", "SI", "SK",
];

/// Whether the country (ISO code) is in the EU.
pub fn is_eu_country(iso: &str) -> bool {
    let iso = iso.trim().to_ascii_uppercase();
    iso == "GR" || (iso != "EL" && EU_PREFIXES.contains(&iso.as_str()))
}

/// A VAT ID written the standard way: upper case, without spaces, dots or dashes.
pub fn normalize_vat_id(id: &str) -> String {
    id.chars().filter(|c| !matches!(c, ' ' | '.' | '-' | '\u{a0}')).flat_map(char::to_uppercase).collect()
}

/// The country (ISO code) of a VAT ID: `EL` is Greece, `XI` Northern Ireland.
pub fn vat_id_country(id: &str) -> Option<&'static str> {
    let id = normalize_vat_id(id);
    let prefix = id.get(..2)?;
    Some(match prefix {
        "EL" => "GR",
        "XI" | "GB" => "GB",
        "CH" => "CH",
        p => *EU_PREFIXES.iter().find(|x| **x == p)?,
    })
}

/// `pattern`: `9` a digit, `A` a letter, `X` a letter or digit, `+` a
/// letter, digit, `+` or `*`; anything else itself.
fn fits(s: &str, pattern: &str) -> bool {
    s.len() == pattern.len()
        && s.chars().zip(pattern.chars()).all(|(c, p)| match p {
            '9' => c.is_ascii_digit(),
            'A' => c.is_ascii_uppercase(),
            'X' => c.is_ascii_uppercase() || c.is_ascii_digit(),
            '+' => c.is_ascii_uppercase() || c.is_ascii_digit() || c == '+' || c == '*',
            p => c == p,
        })
}

/// Check the format of a VAT ID (EU member states, Northern Ireland, the
/// United Kingdom and Switzerland). Only the format: whether the number is
/// registered is confirmed online with the tax authorities. Returns the
/// VAT ID written the standard way.
pub fn check_vat_id(id: &str) -> Result<String, String> {
    let n = normalize_vat_id(id);
    if n.is_empty() {
        return Err("The VAT ID is missing".into());
    }
    let (prefix, rest) = n.split_at(n.char_indices().nth(2).map(|(i, _)| i).unwrap_or(n.len()));
    let digits = |lens: &[usize]| rest.chars().all(|c| c.is_ascii_digit()) && lens.contains(&rest.len());
    let ok = match prefix {
        "AT" => fits(rest, "U99999999"),
        "BE" => digits(&[10]) && (rest.starts_with('0') || rest.starts_with('1')),
        "BG" => digits(&[9, 10]),
        "CY" => fits(rest, "99999999A"),
        "CZ" => digits(&[8, 9, 10]),
        "DE" | "EE" | "EL" | "PT" => digits(&[9]),
        "DK" | "FI" | "HU" | "LU" | "MT" | "SI" => digits(&[8]),
        "ES" => fits(rest, "X9999999X") && !rest.chars().all(|c| c.is_ascii_digit()),
        "FR" => fits(rest, "XX999999999") && !rest[..2].contains(['O', 'I']),
        "HR" | "IT" | "LV" => digits(&[11]),
        "IE" => fits(rest, "9999999A") || fits(rest, "9999999AA") || fits(rest, "9+99999A"),
        "LT" => digits(&[9, 12]),
        "NL" => fits(rest, "999999999B99"),
        "PL" | "SK" => digits(&[10]),
        "RO" => (2..=10).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_digit()),
        "SE" => digits(&[12]) && rest.ends_with("01"),
        "XI" | "GB" => digits(&[9, 12]) || fits(rest, "GD999") || fits(rest, "HA999"),
        "CH" => {
            let core = rest.trim_end_matches("MWST").trim_end_matches("TVA").trim_end_matches("IVA");
            fits(core, "E999999999")
        }
        "EU" => digits(&[9]),
        _ => {
            return Err(format!(
                "{n}: a VAT ID starts with the country code of an EU member state (such as DE, FR, EL for Greece), XI, GB or CH"
            ))
        }
    };
    if ok {
        Ok(n)
    } else {
        Err(format!("{n} is not a valid {prefix} VAT ID: check the number of digits and letters"))
    }
}

/// Country names (English and the country's own) and their ISO codes.
const COUNTRIES: &[(&str, &[&str])] = &[
    ("AT", &["austria", "österreich", "oesterreich"]),
    ("BE", &["belgium", "belgië", "belgie", "belgique", "belgien"]),
    ("BG", &["bulgaria", "bulgarien"]),
    ("CH", &["switzerland", "schweiz", "suisse", "svizzera"]),
    ("CY", &["cyprus", "zypern"]),
    ("CZ", &["czech republic", "czechia", "tschechien", "česko"]),
    ("DE", &["germany", "deutschland"]),
    ("DK", &["denmark", "danmark", "dänemark"]),
    ("EE", &["estonia", "eesti", "estland"]),
    ("ES", &["spain", "españa", "espana", "spanien"]),
    ("FI", &["finland", "suomi", "finnland"]),
    ("FR", &["france", "frankreich"]),
    ("GB", &["united kingdom", "uk", "great britain", "england", "scotland", "wales", "northern ireland", "großbritannien", "vereinigtes königreich"]),
    ("GR", &["greece", "hellas", "griechenland", "ελλάδα"]),
    ("HR", &["croatia", "hrvatska", "kroatien"]),
    ("HU", &["hungary", "magyarország", "ungarn"]),
    ("IE", &["ireland", "éire", "irland"]),
    ("IS", &["iceland", "island"]),
    ("IT", &["italy", "italia", "italien"]),
    ("LI", &["liechtenstein"]),
    ("LT", &["lithuania", "lietuva", "litauen"]),
    ("LU", &["luxembourg", "luxemburg"]),
    ("LV", &["latvia", "latvija", "lettland"]),
    ("MT", &["malta"]),
    ("NL", &["netherlands", "the netherlands", "nederland", "holland", "niederlande"]),
    ("NO", &["norway", "norge", "norwegen"]),
    ("PL", &["poland", "polska", "polen"]),
    ("PT", &["portugal"]),
    ("RO", &["romania", "românia", "rumänien"]),
    ("SE", &["sweden", "sverige", "schweden"]),
    ("SI", &["slovenia", "slovenija", "slowenien"]),
    ("SK", &["slovakia", "slovensko", "slowakei"]),
    ("TR", &["turkey", "türkiye", "türkei"]),
    ("US", &["united states", "united states of america", "usa", "us", "vereinigte staaten"]),
    ("CA", &["canada", "kanada"]),
    ("AU", &["australia", "australien"]),
    ("CN", &["china"]),
    ("JP", &["japan"]),
    ("IN", &["india", "indien"]),
];

/// The ISO code of a country given by name ("Germany", "Deutschland") or
/// code ("DE").
pub fn country_code(country: &str) -> Option<&'static str> {
    let c = country.trim().to_lowercase();
    if c.is_empty() {
        return None;
    }
    let upper = c.to_ascii_uppercase();
    COUNTRIES.iter().find(|(iso, names)| *iso == upper || names.contains(&c.as_str())).map(|(iso, _)| *iso)
}

/// The ISO code of a country as entered: a known name, or two letters.
pub fn country_iso(country: &str) -> Option<String> {
    if let Some(c) = country_code(country) {
        return Some(c.to_string());
    }
    let t = country.trim();
    (t.len() == 2 && t.chars().all(|c| c.is_ascii_alphabetic())).then(|| t.to_ascii_uppercase())
}

/// Check the tax position and VAT ID of a customer or vendor before it is
/// saved: an EU business needs the VAT ID of another member state (written
/// the standard way when saved).
pub(crate) fn check_partner_tax(position: TaxPosition, tax_id: &mut String, db: &Database) -> Result<(), String> {
    if position != TaxPosition::EuBusiness || !db.settings.tax.vat_id_required_for_eu {
        return Ok(());
    }
    let id = check_vat_id(tax_id).map_err(|e| format!("An EU business needs a valid VAT ID. {e}"))?;
    let of = vat_id_country(&id).unwrap_or("");
    if !is_eu_country(of) {
        return Err(format!("{id} is not the VAT ID of an EU member state: choose the tax position Outside the EU"));
    }
    if country_iso(&db.settings.country).is_some_and(|own| own == of) {
        return Err(format!("{id} is from your own country: choose the tax position Domestic"));
    }
    *tax_id = id;
    Ok(())
}

// ───────────────────────────── codes of lines ─────────────────────────────

/// An amount posted for a document line (positive: debit).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    pub account: Id,
    pub amount: f64,
    pub cost_center: Option<Id>,
    pub project: Option<Id>,
    pub tax: Option<TaxTag>,
}

impl Part {
    /// An amount without cost center, project or tax code.
    pub fn plain(account: Id, amount: f64) -> Part {
        Part { account, amount, cost_center: None, project: None, tax: None }
    }
    pub fn negated(self) -> Part {
        Part { amount: -self.amount, ..self }
    }
    fn role(&self) -> Option<TaxRole> {
        self.tax.as_ref().map(|t| t.role)
    }
}

/// Make the net and VAT parts of a sale add up to `net` and `tax` (signed
/// as the parts are): what a credit note really credits can differ by cents
/// from its lines. The difference goes to the largest part.
pub(crate) fn adjust_parts(parts: &mut Vec<Part>, net: f64, tax: f64, tax_account: Id) {
    for (role, target) in [(TaxRole::SaleBase, net), (TaxRole::SaleTax, tax)] {
        let sum = money::sum(parts.iter().filter(|p| p.role() == Some(role)).map(|p| p.amount));
        let diff = money::add(target, -sum);
        if money::cents(diff) == 0 {
            continue;
        }
        let largest = parts
            .iter_mut()
            .filter(|p| p.role() == Some(role))
            .max_by(|a, b| a.amount.abs().partial_cmp(&b.amount.abs()).unwrap_or(std::cmp::Ordering::Equal));
        match largest {
            Some(p) => p.amount = money::add(p.amount, diff),
            None => parts.push(Part::plain(tax_account, diff)),
        }
    }
}

impl Database {
    /// The company's tax code `code` (any case).
    pub fn tax_code(&self, code: &str) -> Option<&TaxCode> {
        let code = code.trim();
        if code.is_empty() {
            return None;
        }
        self.settings.tax.codes.iter().find(|c| c.code.eq_ignore_ascii_case(code))
    }

    /// The company's domestic code with this rate.
    fn code_for_rate(&self, rate: f64) -> Option<&TaxCode> {
        self.settings.tax.codes.iter().find(|c| c.active && c.kind.charged() && money::same(c.rate, rate))
    }

    /// The tax code a document line is taxed by: its own, else the company's
    /// domestic code for its rate, else its rate alone.
    pub fn line_tax(&self, l: &DocLine) -> TaxCode {
        if let Some(c) = self.tax_code(&l.tax_code) {
            return c.clone();
        }
        if l.tax_code.trim().is_empty() {
            if let Some(c) = self.code_for_rate(l.tax_rate) {
                return c.clone();
            }
        }
        TaxCode::plain(l.tax_rate, &l.tax_code)
    }

    pub fn customer_position(&self, customer: Option<Id>) -> TaxPosition {
        customer.and_then(|c| self.get::<Customer>(c)).map(|c| c.tax_position).unwrap_or_default()
    }

    pub fn vendor_position(&self, vendor: Option<Id>) -> TaxPosition {
        vendor.and_then(|v| self.get::<Vendor>(v)).map(|v| v.tax_position).unwrap_or_default()
    }

    /// The code `code` becomes for a partner in `position`.
    fn mapped(&self, code: &str, position: TaxPosition, purchases: bool, service: bool) -> Option<&TaxCode> {
        let m = self
            .settings
            .tax
            .mappings
            .iter()
            .find(|m| m.position == position && m.purchases == purchases && m.code.trim().eq_ignore_ascii_case(code.trim()))?;
        let to = if service && !m.services.trim().is_empty() { &m.services } else { &m.goods };
        self.tax_code(to)
    }

    /// The code a new line gets: the product's code for sales or purchases
    /// (else the domestic code of `rate`), turned into the code for the
    /// partner's tax position. Lines without a product count as services.
    pub fn suggested_tax_code(&self, product: Option<Id>, rate: f64, position: TaxPosition, purchases: bool) -> Option<&TaxCode> {
        let product = product.and_then(|p| self.get::<Product>(p));
        let service = product.is_none_or(|p| p.kind == ProductKind::Service);
        let own = product.map(|p| if purchases { &p.purchase_tax_code } else { &p.sales_tax_code }).and_then(|c| self.tax_code(c));
        let base = own.or_else(|| self.code_for_rate(rate))?;
        self.mapped(&base.code, position, purchases, service).or(Some(base))
    }

    /// Fill in and check the tax codes of a document's lines when it is
    /// saved. A line's own code sets its rate. A line without one gets the
    /// product's code, mapped for the partner's tax position; a domestic line
    /// taxed by its rate keeps it as it is.
    pub(crate) fn apply_tax_codes(&self, lines: &mut [DocLine], position: TaxPosition, purchases: bool) -> Result<(), String> {
        for l in lines.iter_mut() {
            if !l.tax_code.trim().is_empty() {
                let c = self.tax_code(&l.tax_code).ok_or_else(|| {
                    format!("Tax code '{}' does not exist. Choose one of the codes in Company settings → Taxes", l.tax_code.trim())
                })?;
                l.tax_code = c.code.clone();
                l.tax_rate = c.charged_rate();
                continue;
            }
            if let Some(c) = self.suggested_tax_code(l.product_id, l.tax_rate, position, purchases) {
                // Kept when it is not the line's rate as it stands.
                let plain = self.code_for_rate(l.tax_rate).is_some_and(|d| d.code == c.code);
                if !plain {
                    l.tax_code = c.code.clone();
                    l.tax_rate = c.charged_rate();
                }
            }
        }
        Ok(())
    }

    /// The account of a tax code (VAT owed or input VAT).
    pub(crate) fn tax_account(&self, code: &TaxCode, output: bool) -> Result<Id, String> {
        let (acc, standard) = if output { (&code.output_account, "2100") } else { (&code.input_account, "1400") };
        let acc = match acc.trim() {
            "" => standard,
            a => a,
        };
        self.acct(acc).map_err(|_| {
            format!(
                "Account {acc} of tax code {} is missing from the chart of accounts. Add it, or change the tax code in Company settings → Taxes",
                code.label()
            )
        })
    }

    fn valid_account(&self, a: Option<Id>) -> Option<Id> {
        a.filter(|a| self.get::<Account>(*a).is_some())
    }

    /// A line's cost center: its own, else its project's.
    fn line_cost_center(&self, l: &DocLine, project: Option<Id>) -> Option<Id> {
        l.cost_center_id.or_else(|| project.and_then(|p| self.get::<Project>(p)).and_then(|p| p.cost_center_id))
    }

    /// What the lines of a sale post, as credits (negative): the net amount
    /// of each line on its revenue account (the line's, else the product's,
    /// else 4000) with its cost center and project, and the VAT of each code.
    pub(crate) fn sale_parts(&self, lines: &[DocLine], project: Option<Id>) -> Result<Vec<Part>, String> {
        let revenue = self.acct("4000")?;
        let mut parts = Vec::new();
        for l in lines {
            let code = self.line_tax(l);
            let product = l.product_id.and_then(|p| self.get::<Product>(p));
            let account = self
                .valid_account(l.account_id)
                .or_else(|| self.valid_account(product.and_then(|p| p.revenue_account_id)))
                .unwrap_or(revenue);
            let project = l.project_id.or(project);
            let tag = |role| Some(TaxTag { code: code.code.clone(), role });
            parts.push(Part { account, amount: -l.subtotal(), cost_center: self.line_cost_center(l, project), project, tax: tag(TaxRole::SaleBase) });
            let tax = l.tax();
            if tax != 0.0 {
                parts.push(Part { account: self.tax_account(&code, true)?, amount: -tax, cost_center: None, project: None, tax: tag(TaxRole::SaleTax) });
            }
        }
        Ok(parts)
    }

    /// What the lines of a purchase post, as debits (positive): the cost of
    /// each line, its input VAT, and for intra-EU acquisitions and reverse
    /// charge the VAT owed (a credit) and the same as input VAT. `fixed`: the
    /// account every line's net amount goes to (goods received not billed);
    /// `default`: the bill's own expense account.
    pub(crate) fn purchase_parts(&self, lines: &[DocLine], fixed: Option<Id>, default: Option<Id>, vendor: Option<Id>) -> Result<Vec<Part>, String> {
        let other = self.acct("6900")?;
        let vendor_account = self.valid_account(vendor.and_then(|v| self.get::<Vendor>(v)).and_then(|v| v.expense_account_id));
        let deductible = self.settings.tax.input_tax_deductible;
        let mut parts = Vec::new();
        for l in lines {
            let code = self.line_tax(l);
            let product = l.product_id.and_then(|p| self.get::<Product>(p));
            let cost = self
                .valid_account(l.account_id)
                .or_else(|| self.valid_account(default))
                .or_else(|| self.valid_account(product.and_then(|p| p.expense_account_id)))
                .or(vendor_account)
                .unwrap_or(other);
            let project = l.project_id;
            let cc = self.line_cost_center(l, project);
            let tag = |role| Some(TaxTag { code: code.code.clone(), role });
            let net = l.subtotal();
            // Not reclaimed: part of the cost.
            let cost_part = |amount: f64| Part { account: cost, amount, cost_center: cc, project, tax: None };
            if code.kind == TaxKind::ImportVat {
                // The line is the import VAT itself.
                parts.push(if deductible {
                    Part { account: self.tax_account(&code, false)?, amount: net, cost_center: None, project: None, tax: tag(TaxRole::Input) }
                } else {
                    cost_part(net)
                });
            } else {
                parts.push(Part { account: fixed.unwrap_or(cost), amount: net, cost_center: cc, project, tax: tag(TaxRole::PurchaseBase) });
            }
            let input = |amount: f64| -> Result<Part, String> {
                Ok(if deductible {
                    Part { account: self.tax_account(&code, false)?, amount, cost_center: None, project: None, tax: tag(TaxRole::Input) }
                } else {
                    cost_part(amount)
                })
            };
            let tax = l.tax();
            if tax != 0.0 {
                parts.push(input(tax)?);
            }
            if code.kind.self_assessed() {
                let due = money::percent_of(net, code.rate);
                if due != 0.0 {
                    parts.push(Part { account: self.tax_account(&code, true)?, amount: -due, cost_center: None, project: None, tax: tag(TaxRole::PurchaseDue) });
                    parts.push(input(due)?);
                }
            }
        }
        Ok(parts)
    }

    /// Post the parts of a document as one journal entry: parts with the same
    /// account, cost center, project and tax code are added up.
    pub(crate) fn post_parts(&mut self, date: &str, memo: &str, source: &str, reference: &str, parts: Vec<Part>) -> Result<Option<Id>, String> {
        let mut merged: Vec<Part> = Vec::new();
        for p in parts {
            match merged.iter_mut().find(|m| m.account == p.account && m.cost_center == p.cost_center && m.project == p.project && m.tax == p.tax) {
                Some(m) => m.amount = money::add(m.amount, p.amount),
                None => merged.push(p),
            }
        }
        let lines = merged
            .into_iter()
            .map(|p| JournalLine {
                account_id: Some(p.account),
                debit: money::round2(p.amount.max(0.0)),
                credit: money::round2((-p.amount).max(0.0)),
                cost_center_id: p.cost_center,
                project_id: p.project,
                tax: p.tax,
                ..Default::default()
            })
            .collect();
        self.post_je_lines(date, memo, source, reference, lines)
    }

    /// Accounts that hold VAT owed and input VAT (the standard ones and
    /// those of every code).
    pub(crate) fn vat_accounts(&self) -> (Vec<Id>, Vec<Id>) {
        let mut output: Vec<Id> = self.acct("2100").ok().into_iter().collect();
        let mut input: Vec<Id> = self.acct("1400").ok().into_iter().collect();
        for c in &self.settings.tax.codes {
            for (code, list) in [(&c.output_account, &mut output), (&c.input_account, &mut input)] {
                if let Ok(a) = self.acct(code.trim()) {
                    if !list.contains(&a) {
                        list.push(a);
                    }
                }
            }
        }
        (output, input)
    }

    /// A payment to the tax office, or setting input against output VAT: an
    /// entry only on VAT accounts and the bank. Not a taxable event.
    pub(crate) fn is_vat_settlement(&self, je: &JournalEntry, vat: &(Vec<Id>, Vec<Id>)) -> bool {
        let bank = self.bank_ledger_ids();
        je.lines
            .iter()
            .all(|l| l.account_id.is_some_and(|a| vat.0.contains(&a) || vat.1.contains(&a) || bank.contains(&a)))
    }
}

// ───────────────────────────── VAT return by box ─────────────────────────────

/// One box of the VAT return.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VatBoxRow {
    pub box_id: String,
    /// The codes whose amounts are in the box.
    pub codes: Vec<String>,
    pub net: f64,
    pub tax: f64,
}

/// The amounts of one tax code in the period.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VatCodeRow {
    pub code: String,
    pub name: String,
    pub sales_net: f64,
    pub sales_tax: f64,
    pub purchases_net: f64,
    pub tax_due: f64,
    pub input_tax: f64,
}

/// The VAT return of a period by box, from the postings of documents.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VatBoxReport {
    pub from: String,
    pub to: String,
    pub boxes: Vec<VatBoxRow>,
    pub codes: Vec<VatCodeRow>,
    /// VAT posted without a tax code (entries by hand, documents from before
    /// tax codes): owed and input VAT.
    pub other_output: f64,
    pub other_input: f64,
    /// All VAT owed and all input VAT of the period, and the difference.
    pub output_vat: f64,
    pub input_vat: f64,
    pub payable: f64,
}

/// Box ids in their natural order: numbers by value (`21` before `81`), then names.
fn box_order(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u32>(), b.parse::<u32>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        _ => a.cmp(b),
    }
}

impl Database {
    /// The VAT return of a period by box, with the amounts of every tax code.
    /// Payments to the tax office and settling the VAT accounts against each
    /// other are left out, as in [`Database::vat_return`].
    pub fn vat_box_report(&self, from: &str, to: &str) -> VatBoxReport {
        let (from, to) = (range_bound(from), range_bound(to));
        let vat = self.vat_accounts();
        let mut codes: BTreeMap<String, [money::Total; 5]> = BTreeMap::new();
        let (mut other_out, mut other_in, mut out_all, mut in_all) =
            (money::Total::default(), money::Total::default(), money::Total::default(), money::Total::default());
        for je in self
            .journal_entries
            .iter()
            .filter(|j| j.counts() && j.date.as_str() >= from.as_str() && j.date.as_str() <= to.as_str() && !self.is_vat_settlement(j, &vat))
        {
            for l in &je.lines {
                let Some(a) = l.account_id else { continue };
                let (is_out, is_in) = (vat.0.contains(&a), vat.1.contains(&a));
                if is_out {
                    out_all.push(l.credit);
                    out_all.push(-l.debit);
                } else if is_in {
                    in_all.push(l.debit);
                    in_all.push(-l.credit);
                }
                let Some(tag) = &l.tax else {
                    if is_out {
                        other_out.push(l.credit);
                        other_out.push(-l.debit);
                    } else if is_in {
                        other_in.push(l.debit);
                        other_in.push(-l.credit);
                    }
                    continue;
                };
                let sums = codes.entry(tag.code.clone()).or_default();
                let (credit, debit) = (money::add(l.credit, -l.debit), money::add(l.debit, -l.credit));
                match tag.role {
                    TaxRole::SaleBase => sums[0].push(credit),
                    TaxRole::SaleTax => sums[1].push(credit),
                    TaxRole::PurchaseBase => sums[2].push(debit),
                    TaxRole::PurchaseDue => sums[3].push(credit),
                    TaxRole::Input => sums[4].push(debit),
                }
            }
        }
        let mut boxes: BTreeMap<String, VatBoxRow> = BTreeMap::new();
        let mut rows = Vec::new();
        for (code, sums) in codes {
            let v: Vec<f64> = sums.iter().map(|t| money::round2(t.value())).collect();
            let known = self.tax_code(&code).cloned();
            let c = known.clone().unwrap_or_else(|| TaxCode { code: code.clone(), name: "(not in the settings any more)".into(), ..Default::default() });
            let placed = [
                (&c.sales_net_box, v[0], true),
                (&c.sales_tax_box, v[1], false),
                (&c.purchase_net_box, v[2], true),
                (&c.purchase_tax_box, v[3], false),
                (&c.input_box, v[4], false),
            ];
            for (b, amount, is_net) in placed {
                if b.trim().is_empty() || amount == 0.0 {
                    continue;
                }
                let row = boxes.entry(b.trim().to_string()).or_insert_with(|| VatBoxRow { box_id: b.trim().to_string(), ..Default::default() });
                if is_net {
                    row.net = money::add(row.net, amount);
                } else {
                    row.tax = money::add(row.tax, amount);
                }
                if !row.codes.contains(&c.code) {
                    row.codes.push(c.code.clone());
                }
            }
            if v.iter().any(|x| *x != 0.0) {
                rows.push(VatCodeRow {
                    name: known.map(|k| k.name).unwrap_or_else(|| c.name.clone()),
                    code,
                    sales_net: v[0],
                    sales_tax: v[1],
                    purchases_net: v[2],
                    tax_due: v[3],
                    input_tax: v[4],
                });
            }
        }
        let mut boxes: Vec<VatBoxRow> = boxes.into_values().collect();
        boxes.sort_by(|a, b| box_order(&a.box_id, &b.box_id));
        let (output_vat, input_vat) = (money::round2(out_all.value()), money::round2(in_all.value()));
        VatBoxReport {
            from,
            to,
            boxes,
            codes: rows,
            other_output: money::round2(other_out.value()),
            other_input: money::round2(other_in.value()),
            output_vat,
            input_vat,
            payable: money::round2(output_vat - input_vat),
        }
    }
}

// ───────────────────────────── EU sales list ─────────────────────────────

/// One customer of the EU sales list (recapitulative statement).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EuSalesRow {
    pub customer_id: Option<Id>,
    pub customer: String,
    pub vat_id: String,
    /// The country of the VAT ID (ISO code, Greece: EL as on the form).
    pub country: String,
    /// Intra-EU supplies of goods (net).
    pub goods: f64,
    /// Services to EU businesses under the reverse charge (net).
    pub services: f64,
}

impl Database {
    /// Net intra-EU supplies of goods and services (reverse charge) per
    /// customer VAT ID in a period: invoices on their date, minus credit
    /// notes on theirs.
    pub fn eu_sales_list(&self, from: &str, to: &str) -> Vec<EuSalesRow> {
        let (from, to) = (range_bound(from), range_bound(to));
        let range = (from.as_str(), to.as_str());
        // (goods, services) lines of a document.
        let split = |customer: Option<Id>, lines: &[DocLine]| -> (Vec<DocLine>, Vec<DocLine>) {
            let eu = self.customer_position(customer) == TaxPosition::EuBusiness;
            let (mut goods, mut services) = (Vec::new(), Vec::new());
            for l in lines {
                match self.line_tax(l).kind {
                    TaxKind::IntraEuSupply => goods.push(l.clone()),
                    TaxKind::ReverseChargeIssued if eu => services.push(l.clone()),
                    _ => {}
                }
            }
            (goods, services)
        };
        let mut rows: BTreeMap<Option<Id>, (f64, f64)> = BTreeMap::new();
        for i in &self.invoices {
            let (g, s) = split(i.customer_id, &i.lines);
            if g.is_empty() && s.is_empty() {
                continue;
            }
            // In the company's currency, at the invoice's rate.
            let goods = i.in_company(self.booked_net(i.status, &i.date, i.journal_id, &g, range));
            let services = i.in_company(self.booked_net(i.status, &i.date, i.journal_id, &s, range));
            let e = rows.entry(i.customer_id).or_default();
            *e = (money::add(e.0, goods), money::add(e.1, services));
        }
        for r in self.return_orders.iter().filter(|r| r.status == ReturnStatus::Credited) {
            let date = r.journal_id.and_then(|j| self.get::<JournalEntry>(j)).map_or(r.date.as_str(), |j| j.date.as_str());
            if date < range.0 || date > range.1 {
                continue;
            }
            let (g, s) = split(r.customer_id, &r.lines);
            if g.is_empty() && s.is_empty() {
                continue;
            }
            let e = rows.entry(r.customer_id).or_default();
            let at_rate = |x: f64| self.to_company(&r.currency, r.exchange_rate, x, date);
            *e = (money::add(e.0, -at_rate(totals(&g).0)), money::add(e.1, -at_rate(totals(&s).0)));
        }
        rows.into_iter()
            .filter(|(_, (g, s))| money::cents(*g) != 0 || money::cents(*s) != 0)
            .map(|(c, (goods, services))| {
                let customer = c.and_then(|c| self.get::<Customer>(c));
                let vat_id = customer.map(|c| normalize_vat_id(&c.tax_id)).unwrap_or_default();
                EuSalesRow {
                    customer_id: c,
                    customer: customer.map(|c| c.name.clone()).unwrap_or_default(),
                    country: vat_id.get(..2).unwrap_or("").to_string(),
                    vat_id,
                    goods: money::round2(goods),
                    services: money::round2(services),
                }
            })
            .collect()
    }
}

// ───────────────────────────── cost centers and projects ─────────────────────────────

/// Income and costs of one cost center or project in a period.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DimensionRow {
    pub id: Id,
    pub name: String,
    pub income: f64,
    pub expense: f64,
    pub result: f64,
}

impl Database {
    /// Income and costs per cost center (or, with `projects`, per project)
    /// from the posted journal lines of a period.
    pub fn dimension_report(&self, from: &str, to: &str, projects: bool) -> Vec<DimensionRow> {
        let (from, to) = (range_bound(from), range_bound(to));
        let kinds: BTreeMap<Id, AccountKind> = self.accounts.iter().map(|a| (a.id, a.kind)).collect();
        let mut sums: BTreeMap<Id, (money::Total, money::Total)> = BTreeMap::new();
        for je in self.journal_entries.iter().filter(|j| j.counts() && j.date.as_str() >= from.as_str() && j.date.as_str() <= to.as_str()) {
            for l in &je.lines {
                let Some(dim) = (if projects { l.project_id } else { l.cost_center_id }) else { continue };
                let e = sums.entry(dim).or_default();
                match l.account_id.and_then(|a| kinds.get(&a)) {
                    Some(AccountKind::Income) => {
                        e.0.push(l.credit);
                        e.0.push(-l.debit);
                    }
                    Some(AccountKind::Expense) => {
                        e.1.push(l.debit);
                        e.1.push(-l.credit);
                    }
                    _ => {}
                }
            }
        }
        let kind = if projects { EntityKind::Project } else { EntityKind::CostCenter };
        let mut rows: Vec<DimensionRow> = sums
            .into_iter()
            .map(|(id, (i, e))| {
                let (income, expense) = (money::round2(i.value()), money::round2(e.value()));
                DimensionRow { id, name: self.title_of(kind, id), income, expense, result: money::round2(income - expense) }
            })
            .filter(|r| r.income != 0.0 || r.expense != 0.0)
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        rows
    }
}

// ───────────────────────────── legal content ─────────────────────────────

/// What is missing from the company's details for invoices that meet the
/// usual legal requirements (EU VAT directive): an empty list when complete.
pub fn legal_problems(s: &crate::model::Settings) -> Vec<String> {
    let mut out = Vec::new();
    let missing = |x: &str| x.trim().is_empty();
    if missing(&s.company_name) {
        out.push("Company name is missing".to_string());
    }
    if missing(&s.address) || missing(&s.city) {
        out.push("The company's full address (street, postcode and city) is missing".to_string());
    }
    if country_iso(&s.country).is_none() {
        out.push("The company's country is missing or unknown: enter it like Germany or DE".to_string());
    }
    if missing(&s.tax_id) && missing(&s.legal.tax_number) {
        out.push("Enter the company's VAT ID or its tax number".to_string());
    }
    if !missing(&s.tax_id) {
        if let Err(e) = check_vat_id(&s.tax_id) {
            out.push(format!("Company VAT ID: {e}"));
        }
    }
    if !missing(&s.legal.register_number) && missing(&s.legal.register_court) {
        out.push("Enter the register court of the commercial register number".to_string());
    }
    if !missing(&s.legal.legal_form) && missing(&s.legal.managing_directors) && !missing(&s.legal.register_number) {
        out.push("Enter the managing directors of the company".to_string());
    }
    out
}

/// The legal footer of invoices: company and legal form, register, managing
/// directors, tax number and VAT ID, bank.
pub fn legal_footer(s: &crate::model::Settings) -> Vec<String> {
    let l = &s.legal;
    let join = |parts: Vec<String>| parts.into_iter().filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join(" · ");
    let name = if l.legal_form.trim().is_empty() || s.company_name.contains(l.legal_form.trim()) {
        s.company_name.clone()
    } else {
        format!("{} {}", s.company_name, l.legal_form.trim())
    };
    let register = match (l.register_court.trim(), l.register_number.trim()) {
        ("", "") => String::new(),
        (court, "") => court.to_string(),
        ("", number) => format!("Register {number}"),
        (court, number) => format!("Register court {court}, {number}"),
    };
    let directors = match l.managing_directors.trim() {
        "" => String::new(),
        d => format!("Managing directors: {d}"),
    };
    let tax = |label: &str, v: &str| if v.trim().is_empty() { String::new() } else { format!("{label} {}", v.trim()) };
    let bank = join(vec![l.bank_name.clone(), tax("IBAN", &s.bank_iban), tax("BIC", &s.bank_bic)]);
    vec![
        join(vec![name, format!("{} {}", s.address, s.city).trim().to_string(), register, directors]),
        join(vec![tax("Tax number", &l.tax_number), tax("VAT ID", &s.tax_id), bank]),
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect()
}

/// The VAT of a document's lines by code: `(code, net, tax)`, in the order
/// the codes first appear. For the breakdown printed on invoices.
pub fn vat_breakdown(db: &Database, lines: &[DocLine]) -> Vec<(TaxCode, f64, f64)> {
    let mut out: Vec<(TaxCode, f64, f64)> = Vec::new();
    for l in lines {
        let c = db.line_tax(l);
        match out.iter_mut().find(|(x, _, _)| x.code == c.code && money::same(x.charged_rate(), c.charged_rate())) {
            Some(e) => {
                e.1 = money::add(e.1, l.subtotal());
                e.2 = money::add(e.2, l.tax());
            }
            None => out.push((c, l.subtotal(), l.tax())),
        }
    }
    out
}

// ───────────────────────────── checks of documents ─────────────────────────────

/// A service period (from – to): both dates or neither, in order.
fn check_period(from: &str, to: &str) -> Result<(), String> {
    match (from.trim(), to.trim()) {
        ("", "") => Ok(()),
        ("", _) | (_, "") => Err("A service period needs both dates, from and to (or enter a single service date)".into()),
        (f, t) if f > t => Err(format!("The service period ends ({t}) before it starts ({f})")),
        _ => Ok(()),
    }
}

impl Database {
    /// When the goods of an invoice's sales order were delivered, if it has one.
    pub fn delivery_date_of(&self, inv: &Invoice) -> Option<String> {
        let order = inv.sales_order_id.and_then(|o| self.get::<SalesOrder>(o))?;
        self.stock_moves.iter().filter(|m| m.kind == MoveKind::Delivery && m.reference == order.number).map(|m| m.date.clone()).max()
    }

    /// Tax codes, buyer reference and service period of an invoice, when it is saved.
    pub(crate) fn check_invoice_fields(&self, inv: &mut Invoice) -> Result<(), String> {
        self.apply_tax_codes(&mut inv.lines, self.customer_position(inv.customer_id), false)?;
        check_period(&inv.service_from, &inv.service_to)?;
        if inv.buyer_reference.trim().is_empty() {
            if let Some(c) = inv.customer_id.and_then(|c| self.get::<Customer>(c)) {
                inv.buyer_reference = c.buyer_reference.trim().to_string();
            }
        }
        Ok(())
    }

    /// Tax codes and service period of a vendor bill, when it is saved.
    pub(crate) fn check_bill_fields(&self, bill: &mut Bill) -> Result<(), String> {
        self.apply_tax_codes(&mut bill.lines, self.vendor_position(bill.vendor_id), true)?;
        check_period(&bill.service_from, &bill.service_to)
    }

    /// Before an invoice is posted: the VAT IDs that tax-free intra-EU
    /// supplies and reverse charge need, the buyer reference of public
    /// authorities and, when the company requires it, the service date.
    pub(crate) fn check_invoice_tax(&self, inv: &Invoice) -> Result<(), String> {
        let customer = inv.customer_id.and_then(|c| self.get::<Customer>(c));
        let name = customer.map_or("the customer", |c| c.name.as_str());
        if let Some(code) = inv.lines.iter().map(|l| self.line_tax(l)).find(|c| c.kind.needs_vat_ids()) {
            let id = customer.map_or("", |c| c.tax_id.as_str());
            let eu = code.kind == TaxKind::IntraEuSupply || customer.is_some_and(|c| c.tax_position == TaxPosition::EuBusiness);
            if eu {
                check_vat_id(id).map_err(|e| format!("Lines with {} need the VAT ID of {name} on the invoice. {e}", code.label()))?;
            } else if id.trim().is_empty() {
                return Err(format!("Lines with {} need the VAT ID or tax number of {name} on the invoice", code.label()));
            }
            if self.settings.tax_id.trim().is_empty() {
                return Err(format!("Lines with {} need your company's VAT ID on the invoice: enter it in Company settings", code.label()));
            }
        }
        if customer.is_some_and(|c| c.public_sector) && inv.buyer_reference.trim().is_empty() && customer.is_some_and(|c| c.buyer_reference.trim().is_empty()) {
            return Err(format!("{name} is a public authority: enter its buyer reference (routing ID) on the invoice or the customer"));
        }
        let dated = !inv.service_date.trim().is_empty() || !inv.service_from.trim().is_empty() || self.delivery_date_of(inv).is_some();
        if self.settings.tax.service_date_required && !dated {
            return Err("Enter the delivery or service date (or the service period) of the invoice: Company settings require it".into());
        }
        Ok(())
    }
}
