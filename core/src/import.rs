//! Bringing data over from a previous system: customers, vendors, products
//! with their opening stock, employees, the chart of accounts, opening
//! balances, the invoices and bills still open, and the contacts, leads and
//! opportunities of the CRM.
//!
//! [`read_csv`] reads a table with a line of column names (separated by
//! semicolons, commas or tabs, UTF-8 with or without a byte order mark,
//! decimal comma or point). [`Command::ImportRecords`](crate::Command) then
//! checks every row (a dry run, which changes nothing) or imports all rows at
//! once: one change, taken back as a whole if a single row is wrong.
//!
//! Columns are found by the field's key or label, or by a common name in
//! English or German ("Name 1", "USt-IdNr."); other columns are reported and
//! left out. A row that matches a record (customer and vendor by name or VAT
//! ID, product by SKU, account by code, employee by e-mail or number,
//! contact and lead by e-mail or name, opportunity by number or name)
//! updates it instead of adding a second one.
//!
//! Receivables, payables and stock are control accounts (see
//! [`crate::finance`]): their opening balances come in as open invoices,
//! open bills and opening stock, so that reminders, payments and stock
//! work as for any other document. All of them, and the opening balances of
//! the other accounts, are booked against [`OPENING_ACCOUNT`].

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::{Ctx, Database, Outcome};
use crate::finance::control_account_refusal;
use crate::model::*;
use crate::money::SumExact;
use crate::records::Record;
use crate::seed::CUSTOMER_CREDITS;
use crate::util::{canonical_date, parse_date, round2, same_amount};

/// The most rows one import takes.
pub const MAX_IMPORT_ROWS: usize = 5000;

/// The equity account that takes the other side of every opening balance.
/// Once everything is in, its balance is the company's equity at the start.
pub const OPENING_ACCOUNT: &str = "3900";

/// The source of the journal entry with the opening balances.
pub const OPENING_SOURCE: &str = "Opening balance";

/// What a file brings in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ImportKind {
    #[default]
    Customers,
    Vendors,
    Products,
    Employees,
    Accounts,
    OpeningBalances,
    OpenInvoices,
    OpenBills,
    Contacts,
    Leads,
    Opportunities,
}

impl ImportKind {
    pub const ALL: [ImportKind; 11] = [
        ImportKind::Customers,
        ImportKind::Vendors,
        ImportKind::Products,
        ImportKind::Employees,
        ImportKind::Accounts,
        ImportKind::OpeningBalances,
        ImportKind::OpenInvoices,
        ImportKind::OpenBills,
        ImportKind::Contacts,
        ImportKind::Leads,
        ImportKind::Opportunities,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ImportKind::Customers => "Customers",
            ImportKind::Vendors => "Vendors",
            ImportKind::Products => "Products and opening stock",
            ImportKind::Employees => "Employees",
            ImportKind::Accounts => "Chart of accounts",
            ImportKind::OpeningBalances => "Opening balances",
            ImportKind::OpenInvoices => "Open customer invoices",
            ImportKind::OpenBills => "Open vendor bills",
            ImportKind::Contacts => "Contacts",
            ImportKind::Leads => "Leads",
            ImportKind::Opportunities => "Opportunities",
        }
    }

    /// For file names and the dialog's choice list.
    pub fn slug(self) -> &'static str {
        match self {
            ImportKind::Customers => "customers",
            ImportKind::Vendors => "vendors",
            ImportKind::Products => "products",
            ImportKind::Employees => "employees",
            ImportKind::Accounts => "accounts",
            ImportKind::OpeningBalances => "opening-balances",
            ImportKind::OpenInvoices => "open-invoices",
            ImportKind::OpenBills => "open-bills",
            ImportKind::Contacts => "contacts",
            ImportKind::Leads => "leads",
            ImportKind::Opportunities => "opportunities",
        }
    }

    pub fn from_slug(slug: &str) -> Option<ImportKind> {
        ImportKind::ALL.into_iter().find(|k| k.slug() == slug)
    }

    /// `1 customer`, `12 customers`.
    pub fn count(self, n: usize) -> String {
        let (one, many) = match self {
            ImportKind::Customers => ("customer", "customers"),
            ImportKind::Vendors => ("vendor", "vendors"),
            ImportKind::Products => ("product", "products"),
            ImportKind::Employees => ("employee", "employees"),
            ImportKind::Accounts => ("account", "accounts"),
            ImportKind::OpeningBalances => ("opening balance", "opening balances"),
            ImportKind::OpenInvoices => ("open invoice", "open invoices"),
            ImportKind::OpenBills => ("open bill", "open bills"),
            ImportKind::Contacts => ("contact", "contacts"),
            ImportKind::Leads => ("lead", "leads"),
            ImportKind::Opportunities => ("opportunity", "opportunities"),
        };
        format!("{n} {}", if n == 1 { one } else { many })
    }

    /// The records it creates.
    pub fn entity(self) -> EntityKind {
        match self {
            ImportKind::Customers => EntityKind::Customer,
            ImportKind::Vendors => EntityKind::Vendor,
            ImportKind::Products => EntityKind::Product,
            ImportKind::Employees => EntityKind::Employee,
            ImportKind::Accounts => EntityKind::Account,
            ImportKind::OpeningBalances => EntityKind::JournalEntry,
            ImportKind::OpenInvoices => EntityKind::Invoice,
            ImportKind::OpenBills => EntityKind::Bill,
            ImportKind::Contacts => EntityKind::Contact,
            ImportKind::Leads => EntityKind::Lead,
            ImportKind::Opportunities => EntityKind::Opportunity,
        }
    }

    /// The permission needed: the same as for creating the records by hand.
    pub fn module(self) -> Module {
        self.entity().module()
    }

    /// May `role` import this? (Employees: only managers and HR, as for
    /// changing employee records.)
    pub fn allowed(self, role: Role) -> bool {
        role.can(self.module()) && (self != ImportKind::Employees || role.manages_people())
    }

    /// What can be imported from the list of `kind`.
    pub fn for_entity(kind: EntityKind) -> &'static [ImportKind] {
        match kind {
            EntityKind::Customer => &[ImportKind::Customers],
            EntityKind::Vendor => &[ImportKind::Vendors],
            EntityKind::Product => &[ImportKind::Products],
            EntityKind::Employee => &[ImportKind::Employees],
            EntityKind::Account => &[ImportKind::Accounts, ImportKind::OpeningBalances],
            EntityKind::JournalEntry => &[ImportKind::OpeningBalances],
            EntityKind::Invoice => &[ImportKind::OpenInvoices],
            EntityKind::Bill => &[ImportKind::OpenBills],
            EntityKind::Contact => &[ImportKind::Contacts],
            EntityKind::Lead => &[ImportKind::Leads],
            EntityKind::Opportunity => &[ImportKind::Opportunities],
            _ => &[],
        }
    }

    /// Does the import book something on a date the user chooses (opening
    /// stock, opening balances)?
    pub fn uses_date(self) -> bool {
        matches!(self, ImportKind::Products | ImportKind::OpeningBalances)
    }

    /// What a file needs, in a sentence or two.
    pub fn hint(self) -> &'static str {
        match self {
            ImportKind::Customers => "One row per customer. A row whose name or VAT ID matches a customer updates it.",
            ImportKind::Vendors => "One row per vendor. A row whose name or VAT ID matches a vendor updates it.",
            ImportKind::Products => {
                "One row per product, matched by SKU. Opening stock: one row per product and warehouse with the quantity and the cost price, booked on the date below against account 3900 Opening balance."
            }
            ImportKind::Employees => {
                "One row per person, matched by e-mail or employee number. Pay and bank details are read only for users with access to payroll."
            }
            ImportKind::Accounts => "Accounts to add to the chart of accounts, or to rename, matched by code. New accounts need a type.",
            ImportKind::OpeningBalances => {
                "The balance of each account on the date below: Debit and Credit, or a Balance (negative for credit). One journal entry is posted; the difference goes to account 3900 Opening balance. A bank account in another currency also needs its balance in that currency. Receivables, payables and stock come in as open invoices, open bills and products with their opening stock."
            }
            ImportKind::OpenInvoices => {
                "Invoices your customers have not paid yet, with the amount still open. They are posted against account 3900 Opening balance, so reminders and payments work as for any invoice."
            }
            ImportKind::OpenBills => {
                "Bills you have not paid yet, with the amount still open and the vendor's invoice number. They are posted against account 3900 Opening balance, so payments work as for any bill."
            }
            ImportKind::Contacts => {
                "One row per person, matched by e-mail, else by name at the same customer. The customer (by name, VAT ID or customer number) must exist: import the customers first."
            }
            ImportKind::Leads => "One row per lead, matched by e-mail, else by name and company. Converted leads come in as customers and contacts instead.",
            ImportKind::Opportunities => {
                "One row per deal, matched by number, else by name at the same customer. The customer must exist; the contact and the owner (user name or full name) are optional."
            }
        }
    }

    /// The columns JERP reads, in template order.
    pub fn columns(self) -> Vec<ImportColumn> {
        use CellType as C;
        let partner_name: &'static [&'static str] = match self {
            ImportKind::Vendors => &["name1", "company", "companyname", "vendor", "vendorname", "supplier", "suppliername", "lieferant", "kreditor", "firma", "firmenname"],
            _ => &["name1", "company", "companyname", "customer", "customername", "accountname", "kunde", "kundenname", "debitor", "firma", "firmenname"],
        };
        let partner = || {
            vec![
                col("name", "Name", C::Text, partner_name).req(),
                col("contact_person", "Contact person", C::Text, &["contact", "contactname", "ansprechpartner", "attention"]),
                col("email", "E-mail", C::Text, &["mail", "emailaddress", "emailadresse"]),
                col("phone", "Phone", C::Text, &["telephone", "tel", "telefon", "phonenumber", "telefonnummer"]),
                col("address", "Address", C::Text, &["street", "strasse", "addressline1", "anschrift", "adresse"]),
                col("postal_code", "Postal code", C::Link, &["zip", "zipcode", "postcode", "plz", "postleitzahl"]),
                col("city", "City", C::Text, &["town", "ort", "stadt"]),
                col("country", "Country", C::Text, &["land", "countrycode"]),
                col("tax_id", "Tax / VAT ID", C::Text, &[
                    "vatid", "vat", "vatnumber", "vatno", "taxid", "taxnumber", "ustidnr", "ustid", "ustidnummer", "umsatzsteuerid", "steuernummer",
                ]),
            ]
        };
        let terms = || col("payment_terms_days", "Payment terms (days)", C::Int, &["paymentterms", "terms", "zahlungsziel", "netdays"]);
        let notes = || col("notes", "Notes", C::Text, &["note", "comment", "comments", "remarks", "bemerkung", "bemerkungen", "notiz"]);
        let person = || {
            vec![
                col("first_name", "First name", C::Text, &["firstname", "givenname", "forename", "vorname"]),
                col("last_name", "Last name", C::Text, &["lastname", "surname", "familyname", "nachname"]),
                col("full_name", "Full name", C::Link, &["name", "contactname", "fullname"]).alt(),
            ]
        };
        let consent = || {
            [
                col("consent_on", "Consent date", C::Date, &["consentdate", "consentgiven", "optindate", "einwilligungsdatum"]),
                col("consent_source", "Consent source", C::Text, &["consentsource", "optinsource", "einwilligungsquelle"]),
                col("consent_purpose", "Consent purpose", C::Text, &["consentpurpose", "einwilligungszweck"]),
            ]
        };
        let owner = || col("owner", "Owner", C::Link, &["salesperson", "assignedto", "responsible", "verantwortlich", "betreuer", "vertriebsmitarbeiter"]);
        let due = || col("due_date", "Due date", C::Date, &["due", "duedate", "falligkeit", "faelligkeit", "falligam", "faelligam", "zahlbarbis"]);
        let open = || {
            col("amount", "Open amount", C::Num, &[
                "amount", "open", "openamount", "amountdue", "outstanding", "balance", "offen", "offenerbetrag", "restbetrag", "betrag", "saldo",
            ])
            .req()
        };
        match self {
            ImportKind::Customers => {
                let mut v = partner();
                v.extend([
                    col("industry", "Industry", C::Text, &["branche", "sector"]),
                    col("website", "Website", C::Text, &["web", "url", "homepage", "internet"]),
                    terms(),
                    col("credit_limit", "Credit limit", C::Num, &["kreditlimit"]),
                    notes(),
                ]);
                v
            }
            ImportKind::Vendors => {
                let mut v = partner();
                v.extend([terms(), notes()]);
                v
            }
            ImportKind::Products => vec![
                col("sku", "SKU", C::Text, &[
                    "itemnumber", "itemno", "item", "articlenumber", "articleno", "artikelnummer", "artikelnr", "artnr", "productcode", "productnumber",
                    "partnumber", "materialnumber", "materialnummer", "code",
                ])
                .req(),
                col("name", "Name", C::Text, &["productname", "itemname", "bezeichnung", "artikelbezeichnung", "artikelname", "title"]),
                col("category", "Category", C::Text, &["group", "productgroup", "itemgroup", "warengruppe", "artikelgruppe", "kategorie"]),
                col("kind", "Type", C::Choice(PRODUCT_KINDS), &["producttype", "itemtype", "art", "artikelart"]),
                col("unit", "Unit", C::Text, &["uom", "unitofmeasure", "einheit", "mengeneinheit"]),
                col("sale_price", "Sale price", C::Num, &["price", "salesprice", "listprice", "sellingprice", "verkaufspreis", "vkpreis", "preis"]),
                col("cost_price", "Cost price", C::Num, &["cost", "unitcost", "purchaseprice", "standardcost", "averagecost", "einkaufspreis", "ekpreis"]),
                col("tax_rate", "Tax %", C::Num, &["taxrate", "vat", "vatrate", "mwst", "mwstsatz", "ust", "steuersatz"]),
                col("reorder_level", "Reorder level", C::Num, &["reorderpoint", "minstock", "minimumstock", "mindestbestand", "meldebestand"]),
                col("vendor", "Preferred vendor", C::Link, &["vendor", "supplier", "lieferant", "hauptlieferant"]),
                col("lead_time_days", "Lead time (days)", C::Int, &["leadtime", "lieferzeit", "wiederbeschaffungszeit"]),
                col("barcode", "Barcode", C::Text, &["ean", "gtin", "upc", "ean13"]),
                col("active", "Active", C::Bool, &["aktiv"]),
                col("description", "Description", C::Text, &["longdescription", "beschreibung", "langtext"]),
                col("opening_stock", "Opening stock", C::Num, &[
                    "stock", "onhand", "quantity", "qty", "instock", "bestand", "lagerbestand", "menge", "anfangsbestand",
                ]),
                col("warehouse", "Warehouse", C::Link, &["lager", "lagerort", "location", "warehousecode"]),
            ],
            ImportKind::Employees => vec![
                col("employee_no", "Employee #", C::Text, &[
                    "employeeno", "employeenumber", "employeeid", "personnelnumber", "staffnumber", "personalnummer", "personalnr", "persnr",
                ]),
                col("first_name", "First name", C::Text, &["firstname", "givenname", "forename", "vorname"]),
                col("last_name", "Last name", C::Text, &["lastname", "surname", "familyname", "nachname"]),
                col("full_name", "Full name", C::Link, &["name", "employeename", "mitarbeiter"]).alt(),
                col("job_title", "Job title", C::Text, &["title", "position", "jobtitle", "stelle", "funktion", "stellenbezeichnung"]),
                col("department", "Department", C::Link, &["dept", "abteilung"]),
                col("email", "E-mail", C::Text, &["mail", "workemail", "emailaddress"]),
                col("phone", "Phone", C::Text, &["telephone", "tel", "telefon", "mobile", "handy"]),
                col("employment_type", "Employment type", C::Choice(EMPLOYMENT_TYPES), &["contracttype", "beschaftigungsart", "vertragsart"]),
                col("status", "Status", C::Choice(EMPLOYEE_STATUSES), &[]),
                col("hire_date", "Hire date", C::Date, &["startdate", "hiredon", "joined", "joiningdate", "entrydate", "eintrittsdatum", "eintritt"]),
                col("exit_date", "Last working day", C::Date, &["exitdate", "enddate", "leavingdate", "terminationdate", "austrittsdatum", "austritt"]),
                col("birth_date", "Birth date", C::Date, &["dateofbirth", "dob", "birthday", "geburtsdatum"]),
                col("annual_leave_days", "Leave days / year", C::Num, &[
                    "leavedays", "vacationdays", "holidaydays", "holidayentitlement", "annualleave", "urlaubstage", "urlaubsanspruch",
                ]),
                col("address", "Address", C::Text, &["street", "strasse", "anschrift", "adresse", "homeaddress"]),
                col("emergency_contact", "Emergency contact", C::Text, &["notfallkontakt"]),
                col("salary", "Annual salary", C::Num, &["salary", "grosssalary", "annualgross", "jahresgehalt", "gehalt", "bruttojahresgehalt"]),
                col("iban", "IBAN or account number", C::Text, &["iban", "bankaccount", "kontonummer"]),
                col("bank_code", "BIC, sort code or routing number", C::Text, &["bic", "swift", "sortcode", "routingnumber", "blz", "bankcode"]),
                notes(),
            ],
            ImportKind::Accounts => vec![
                col("code", "Code", C::Text, &["accountcode", "accountnumber", "accountno", "account", "konto", "kontonummer", "kontonr", "number", "nr"]).req(),
                col("name", "Name", C::Text, &["accountname", "bezeichnung", "kontobezeichnung", "kontoname", "title"]),
                col("kind", "Type", C::Choice(ACCOUNT_KINDS), &["accounttype", "kontoart", "kontotyp", "category"]),
                col("description", "Description", C::Text, &["beschreibung"]),
            ],
            ImportKind::OpeningBalances => vec![
                col("account", "Account", C::Link, &["accountcode", "accountnumber", "accountno", "code", "konto", "kontonummer", "kontonr"]).req(),
                col("debit", "Debit", C::Num, &["dr", "soll", "debitamount", "debitbalance"]),
                col("credit", "Credit", C::Num, &["cr", "haben", "creditamount", "creditbalance"]),
                col("balance", "Balance", C::Num, &["amount", "saldo", "betrag", "closingbalance", "endsaldo"]).alt(),
                col("date", "Date", C::Date, &["asof", "asat", "datum", "stichtag", "balancedate"]),
                // Of a bank account in another currency: its balance in that currency.
                col("amount_currency", "Balance in the account's currency", C::Num, &[
                    "foreigncurrency", "balanceforeigncurrency", "foreignbalance", "amountforeigncurrency", "fremdwahrung", "saldofremdwahrung", "betragfremdwahrung",
                ]),
            ],
            ImportKind::OpenInvoices => vec![
                col("customer", "Customer", C::Link, &["customername", "account", "accountname", "kunde", "kundenname", "debitor", "name", "name1"]).req(),
                col("number", "Invoice number", C::Text, &[
                    "number", "invoice", "invoiceno", "invoicenumber", "documentnumber", "document", "rechnung", "rechnungsnummer", "rechnungsnr",
                    "belegnummer", "belegnr",
                ])
                .req(),
                col("date", "Invoice date", C::Date, &["date", "invoicedate", "documentdate", "rechnungsdatum", "belegdatum", "datum"]).req(),
                due(),
                open(),
                notes(),
            ],
            ImportKind::OpenBills => vec![
                col("vendor", "Vendor", C::Link, &["vendorname", "supplier", "suppliername", "lieferant", "kreditor", "name", "name1"]).req(),
                col("number", "Vendor invoice number", C::Text, &[
                    "number", "invoice", "invoiceno", "invoicenumber", "vendorinvoice", "vendorreference", "reference", "documentnumber",
                    "rechnungsnummer", "rechnungsnr", "belegnummer", "belegnr",
                ])
                .req(),
                col("date", "Bill date", C::Date, &["date", "invoicedate", "billdate", "documentdate", "rechnungsdatum", "belegdatum", "datum"]).req(),
                due(),
                open(),
                notes(),
            ],
            ImportKind::Contacts => {
                let mut v = person();
                v.extend([
                    col("customer", "Customer", C::Link, &[
                        "company", "companyname", "account", "accountname", "customername", "organization", "organisation", "firma", "kunde", "kundenname",
                    ]),
                    col("job_title", "Job title", C::Text, &["title", "position", "jobtitle", "funktion"]),
                    col("department", "Department", C::Text, &["dept", "abteilung"]),
                    col("email", "E-mail", C::Text, &["mail", "emailaddress", "emailadresse"]),
                    col("phone", "Phone", C::Text, &["telephone", "tel", "telefon", "phonenumber", "businessphone"]),
                    col("mobile", "Mobile", C::Text, &["mobilephone", "cell", "cellphone", "handy", "mobil"]),
                    col("email_opt_out", "No e-mails", C::Bool, &["emailoptout", "optout", "donotemail", "unsubscribed"]),
                    owner(),
                ]);
                v.extend(consent());
                v.push(notes());
                v
            }
            ImportKind::Leads => {
                let mut v = person();
                v.extend([
                    col("company", "Company", C::Text, &["companyname", "organization", "organisation", "account", "firma", "firmenname"]),
                    col("job_title", "Job title", C::Text, &["title", "position", "jobtitle", "funktion"]),
                    col("email", "E-mail", C::Text, &["mail", "emailaddress", "emailadresse"]),
                    col("phone", "Phone", C::Text, &["telephone", "tel", "telefon", "phonenumber", "mobile"]),
                    col("website", "Website", C::Text, &["web", "url", "homepage", "internet"]),
                    col("city", "City", C::Text, &["town", "ort", "stadt"]),
                    col("country", "Country", C::Text, &["land", "countrycode"]),
                    col("industry", "Industry", C::Text, &["branche", "sector"]),
                    col("source", "Source", C::Choice(LEAD_SOURCES), &["leadsource", "quelle", "herkunft"]),
                    col("status", "Status", C::Choice(LEAD_STATUSES), &["leadstatus"]),
                    col("rating", "Rating", C::Choice(RATINGS), &["bewertung", "temperature"]),
                    col("estimated_value", "Estimated value", C::Num, &["value", "potential", "wert", "potenzial"]),
                    owner(),
                ]);
                v.extend(consent());
                v.push(col("description", "Description", C::Text, &["notes", "note", "comment", "comments", "beschreibung", "bemerkung"]));
                v
            }
            ImportKind::Opportunities => vec![
                col("number", "Number", C::Text, &["opportunitynumber", "opportunityid", "dealnumber", "dealid", "nr"]),
                col("name", "Name", C::Text, &["opportunity", "opportunityname", "deal", "dealname", "subject", "bezeichnung", "titel"]).req(),
                col("customer", "Customer", C::Link, &["account", "accountname", "company", "customername", "organization", "kunde", "kundenname", "firma"])
                    .req(),
                col("contact", "Contact", C::Link, &["contactname", "contactperson", "ansprechpartner"]),
                col("stage", "Stage", C::Choice(OPP_STAGES), &["phase", "salesstage", "dealstage", "status"]),
                col("amount", "Amount", C::Num, &["value", "dealvalue", "expectedrevenue", "betrag", "wert", "volumen"]),
                col("probability", "Probability %", C::Num, &["chance", "wahrscheinlichkeit"]),
                col("close_date", "Close date", C::Date, &["closedate", "expectedclose", "expectedclosedate", "abschlussdatum"]).req(),
                col("source", "Source", C::Choice(LEAD_SOURCES), &["leadsource", "quelle", "herkunft"]),
                col("next_step", "Next step", C::Text, &["nextstep", "nachsterschritt", "naechsterschritt"]),
                col("lost_reason", "Lost reason", C::Text, &["lostreason", "reasonlost", "verlustgrund"]),
                owner(),
                col("description", "Description", C::Text, &["notes", "note", "comment", "comments", "beschreibung", "bemerkung"]),
            ],
        }
    }

    /// The column names of the template for `role`: what they may import.
    pub fn template(self, role: Role) -> Vec<&'static str> {
        let left_out: &[&str] = match self {
            ImportKind::Customers if !role.can(Module::Finance) => &["credit_limit"],
            ImportKind::Employees if !role.can(Module::Payroll) => &["salary", "iban", "bank_code"],
            _ => &[],
        };
        self.columns().into_iter().filter(|c| !c.alternative && !left_out.contains(&c.key)).map(|c| c.label).collect()
    }
}

/// How a cell is read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CellType {
    Text,
    /// A whole number of zero or more.
    Int,
    Num,
    Date,
    Bool,
    /// One of a list: `(name in a file, value)`; the values themselves count too.
    Choice(&'static [(&'static str, &'static str)]),
    /// Another record named in the cell, or a value read specially.
    Link,
}

/// A column JERP reads.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportColumn {
    pub key: &'static str,
    /// The column name in the template.
    pub label: &'static str,
    /// Without this column, the file is refused.
    pub required: bool,
    /// Read when present, but another column (in the template) says the same.
    pub alternative: bool,
    pub cell: CellType,
    /// Other names it goes by, written as [`norm`] gives them.
    pub aliases: &'static [&'static str],
}

impl ImportColumn {
    fn req(mut self) -> Self {
        self.required = true;
        self
    }

    fn alt(mut self) -> Self {
        self.alternative = true;
        self
    }

    /// Is a column of the file (its name through [`norm`]) this one?
    fn known(&self, name: &str) -> bool {
        norm(self.key) == name || norm(self.label) == name || self.aliases.iter().any(|a| norm(a) == name)
    }
}

fn col(key: &'static str, label: &'static str, cell: CellType, aliases: &'static [&'static str]) -> ImportColumn {
    ImportColumn { key, label, required: false, alternative: false, cell, aliases }
}

const PRODUCT_KINDS: &[(&str, &str)] = &[
    ("goods", "Stockable"),
    ("stock", "Stockable"),
    ("stocked", "Stockable"),
    ("inventory", "Stockable"),
    ("lagerartikel", "Stockable"),
    ("ware", "Stockable"),
    ("service", "Service"),
    ("services", "Service"),
    ("dienstleistung", "Service"),
    ("leistung", "Service"),
    ("consumable", "Consumable"),
    ("consumables", "Consumable"),
    ("nonstock", "Consumable"),
    ("verbrauchsmaterial", "Consumable"),
];

const EMPLOYMENT_TYPES: &[(&str, &str)] = &[
    ("ft", "FullTime"),
    ("vollzeit", "FullTime"),
    ("pt", "PartTime"),
    ("teilzeit", "PartTime"),
    ("contractor", "Contract"),
    ("freelance", "Contract"),
    ("befristet", "Contract"),
    ("internship", "Intern"),
    ("trainee", "Intern"),
    ("praktikant", "Intern"),
    ("werkstudent", "Intern"),
];

const EMPLOYEE_STATUSES: &[(&str, &str)] = &[
    ("employed", "Active"),
    ("aktiv", "Active"),
    ("leave", "OnLeave"),
    ("beurlaubt", "OnLeave"),
    ("left", "Terminated"),
    ("inactive", "Terminated"),
    ("former", "Terminated"),
    ("ausgeschieden", "Terminated"),
];

const LEAD_SOURCES: &[(&str, &str)] = &[
    ("web", "Website"),
    ("webform", "Website"),
    ("online", "Website"),
    ("empfehlung", "Referral"),
    ("tradeshow", "Event"),
    ("messe", "Event"),
    ("veranstaltung", "Event"),
    ("kampagne", "Campaign"),
    ("email", "Campaign"),
    ("coldcall", "ColdCall"),
    ("kaltakquise", "ColdCall"),
    ("phone", "ColdCall"),
    ("partner", "Partner"),
    ("reseller", "Partner"),
    ("sonstige", "Other"),
];

const LEAD_STATUSES: &[(&str, &str)] = &[
    ("open", "New"),
    ("neu", "New"),
    ("contacted", "Working"),
    ("inprogress", "Working"),
    ("inbearbeitung", "Working"),
    ("nurture", "Nurturing"),
    ("qualifiziert", "Qualified"),
    ("disqualified", "Unqualified"),
    ("junk", "Unqualified"),
    ("unqualifiziert", "Unqualified"),
];

const RATINGS: &[(&str, &str)] = &[("heiss", "Hot"), ("heis", "Hot"), ("warm", "Warm"), ("kalt", "Cold")];

const OPP_STAGES: &[(&str, &str)] = &[
    ("prospect", "Prospecting"),
    ("lead", "Prospecting"),
    ("qualify", "Qualification"),
    ("qualified", "Qualification"),
    ("needs", "NeedsAnalysis"),
    ("analysis", "NeedsAnalysis"),
    ("bedarfsanalyse", "NeedsAnalysis"),
    ("quote", "Proposal"),
    ("quotation", "Proposal"),
    ("angebot", "Proposal"),
    ("negotiating", "Negotiation"),
    ("verhandlung", "Negotiation"),
    ("won", "ClosedWon"),
    ("closedwon", "ClosedWon"),
    ("gewonnen", "ClosedWon"),
    ("lost", "ClosedLost"),
    ("closedlost", "ClosedLost"),
    ("verloren", "ClosedLost"),
];

const ACCOUNT_KINDS: &[(&str, &str)] = &[
    ("assets", "Asset"),
    ("aktiv", "Asset"),
    ("aktiva", "Asset"),
    ("aktivkonto", "Asset"),
    ("liabilities", "Liability"),
    ("passiv", "Liability"),
    ("passiva", "Liability"),
    ("verbindlichkeit", "Liability"),
    ("capital", "Equity"),
    ("eigenkapital", "Equity"),
    ("revenue", "Income"),
    ("sales", "Income"),
    ("ertrag", "Income"),
    ("erlos", "Income"),
    ("erloese", "Income"),
    ("expenses", "Expense"),
    ("cost", "Expense"),
    ("costs", "Expense"),
    ("aufwand", "Expense"),
    ("kosten", "Expense"),
];

/// A column name or choice as compared: lower case, letters and digits only,
/// accents and umlauts plain. `USt-IdNr.` → `ustidnr`, `E-Mail` → `email`.
pub fn norm(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.push(c),
            _ => {}
        }
    }
    out
}

/// The same text, ignoring case and spaces around it.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// A number as people write it: `1234.5`, `1,234.50`, `1.234,50` (with
/// `decimal_comma`), `€ 12`, `19 %`, `1'000`, `120.00-`.
pub(crate) fn number(s: &str, decimal_comma: bool) -> Option<f64> {
    let mut t: String = s.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '’' | '€' | '$' | '£' | '¥' | '%')).collect();
    // Some systems put the minus sign last.
    if t.len() > 1 && t.ends_with('-') && !t.starts_with('-') {
        t = format!("-{}", &t[..t.len() - 1]);
    }
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')) {
        return None;
    }
    let t = if decimal_comma { t.replace('.', "").replace(',', ".") } else { t.replace(',', "") };
    t.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// `2026-12-31`, `31.12.2026`, `31/12/2026`, `31.12.26`; `12/31/2026` when
/// the day can only come second. A time after the date is left out.
pub(crate) fn date_cell(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(d) = canonical_date(s) {
        return Some(d);
    }
    let s = s.split([' ', 'T']).next().unwrap_or(s);
    if let Some(d) = canonical_date(s) {
        return Some(d);
    }
    let parts: Vec<&str> = s.split(['.', '/', '-']).collect();
    let [a, b, y] = parts.as_slice() else { return None };
    let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
    let y: i32 = match y.len() {
        4 => y.parse().ok()?,
        2 => 2000 + y.parse::<i32>().ok()?,
        _ => return None,
    };
    let (day, month) = if b > 12 && a <= 12 { (b, a) } else { (a, b) };
    let iso = format!("{y:04}-{month:02}-{day:02}");
    parse_date(&iso).map(|_| iso)
}

pub(crate) fn boolean(s: &str) -> Option<bool> {
    match norm(s).as_str() {
        "yes" | "y" | "true" | "1" | "x" | "ja" | "j" | "active" | "aktiv" | "wahr" => Some(true),
        "no" | "n" | "false" | "0" | "nein" | "inactive" | "inaktiv" | "falsch" => Some(false),
        _ => None,
    }
}

fn choice(cell: &str, pairs: &[(&'static str, &'static str)]) -> Option<&'static str> {
    let n = norm(cell);
    pairs.iter().find(|(name, value)| norm(name) == n || norm(value) == n).map(|(_, value)| *value)
}

/// The values of a choice, for a message: `Full time, Part time`.
fn choices(pairs: &[(&'static str, &'static str)]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for &(_, value) in pairs {
        if !seen.contains(&value) {
            seen.push(value);
        }
    }
    seen.into_iter().map(crate::schema::humanize).collect::<Vec<_>>().join(", ")
}

fn is_blank(row: &[String]) -> bool {
    row.iter().all(|c| c.trim().is_empty())
}

// ───────────────────────────── reading a file ─────────────────────────────

/// A table read from a CSV file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CsvTable {
    /// The column names (the first line that is not empty).
    pub columns: Vec<String>,
    /// The lines below it, cell by cell.
    pub rows: Vec<Vec<String>>,
    pub separator: char,
    /// Numbers are written with a decimal comma (`1.234,50`).
    pub decimal_comma: bool,
}

impl CsvTable {
    /// The rows with at least one value.
    pub fn filled(&self) -> usize {
        self.rows.iter().filter(|r| !is_blank(r)).count()
    }
}

/// Read a CSV file: semicolons, tabs or commas (whichever separates the
/// column names), quoted cells (also over several lines), UTF-8 with or
/// without a byte order mark. Whether numbers have a decimal comma is read
/// from the numbers themselves; when they do not tell, a semicolon file has.
pub fn read_csv(text: &str) -> Result<CsvTable, String> {
    let text = text.trim_start_matches('\u{feff}');
    let header = text.lines().find(|l| !l.trim().is_empty()).ok_or("The file is empty")?;
    // On a tie the last wins: a semicolon.
    let separator = [',', '\t', ';'].into_iter().max_by_key(|s| outside_quotes(header, *s)).unwrap_or(';');
    let mut rows = records(text, separator).into_iter();
    let columns = rows.by_ref().find(|r| !is_blank(r.as_slice())).ok_or("The file is empty")?;
    let mut rows: Vec<Vec<String>> = rows.collect();
    while rows.last().is_some_and(|r| is_blank(r.as_slice())) {
        rows.pop();
    }
    let decimal_comma = decimal_comma(&rows, separator);
    Ok(CsvTable { columns, rows, separator, decimal_comma })
}

/// How often `sep` occurs in `line` outside quotes.
fn outside_quotes(line: &str, sep: char) -> usize {
    let mut quoted = false;
    let mut n = 0;
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            n += 1;
        }
    }
    n
}

/// The records of a CSV text, with their cells trimmed.
fn records(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '"' if cur.trim().is_empty() => {
                cur.clear();
                quoted = true;
            }
            '\r' => {}
            '\n' => {
                row.push(cur.trim().to_string());
                cur.clear();
                rows.push(std::mem::take(&mut row));
            }
            c if c == sep => {
                row.push(cur.trim().to_string());
                cur.clear();
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur.trim().to_string());
        rows.push(row);
    }
    rows
}

/// Do the numbers of the file have a decimal comma? Counted from the cells
/// that can only be read one way (`12,5` or `1.234,50` against `12.5`).
fn decimal_comma(rows: &[Vec<String>], separator: char) -> bool {
    let (mut comma, mut point) = (0usize, 0usize);
    for cell in rows.iter().flatten() {
        let t: String = cell.chars().filter(|c| !c.is_whitespace() && !matches!(c, '€' | '$' | '£' | '%' | '-' | '+')).collect();
        if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
            continue;
        }
        let decimals = |at: usize| t.len() - at - 1;
        match (t.rfind('.'), t.rfind(',')) {
            (Some(p), Some(c)) if c > p => comma += 1,
            (Some(_), Some(_)) => point += 1,
            (None, Some(c)) if t.matches(',').count() == 1 && decimals(c) != 3 => comma += 1,
            (Some(p), None) if t.matches('.').count() == 1 && decimals(p) != 3 => point += 1,
            _ => {}
        }
    }
    if comma == point {
        separator == ';'
    } else {
        comma > point
    }
}

// ───────────────────────────── the report ─────────────────────────────

/// What an import does (or would do) with one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RowAction {
    #[default]
    Create,
    Update,
    /// Already there as the row says.
    Unchanged,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RowResult {
    /// The row in the spreadsheet: the column names are row 1.
    pub row: usize,
    pub action: RowAction,
    /// The record: a name, SKU, code or number.
    pub title: String,
    /// What is wrong, or what else happens (stock booked, a department added).
    pub message: String,
}

/// How a column of the file is read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnMatch {
    /// As in the file.
    pub column: String,
    /// The field it fills; empty when it is left out.
    pub field: String,
    /// Why it is left out.
    pub note: String,
}

/// The result of an import or of its dry run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportReport {
    pub kind: ImportKind,
    pub dry_run: bool,
    pub columns: Vec<ColumnMatch>,
    /// Row by row (dry runs only: an import keeps the counts).
    pub rows: Vec<RowResult>,
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub errors: usize,
    /// About the import as a whole, such as the journal entry it posts.
    pub notes: Vec<String>,
}

impl ImportReport {
    /// Can the rows be imported? No errors, and something to change.
    pub fn ready(&self) -> bool {
        self.errors == 0 && self.created + self.updated > 0
    }
}

/// `1 row`, `12 rows`.
fn rows_text(n: usize) -> String {
    format!("{n} {}", if n == 1 { "row" } else { "rows" })
}

fn too_many(n: usize) -> String {
    format!("The file has {n} rows; JERP imports up to {MAX_IMPORT_ROWS} rows at a time. Split it into smaller files and import them one after the other.")
}

// ───────────────────────────── the import ─────────────────────────────

/// The arguments of [`Command::ImportRecords`](crate::Command).
pub(crate) struct ImportRequest {
    pub kind: ImportKind,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub decimal_comma: bool,
    pub date: String,
    pub dry_run: bool,
}

/// The columns of a file, matched to the columns JERP reads.
struct Sheet {
    cols: Vec<ImportColumn>,
    /// For each of `cols`, the file's column it is read from.
    at: Vec<Option<usize>>,
    decimal_comma: bool,
    /// Columns that fill fields of your own, with their position.
    custom: Vec<(crate::custom_fields::CustomField, usize)>,
}

impl Sheet {
    /// Match the file's column names; `restricted`: fields the user may not
    /// set, with the reason.
    fn read(kind: ImportKind, headers: &[String], decimal_comma: bool, restricted: &[(&'static str, &'static str)]) -> (Sheet, Vec<ColumnMatch>) {
        let cols = kind.columns();
        let mut at: Vec<Option<usize>> = vec![None; cols.len()];
        let mut matches = Vec::new();
        for (h, header) in headers.iter().enumerate() {
            let name = norm(header);
            if name.is_empty() {
                continue;
            }
            let (field, note) = match cols.iter().position(|c| c.known(&name)) {
                None => (String::new(), "not a column JERP reads: left out".to_string()),
                Some(i) if at[i].is_some() => (String::new(), format!("{} is read from an earlier column: left out", cols[i].label)),
                Some(i) => match restricted.iter().find(|(key, _)| *key == cols[i].key) {
                    Some((_, why)) => (String::new(), format!("left out: {why}")),
                    None => {
                        at[i] = Some(h);
                        (cols[i].label.to_string(), String::new())
                    }
                },
            };
            matches.push(ColumnMatch { column: header.trim().to_string(), field, note });
        }
        (Sheet { cols, at, decimal_comma, custom: Vec::new() }, matches)
    }

    /// Refuse a file without the columns every row needs.
    fn check_columns(&self, kind: ImportKind, headers: &[String]) -> Result<(), String> {
        let amounts = || kind == ImportKind::OpeningBalances && !self.has("debit") && !self.has("credit") && !self.has("balance");
        let missing = self
            .cols
            .iter()
            .zip(&self.at)
            .find(|(c, at)| c.required && at.is_none())
            .map(|(c, _)| c.label)
            .or_else(|| amounts().then_some("Debit and Credit (or Balance)"));
        match missing {
            None => Ok(()),
            Some(what) => Err(format!(
                "The file has no column for {what}. Its columns are: {}. Download the template to see the column names JERP reads.",
                headers.join(", ")
            )),
        }
    }

    fn index(&self, key: &str) -> Option<usize> {
        self.cols.iter().position(|c| c.key == key)
    }

    /// Is the column in the file?
    fn has(&self, key: &str) -> bool {
        self.index(key).is_some_and(|i| self.at[i].is_some())
    }

    fn label(&self, key: &str) -> &'static str {
        self.index(key).map_or("", |i| self.cols[i].label)
    }

    /// The cell of `key` in `row`, if it has a value.
    fn get<'r>(&self, row: &'r [String], key: &str) -> Option<&'r str> {
        let i = self.index(key)?;
        let cell = row.get(self.at[i]?)?.trim();
        // A spreadsheet's protection against formulas ('=…) is not part of the value.
        let cell = match cell.strip_prefix('\'') {
            Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
            _ => cell,
        };
        (!cell.is_empty()).then_some(cell)
    }

    fn num(&self, row: &[String], key: &str) -> Result<Option<f64>, String> {
        self.get(row, key)
            .map(|c| number(c, self.decimal_comma).ok_or_else(|| format!("{}: '{c}' is not a number", self.label(key))))
            .transpose()
    }

    fn date(&self, row: &[String], key: &str) -> Result<Option<String>, String> {
        self.get(row, key)
            .map(|c| date_cell(c).ok_or_else(|| format!("{}: '{c}' is not a date; write it like 2026-12-31 or 31.12.2026", self.label(key))))
            .transpose()
    }

    /// A cell as the value of a record's field (`None`: read specially).
    fn value(&self, c: &ImportColumn, cell: &str) -> Result<Option<Value>, String> {
        let bad = |what: &str| format!("{}: '{cell}' is not {what}", c.label);
        let v = match c.cell {
            CellType::Text => json!(cell),
            CellType::Int => {
                let whole = |n: &f64| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n);
                let n: f64 = number(cell, self.decimal_comma).filter(whole).ok_or_else(|| bad("a whole number"))?;
                json!(n as u64)
            }
            CellType::Num => {
                let n: f64 = number(cell, self.decimal_comma).ok_or_else(|| bad("a number"))?;
                json!(n)
            }
            CellType::Date => {
                let d: String = date_cell(cell).ok_or_else(|| bad("a date; write it like 2026-12-31 or 31.12.2026"))?;
                json!(d)
            }
            CellType::Bool => {
                let b: bool = boolean(cell).ok_or_else(|| bad("yes or no"))?;
                json!(b)
            }
            CellType::Choice(pairs) => {
                let x: &str = choice(cell, pairs).ok_or_else(|| format!("{}: '{cell}' is not one of {}", c.label, choices(pairs)))?;
                json!(x)
            }
            CellType::Link => return Ok(None),
        };
        Ok(Some(v))
    }

    /// Set a record's own fields from the row. Empty cells keep what is stored.
    fn fill(&self, row: &[String], v: &mut Value) -> Result<(), String> {
        for c in &self.cols {
            if v.get(c.key).is_none() {
                continue;
            }
            let Some(cell) = self.get(row, c.key) else { continue };
            if let Some(x) = self.value(c, cell)? {
                v[c.key] = x;
            }
        }
        crate::custom_fields::fill_from_row(&self.custom, row, self.decimal_comma, v)
    }

    /// `12345` and `Berlin` → `12345 Berlin`.
    fn postal_code(&self, row: &[String], v: &mut Value) {
        if let (Some(code), Some(city)) = (self.get(row, "postal_code"), self.get(row, "city")) {
            v["city"] = json!(format!("{code} {city}"));
        }
    }

    /// How the row names its record, for a row with an error.
    fn title(&self, kind: ImportKind, row: &[String]) -> String {
        let keys: &[&str] = match kind {
            ImportKind::Customers | ImportKind::Vendors => &["name", "tax_id"],
            ImportKind::Products => &["sku", "name"],
            ImportKind::Employees => &["email", "full_name", "last_name", "employee_no"],
            ImportKind::Accounts => &["code", "name"],
            ImportKind::OpeningBalances => &["account"],
            ImportKind::OpenInvoices | ImportKind::OpenBills => &["number"],
            ImportKind::Contacts => &["email", "full_name", "last_name"],
            ImportKind::Leads => &["email", "full_name", "last_name", "company"],
            ImportKind::Opportunities => &["number", "name"],
        };
        keys.iter().find_map(|key| self.get(row, key)).unwrap_or_default().to_string()
    }
}

/// What happened to one row.
struct Done {
    action: RowAction,
    title: String,
    note: String,
    id: Id,
}

/// One account's opening balance.
struct Balance {
    account: Id,
    debit: f64,
    credit: f64,
    date: Option<String>,
    /// Of the ledger account of a bank account in another currency: that
    /// currency and the balance in it (signed like debit − credit).
    currency: String,
    amount_currency: f64,
}

/// `Anna Berg` or `Berg, Anna` → (`Anna`, `Berg`).
fn split_name(full: &str) -> (String, String) {
    if let Some((last, first)) = full.split_once(',') {
        return (first.trim().to_string(), last.trim().to_string());
    }
    match full.trim().rsplit_once(' ') {
        Some((first, last)) => (first.trim().to_string(), last.trim().to_string()),
        None => (String::new(), full.trim().to_string()),
    }
}

/// Why an account takes no opening balance here, and what to import instead.
fn opening_refusal(acc: &Account) -> Option<String> {
    let instead = match acc.code.as_str() {
        "1100" => "import the open customer invoices instead",
        "2000" => "import the open vendor bills instead",
        "1200" => "import the products with their opening stock instead",
        c if c == CUSTOMER_CREDITS => "enter the credit notes (customer returns) instead",
        c if c == OPENING_ACCOUNT => "it takes the difference of the opening balances itself",
        _ => return control_account_refusal(acc),
    };
    Some(format!("{} {} takes no opening balance here: {instead}", acc.code, acc.name))
}

/// The amount still open of an invoice or bill.
fn open_amount(s: &Sheet, row: &[String]) -> Result<f64, String> {
    let amount = round2(s.num(row, "amount")?.ok_or("Open amount is required")?);
    if amount <= 0.0 {
        return Err("The open amount must be greater than zero. Enter what you owe a customer as a credit note, and what a vendor owes you as a refund".into());
    }
    Ok(amount)
}

/// The one line of an invoice or bill taken over.
fn opening_line(amount: f64) -> DocLine {
    DocLine { description: "Open amount from your previous system".into(), quantity: 1.0, unit_price: amount, ..Default::default() }
}

impl Database {
    /// Check or import the rows of a file (see the module documentation).
    /// A real import refuses the whole file when one row is wrong.
    pub(crate) fn import_records(&mut self, ctx: &Ctx, req: ImportRequest) -> Result<Outcome, String> {
        let ImportRequest { kind, columns, rows, decimal_comma, date, dry_run } = req;
        let user = self.user_by_name(&ctx.user).cloned().ok_or("Please sign in again")?;
        let filled = rows.iter().filter(|r| !is_blank(r)).count();
        if filled > MAX_IMPORT_ROWS {
            return Err(too_many(filled));
        }
        if filled == 0 {
            return Err("The file has no rows below its column names".into());
        }
        let restricted = self.restricted(&user, kind);
        let (mut sheet, mut matches) = Sheet::read(kind, &columns, decimal_comma, &restricted);
        sheet.custom = crate::custom_fields::import_columns(self, &user, kind.entity(), &columns, &mut matches);
        sheet.check_columns(kind, &columns)?;
        let date = match date.trim() {
            "" => ctx.today.clone(),
            d => date_cell(d).ok_or_else(|| format!("'{d}' is not a date; enter it like 2026-12-31"))?,
        };
        let mut report = ImportReport { kind, dry_run, columns: matches, ..Default::default() };
        let mut balances: Vec<Balance> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            if is_blank(row) {
                continue;
            }
            let done = match kind {
                ImportKind::Customers => self.import_customer(ctx, &user, &sheet, row),
                ImportKind::Vendors => self.import_vendor(ctx, &user, &sheet, row),
                ImportKind::Products => self.import_product(ctx, &user, &sheet, row, &date),
                ImportKind::Employees => self.import_employee(ctx, &user, &sheet, row),
                ImportKind::Accounts => self.import_account(ctx, &user, &sheet, row),
                ImportKind::OpeningBalances => self.opening_balance(&sheet, row).map(|(balance, done)| {
                    balances.extend(balance);
                    done
                }),
                ImportKind::OpenInvoices => self.open_invoice(&sheet, row),
                ImportKind::OpenBills => self.open_bill(&sheet, row),
                ImportKind::Contacts => self.import_contact(ctx, &user, &sheet, row),
                ImportKind::Leads => self.import_lead(ctx, &user, &sheet, row),
                ImportKind::Opportunities => self.import_opportunity(ctx, &user, &sheet, row),
            };
            let result = match done {
                Ok(d) => {
                    match d.action {
                        RowAction::Create => report.created += 1,
                        RowAction::Update => report.updated += 1,
                        RowAction::Unchanged => report.unchanged += 1,
                        RowAction::Error => report.errors += 1,
                    }
                    RowResult { row: i + 2, action: d.action, title: d.title, message: d.note }
                }
                Err(e) => {
                    report.errors += 1;
                    RowResult { row: i + 2, action: RowAction::Error, title: sheet.title(kind, row), message: e }
                }
            };
            report.rows.push(result);
        }
        if kind == ImportKind::OpeningBalances && report.errors == 0 {
            self.post_opening_balances(&date, &balances, &mut report)?;
        }
        if report.errors > 0 && !dry_run {
            let shown: Vec<String> = report
                .rows
                .iter()
                .filter(|r| r.action == RowAction::Error)
                .take(3)
                .map(|r| format!("row {}: {}", r.row, r.message))
                .collect();
            let more = if report.errors > shown.len() { "; …" } else { "" };
            return Err(format!(
                "Nothing was imported: {} of the file {} errors ({}{more}). Check the file again to see them all.",
                rows_text(report.errors),
                if report.errors == 1 { "has" } else { "have" },
                shown.join("; ")
            ));
        }
        let mut parts = vec![format!("{} new", report.created)];
        if report.updated > 0 {
            parts.push(format!("{} {}", report.updated, if dry_run { "to update" } else { "updated" }));
        }
        if report.unchanged > 0 {
            parts.push(format!("{} already up to date", report.unchanged));
        }
        let message = if dry_run {
            if report.errors > 0 {
                parts.push(format!("{} with errors", report.errors));
            }
            format!("{} checked: {}", rows_text(filled), parts.join(", "))
        } else if report.created + report.updated == 0 {
            format!("Nothing to import: all {} are already up to date", kind.count(report.unchanged))
        } else {
            format!("Imported {}: {}", kind.count(report.created + report.updated), parts.join(", "))
        };
        // The reply and the audit log keep the counts, not every row.
        if !dry_run {
            report.rows.clear();
        }
        Ok(Outcome { import: Some(report), ..Outcome::new(message, Some(kind.entity()), None) })
    }

    /// Fields of `kind` that `user` may not set, with the reason.
    fn restricted(&self, user: &User, kind: ImportKind) -> Vec<(&'static str, &'static str)> {
        match kind {
            ImportKind::Customers if !user.role.can(Module::Finance) => vec![("credit_limit", "only managers and finance set credit limits")],
            ImportKind::Employees => self
                .hidden_fields(user, EntityKind::Employee, None)
                .into_iter()
                .map(|f| (f, "only payroll (HR, finance and administrators) enters pay and bank details"))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The stored record to change, or a new one.
    fn import_base(&self, kind: EntityKind, found: Option<Id>, today: &str) -> Value {
        found.and_then(|id| self.get_value(kind, id)).unwrap_or_else(|| self.new_record(kind, today))
    }

    /// Save a record like its form does: what the user does not see stays
    /// as it is stored, and the same rules apply.
    fn store<T: Record>(&mut self, ctx: &Ctx, user: &User, mut v: Value, found: Option<Id>) -> Result<Done, String> {
        self.keep_hidden(user, T::KIND, &mut v);
        crate::custom_fields::check_input(self, Some(user), T::KIND, &mut v)?;
        if let Some(id) = found {
            let new: T = serde_json::from_value(v.clone()).map_err(|e| format!("Invalid data: {e}"))?;
            if self.get::<T>(id) == Some(&new) {
                return Ok(Done { action: RowAction::Unchanged, title: new.title(), note: String::new(), id });
            }
        }
        let id = self.save::<T>(v)?;
        self.after_save(ctx, T::KIND, id);
        let title = self.get::<T>(id).map(|r| r.title()).unwrap_or_default();
        let action = if found.is_some() { RowAction::Update } else { RowAction::Create };
        Ok(Done { action, title, note: String::new(), id })
    }

    fn import_customer(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let (name, tax) = (s.get(row, "name"), s.get(row, "tax_id"));
        let found = name
            .and_then(|n| self.customers.iter().find(|c| same(&c.name, n)))
            .or_else(|| tax.and_then(|t| self.customers.iter().find(|c| same(&c.tax_id, t))))
            .map(|c| c.id);
        let mut v = self.import_base(EntityKind::Customer, found, &ctx.today);
        s.fill(row, &mut v)?;
        s.postal_code(row, &mut v);
        self.store::<Customer>(ctx, user, v, found)
    }

    fn import_vendor(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let (name, tax) = (s.get(row, "name"), s.get(row, "tax_id"));
        let found = name
            .and_then(|n| self.vendors.iter().find(|c| same(&c.name, n)))
            .or_else(|| tax.and_then(|t| self.vendors.iter().find(|c| same(&c.tax_id, t))))
            .map(|c| c.id);
        let mut v = self.import_base(EntityKind::Vendor, found, &ctx.today);
        s.fill(row, &mut v)?;
        s.postal_code(row, &mut v);
        self.store::<Vendor>(ctx, user, v, found)
    }

    /// The first and last name of a row: their own columns, or the full name split.
    fn person_name(s: &Sheet, row: &[String]) -> (String, String) {
        let (first, last) = (s.get(row, "first_name"), s.get(row, "last_name"));
        match (first, last, s.get(row, "full_name")) {
            (None, None, Some(full)) => split_name(full),
            _ => (first.unwrap_or_default().to_string(), last.unwrap_or_default().to_string()),
        }
    }

    /// The customer a cell names: by name, VAT ID or customer number.
    fn customer_named(&self, who: &str) -> Result<Id, String> {
        self.customers
            .iter()
            .find(|c| same(&c.name, who) || (!c.tax_id.trim().is_empty() && same(&c.tax_id, who)) || (!c.number.is_empty() && same(&c.number, who)))
            .map(|c| c.id)
            .ok_or_else(|| format!("Customer '{who}' not found: import the customers first"))
    }

    /// The user a cell names: by user name, full name or e-mail.
    fn user_named(&self, who: &str) -> Result<Id, String> {
        self.users
            .iter()
            .find(|u| same(&u.username, who) || same(&u.full_name, who) || (!u.email.trim().is_empty() && same(&u.email, who)))
            .map(|u| u.id)
            .ok_or_else(|| format!("Owner '{who}' is not a user of JERP"))
    }

    /// Owner and consent of a person or deal; the name when it is in the row.
    fn fill_person(&self, s: &Sheet, row: &[String], v: &mut Value) -> Result<(), String> {
        let (first, last) = Self::person_name(s, row);
        if !first.is_empty() {
            v["first_name"] = json!(first);
        }
        if !last.is_empty() {
            v["last_name"] = json!(last);
        }
        if let Some(who) = s.get(row, "owner") {
            v["owner_id"] = json!(self.user_named(who)?);
        }
        Ok(())
    }

    fn import_contact(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let customer = s.get(row, "customer").map(|c| self.customer_named(c)).transpose()?;
        let (first, last) = Self::person_name(s, row);
        if first.is_empty() && last.is_empty() {
            return Err("A contact needs a name (First name and Last name, or Full name)".into());
        }
        let email = s.get(row, "email");
        let found = email
            .and_then(|e| self.contacts.iter().find(|c| !c.email.trim().is_empty() && same(&c.email, e)))
            .or_else(|| self.contacts.iter().find(|c| same(&c.first_name, &first) && same(&c.last_name, &last) && c.customer_id == customer))
            .map(|c| c.id);
        let mut v = self.import_base(EntityKind::Contact, found, &ctx.today);
        s.fill(row, &mut v)?;
        self.fill_person(s, row, &mut v)?;
        if let Some(c) = customer {
            v["customer_id"] = json!(c);
        }
        self.store::<Contact>(ctx, user, v, found)
    }

    fn import_lead(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let (first, last) = Self::person_name(s, row);
        let company = s.get(row, "company").unwrap_or_default();
        if first.is_empty() && last.is_empty() && company.is_empty() {
            return Err("A lead needs a name or a company".into());
        }
        if s.get(row, "status").is_some_and(|c| matches!(norm(c).as_str(), "converted" | "konvertiert")) {
            return Err("Converted leads are not imported: import the customer and the contact instead".into());
        }
        let email = s.get(row, "email");
        let found = email
            .and_then(|e| self.leads.iter().find(|l| !l.email.trim().is_empty() && same(&l.email, e)))
            .or_else(|| self.leads.iter().find(|l| same(&l.first_name, &first) && same(&l.last_name, &last) && same(&l.company, company)))
            .map(|l| l.id);
        if found.and_then(|id| self.get::<Lead>(id)).is_some_and(|l| l.status == LeadStatus::Converted) {
            return Err("This lead was converted already: change the customer and contact instead".into());
        }
        let mut v = self.import_base(EntityKind::Lead, found, &ctx.today);
        s.fill(row, &mut v)?;
        self.fill_person(s, row, &mut v)?;
        self.store::<Lead>(ctx, user, v, found)
    }

    fn import_opportunity(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let name = s.get(row, "name").ok_or("Name is required")?;
        let customer = self.customer_named(s.get(row, "customer").ok_or("Customer is required")?)?;
        let contact = match s.get(row, "contact") {
            None => None,
            Some(who) => Some(
                self.contacts
                    .iter()
                    .find(|c| c.customer_id == Some(customer) && (same(&c.full_name(), who) || (!c.email.trim().is_empty() && same(&c.email, who))))
                    .map(|c| c.id)
                    .ok_or_else(|| format!("Contact '{who}' not found at this customer: import the contacts first"))?,
            ),
        };
        let found = s
            .get(row, "number")
            .and_then(|n| self.opportunities.iter().find(|o| same(&o.number, n)))
            .or_else(|| self.opportunities.iter().find(|o| same(&o.name, name) && o.customer_id == Some(customer)))
            .map(|o| o.id);
        let mut v = self.import_base(EntityKind::Opportunity, found, &ctx.today);
        s.fill(row, &mut v)?;
        v["customer_id"] = json!(customer);
        if let Some(c) = contact {
            v["contact_id"] = json!(c);
        }
        if let Some(who) = s.get(row, "owner") {
            v["owner_id"] = json!(self.user_named(who)?);
        }
        self.store::<Opportunity>(ctx, user, v, found)
    }

    fn import_product(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String], date: &str) -> Result<Done, String> {
        let sku = s.get(row, "sku").ok_or("SKU is required")?;
        let found = self.products.iter().find(|p| same(&p.sku, sku)).map(|p| p.id);
        let mut v = self.import_base(EntityKind::Product, found, &ctx.today);
        s.fill(row, &mut v)?;
        if let Some(name) = s.get(row, "vendor") {
            let vendor: Id = self
                .vendors
                .iter()
                .find(|x| same(&x.name, name))
                .map(|x| x.id)
                .ok_or_else(|| format!("Vendor '{name}' not found: import the vendors first"))?;
            v["vendor_id"] = json!(vendor);
        }
        let quantity = s.num(row, "opening_stock")?.filter(|q| *q != 0.0);
        let unit_cost = s.num(row, "cost_price")?;
        // Goods in stock keep their average cost: opening stock brings its own.
        if let (Some(id), Some(_)) = (found, quantity) {
            if self.on_hand(id, None) != 0.0 {
                let cost = self.get::<Product>(id).map_or(0.0, |p| p.cost_price);
                v["cost_price"] = json!(cost);
            }
        }
        let mut done = self.store::<Product>(ctx, user, v, found)?;
        let Some(quantity) = quantity else { return Ok(done) };
        let product = self.get::<Product>(done.id).cloned().ok_or("Product not found")?;
        let warehouse = match s.get(row, "warehouse") {
            Some(w) => self.warehouses.iter().find(|x| same(&x.code, w) || same(&x.name, w)).cloned().ok_or_else(|| format!("Warehouse '{w}' not found"))?,
            None => self.warehouses.first().cloned().ok_or("Create a warehouse first")?,
        };
        let stock = format!("{quantity} {} in {}", product.unit, warehouse.name);
        let have = self.on_hand(product.id, Some(warehouse.id));
        if have != 0.0 {
            if (have - quantity).abs() < 0.0001 {
                done.note = format!("{stock} already");
                return Ok(done);
            }
            return Err(format!(
                "{} already has {have} {} in {}: correct the difference with a stock adjustment",
                product.name, product.unit, warehouse.name
            ));
        }
        if quantity < 0.0 {
            return Err("Opening stock cannot be negative".into());
        }
        let cost = unit_cost.unwrap_or(product.cost_price);
        self.opening_stock(date, &product, warehouse.id, quantity, cost)?;
        if done.action == RowAction::Unchanged {
            done.action = RowAction::Update;
        }
        done.note = format!("{stock} at {cost:.2}");
        Ok(done)
    }

    /// Book stock taken over: into the warehouse and account 1200, against
    /// the opening balance account.
    fn opening_stock(&mut self, date: &str, product: &Product, warehouse: Id, quantity: f64, unit_cost: f64) -> Result<(), String> {
        self.check_open(date)?;
        let id = self.insert(StockMove {
            date: date.to_string(),
            product_id: Some(product.id),
            warehouse_id: Some(warehouse),
            quantity,
            unit_cost,
            kind: MoveKind::Adjustment,
            reference: OPENING_SOURCE.to_string(),
            ..Default::default()
        })?;
        // The move's own check may have set the cost (none given: the product's).
        let cost = self.get::<StockMove>(id).map_or(unit_cost, |m| m.unit_cost);
        self.average_in(product.id, quantity, cost);
        let value = round2(quantity * cost);
        let inventory = self.acct("1200")?;
        let opening = self.standard_acct(OPENING_ACCOUNT)?;
        let memo = format!("Opening stock · {}", product.name);
        self.post_je(date, &memo, "Inventory", &format!("ADJ-{id}"), vec![(inventory, value, 0.0), (opening, 0.0, value)])?;
        Ok(())
    }

    fn import_employee(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let (email, number) = (s.get(row, "email"), s.get(row, "employee_no"));
        let found = email
            .and_then(|m| self.employees.iter().find(|e| same(&e.email, m)))
            .or_else(|| number.and_then(|n| self.employees.iter().find(|e| same(&e.employee_no, n))))
            .map(|e| e.id);
        let mut v = self.import_base(EntityKind::Employee, found, &ctx.today);
        s.fill(row, &mut v)?;
        if let (Some(full), None, None) = (s.get(row, "full_name"), s.get(row, "first_name"), s.get(row, "last_name")) {
            let (first, last) = split_name(full);
            v["first_name"] = json!(first);
            v["last_name"] = json!(last);
        }
        let mut note = String::new();
        if let Some(d) = s.get(row, "department") {
            let existing = self.departments.iter().find(|x| same(&x.name, d) || same(&x.code, d)).map(|x| x.id);
            let id = match existing {
                Some(id) => id,
                None => {
                    note = format!("new department {d}");
                    self.insert(Department { name: d.to_string(), ..Default::default() })?
                }
            };
            v["department_id"] = json!(id);
        }
        let mut done = self.store::<Employee>(ctx, user, v, found)?;
        if !note.is_empty() {
            done.note = note;
        }
        Ok(done)
    }

    fn import_account(&mut self, ctx: &Ctx, user: &User, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let code = s.get(row, "code").ok_or("Code is required")?;
        let found = self.accounts.iter().find(|a| a.code.trim() == code).map(|a| a.id);
        if found.is_none() && s.get(row, "kind").is_none() {
            return Err("A new account needs a type: asset, liability, equity, income or expense".into());
        }
        let mut v = self.import_base(EntityKind::Account, found, &ctx.today);
        s.fill(row, &mut v)?;
        self.store::<Account>(ctx, user, v, found)
    }

    /// Read one opening balance; they are posted together at the end.
    fn opening_balance(&self, s: &Sheet, row: &[String]) -> Result<(Option<Balance>, Done), String> {
        let code = s.get(row, "account").ok_or("Account is required")?;
        let acc = self
            .accounts
            .iter()
            .find(|a| a.code.trim() == code)
            .cloned()
            .ok_or_else(|| format!("Account {code} is not in the chart of accounts: import it with the chart of accounts first"))?;
        if let Some(why) = opening_refusal(&acc) {
            return Err(why);
        }
        let title = format!("{} {}", acc.code, acc.name);
        // Cancelling the entry posts its mirror image (with the same source).
        let reversal = |j: &JournalEntry| self.journal_entries.iter().any(|o| o.reversed_by == Some(j.id));
        let earlier = self.journal_entries.iter().find(|j| {
            j.source == OPENING_SOURCE
                && j.status == DocStatus::Posted
                && j.reversed_by.is_none()
                && j.lines.iter().any(|l| l.account_id == Some(acc.id))
                && !reversal(j)
        });
        if let Some(je) = earlier {
            return Err(format!("{title} already has an opening balance ({}). Cancel that entry first to import its balance again", je.number));
        }
        let debit = s.num(row, "debit")?.unwrap_or(0.0);
        let credit = s.num(row, "credit")?.unwrap_or(0.0);
        let balance = s.num(row, "balance")?.unwrap_or(0.0);
        let date = s.date(row, "date")?;
        let net = round2(debit - credit + balance);
        if net == 0.0 {
            return Ok((None, Done { action: RowAction::Unchanged, title, note: "nothing to post".into(), id: acc.id }));
        }
        let (debit, credit, mut note) = if net > 0.0 { (net, 0.0, format!("debit {net:.2}")) } else { (0.0, -net, format!("credit {:.2}", -net)) };
        // The ledger account of a bank account in another currency keeps its
        // balance in that currency too (for its own balance and revaluation).
        let (mut currency, mut amount_currency) = (String::new(), 0.0);
        if let Some(b) = self.foreign_bank_of(&acc) {
            let cur = b.currency.trim().to_uppercase();
            let Some(own) = s.num(row, "amount_currency")?.map(round2) else {
                return Err(format!(
                    "{title} is the account of {}, which is in {cur}: enter its balance in {cur} too, in the column Balance in the account's currency",
                    b.label()
                ));
            };
            if crate::money::cents(own) == 0 || (own > 0.0) != (net > 0.0) {
                return Err(format!("{title}: the balance in {cur} ({own:.2}) and in the company's currency ({net:.2}) must both be debits or both credits"));
            }
            note = format!("{note} ({own:.2} {cur})");
            (currency, amount_currency) = (cur, own);
        }
        let balance = Balance { account: acc.id, debit, credit, date, currency, amount_currency };
        Ok((Some(balance), Done { action: RowAction::Create, title, note, id: acc.id }))
    }

    /// One journal entry with every opening balance; the difference goes to
    /// the opening balance account.
    fn post_opening_balances(&mut self, fallback: &str, balances: &[Balance], report: &mut ImportReport) -> Result<(), String> {
        if balances.is_empty() {
            return Ok(());
        }
        let mut dates: Vec<&str> = balances.iter().filter_map(|b| b.date.as_deref()).collect();
        dates.sort_unstable();
        dates.dedup();
        let date = match dates.as_slice() {
            [] => fallback.to_string(),
            [d] => d.to_string(),
            [first, .., last] => {
                return Err(format!("All opening balances need the same date, but the file has dates from {first} to {last}. Import each date on its own"))
            }
        };
        self.check_open(&date)?;
        let debit = balances.iter().map(|b| b.debit).sum_exact();
        let credit = balances.iter().map(|b| b.credit).sum_exact();
        let difference = round2(debit - credit);
        let opening = self.standard_acct(OPENING_ACCOUNT)?;
        let line = |account: Id, debit: f64, credit: f64| JournalLine { account_id: Some(account), debit, credit, ..Default::default() };
        // A bank account in another currency: with its balance in that currency.
        let mut lines: Vec<JournalLine> =
            balances.iter().map(|b| JournalLine { currency: b.currency.clone(), amount_currency: b.amount_currency, ..line(b.account, b.debit, b.credit) }).collect();
        if difference > 0.0 {
            lines.push(line(opening, 0.0, difference));
        } else if difference < 0.0 {
            lines.push(line(opening, -difference, 0.0));
        }
        let Some(je) = self.post_je_lines(&date, "Opening balances from your previous system", OPENING_SOURCE, "Opening balances", lines)? else {
            return Ok(());
        };
        let number = self.get::<JournalEntry>(je).map(|j| j.number.clone()).unwrap_or_default();
        report.notes.push(format!(
            "Journal entry {number} on {date}: debits {debit:.2}, credits {credit:.2}. The difference of {:.2} goes to account {OPENING_ACCOUNT} Opening balance.",
            difference.abs()
        ));
        Ok(())
    }

    fn open_invoice(&mut self, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let who = s.get(row, "customer").ok_or("Customer is required")?;
        let customer = self
            .customers
            .iter()
            .find(|c| same(&c.name, who) || same(&c.tax_id, who))
            .cloned()
            .ok_or_else(|| format!("Customer '{who}' not found: import the customers first"))?;
        let number = s.get(row, "number").ok_or("Invoice number is required")?;
        let date = s.date(row, "date")?.ok_or("Invoice date is required")?;
        let due = s.date(row, "due_date")?;
        let amount = open_amount(s, row)?;
        let title = format!("{number} · {}", customer.name);
        if let Some(inv) = self.invoices.iter().find(|i| same(&i.number, number) && i.status != InvoiceStatus::Cancelled) {
            if inv.customer_id == Some(customer.id) && same_amount(inv.total(), amount) {
                return Ok(Done { action: RowAction::Unchanged, title, note: "imported before".into(), id: inv.id });
            }
            return Err(format!("Invoice number {number} is already used by another invoice"));
        }
        if due.as_ref().is_some_and(|d| *d < date) {
            return Err("The due date is before the invoice date".into());
        }
        self.check_open(&date)?;
        let invoice = Invoice {
            customer_id: Some(customer.id),
            number: number.to_string(),
            date: date.clone(),
            due_date: due.unwrap_or_default(),
            lines: vec![opening_line(amount)],
            notes: s.get(row, "notes").unwrap_or_default().to_string(),
            ..Default::default()
        };
        let id = self.insert(invoice)?;
        let receivables = self.acct("1100")?;
        let opening = self.standard_acct(OPENING_ACCOUNT)?;
        let memo = format!("Opening balance · invoice {number} · {}", customer.name);
        let je = self.post_je(&date, &memo, "Sales", number, vec![(receivables, amount, 0.0), (opening, 0.0, amount)])?;
        let mut due_date = String::new();
        if let Some(i) = self.get_mut::<Invoice>(id) {
            // The number from the previous system.
            i.number = number.to_string();
            i.status = InvoiceStatus::Posted;
            i.journal_id = je;
            due_date = i.due_date.clone();
        }
        Ok(Done { action: RowAction::Create, title, note: format!("open {amount:.2}, due {due_date}"), id })
    }

    fn open_bill(&mut self, s: &Sheet, row: &[String]) -> Result<Done, String> {
        let who = s.get(row, "vendor").ok_or("Vendor is required")?;
        let vendor = self
            .vendors
            .iter()
            .find(|v| same(&v.name, who) || same(&v.tax_id, who))
            .cloned()
            .ok_or_else(|| format!("Vendor '{who}' not found: import the vendors first"))?;
        let number = s.get(row, "number").ok_or("Vendor invoice number is required")?;
        let date = s.date(row, "date")?.ok_or("Bill date is required")?;
        let due = s.date(row, "due_date")?;
        let amount = open_amount(s, row)?;
        let title = format!("{number} · {}", vendor.name);
        let earlier = self
            .bills
            .iter()
            .find(|b| b.vendor_id == Some(vendor.id) && same(&b.vendor_reference, number) && b.status != InvoiceStatus::Cancelled);
        if let Some(bill) = earlier {
            if same_amount(bill.total(), amount) {
                return Ok(Done { action: RowAction::Unchanged, title, note: format!("imported before as {}", bill.number), id: bill.id });
            }
            return Err(format!("{} already has a bill with the number {number} ({})", vendor.name, bill.number));
        }
        if due.as_ref().is_some_and(|d| *d < date) {
            return Err("The due date is before the bill date".into());
        }
        self.check_open(&date)?;
        let bill = Bill {
            vendor_id: Some(vendor.id),
            vendor_reference: number.to_string(),
            date: date.clone(),
            due_date: due.unwrap_or_default(),
            lines: vec![opening_line(amount)],
            notes: s.get(row, "notes").unwrap_or_default().to_string(),
            ..Default::default()
        };
        let id = self.insert(bill)?;
        let payables = self.acct("2000")?;
        let opening = self.standard_acct(OPENING_ACCOUNT)?;
        // Posted at once, so it is numbered now.
        let ours = self.next_doc_number(crate::numbering::DocSeq::Bill, &date);
        let memo = format!("Opening balance · bill {number} · {}", vendor.name);
        let je = self.post_je(&date, &memo, "Purchasing", &ours, vec![(opening, amount, 0.0), (payables, 0.0, amount)])?;
        let mut due_date = String::new();
        if let Some(b) = self.get_mut::<Bill>(id) {
            b.number = ours.clone();
            b.status = InvoiceStatus::Posted;
            b.journal_id = je;
            due_date = b.due_date.clone();
        }
        Ok(Done { action: RowAction::Create, title, note: format!("{ours}, open {amount:.2}, due {due_date}"), id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_read_with_any_separator_and_decimal_style() {
        let t = read_csv("\u{feff}Name;Credit limit\r\n\"Berg; Söhne\";1.234,50\r\n\r\n").unwrap();
        assert_eq!((t.separator, t.decimal_comma), (';', true));
        assert_eq!(t.columns, vec!["Name", "Credit limit"]);
        assert_eq!(t.rows, vec![vec!["Berg; Söhne".to_string(), "1.234,50".to_string()]]);
        let t = read_csv("sku,name,price\nA-1,\"Lamp, \"\"big\"\"\nwhite\",12.50\n").unwrap();
        assert_eq!((t.separator, t.decimal_comma), (',', false));
        assert_eq!(t.rows[0][1], "Lamp, \"big\"\nwhite");
        assert_eq!(number("1.234,50", true), Some(1234.5));
        assert_eq!(number("1,234.50", false), Some(1234.5));
        assert_eq!(number("€ 120.00-", false), Some(-120.0));
        assert_eq!(number("19 %", true), Some(19.0));
        assert_eq!(number("12 EUR", false), None);
        assert_eq!(date_cell("31.12.2026").as_deref(), Some("2026-12-31"));
        assert_eq!(date_cell("12/31/2026").as_deref(), Some("2026-12-31"));
        assert_eq!(date_cell("2026-02-30"), None);
        assert_eq!(norm("USt-IdNr."), "ustidnr");
        assert_eq!(norm("Fälligkeit"), "falligkeit");
    }

    #[test]
    fn every_template_column_is_read_back_and_names_are_unambiguous() {
        for kind in ImportKind::ALL {
            let cols = kind.columns();
            for c in &cols {
                let first = cols.iter().find(|x| x.known(&norm(c.label))).map(|x| x.key);
                assert_eq!(first, Some(c.key), "{kind:?}: the column '{}' is read as another one", c.label);
            }
            assert_eq!(ImportKind::from_slug(kind.slug()), Some(kind));
        }
    }
}
