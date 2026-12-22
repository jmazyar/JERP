//! A fresh company file and a realistic demo company.
//!
//! The demo is generated *through the real command processor*, so every
//! invoice, stock move and payroll run is backed by proper journal entries,
//! and the books balance.

use chrono::Datelike;

use crate::db::{Command, Ctx, Database, Outcome, SCHEMA_VERSION};
use crate::model::*;
use crate::util::*;

/// A name for a web address: lower case, without accents or spaces.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.to_lowercase().chars() {
        match ch {
            'á' | 'à' | 'â' | 'ã' => out.push('a'),
            'ä' | 'æ' => out.push_str("ae"),
            'ć' | 'č' | 'ç' => out.push('c'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ó' | 'ò' | 'ô' | 'õ' => out.push('o'),
            'ö' | 'ø' => out.push_str("oe"),
            'š' => out.push('s'),
            'ú' | 'ù' | 'û' => out.push('u'),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            ' ' | '-' => out.push('-'),
            _ => {}
        }
    }
    out
}

fn acc(code: &str, name: &str, kind: AccountKind, description: &str) -> Account {
    Account { id: 0, code: code.into(), name: name.into(), kind, description: description.into() }
}

/// Account for customers' credit balances (credit notes not yet used or refunded).
pub const CUSTOMER_CREDITS: &str = "2150";

/// Account for credits from vendors (vendor credit notes not yet set
/// against bills or paid back).
pub const VENDOR_CREDITS: &str = "1450";

/// The demo company's name: its untouched books need no confirmation to be
/// replaced (see [`Database::confirm_replacing`]).
pub const DEMO_COMPANY: &str = "Aurora Lighting GmbH";

/// The accounts JERP itself posts to or checks, found by their code. Their
/// code and type cannot be changed.
pub(crate) const ENGINE_ACCOUNTS: [&str; 27] = [
    "1000", "1100", "1200", "1400", VENDOR_CREDITS, "1500", "1590", "2000", "2050", "2100", CUSTOMER_CREDITS, "2200", "2210", "2220", "2300", "2400",
    "4000", "5000", "5100", "5200", "6000", "6050", "6300", "6400", "6700", "6800", "6900",
];

/// The standard chart of accounts. Codes are referenced by the posting logic.
pub fn default_accounts() -> Vec<Account> {
    use AccountKind::*;
    vec![
        acc("1000", "Bank", Asset, "Main operating bank account"),
        acc("1100", "Accounts receivable", Asset, "Open customer invoices"),
        acc("1200", "Inventory", Asset, "Stock valued at moving average cost"),
        acc("1400", "Input VAT", Asset, "Recoverable VAT on purchases"),
        acc(VENDOR_CREDITS, "Vendor credits", Asset, "Vendor credit notes not yet set against bills or paid back"),
        acc("1500", "Fixed assets", Asset, "Equipment, machinery, vehicles"),
        acc("1590", "Accumulated depreciation", Asset, "Contra asset"),
        acc("2000", "Accounts payable", Liability, "Open vendor bills"),
        acc("2050", "Goods received not invoiced", Liability, "GR/IR clearing account"),
        acc("2100", "Output VAT", Liability, "VAT charged to customers"),
        acc(CUSTOMER_CREDITS, "Customer credits", Liability, "Credit notes not yet set against invoices or refunded"),
        acc("2200", "Income tax payable", Liability, "Withheld employee income tax"),
        acc("2210", "Social security payable", Liability, "Social contributions of employees and employer"),
        acc("2220", "Other payroll deductions", Liability, "Withheld from salaries for others, such as pensions or garnishments"),
        acc("2300", "Salaries payable", Liability, "Net salaries to pay"),
        acc("2400", "Employee reimbursements", Liability, "Approved expense claims to pay"),
        acc("3000", "Share capital", Equity, "Owner investment"),
        acc("3100", "Retained earnings", Equity, "Profits of prior years"),
        acc("3900", "Opening balance", Equity, "Balances taken over from your previous system; part of equity once everything is in"),
        acc("4000", "Sales revenue", Income, "Revenue from goods and services"),
        acc("4900", "Other income", Income, ""),
        acc("5000", "Cost of goods sold", Expense, "Inventory cost of delivered goods"),
        acc("5100", "Inventory adjustments", Expense, "Shrinkage, write-offs and count differences"),
        acc("5200", "Purchase price variances", Expense, "Billed prices that differ from the purchase order, and returns at a different cost"),
        acc("6000", "Salaries and wages", Expense, "Gross payroll"),
        acc("6050", "Employer payroll costs", Expense, "Social contributions and taxes paid by the employer"),
        acc("6100", "Rent", Expense, ""),
        acc("6200", "Utilities", Expense, ""),
        acc("6300", "Travel and expenses", Expense, "Reimbursed employee expenses"),
        acc("6400", "Depreciation", Expense, ""),
        acc("6500", "Office and software", Expense, ""),
        acc("6600", "Marketing", Expense, ""),
        acc("6700", "Repairs and maintenance", Expense, "Servicing and repair of equipment"),
        acc("6800", "Bank charges", Expense, "Account fees and transaction costs"),
        acc("6900", "Other expenses", Expense, "Default account for uncategorised bills"),
    ]
}

impl Database {
    /// An empty company: chart of accounts, one warehouse and `admin`/`admin`.
    pub fn fresh(today: &str) -> Database {
        let mut db = Database { schema_version: SCHEMA_VERSION, ..Default::default() };
        for a in default_accounts() {
            db.add(a);
        }
        db.add(Warehouse { id: 0, code: "WH1".into(), name: "Main warehouse".into(), address: String::new() });
        let admin = db.add(User {
            username: "admin".into(),
            full_name: "Administrator".into(),
            role: Role::Admin,
            active: true,
            ..Default::default()
        });
        let _ = db.set_published_password(&Ctx::new("admin", &format!("{today}T00:00:00")), admin, "admin");
        db
    }

    /// A lighting manufacturer with seven months of history.
    pub fn demo(today: &str) -> Database {
        let mut s = Seeder { db: Database::fresh(today), today: today.to_string() };
        s.build();
        s.db
    }
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum St {
    Quote,
    Confirmed,
    Delivered,
    Invoiced,
    Partial,
    Paid,
}

struct Seeder {
    db: Database,
    today: String,
}

impl Seeder {
    /// Date `day` (1-based) of the month `back` months ago, never after today.
    fn d(&self, back: i32, day: i64) -> String {
        let base = add_months(&month_start(&self.today), -back);
        let s = add_days(&base, day - 1);
        if s > self.today {
            self.today.clone()
        } else {
            s
        }
    }

    fn clamp(&self, date: String) -> String {
        if date > self.today {
            self.today.clone()
        } else {
            date
        }
    }

    fn run(&mut self, date: &str, cmd: Command) -> Option<Outcome> {
        let date = self.clamp(date.to_string());
        let ctx = Ctx::new("admin", &format!("{date}T09:00:00"));
        self.db.apply(&ctx, cmd).ok()
    }

    fn pid(&self, sku: &str) -> Option<Id> {
        self.db.products.iter().find(|p| p.sku == sku).map(|p| p.id)
    }

    fn acct_opt(&self, code: &str) -> Option<Id> {
        self.db.acct(code).ok()
    }

    fn line(&self, sku: &str, qty: f64, price: f64) -> DocLine {
        let p = self.db.products.iter().find(|p| p.sku == sku);
        DocLine {
            source_line: None,
            product_id: p.map(|p| p.id),
            description: p.map(|p| p.name.clone()).unwrap_or_else(|| sku.to_string()),
            quantity: qty,
            unit_price: if price > 0.0 { price } else { p.map(|p| p.sale_price).unwrap_or(0.0) },
            discount_pct: 0.0,
            tax_rate: self.db.settings.default_tax_rate,
            ..Default::default()
        }
    }

    fn je(&mut self, date: &str, memo: &str, reference: &str, lines: &[(&str, f64, f64)]) {
        let mut v = Vec::new();
        for (code, d, c) in lines {
            if let Some(a) = self.acct_opt(code) {
                v.push((a, *d, *c));
            }
        }
        let _ = self.db.post_je(date, memo, "Manual", reference, v);
    }

    fn build(&mut self) {
        self.settings();
        let wh2 = self.db.add(Warehouse {
            id: 0,
            code: "WH2".into(),
            name: "East distribution hub".into(),
            address: "Hafenstraße 12, 04109 Leipzig".into(),
        });
        if let Some(w) = self.db.warehouses.first_mut() {
            w.address = "Industriestraße 4, 10115 Berlin".into();
        }
        self.cost_centers();
        let emps = self.people();
        self.users(&emps);
        self.products();
        let customers = self.customers();
        let vendors = self.vendors();
        self.boms();

        // ── opening balance and fixed assets ──
        let open = self.d(7, 1);
        self.je(&open, "Opening balance — share capital", "OPEN", &[("1000", 450_000.0, 0.0), ("3000", 0.0, 450_000.0)]);
        self.assets(&emps);

        // ── initial purchasing and production ──
        let wh1 = self.db.warehouses.first().map(|w| w.id);
        self.po(6, 2, vendors[0], &[("ALU-SHEET", 400.0, 18.0)], St::Paid);
        self.po(6, 2, vendors[1], &[("LED-MOD", 1000.0, 6.5), ("BULB-E27", 300.0, 7.0)], St::Paid);
        self.po(6, 3, vendors[2], &[("DRV-24V", 400.0, 9.0), ("CABLE-3M", 400.0, 2.2)], St::Paid);
        self.po(6, 3, vendors[3], &[("SCREW-SET", 500.0, 0.8), ("PKG-BOX", 500.0, 1.5)], St::Paid);
        for (sku, qty) in [("LAMP-PRO", 60.0), ("LAMP-MINI", 80.0), ("PANEL-60", 40.0), ("TRACK-SYS", 15.0)] {
            self.wo(6, 10, sku, qty, true);
        }
        // transfer some stock to the east hub
        let date = self.d(6, 12);
        let sent = [("BULB-E27", 20.0), ("LAMP-MINI", 10.0)];
        let lines: Vec<TransferLine> = sent.iter().map(|(sku, qty)| TransferLine { product_id: self.pid(sku), quantity: *qty, ..Default::default() }).collect();
        let transfer = self.db.add(Transfer {
            date: date.clone(),
            from_warehouse_id: wh1,
            to_warehouse_id: Some(wh2),
            lines,
            status: TransferStatus::Done,
            shipped_on: date.clone(),
            received_on: date.clone(),
            notes: "Stock for the east hub".into(),
            ..Default::default()
        });
        let number = self.db.get::<Transfer>(transfer).map(|t| t.number.clone()).unwrap_or_default();
        for (sku, qty) in sent {
            if let Some(p) = self.pid(sku) {
                let cost = self.db.get::<Product>(p).map(|p| p.cost_price).unwrap_or(0.0);
                for (wh, q) in [(wh1, -qty), (Some(wh2), qty)] {
                    self.db.add(StockMove {
                        date: date.clone(),
                        product_id: Some(p),
                        warehouse_id: wh,
                        quantity: q,
                        unit_cost: cost,
                        kind: MoveKind::Transfer,
                        reference: number.clone(),
                        ..Default::default()
                    });
                }
            }
        }

        // ── monthly overheads ──
        for back in (0..=6).rev() {
            let paid = if back > 0 { St::Paid } else { St::Invoiced };
            self.bill(back, 1, vendors[4], "Office & warehouse rent", 5200.0, "6100", paid);
            self.bill(back, 5, vendors[5], "Electricity and heating", 640.0 + back as f64 * 35.0, "6200", paid);
        }

        // ── second purchasing wave and production ──
        self.po(3, 1, vendors[1], &[("BULB-E27", 200.0, 7.2), ("LED-MOD", 300.0, 6.4)], St::Paid);
        self.wo(2, 1, "LAMP-PRO", 70.0, true);
        self.wo(2, 1, "LAMP-MINI", 60.0, true);

        // ── sales ──
        type L = &'static [(&'static str, f64, f64)];
        let orders: [(i32, i64, usize, L, St); 23] = [
            (5, 4, 0, &[("LAMP-PRO", 30.0, 0.0), ("BULB-E27", 60.0, 0.0)], St::Paid),
            (5, 12, 1, &[("PANEL-60", 12.0, 0.0), ("SRV-PROJECT", 1.0, 88_400.0)], St::Paid),
            (5, 20, 2, &[("LAMP-MINI", 25.0, 0.0), ("SRV-INSTALL", 16.0, 0.0)], St::Paid),
            (4, 3, 3, &[("TRACK-SYS", 3.0, 0.0), ("SRV-DESIGN", 12.0, 0.0)], St::Paid),
            (4, 10, 4, &[("SRV-PROJECT", 1.0, 101_800.0), ("PANEL-60", 8.0, 0.0)], St::Paid),
            (4, 18, 0, &[("BULB-E27", 80.0, 0.0), ("LAMP-PRO", 10.0, 0.0)], St::Paid),
            (4, 25, 5, &[("LAMP-MINI", 20.0, 0.0)], St::Paid),
            (3, 5, 6, &[("SRV-PROJECT", 1.0, 94_200.0), ("LAMP-PRO", 15.0, 0.0)], St::Paid),
            (3, 14, 1, &[("LAMP-MINI", 25.0, 0.0), ("BULB-E27", 40.0, 0.0)], St::Paid),
            (3, 22, 7, &[("TRACK-SYS", 4.0, 0.0), ("SRV-INSTALL", 24.0, 0.0)], St::Paid),
            (2, 3, 2, &[("SRV-PROJECT", 1.0, 109_500.0), ("PANEL-60", 10.0, 0.0)], St::Paid),
            (2, 11, 3, &[("LAMP-PRO", 20.0, 0.0)], St::Paid),
            (2, 19, 4, &[("LAMP-MINI", 20.0, 0.0), ("BULB-E27", 30.0, 0.0)], St::Partial),
            (2, 26, 6, &[("TRACK-SYS", 3.0, 0.0), ("SRV-DESIGN", 16.0, 0.0)], St::Paid),
            (1, 4, 0, &[("SRV-PROJECT", 1.0, 96_900.0), ("LAMP-PRO", 15.0, 0.0)], St::Paid),
            (1, 12, 5, &[("PANEL-60", 8.0, 0.0)], St::Invoiced),
            (1, 20, 7, &[("LAMP-MINI", 18.0, 0.0), ("SRV-INSTALL", 20.0, 0.0)], St::Invoiced),
            (1, 27, 1, &[("TRACK-SYS", 2.0, 0.0), ("SRV-PROJECT", 1.0, 78_600.0)], St::Partial),
            (0, 2, 2, &[("LAMP-PRO", 10.0, 0.0), ("SRV-INSTALL", 8.0, 0.0)], St::Invoiced),
            (0, 5, 3, &[("LAMP-MINI", 12.0, 0.0), ("BULB-E27", 20.0, 0.0)], St::Delivered),
            (0, 8, 4, &[("PANEL-60", 6.0, 0.0)], St::Confirmed),
            (0, 10, 6, &[("TRACK-SYS", 2.0, 0.0), ("SRV-DESIGN", 8.0, 0.0)], St::Quote),
            (0, 12, 7, &[("SRV-PROJECT", 1.0, 132_000.0)], St::Quote),
        ];
        for (back, day, c, lines, st) in orders {
            self.so(back, day, customers[c % customers.len()], lines, st);
        }

        // ── open purchasing ──
        self.po(0, 3, vendors[2], &[("DRV-24V", 200.0, 8.8)], St::Confirmed);
        self.po(0, 6, vendors[0], &[("ALU-SHEET", 150.0, 18.5)], St::Quote);
        self.wo(0, 9, "LAMP-PRO", 40.0, false);

        // ── payroll, depreciation ──
        for back in (1..=3).rev() {
            let period = period_of(&self.d(back, 1));
            let end = period_end(&period);
            self.run(&end, Command::RunPayroll { period: period.clone() });
            self.run(&end, Command::PayPayroll { period });
        }
        for back in (1..=7).rev() {
            let period = period_of(&self.d(back, 1));
            self.run(&period_end(&period), Command::RunDepreciation { period });
        }

        self.hr_requests(&emps);
        self.people_extras(&emps);
        self.crm(&customers);
        self.recruiting(&emps);
        self.projects(&emps, &customers);
        self.operations(&emps, &customers, &vendors);

        // a draft invoice and a draft journal entry to play with
        let draft = Invoice {
            customer_id: customers.get(7).copied(),
            date: self.today.clone(),
            lines: vec![self.line("SRV-DESIGN", 6.0, 0.0), self.line("LAMP-PRO", 4.0, 0.0)],
            notes: "Follow-up consulting".into(),
            ..Default::default()
        };
        let _ = self.db.insert(draft);
        let (bank, mkt) = (self.acct_opt("1000"), self.acct_opt("6600"));
        let _ = self.db.insert(JournalEntry {
            date: self.today.clone(),
            memo: "Trade fair booth deposit".into(),
            reference: "LIGHT+BUILD".into(),
            lines: vec![
                JournalLine { account_id: mkt, description: "Booth deposit".into(), debit: 3500.0, ..Default::default() },
                JournalLine { account_id: bank, description: String::new(), credit: 3500.0, ..Default::default() },
            ],
            ..Default::default()
        });
    }

    fn settings(&mut self) {
        let s = &mut self.db.settings;
        s.company_name = DEMO_COMPANY.into();
        s.address = "Industriestraße 4".into();
        s.city = "10115 Berlin".into();
        s.country = "Germany".into();
        s.email = "hello@aurora-lighting.example".into();
        s.phone = "+49 30 1234 5670".into();
        s.website = "aurora-lighting.example".into();
        s.tax_id = "DE123456789".into();
        s.currency = "EUR".into();
        s.invoice_footer = "Aurora Lighting GmbH · IBAN DE00 1234 5678 9012 3456 78 · Thank you for your business!".into();
        s.careers_intro = "We design and build beautiful, efficient lighting for offices, hotels and schools across Europe. \
                           Join a small, kind team that ships real products."
            .into();
        // People: Berlin's public holidays, working time and certificates.
        s.hr.holiday_region = "DE-BE".into();
        s.hr.time_tracking = TimeTracking::HoursPerDay;
        s.hr.required_certificates = "Warehouse Specialist: Forklift licence, First aid\nProduction Lead: First aid".into();
        s.hr.per_diem_rates = "Germany = 28 / 14\nAustria = 30 / 15\nFrance = 53 / 36".into();
    }

    fn cost_centers(&mut self) {
        for (code, name, manager, budget) in [
            ("CC100", "Administration", "Sophie Wagner", 180_000.0),
            ("CC200", "Sales & marketing", "Lukas Becker", 240_000.0),
            ("CC300", "Production", "Hannah Koch", 420_000.0),
            ("CC400", "Research & development", "Clara Neumann", 310_000.0),
        ] {
            self.db.add(CostCenter { id: 0, code: code.into(), name: name.into(), manager: manager.into(), budget });
        }
    }

    fn people(&mut self) -> Vec<Id> {
        let depts = [
            ("MGT", "Management", Some(1u64)),
            ("SAL", "Sales", Some(2)),
            ("FIN", "Finance", Some(1)),
            ("OPS", "Operations", Some(3)),
            ("ENG", "Engineering", Some(4)),
            ("PPL", "People & Culture", Some(1)),
        ];
        let mut dept_ids = Vec::new();
        for (code, name, cc) in depts {
            dept_ids.push(self.db.add(Department {
                code: code.into(),
                name: name.into(),
                cost_center_id: cc,
                ..Default::default()
            }));
        }
        // first, last, title, dept, salary, manager index, hired months ago
        type Staff<'a> = (&'a str, &'a str, &'a str, usize, f64, Option<usize>, i32);
        let staff: [Staff; 12] = [
            ("Sophie", "Wagner", "Chief Executive Officer", 0, 132_000.0, None, 60),
            ("Lukas", "Becker", "Head of Sales", 1, 92_000.0, Some(0), 48),
            ("Mia", "Schneider", "Account Executive", 1, 61_000.0, Some(1), 20),
            ("Emma", "Hoffmann", "Finance Manager", 2, 84_000.0, Some(0), 40),
            ("Noah", "Schulz", "Accountant", 2, 54_000.0, Some(3), 14),
            ("Hannah", "Koch", "Operations Manager", 3, 78_000.0, Some(0), 52),
            ("Elias", "Richter", "Production Lead", 3, 56_000.0, Some(5), 30),
            ("Lea", "Klein", "Warehouse Specialist", 3, 41_000.0, Some(5), 11),
            ("Clara", "Neumann", "Head of Engineering", 4, 98_000.0, Some(0), 44),
            ("Paul", "Schwarz", "Senior Engineer", 4, 79_000.0, Some(8), 26),
            ("Felix", "Braun", "People & Culture Lead", 5, 70_000.0, Some(0), 36),
            ("Amira", "Haddad", "Talent Acquisition Partner", 5, 56_000.0, Some(10), 9),
        ];
        let mut ids: Vec<Id> = Vec::new();
        for (i, (first, last, title, dept, salary, mgr, hired)) in staff.iter().enumerate() {
            let id = self.db.add(Employee {
                first_name: first.to_string(),
                last_name: last.to_string(),
                email: format!("{}.{}@aurora-lighting.example", first.to_lowercase(), last.to_lowercase()),
                phone: format!("+49 30 1234 56{:02}", 71 + i),
                job_title: title.to_string(),
                department_id: dept_ids.get(*dept).copied(),
                manager_id: mgr.and_then(|m| ids.get(m).copied()),
                employment_type: if i == 7 { EmploymentType::PartTime } else { EmploymentType::FullTime },
                status: EmployeeStatus::Active,
                hire_date: add_months(&self.today, -hired),
                birth_date: format!("{}-{:02}-{:02}", 1975 + (i * 3) % 25, 1 + (i * 5) % 12, 1 + (i * 7) % 27),
                salary: *salary,
                annual_leave_days: 28.0,
                address: "Berlin, Germany".into(),
                iban: format!("DE89 3704 0044 0532 0130 {:02}", i),
                emergency_contact: "On file".into(),
                ..Default::default()
            });
            ids.push(id);
        }
        // department managers
        let managers = [0usize, 1, 3, 5, 8, 10];
        for (d, m) in dept_ids.iter().zip(managers) {
            let mid = ids.get(m).copied();
            if let Some(dep) = self.db.get_mut::<Department>(*d) {
                dep.manager_id = mid;
            }
        }
        ids
    }

    fn users(&mut self, emps: &[Id]) {
        if let Some(u) = self.db.users.first_mut() {
            u.full_name = "Sophie Wagner".into();
            u.email = "sophie.wagner@aurora-lighting.example".into();
            u.employee_id = emps.first().copied();
        }
        let ctx = Ctx::new("admin", &format!("{}T00:00:00", self.today));
        for (username, name, role, emp) in [
            ("emma", "Emma Hoffmann", Role::Accountant, 3usize),
            ("lukas", "Lukas Becker", Role::Sales, 1),
            ("felix", "Felix Braun", Role::Hr, 10),
            ("lea", "Lea Klein", Role::Warehouse, 7),
            ("amira", "Amira Haddad", Role::Recruiter, 11),
            ("hannah", "Hannah Koch", Role::Manager, 5),
            ("paul", "Paul Schwarz", Role::Employee, 9),
            ("mia", "Mia Schneider", Role::Sales, 2),
            ("nina", "Nina Vogt", Role::Support, 99),
        ] {
            let id = self.db.add(User {
                username: username.into(),
                full_name: name.into(),
                email: format!("{username}@aurora-lighting.example"),
                role,
                active: true,
                employee_id: emps.get(emp).copied(),
                ..Default::default()
            });
            let _ = self.db.set_published_password(&ctx, id, "demo");
        }
    }

    fn products(&mut self) {
        use ProductKind::*;
        let tax = self.db.settings.default_tax_rate;
        type Item<'a> = (&'a str, &'a str, &'a str, ProductKind, &'a str, f64, f64, f64);
        let items: [Item; 14] = [
            ("ALU-SHEET", "Aluminium sheet 2 mm", "Raw materials", Stockable, "sheet", 0.0, 18.0, 80.0),
            ("LED-MOD", "LED module 12 W", "Components", Stockable, "pcs", 0.0, 6.5, 200.0),
            ("DRV-24V", "LED driver 24 V", "Components", Stockable, "pcs", 0.0, 9.0, 60.0),
            ("CABLE-3M", "Power cable 3 m", "Components", Stockable, "pcs", 0.0, 2.2, 60.0),
            ("SCREW-SET", "Mounting screw set", "Components", Consumable, "set", 0.0, 0.8, 50.0),
            ("PKG-BOX", "Retail gift box", "Packaging", Consumable, "pcs", 0.0, 1.5, 50.0),
            ("LAMP-PRO", "Aurora Pro desk lamp", "Finished goods", Stockable, "pcs", 249.0, 0.0, 25.0),
            ("LAMP-MINI", "Aurora Mini lamp", "Finished goods", Stockable, "pcs", 129.0, 0.0, 25.0),
            ("PANEL-60", "LED ceiling panel 60×60", "Finished goods", Stockable, "pcs", 389.0, 0.0, 10.0),
            ("TRACK-SYS", "Track lighting system", "Finished goods", Stockable, "set", 2490.0, 0.0, 4.0),
            ("BULB-E27", "Smart bulb E27", "Merchandise", Stockable, "pcs", 24.9, 7.0, 50.0),
            ("SRV-INSTALL", "Installation (per hour)", "Services", Service, "h", 95.0, 0.0, 0.0),
            ("SRV-DESIGN", "Lighting design consulting (per hour)", "Services", Service, "h", 140.0, 0.0, 0.0),
            ("SRV-PROJECT", "Turnkey lighting project", "Services", Service, "project", 0.0, 0.0, 0.0),
        ];
        for (i, (sku, name, cat, kind, unit, sale, cost, reorder)) in items.iter().enumerate() {
            self.db.add(Product {
                sku: sku.to_string(),
                name: name.to_string(),
                category: cat.to_string(),
                kind: *kind,
                unit: unit.to_string(),
                sale_price: *sale,
                cost_price: *cost,
                tax_rate: tax,
                reorder_level: *reorder,
                barcode: format!("40012345{:05}", 10_000 + i * 7),
                description: String::new(),
                active: true,
                ..Default::default()
            });
        }
    }

    fn customers(&mut self) -> Vec<Id> {
        let list = [
            ("Northwind Offices AG", "Katrin Vogel", "Berlin", "Germany", 30),
            ("Blue Harbor Hotels", "Marco Rossi", "Hamburg", "Germany", 30),
            ("Kestrel Architects", "Julia Brandt", "Munich", "Germany", 14),
            ("Lumen Retail Group", "Tom Fischer", "Cologne", "Germany", 30),
            ("Fjord Logistics A/S", "Freja Nielsen", "Copenhagen", "Denmark", 45),
            ("Alpine Medical Center", "Dr. Stefan Huber", "Innsbruck", "Austria", 30),
            ("Cobalt Coworking B.V.", "Sanne de Vries", "Amsterdam", "Netherlands", 14),
            ("Verdant Schools Trust", "Oliver Hart", "Leipzig", "Germany", 30),
        ];
        list.iter()
            .enumerate()
            .map(|(i, (name, contact, city, country, terms))| {
                let slug: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
                self.db.add(Customer {
                    number: format!("C-{:05}", i + 1),
                    name: name.to_string(),
                    contact_person: contact.to_string(),
                    email: format!("purchasing@{}.example", &slug[..slug.len().min(12)]),
                    phone: format!("+49 40 555 01{:02}", i * 3),
                    address: format!("{} Business Park {}", city, i + 1),
                    city: city.to_string(),
                    country: country.to_string(),
                    tax_id: format!("EU{:09}", 482_113_000 + i * 977),
                    credit_limit: 150_000.0,
                    payment_terms_days: *terms,
                    ..Default::default()
                })
            })
            .collect()
    }

    fn vendors(&mut self) -> Vec<Id> {
        let list = [
            ("Metallwerk Süd GmbH", "Andreas Maier", "Stuttgart", "Germany", 30),
            ("Photon Components Ltd", "Grace Liu", "Manchester", "United Kingdom", 45),
            ("PowerDrive Electronics", "Pieter Jansen", "Eindhoven", "Netherlands", 30),
            ("PackRight Solutions", "Nina Kraus", "Dresden", "Germany", 14),
            ("Urban Properties KG", "Ralf Simon", "Berlin", "Germany", 7),
            ("Stadtwerke Energie", "Customer service", "Berlin", "Germany", 14),
        ];
        list.iter()
            .enumerate()
            .map(|(i, (name, contact, city, country, terms))| {
                self.db.add(Vendor {
                    number: format!("V-{:05}", i + 1),
                    name: name.to_string(),
                    contact_person: contact.to_string(),
                    email: format!("orders{}@vendor.example", i + 1),
                    phone: format!("+49 711 400 2{:02}", i * 4),
                    address: format!("{city} industrial area"),
                    city: city.to_string(),
                    country: country.to_string(),
                    tax_id: format!("EU{:09}", 731_550_000 + i * 613),
                    payment_terms_days: *terms,
                    ..Default::default()
                })
            })
            .collect()
    }

    fn boms(&mut self) {
        let recipes: [(&str, &[(&str, f64)]); 4] = [
            ("LAMP-PRO", &[("ALU-SHEET", 1.0), ("LED-MOD", 2.0), ("DRV-24V", 1.0), ("CABLE-3M", 1.0), ("SCREW-SET", 1.0), ("PKG-BOX", 1.0)]),
            ("LAMP-MINI", &[("ALU-SHEET", 0.5), ("LED-MOD", 1.0), ("DRV-24V", 1.0), ("CABLE-3M", 1.0), ("SCREW-SET", 1.0), ("PKG-BOX", 1.0)]),
            ("PANEL-60", &[("ALU-SHEET", 2.0), ("LED-MOD", 8.0), ("DRV-24V", 1.0), ("SCREW-SET", 1.0), ("PKG-BOX", 1.0)]),
            ("TRACK-SYS", &[("ALU-SHEET", 3.0), ("LED-MOD", 6.0), ("DRV-24V", 3.0), ("CABLE-3M", 2.0), ("SCREW-SET", 2.0), ("PKG-BOX", 1.0)]),
        ];
        for (sku, comps) in recipes {
            let components = comps.iter().map(|(c, q)| BomLine { product_id: self.pid(c), quantity: *q }).collect();
            let name = format!("BOM {}", self.db.products.iter().find(|p| p.sku == sku).map(|p| p.name.clone()).unwrap_or_default());
            let product_id = self.pid(sku);
            let _ = self.db.insert(Bom { name, product_id, quantity: 1.0, components, ..Default::default() });
        }
    }

    fn wo(&mut self, back: i32, day: i64, sku: &str, qty: f64, complete: bool) {
        let Some(pid) = self.pid(sku) else { return };
        let Some(bom) = self.db.boms.iter().find(|b| b.product_id == Some(pid)).map(|b| b.id) else { return };
        let date = self.d(back, day);
        let Ok(id) = self.db.insert(WorkOrder {
            bom_id: Some(bom),
            quantity: qty,
            planned_date: date.clone(),
            ..Default::default()
        }) else {
            return;
        };
        if complete {
            self.run(&date, Command::StartWorkOrder { id });
            self.run(&date, Command::CompleteWorkOrder { id, at_standard: false });
        }
    }

    fn po(&mut self, back: i32, day: i64, vendor: Id, lines: &[(&str, f64, f64)], st: St) {
        let date = self.d(back, day);
        let lines = lines.iter().map(|(sku, q, p)| self.line(sku, *q, *p)).collect();
        let Ok(id) = self.db.insert(PurchaseOrder {
            vendor_id: Some(vendor),
            date: date.clone(),
            expected_date: add_days(&date, 7),
            lines,
            ..Default::default()
        }) else {
            return;
        };
        if st >= St::Confirmed {
            self.run(&date, Command::OrderPurchase { id });
        }
        if st >= St::Delivered {
            self.run(&add_days(&date, 4), Command::ReceivePurchase { id });
        }
        if st >= St::Invoiced {
            if let Some(out) = self.run(&add_days(&date, 4), Command::BillPurchase { id }) {
                if st == St::Paid {
                    if let Some(bill) = out.id {
                        self.pay_bill(bill, &add_days(&date, 25));
                    }
                }
            }
        }
    }

    fn pay_bill(&mut self, bill: Id, date: &str) {
        let amount = self.db.get::<Bill>(bill).map(|b| b.open_amount()).unwrap_or(0.0);
        if amount > 0.0 {
            let date = self.clamp(date.to_string());
            self.run(
                &date,
                Command::RegisterPayment {
                    direction: PaymentDirection::Outgoing,
                    doc_id: bill,
                    amount,
                    method: "Bank transfer".into(),
                    date: date.clone(),
                    reference: String::new(),
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bill(&mut self, back: i32, day: i64, vendor: Id, text: &str, amount: f64, account: &str, st: St) {
        let date = self.d(back, day);
        let bill = Bill {
            vendor_id: Some(vendor),
            vendor_reference: format!("R-{}-{:02}", period_of(&date).replace('-', ""), day),
            date: date.clone(),
            expense_account_id: self.acct_opt(account),
            lines: vec![DocLine {
                description: format!("{text} {}", period_of(&date)),
                quantity: 1.0,
                unit_price: amount,
                tax_rate: self.db.settings.default_tax_rate,
                ..Default::default()
            }],
            ..Default::default()
        };
        let Ok(id) = self.db.insert(bill) else { return };
        self.run(&date, Command::PostBill { id });
        if st == St::Paid {
            self.pay_bill(id, &add_days(&date, 6));
        }
    }

    fn so(&mut self, back: i32, day: i64, customer: Id, lines: &[(&str, f64, f64)], st: St) {
        let date = self.d(back, day);
        let lines = lines.iter().map(|(sku, q, p)| self.line(sku, *q, *p)).collect();
        let Ok(id) = self.db.insert(SalesOrder {
            customer_id: Some(customer),
            date: date.clone(),
            delivery_date: add_days(&date, 5),
            lines,
            ..Default::default()
        }) else {
            return;
        };
        if st >= St::Confirmed {
            self.run(&date, Command::ConfirmSalesOrder { id });
        }
        if st >= St::Delivered {
            self.run(&add_days(&date, 1), Command::DeliverSalesOrder { id });
        }
        if st >= St::Invoiced {
            let Some(out) = self.run(&add_days(&date, 2), Command::InvoiceSalesOrder { id }) else { return };
            let Some(inv) = out.id else { return };
            let total = self.db.get::<Invoice>(inv).map(|i| i.total()).unwrap_or(0.0);
            let amount = match st {
                St::Paid => total,
                St::Partial => round2(total * 0.5),
                _ => 0.0,
            };
            if amount > 0.0 {
                let pay_date = self.clamp(add_days(&date, 21));
                self.run(
                    &pay_date,
                    Command::RegisterPayment {
                        direction: PaymentDirection::Incoming,
                        doc_id: inv,
                        amount,
                        method: "Bank transfer".into(),
                        date: pay_date.clone(),
                        reference: String::new(),
                    },
                );
            }
        }
    }

    fn assets(&mut self, emps: &[Id]) {
        let date = self.d(7, 5);
        let list = [
            ("MacBook Pro 16\" (6 units)", "IT equipment", 18_000.0, 0.0, 36u32, Some(8usize)),
            ("CNC press brake", "Machinery", 64_000.0, 4_000.0, 120, Some(5)),
            ("Electric delivery van", "Vehicles", 38_000.0, 8_000.0, 60, Some(7)),
            ("Office furniture", "Furniture", 12_500.0, 500.0, 96, None),
            ("Industrial 3D printer", "Machinery", 6_800.0, 0.0, 48, Some(9)),
        ];
        let mut total = 0.0;
        for (name, cat, cost, salvage, life, holder) in list {
            total += cost;
            let _ = self.db.insert(Asset {
                name: name.into(),
                category: cat.into(),
                purchase_date: date.clone(),
                cost,
                salvage_value: salvage,
                useful_life_months: life,
                location: "Berlin HQ".into(),
                assigned_to: holder.and_then(|h| emps.get(h).copied()),
                status: AssetStatus::Active,
                ..Default::default()
            });
        }
        self.je(&date, "Purchase of fixed assets", "FA-OPEN", &[("1500", total, 0.0), ("1000", 0.0, total)]);
    }

    /// Employment history, company holidays, working time and certificates.
    fn people_extras(&mut self, emps: &[Id]) {
        let e = |i: usize| emps.get(i).copied();
        let year = self.today.get(..4).unwrap_or("2026").to_string();
        // Half days off on Christmas Eve and New Year's Eve.
        for (day, name) in [("12-24", "Christmas Eve"), ("12-31", "New Year's Eve")] {
            self.db.add(Holiday { date: format!("{year}-{day}"), name: name.into(), half_day: true, ..Default::default() });
        }
        // A raise and a promotion, with the terms before them.
        let changes = [
            (9usize, 72_000.0, "Engineer", year_start(&self.today), "Annual raise and promotion"),
            (2, 55_000.0, "Sales Representative", month_start(&add_months(&self.today, -6)), "Promotion to Account Executive"),
        ];
        for (i, before, title, from, reason) in changes {
            let Some(emp) = e(i).and_then(|id| self.db.get::<Employee>(id)).cloned() else { continue };
            if emp.hire_date >= from {
                continue;
            }
            self.db.add(Employment { salary: before, job_title: title.into(), reason: "Hired".into(), ..Employment::of(&emp) });
            self.db.add(Employment { valid_from: from, reason: reason.into(), ..Employment::of(&emp) });
        }
        // A part-time contract of 20 hours; a fixed-term contract on probation.
        if let Some(lea) = e(7).and_then(|id| self.db.get_mut::<Employee>(id)) {
            lea.weekly_hours = 20.0;
        }
        let (probation, fixed) = (add_months(&self.today, -3), add_months(&self.today, 15));
        if let Some(amira) = e(11).and_then(|id| self.db.get_mut::<Employee>(id)) {
            amira.contract_type = ContractTerm::FixedTerm;
            amira.contract_until = fixed;
            amira.probation_until = add_months(&amira.hire_date, 6).max(probation);
        }
        // Certificates: one runs out soon, one has run out.
        let trainings = [
            (7usize, "Forklift licence", TrainingKind::License, add_months(&self.today, -34), add_days(&self.today, 40)),
            (7, "First aid", TrainingKind::Certificate, add_months(&self.today, -20), add_months(&self.today, 4)),
            (6, "First aid", TrainingKind::Certificate, add_months(&self.today, -26), add_days(&self.today, -10)),
            (5, "Fire warden", TrainingKind::Training, add_months(&self.today, -8), String::new()),
            (9, "Functional safety engineer (IEC 61508)", TrainingKind::Certificate, add_months(&self.today, -14), add_months(&self.today, 22)),
        ];
        for (i, title, kind, issued, until) in trainings {
            let _ = self.db.insert(Training {
                employee_id: e(i),
                title: title.into(),
                kind,
                provider: "Berlin Safety Academy".into(),
                issued_on: issued,
                valid_until: until,
                ..Default::default()
            });
        }
        // Two weeks of recorded hours, with some overtime.
        if let Some(paul) = e(9) {
            for back in 1..=14 {
                let day = add_days(&self.today, -back);
                if parse_date(&day).is_some_and(|d| d.weekday().number_from_monday() <= 5) {
                    let hours = if back % 3 == 0 { 9.5 } else { 8.0 };
                    let _ = self.db.insert(Attendance { employee_id: Some(paul), date: day, hours, ..Default::default() });
                }
            }
        }
    }

    fn hr_requests(&mut self, emps: &[Id]) {
        let e = |i: usize| emps.get(i).copied();
        let leaves = [
            (2usize, LeaveKind::Vacation, self.d(1, 8), self.d(1, 12), Some(true), "Family trip"),
            (4, LeaveKind::Sick, self.d(1, 15), self.d(1, 16), Some(true), "Flu"),
            (6, LeaveKind::Vacation, self.d(2, 20), self.d(2, 24), Some(true), "Summer holiday"),
            (9, LeaveKind::Vacation, add_days(&self.today, 10), add_days(&self.today, 16), None, "Hiking in the Alps"),
            (8, LeaveKind::Vacation, add_days(&self.today, 20), add_days(&self.today, 24), None, "Conference + holiday"),
            (7, LeaveKind::Other, add_days(&self.today, 3), add_days(&self.today, 3), None, "Moving house"),
            (1, LeaveKind::Unpaid, self.d(3, 2), self.d(3, 2), Some(false), "Personal"),
        ];
        for (emp, kind, start, end, decision, reason) in leaves {
            let Ok(id) = self.db.insert(LeaveRequest {
                employee_id: e(emp),
                kind,
                start_date: start.clone(),
                end_date: end,
                reason: reason.into(),
                ..Default::default()
            }) else {
                continue;
            };
            if let Some(approve) = decision {
                self.run(&start, Command::DecideLeave { id, approve });
            }
        }
        let claims = [
            (2usize, self.d(1, 9), "Travel", 486.40, "Train + hotel, customer visit Hamburg", Some(true)),
            (1, self.d(1, 18), "Meals", 128.50, "Client dinner Blue Harbor", Some(true)),
            (9, self.d(0, 3), "Equipment", 249.00, "Mechanical keyboard and dock", None),
            (11, self.d(0, 6), "Training", 690.00, "Recruiting conference ticket", None),
            (6, self.d(2, 12), "Travel", 212.00, "Supplier visit Stuttgart", Some(false)),
        ];
        for (emp, date, cat, amount, desc, decision) in claims {
            let Ok(id) = self.db.insert(ExpenseClaim {
                employee_id: e(emp),
                date: date.clone(),
                category: cat.into(),
                amount,
                description: desc.into(),
                ..Default::default()
            }) else {
                continue;
            };
            if let Some(approve) = decision {
                self.run(&date, Command::DecideExpense { id, approve });
            }
        }
    }

    fn crm(&mut self, customers: &[Id]) {
        let user = |db: &Database, name: &str| db.user_by_name(name).map(|u| u.id);
        let (lukas, mia, nina, admin) =
            (user(&self.db, "lukas"), user(&self.db, "mia"), user(&self.db, "nina"), user(&self.db, "admin"));
        let today = self.today.clone();
        let day = |n: i64| add_days(&today, n);
        let slug = |s: &str| -> String {
            let s: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
            s.chars().take(14).collect()
        };
        let cust = |i: usize| customers.get(i).copied();

        // ── accounts: owners and industries ──
        let industries = ["Real estate", "Hospitality", "Architecture", "Retail", "Logistics", "Healthcare", "Real estate", "Education"];
        for (i, cid) in customers.iter().enumerate() {
            if let Some(c) = self.db.get_mut::<Customer>(*cid) {
                c.owner_id = if i % 2 == 0 { lukas } else { mia };
                c.industry = industries[i % industries.len()].into();
                c.website = format!("https://www.{}.example", slug(&c.name));
            }
        }

        // ── contacts: the purchasing contact plus one more per account ──
        let second = [
            ("Jonas", "Keller", "Facility Manager"),
            ("Lina", "Petersen", "Procurement Lead"),
            ("Max", "Brandt", "Partner Architect"),
            ("Sara", "Yilmaz", "Store Design Manager"),
            ("Mads", "Larsen", "Operations Director"),
            ("Eva", "Gruber", "Technical Services"),
            ("Daan", "Bakker", "Community Manager"),
            ("Grace", "Whitfield", "Estates Manager"),
        ];
        let mut primary: Vec<Option<Id>> = Vec::new();
        for (i, cid) in customers.iter().enumerate() {
            let Some(c) = self.db.get::<Customer>(*cid).cloned() else {
                primary.push(None);
                continue;
            };
            let person = c.contact_person.trim_start_matches("Dr. ").to_string();
            let (first, last) = person.rsplit_once(' ').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), person.clone()));
            let domain = slug(&c.name);
            let p = self.db.insert(Contact {
                first_name: first.clone(),
                last_name: last.clone(),
                job_title: "Purchasing Manager".into(),
                customer_id: Some(*cid),
                email: format!("{}.{}@{domain}.example", slug(&first), slug(&last)),
                phone: c.phone.clone(),
                primary: true,
                owner_id: c.owner_id,
                ..Default::default()
            });
            primary.push(p.ok());
            let (f, l, t) = second[i % second.len()];
            let _ = self.db.insert(Contact {
                first_name: f.into(),
                last_name: l.into(),
                job_title: t.into(),
                customer_id: Some(*cid),
                email: format!("{}.{}@{domain}.example", slug(f), slug(l)),
                mobile: format!("+49 171 555 {:04}", 1200 + i * 37),
                owner_id: c.owner_id,
                ..Default::default()
            });
        }
        let contact = |i: usize| primary.get(i).copied().flatten();

        // ── campaigns ──
        let mut camps = Vec::new();
        for (name, kind, status, start, end, budget, cost, expected, desc) in [
            ("Light+Build trade fair", CampaignKind::Event, CampaignStatus::Completed, -120, -115, 18_000.0, 16_500.0, 150_000.0,
             "Booth at the world's leading lighting fair in Frankfurt."),
            ("Smart buildings webinar", CampaignKind::Webinar, CampaignStatus::Completed, -60, -60, 2_500.0, 1_800.0, 60_000.0,
             "Live demo of connected lighting for facility managers."),
            ("Q4 LinkedIn ads", CampaignKind::Advertising, CampaignStatus::Active, -30, 30, 6_000.0, 3_200.0, 80_000.0,
             "Sponsored posts aimed at retail and hospitality decision makers."),
        ] {
            let id = self.db.insert(Campaign {
                name: name.into(),
                kind,
                status,
                start_date: day(start),
                end_date: day(end),
                budget,
                actual_cost: cost,
                expected_revenue: expected,
                owner_id: lukas,
                description: desc.into(),
                ..Default::default()
            });
            camps.push(id.ok());
        }
        let camp = |i: Option<usize>| i.and_then(|i| camps.get(i).copied().flatten());

        // ── leads ──
        use LeadSource as Src;
        use LeadStatus as Ls;
        type LeadRow = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, LeadSource, LeadStatus, Rating, f64, bool, Option<usize>);
        let leads: [LeadRow; 10] = [
            ("Anna", "Berg", "Head of Facilities", "Helios Bank", "Frankfurt", "Germany", "Banking", Src::Event, Ls::Qualified, Rating::Hot, 145_000.0, true, Some(0)),
            ("Karl", "Weiss", "Exhibition Manager", "Stadtmuseum Dresden", "Dresden", "Germany", "Culture", Src::Website, Ls::Working, Rating::Warm, 74_000.0, true, Some(1)),
            ("Jan", "Ott", "Managing Director", "ParkSafe GmbH", "Stuttgart", "Germany", "Real estate", Src::ColdCall, Ls::Unqualified, Rating::Cold, 31_000.0, false, None),
            ("Priya", "Nair", "Sustainability Lead", "Orbit Data Centers", "Hamburg", "Germany", "Technology", Src::Campaign, Ls::Nurturing, Rating::Warm, 98_000.0, false, Some(2)),
            ("Lucas", "Martin", "Head of Store Operations", "Maison Claire", "Paris", "France", "Retail", Src::Referral, Ls::New, Rating::Hot, 56_000.0, true, None),
            ("Ingrid", "Solberg", "Procurement Manager", "Nordic Rail AS", "Oslo", "Norway", "Transport", Src::Partner, Ls::Working, Rating::Warm, 120_000.0, false, None),
            ("Tomasz", "Nowak", "Owner", "Nowak Hospitality", "Wroclaw", "Poland", "Hospitality", Src::Website, Ls::New, Rating::Warm, 22_000.0, true, Some(2)),
            ("Elena", "Rossi", "Facility Director", "Milano Fashion Hub", "Milan", "Italy", "Retail", Src::Event, Ls::Qualified, Rating::Hot, 64_000.0, true, Some(0)),
            ("Ben", "Carter", "IT Manager", "Brightside Clinics", "Manchester", "United Kingdom", "Healthcare", Src::Website, Ls::New, Rating::Cold, 15_000.0, false, Some(1)),
            ("Mila", "Novak", "Architect", "Studio Nova", "Vienna", "Austria", "Architecture", Src::Referral, Ls::Qualified, Rating::Warm, 38_000.0, true, None),
        ];
        let mut lead_ids = Vec::new();
        for (i, (first, last, title, company, city, country, industry, source, status, rating, value, phone, c)) in leads.into_iter().enumerate() {
            let id = self.db.insert(Lead {
                first_name: first.into(),
                last_name: last.into(),
                job_title: title.into(),
                company: company.into(),
                email: format!("{}.{}@{}.example", slug(first), slug(last), slug(company)),
                phone: if phone { format!("+49 30 555 7{:03}", i * 11) } else { String::new() },
                city: city.into(),
                country: country.into(),
                industry: industry.into(),
                source,
                status,
                rating,
                estimated_value: value,
                owner_id: if i % 2 == 0 { lukas } else { mia },
                campaign_id: camp(c),
                description: format!("{company} is looking at LED and smart lighting options."),
                ..Default::default()
            });
            lead_ids.push(id.ok());
        }
        let lead = |i: usize| lead_ids.get(i).copied().flatten();

        // ── opportunities on existing accounts ──
        use OppStage as Os;
        type OppRow = (&'static str, usize, OppStage, f64, i64, bool, Option<usize>, &'static str, &'static str);
        let opps: [OppRow; 12] = [
            ("Northwind HQ — phase 2, floors 7–12", 0, Os::Negotiation, 182_000.0, 12, true, Some(0), "Final pricing call with the CFO", ""),
            ("Blue Harbor — lobby and bar lighting", 1, Os::Proposal, 68_000.0, 25, false, None, "Send the revised proposal", ""),
            ("Kestrel — design studio fit-out", 2, Os::NeedsAnalysis, 41_000.0, 40, false, Some(1), "Site visit in Munich", ""),
            ("Lumen Retail — flagship store Cologne", 3, Os::NeedsAnalysis, 0.0, 18, true, Some(2), "Review the lighting simulation", ""),
            ("Fjord — warehouse LED upgrade", 4, Os::Qualification, 52_000.0, 55, false, None, "Find the decision maker", ""),
            ("Alpine — clinic corridor refresh", 5, Os::ClosedWon, 39_000.0, -20, false, None, "", ""),
            ("Cobalt — new Amsterdam floor", 6, Os::Prospecting, 27_500.0, 70, false, Some(2), "Intro meeting", ""),
            ("Verdant — campus lighting framework", 7, Os::Negotiation, 210_000.0, 35, true, Some(0), "Legal review of the framework", ""),
            ("Northwind — maintenance contract 2027", 0, Os::ClosedWon, 24_000.0, -45, true, None, "", ""),
            ("Blue Harbor — spa area", 1, Os::ClosedLost, 18_000.0, -30, false, None, "", "Budget moved to next year"),
            ("Lumen Retail — roll-out to 5 stores", 3, Os::ClosedWon, 132_000.0, -75, true, Some(0), "", ""),
            ("Fjord — Copenhagen office", 4, Os::ClosedLost, 31_000.0, -60, false, None, "", "Chose a cheaper competitor"),
        ];
        let mut opp_ids = Vec::new();
        for (name, c, stage, amount, close, by_lukas, campaign, next, lost) in opps {
            let lines = if amount == 0.0 {
                vec![self.line("PANEL-60", 40.0, 0.0), self.line("TRACK-SYS", 6.0, 0.0), self.line("SRV-INSTALL", 60.0, 0.0)]
            } else {
                Vec::new()
            };
            let id = self.db.insert(Opportunity {
                name: name.into(),
                customer_id: cust(c),
                contact_id: contact(c),
                owner_id: if by_lukas { lukas } else { mia },
                campaign_id: camp(campaign),
                stage,
                amount,
                close_date: day(close),
                source: if campaign.is_some() { LeadSource::Campaign } else { LeadSource::Referral },
                next_step: next.into(),
                lost_reason: lost.into(),
                lines,
                ..Default::default()
            });
            opp_ids.push(id.ok());
        }
        let opp = |i: usize| opp_ids.get(i).copied().flatten();
        // quotes straight from the pipeline
        for i in [1usize, 3] {
            if let Some(id) = opp(i) {
                self.run(&today, Command::QuoteOpportunity { id });
            }
        }
        // two qualified leads converted into accounts, contacts and opportunities
        for i in [7usize, 9] {
            if let Some(id) = lead(i) {
                self.run(&day(-4), Command::ConvertLead { id });
            }
        }

        // ── service cases ──
        type CaseRow = (&'static str, usize, Priority, CaseStatus, CaseOrigin, i64, Option<&'static str>, Option<i64>, &'static str, &'static str);
        let cases: [CaseRow; 8] = [
            ("Panel flickers after firmware update", 0, Priority::High, CaseStatus::Working, CaseOrigin::Phone, -1, Some("PANEL-60"), None,
             "Three panels on floor 4 flicker since the last update.", ""),
            ("Missing mounting screws in delivery", 3, Priority::Medium, CaseStatus::New, CaseOrigin::Email, 0, Some("SCREW-SET"), None,
             "Delivery for the Cologne store arrived without screw sets.", ""),
            ("Driver failure in corridor B", 5, Priority::Urgent, CaseStatus::Working, CaseOrigin::Phone, -2, Some("DRV-24V"), None,
             "Corridor B is dark. Clinic needs a fix today.", ""),
            ("Colour temperature does not match", 1, Priority::Medium, CaseStatus::Waiting, CaseOrigin::Email, -4, Some("LAMP-PRO"), None,
             "New lamps look cooler than the ones installed last year. Waiting for photos.", ""),
            ("Request for installation manual", 2, Priority::Low, CaseStatus::Resolved, CaseOrigin::Web, -10, None, Some(-9),
             "Architect needs the mounting manual for the track system.", "Sent the PDF manual and video link."),
            ("Invoice address change", 6, Priority::Low, CaseStatus::Closed, CaseOrigin::Email, -20, None, Some(-19),
             "Please send future invoices to the new Amsterdam office.", "Address updated on the account."),
            ("App cannot find the lamp", 7, Priority::High, CaseStatus::Resolved, CaseOrigin::Chat, -14, Some("LAMP-MINI"), Some(-12),
             "Teachers cannot pair the mini lamps with the app.", "Firmware 2.4 fixes pairing; guided the customer through the update."),
            ("Warranty claim — three dead LED modules", 4, Priority::Medium, CaseStatus::Resolved, CaseOrigin::Phone, -30, Some("LED-MOD"), Some(-24),
             "Three modules failed within the first month.", "Replacement modules shipped free of charge."),
        ];
        let mut case_ids = Vec::new();
        for (subject, c, priority, status, origin, opened, sku, resolved, desc, resolution) in cases {
            let product_id = sku.and_then(|s| self.pid(s));
            let id = self.db.insert(Case {
                subject: subject.into(),
                customer_id: cust(c),
                contact_id: contact(c),
                product_id,
                owner_id: nina,
                status,
                priority,
                origin,
                opened_on: day(opened),
                resolved_on: resolved.map(&day).unwrap_or_default(),
                description: desc.into(),
                resolution: resolution.into(),
                ..Default::default()
            });
            case_ids.push(id.ok());
        }
        let case = |i: usize| case_ids.get(i).copied().flatten();

        // ── activities ──
        use ActivityKind as K;
        type ActRow = (ActivityKind, &'static str, bool, i64, &'static str, Option<Id>, Option<usize>, Option<Id>, Option<Id>, Option<Id>, &'static str);
        let acts: Vec<ActRow> = vec![
            // kind, subject, done, day, time, owner, account, opportunity, lead, case, notes
            (K::Call, "Discovery call", true, -40, "10:00", lukas, Some(0), opp(0), None, None, "Six more floors planned for next year. Budget approved in principle."),
            (K::Meeting, "Site walk-through floors 7–12", true, -21, "09:30", lukas, Some(0), opp(0), None, None, "Measured all floors; sensors needed in meeting rooms."),
            (K::Email, "Sent pricing proposal v2", true, -6, "16:10", lukas, Some(0), opp(0), None, None, ""),
            (K::Todo, "Prepare the final offer", false, 1, "", lukas, Some(0), opp(0), None, None, ""),
            (K::Meeting, "Pricing call with the CFO", false, 3, "14:00", lukas, Some(0), opp(0), None, None, ""),
            (K::Call, "Intro call with procurement", true, -15, "11:00", mia, Some(1), opp(1), None, None, ""),
            (K::Email, "Proposal sent", true, -3, "15:20", mia, Some(1), opp(1), None, None, ""),
            (K::Call, "Follow up on the proposal", false, 0, "11:30", mia, Some(1), opp(1), None, None, ""),
            (K::Call, "Spa project on hold", true, -31, "13:00", mia, Some(1), opp(9), None, None, "Budget moved to next year — revisit in Q2."),
            (K::Meeting, "Site visit Munich studio", false, 6, "10:00", mia, Some(2), opp(2), None, None, ""),
            (K::Meeting, "Lighting simulation workshop", true, -9, "13:30", lukas, Some(3), opp(3), None, None, "Customer prefers 3000 K in the fitting rooms."),
            (K::Todo, "Check stock for the roll-out", false, 4, "", lukas, Some(3), opp(3), None, None, ""),
            (K::Meeting, "Kick-off at the clinic", true, -18, "08:30", mia, Some(5), opp(5), None, None, ""),
            (K::Call, "Check satisfaction after installation", false, -2, "", mia, Some(5), None, None, None, ""),
            (K::Note, "Decision expected after the board meeting in January", true, -2, "", lukas, Some(7), opp(7), None, None, ""),
            (K::Todo, "Send framework draft to legal", false, -1, "", lukas, Some(7), opp(7), None, None, ""),
            (K::Todo, "Renewal reminder", false, 20, "", lukas, Some(0), opp(8), None, None, ""),
            (K::Call, "Called about budget", true, -12, "10:15", lukas, None, None, lead(0), None, "Budget for 2027 confirmed; wants a proposal."),
            (K::Email, "Sent museum references", true, -5, "09:00", lukas, None, None, lead(1), None, ""),
            (K::Email, "Send case study", false, 0, "", mia, None, None, lead(3), None, ""),
            (K::Call, "Qualify budget and timeline", false, 2, "15:00", lukas, None, None, lead(4), None, ""),
            (K::Call, "Left a voicemail", true, -8, "16:45", mia, None, None, lead(5), None, ""),
            (K::Call, "Called the clinic, replacement driver sent", true, -1, "08:15", nina, Some(5), None, None, case(2), ""),
            (K::Email, "Asked for photos of the installation", true, -3, "12:00", nina, Some(1), None, None, case(3), ""),
            (K::Todo, "Review the Q4 forecast", false, 0, "", admin, None, None, None, None, ""),
        ];
        for (kind, subject, done, d, time, owner, account, opportunity_id, lead_id, case_id, notes) in acts {
            let _ = self.db.insert(Activity {
                kind,
                subject: subject.into(),
                status: if done { ActivityStatus::Done } else { ActivityStatus::Open },
                date: day(d),
                time: time.into(),
                duration_min: if matches!(kind, K::Meeting) { 60 } else if matches!(kind, K::Call) { 15 } else { 0 },
                owner_id: owner,
                customer_id: account.and_then(cust),
                contact_id: account.and_then(contact),
                opportunity_id,
                lead_id,
                case_id,
                notes: notes.into(),
                ..Default::default()
            });
        }
    }

    fn recruiting(&mut self, emps: &[Id]) {
        let dept = |db: &Database, name: &str| db.departments.iter().find(|d| d.name == name).map(|d| d.id);
        let jobs = [
            ("Senior Rust Engineer", "Engineering", "Berlin · Remote (EU)", EmploymentType::FullTime, true, 75_000.0, 95_000.0, 1u32, JobStatus::Published, 8usize,
             "Build the firmware and cloud services behind our connected lights. You will own features end to end, from embedded Rust on the lamp to the API our customers use.",
             "• 4+ years of professional Rust or C++\n• Experience designing APIs or services used by customers\n• Clear written communication in English"),
            ("Field Installation Technician", "Operations", "Munich", EmploymentType::FullTime, false, 42_000.0, 50_000.0, 2, JobStatus::Published, 5,
             "Install and commission lighting systems at customer sites across southern Germany.",
             "• Electrician qualification\n• Driving licence (B)\n• Friendly with customers"),
            ("Account Executive DACH", "Sales", "Berlin", EmploymentType::FullTime, false, 55_000.0, 70_000.0, 1, JobStatus::Published, 1,
             "Win new architecture firms, hotel groups and facility managers in Germany, Austria and Switzerland.",
             "• 3+ years B2B sales\n• Fluent German and English\n• Driving licence (B)"),
            ("Junior Accountant", "Finance", "Berlin (hybrid)", EmploymentType::PartTime, false, 38_000.0, 44_000.0, 1, JobStatus::Published, 3,
             "Support month-end closing, vendor bills and payroll in a small, friendly finance team.",
             "• Degree or apprenticeship in accounting\n• Eye for detail\n• Good German and English"),
            ("Product Marketing Manager", "Sales", "Berlin", EmploymentType::FullTime, true, 60_000.0, 75_000.0, 1, JobStatus::Draft, 1,
             "Tell the story of our products and launch the Aurora Pro v2.", "• 4+ years product marketing"),
            ("Warehouse Associate", "Operations", "Leipzig", EmploymentType::FullTime, false, 34_000.0, 38_000.0, 1, JobStatus::Published, 5,
             "Pick, pack and ship orders from our east distribution hub.",
             "• Reliable and careful\n• Able to lift parcels of up to 20 kg"),
        ];
        let mut job_ids = Vec::new();
        for (title, d, location, et, remote, min, max, openings, status, mgr, desc, req) in jobs {
            let department_id = dept(&self.db, d);
            let created = add_days(&self.today, -40 + job_ids.len() as i64 * 6);
            job_ids.push(self.db.add(Job {
                title: title.into(),
                department_id,
                location: location.into(),
                employment_type: et,
                remote,
                salary_min: min,
                salary_max: max,
                openings,
                status,
                hiring_manager_id: emps.get(mgr).copied(),
                created,
                description: desc.into(),
                requirements: req.into(),
                ..Default::default()
            }));
        }
        self.job_ads(&job_ids);
        use CandidateSource as Src;
        use Stage as S;
        let cands = [
            ("Ana", "Petrović", 0usize, S::Offer, Src::LinkedIn, 5u32, "Copperleaf Embedded", 92_000.0, 30),
            ("David", "Okafor", 0, S::Interview, Src::Referral, 4, "Freelance", 88_000.0, 21),
            ("Mei", "Tanaka", 0, S::Screening, Src::CareersPage, 4, "Nordlicht Sensorik", 85_000.0, 12),
            ("Lars", "Johansson", 0, S::Applied, Src::JobBoard, 3, "Wavecrest Audio", 90_000.0, 3),
            ("Priya", "Raman", 0, S::Rejected, Src::LinkedIn, 2, "Brightpath Software", 80_000.0, 35),
            ("Tobias", "Lang", 1, S::Interview, Src::CareersPage, 4, "Elektro Sonnberg", 47_000.0, 18),
            ("Kemal", "Yilmaz", 1, S::Screening, Src::Agency, 3, "Kessler Automation", 45_000.0, 9),
            ("Sven", "Peters", 1, S::Applied, Src::CareersPage, 3, "", 44_000.0, 2),
            ("Laura", "García", 2, S::Offer, Src::Referral, 5, "Lumenhaus Interiors", 68_000.0, 28),
            ("Moritz", "Kühn", 2, S::Interview, Src::LinkedIn, 4, "Glimmer Lighting", 64_000.0, 16),
            ("Chloé", "Martin", 2, S::Applied, Src::CareersPage, 3, "Vantor Energy", 60_000.0, 4),
            ("Ines", "Ferreira", 3, S::Screening, Src::JobBoard, 4, "Hartwig & Partner Audit", 42_000.0, 10),
            ("Jakob", "Wolff", 3, S::Applied, Src::CareersPage, 2, "", 40_000.0, 1),
            ("Yara", "Mansour", 3, S::Interview, Src::Referral, 5, "Kestrel Tax Advisors", 43_000.0, 14),
            ("Nils", "Hansen", 1, S::Rejected, Src::JobBoard, 1, "", 50_000.0, 25),
            ("Olivia", "Brown", 0, S::Applied, Src::CareersPage, 0, "Tonfeld Studios", 87_000.0, 1),
            ("Jonas", "Weber", 5, S::Offer, Src::CareersPage, 4, "Swiftline Logistics", 36_000.0, 62),
            ("Marco", "Rossi", 5, S::Rejected, Src::JobBoard, 2, "", 39_000.0, 430),
        ];
        let mut cand_ids = Vec::new();
        for (first, last, job, stage, source, rating, company, salary, ago) in cands {
            let id = self.db.add(Candidate {
                first_name: first.into(),
                last_name: last.into(),
                email: format!("{}.{}@mail.example", first.to_lowercase(), last.to_lowercase().replace(' ', "")),
                phone: format!("+49 151 {:07}", 4_400_000 + cand_ids.len() * 1_337),
                job_id: job_ids.get(job).copied(),
                stage,
                source,
                rating,
                current_company: company.into(),
                expected_salary: salary,
                // A placeholder profile: the demo people do not exist.
                linkedin: format!("https://profiles.example.com/{}-{}", slug(first), slug(last)),
                tags: if rating >= 4 { "strong".into() } else { String::new() },
                applied_on: add_days(&self.today, -ago),
                ..Default::default()
            });
            cand_ids.push(id);
        }
        let interviews = [
            (0usize, -12, "10:00", InterviewKind::Video, 8usize, InterviewStatus::Completed, 5u32, "Excellent systems knowledge, great communicator. Strong hire."),
            (0, -6, "14:00", InterviewKind::Technical, 9, InterviewStatus::Completed, 5, "Pair programming went very well."),
            (1, 2, "11:00", InterviewKind::Technical, 9, InterviewStatus::Scheduled, 0, ""),
            (5, 1, "09:30", InterviewKind::Onsite, 5, InterviewStatus::Scheduled, 0, ""),
            (8, -8, "15:00", InterviewKind::Video, 1, InterviewStatus::Completed, 5, "Brings an existing network of architects."),
            (9, 3, "16:00", InterviewKind::Video, 1, InterviewStatus::Scheduled, 0, ""),
            (13, 0, "13:00", InterviewKind::Phone, 3, InterviewStatus::Scheduled, 0, ""),
            // Nils did not come to his interview ("No show").
            (14, -13, "10:00", InterviewKind::Onsite, 5, InterviewStatus::Cancelled, 0, "Did not come to the on-site interview and did not answer our follow-up e-mail."),
        ];
        for (cand, offset, time, kind, interviewer, status, score, feedback) in interviews {
            let _ = self.db.insert(Interview {
                candidate_id: cand_ids.get(cand).copied(),
                date: add_days(&self.today, offset),
                time: time.into(),
                kind,
                interviewer_id: emps.get(interviewer).copied(),
                status,
                score,
                feedback: feedback.into(),
                ..Default::default()
            });
        }
        self.hiring_extras(emps, &job_ids, &cand_ids);
    }

    /// The structured parts of the job ads: tasks, nice to have, benefits,
    /// contract, hours, contact, closing date and hiring steps.
    fn job_ads(&mut self, job_ids: &[Id]) {
        use ContractTerm as T;
        let benefits = "30 days of vacation\nPublic transport ticket or bike leasing\nCompany pension with an employer contribution\nTraining budget of 1,500 per year";
        let ads = [
            (
                "Design and build features end to end, from the lamp firmware to the cloud API\nReview code and pair with the embedded and web teams\nImprove reliability and the speed of our over-the-air updates\nHelp customers' developers use our API",
                "Embedded Rust or experience with IoT devices\nCloud services and message queues\nOpen source contributions",
                "Remote within the EU, with two team weeks in Berlin per year\nHardware and home office budget",
                T::Permanent, 0, 40.0, 45,
                "Short call with our recruiter (30 minutes)\nVideo interview with the hiring manager\nTechnical interview: pair programming on a small task\nOffer within a week of the last interview",
            ),
            (
                "Install and commission lighting systems at customer sites\nTrain facility staff to use the control app\nDocument each installation and report faults\nSupport the service team with repairs",
                "Experience with building automation or lighting controls\nEnglish for international customers",
                "Company van, also for the trip home\nTools and work clothes provided",
                T::Permanent, 0, 40.0, 30,
                "Short phone call with our recruiter\nOn-site interview at our Munich workshop, with a practical task\nOffer within a week",
            ),
            (
                "Win new architecture firms, hotel groups and facility managers\nRun the sales cycle from first meeting to signed contract\nKeep the opportunity pipeline and forecast up to date\nWork with installation and service on large projects",
                "Background in construction or lighting\nA network among architects or facility managers",
                "Commission on top of the salary\nCompany car, also for private use",
                T::Permanent, 0, 40.0, 21,
                "Video call with our recruiter\nInterview with the head of sales\nPresentation of a sales case to the team\nOffer within a week",
            ),
            (
                "Enter and check vendor bills and expense claims\nPrepare bank reconciliations and the monthly payroll\nHelp with month-end and year-end closing\nAnswer questions from colleagues and vendors",
                "Experience with an ERP system\nKnowledge of payroll",
                "Flexible hours and two days at home per week",
                T::Permanent, 0, 25.0, 28,
                "Short call with our recruiter\nInterview with the finance team lead\nOffer within a week",
            ),
            (
                "Plan and run product launches\nWrite product pages, brochures and sales material\nAnalyse markets and competitors",
                "Experience with lighting or smart-home products",
                "Remote work up to three days per week",
                T::Permanent, 0, 40.0, 0,
                "Call with our recruiter\nInterview with the head of sales\nCase study presented to the team",
            ),
            (
                "Pick, pack and ship customer orders\nReceive goods and put them away\nCount stock and report damaged goods",
                "Forklift licence\nExperience in a warehouse",
                "Shift allowance for early shifts\nSafety shoes and work clothes provided",
                T::FixedTerm, 12, 38.0, 0,
                "Short phone call\nTrial half day in the warehouse\nOffer in the same week",
            ),
        ];
        for (k, (tasks, nice, extra, contract, months, hours, closes_in, steps)) in ads.into_iter().enumerate() {
            let today = self.today.clone();
            let Some(j) = job_ids.get(k).and_then(|j| self.db.get_mut::<Job>(*j)) else { continue };
            j.responsibilities = tasks.into();
            j.nice_to_have = nice.into();
            j.benefits = format!("{benefits}\n{extra}");
            j.contract = contract;
            j.contract_months = months;
            j.hours_per_week = hours;
            j.contact_name = "Amira Haddad".into();
            j.contact_email = "amira.haddad@aurora-lighting.example".into();
            j.closes_on = if closes_in > 0 { add_days(&today, closes_in) } else { String::new() };
            j.hiring_steps = steps.into();
        }
    }

    /// Recruiting data: screening questions, scorecards, stage history,
    /// referrals, reasons, offers, e-mail templates and one completed hire.
    fn hiring_extras(&mut self, emps: &[Id], job_ids: &[Id], cand_ids: &[Id]) {
        use QuestionKind as Q;
        let q = |question: &str, kind: Q, required: bool, must_be: &str| JobQuestion {
            question: question.into(),
            kind,
            required,
            must_be: must_be.into(),
        };
        let recruiter = self.db.user_by_name("amira").map(|u| u.id);
        let setup: [(Vec<JobQuestion>, &str); 6] = [
            (
                vec![
                    q("Do you have the right to work in the EU?", Q::YesNo, true, "Yes"),
                    q("Years of professional Rust or C++ experience", Q::Number, true, "3"),
                    q("Link to a project you are proud of", Q::Text, false, ""),
                ],
                "Rust and systems design\nEmbedded / IoT\nCode quality\nCommunication\nTeamwork",
            ),
            (
                vec![
                    q("Do you hold an electrician qualification?", Q::YesNo, true, "Yes"),
                    q("Do you have a driving licence (class B)?", Q::YesNo, true, "Yes"),
                ],
                "Technical skills\nSafety awareness\nCustomer manner\nReliability",
            ),
            (
                vec![
                    q("Years of B2B sales experience", Q::Number, true, "2"),
                    q("Do you speak German fluently?", Q::YesNo, true, "Yes"),
                ],
                "Sales track record\nNegotiation\nIndustry network\nGerman and English",
            ),
            (vec![q("Which accounting software have you used?", Q::Text, false, "")], "Accounting knowledge\nAccuracy\nERP experience\nTeam fit"),
            (vec![], "Storytelling\nLaunch experience\nAnalytics"),
            (vec![q("Can you work early shifts (6:00–14:30)?", Q::YesNo, true, "Yes")], "Reliability\nCare with goods\nTeamwork"),
        ];
        for (i, (questions, scorecard)) in setup.into_iter().enumerate() {
            if let Some(j) = job_ids.get(i).and_then(|j| self.db.get_mut::<Job>(*j)) {
                j.questions = questions;
                j.scorecard = scorecard.into();
                j.recruiter_id = recruiter;
                if j.status == JobStatus::Published {
                    j.published_on = j.created.clone();
                }
            }
        }
        // the warehouse job opened long ago (it also had last year's applicant)
        if let Some(j) = job_ids.get(5).and_then(|j| self.db.get_mut::<Job>(*j)) {
            j.created = add_days(&self.today, -440);
            j.published_on = j.created.clone();
        }

        // stage history, answers, referrals and reasons
        let order = [Stage::Applied, Stage::Screening, Stage::Interview, Stage::Offer];
        let today = self.today.clone();
        let referrers = [emps.get(2).copied(), emps.get(6).copied(), emps.get(4).copied()];
        let mut referral = 0;
        let jobs: Vec<Job> = self.db.jobs.to_vec();
        for (n, cid) in cand_ids.iter().enumerate() {
            let Some(c) = self.db.get_mut::<Candidate>(*cid) else { continue };
            let applied = c.applied_on.clone();
            let age = days_between(&applied, &today).max(1);
            let target = c.stage;
            // Nils had an interview, which he did not come to.
            let no_show = target == Stage::Rejected && c.first_name == "Nils";
            let reached = match target {
                Stage::Rejected if no_show => 3,
                Stage::Rejected => if c.rating >= 2 && age > 20 { 2 } else { 1 },
                s => order.iter().position(|x| *x == s).map(|p| p + 1).unwrap_or(1),
            };
            let steps = reached.max(1);
            // rejected candidates are usually turned down within a few weeks
            let span = if target == Stage::Rejected { age.min(20) } else { age };
            c.history = (0..steps)
                .map(|k| StageEvent {
                    date: add_days(&applied, (span * k as i64) / (steps as i64 + 1)),
                    stage: order[k],
                    by: if k == 0 { String::new() } else { "amira".into() },
                })
                .collect();
            if target == Stage::Rejected {
                c.history.push(StageEvent { date: add_days(&applied, (span * steps as i64) / (steps as i64 + 1)), stage: Stage::Rejected, by: "amira".into() });
                // "No show" only for whoever missed an interview.
                c.reject_reason = match (no_show, n % 2) {
                    (true, _) => RejectReason::NoShow,
                    (false, 0) => RejectReason::NotQualified,
                    (false, _) => RejectReason::SalaryExpectations,
                };
            }
            // When they could start, as applicants state it.
            let (notice, weeks) = [("1 month", 6), ("3 months", 14), ("Immediately", 2), ("6 weeks", 8)][n % 4];
            c.notice_period = notice.into();
            c.available_from = add_days(&applied, weeks * 7);
            if c.source == CandidateSource::Referral {
                c.referred_by = referrers[referral % referrers.len()];
                referral += 1;
            }
            if c.source == CandidateSource::CareersPage {
                c.consent_on = applied.clone();
                if let Some(job) = c.job_id.and_then(|j| jobs.iter().find(|x| x.id == j)) {
                    c.answers = job
                        .questions
                        .iter()
                        .map(|q| QuestionAnswer {
                            question: q.question.clone(),
                            answer: match q.kind {
                                Q::YesNo => "Yes".into(),
                                Q::Number => "5".into(),
                                Q::Text if q.question.starts_with("Link") => "https://portfolio.example.com/lighting-tools".into(),
                                Q::Text if q.question.contains("accounting software") => {
                                    "The ERP system of my training company, and spreadsheets for reports".into()
                                }
                                Q::Text => "Happy to tell you more in the interview".into(),
                            },
                            passed: true,
                        })
                        .collect();
                }
                c.cover_letter = format!(
                    "Dear hiring team,\n\nI would love to join {} because your products combine design and engineering. \
                     In my current role I work on similar problems every day.\n\nBest regards,\n{}",
                    "Aurora Lighting",
                    c.full_name()
                );
            }
        }

        // scorecards on completed interviews
        let ivs: Vec<(Id, Option<Id>, u32)> =
            self.db.interviews.iter().filter(|i| i.status == InterviewStatus::Completed).map(|i| (i.id, i.candidate_id, i.score)).collect();
        for (k, (iid, cid, score)) in ivs.into_iter().enumerate() {
            let template = cid.map(|c| self.db.scorecard_template(c)).unwrap_or_default();
            if let Some(i) = self.db.get_mut::<Interview>(iid) {
                i.ratings = template
                    .into_iter()
                    .enumerate()
                    .map(|(j, mut r)| {
                        r.score = (score as i64 - ((j + k) % 2) as i64).clamp(1, 5) as u32;
                        r
                    })
                    .collect();
                i.recommendation = if score >= 5 { Recommendation::StrongYes } else { Recommendation::Yes };
            }
        }

        // e-mail templates
        for (name, stage, subject, body) in [
            ("Application received", Stage::Applied, "Your application for {job_title}",
             "Hi {first_name},\n\nthank you for applying for the {job_title} position at {company}. We have received your application and will get back to you within a week.\n\nBest regards,\n{sender}"),
            ("Interview invitation", Stage::Interview, "Interview for {job_title} at {company}",
             "Hi {first_name},\n\nwe enjoyed reading your application and would like to invite you to a {interview_type} interview on {interview_date} at {interview_time}. Please let us know if this time works for you.\n\nBest regards,\n{sender}"),
            ("Offer letter", Stage::Offer, "Your offer from {company}",
             "Hi {first_name},\n\nwe are delighted to offer you the {job_title} position with a yearly salary of {salary}, starting on {start_date}. The offer letter is attached.\n\nWe look forward to hearing from you,\n{sender}"),
            ("Rejection", Stage::Rejected, "Your application for {job_title}",
             "Hi {first_name},\n\nthank you for your interest in {company} and the time you invested. After careful consideration we have decided to move forward with other candidates for the {job_title} role.\n\nWe wish you all the best,\n{sender}"),
            ("Welcome aboard", Stage::Hired, "Welcome to {company}!",
             "Hi {first_name},\n\nwelcome to the team! Your first day is {start_date}. We will send your schedule and account details a few days before.\n\nSee you soon,\n{sender}"),
        ] {
            self.db.add(EmailTemplate { name: name.into(), stage, subject: subject.into(), body: body.into(), ..Default::default() });
        }

        // offers: one sent, one waiting for approval, one accepted and hired
        let offer = |cand: Option<Id>, job: Option<Id>, salary: f64, start: String, status: OfferStatus, sent: String| Offer {
            candidate_id: cand,
            job_id: job,
            salary,
            employment_type: EmploymentType::FullTime,
            start_date: start,
            expires_on: if sent.is_empty() { String::new() } else { add_days(&sent, 10) },
            approved_by: if matches!(status, OfferStatus::Draft | OfferStatus::PendingApproval) { String::new() } else { "hannah".into() },
            prepared_by: "amira".into(),
            status,
            sent_on: sent,
            vacation_days: 30.0,
            terms: "This offer is subject to the signature of an employment contract. Probation period: 6 months.".into(),
            ..Default::default()
        };
        let ana = cand_ids.first().copied();
        let laura = cand_ids.get(8).copied();
        let jonas = cand_ids.get(16).copied();
        let o1 = offer(ana, job_ids.first().copied(), 90_000.0, add_days(&today, 49), OfferStatus::Sent, add_days(&today, -3));
        self.db.add(o1);
        let o2 = offer(laura, job_ids.get(2).copied(), 66_000.0, add_days(&today, 33), OfferStatus::PendingApproval, String::new());
        self.db.add(o2);
        // Jonas' offer goes out the day after he reached the offer stage
        let offer_day = jonas
            .and_then(|j| self.db.get::<Candidate>(j))
            .and_then(|c| c.history.last().map(|h| h.date.clone()))
            .unwrap_or_else(|| add_days(&today, -25));
        let sent = add_days(&offer_day, 1);
        let mut o3 = offer(jonas, job_ids.get(5).copied(), 36_500.0, add_days(&today, -20), OfferStatus::Accepted, sent.clone());
        o3.responded_on = add_days(&sent, 2);
        self.db.add(o3);
        if let Some(j) = jonas {
            self.run(&add_days(&sent, 3), Command::HireCandidate { id: j });
            // onboarding is mostly done for him
            let name = self.db.get::<Candidate>(j).map(|c| c.full_name()).unwrap_or_default();
            let t = self.today.clone();
            for task in self.db.tasks.iter_mut().filter(|x| x.title.ends_with(&name) && x.due_date < t) {
                task.status = TaskStatus::Done;
            }
        }

        // a logged e-mail on Ana
        if let Some(a) = ana {
            let (subject, body) = self.db.render_text(
                "Your offer from {company}",
                "Hi {first_name},\n\nwe are delighted to offer you the {job_title} position. The offer letter is attached.\n\nBest regards,\n{sender}",
                a,
                "amira",
            );
            self.db.add(Comment {
                record_kind: EntityKind::Candidate,
                record_id: a,
                author: "amira".into(),
                at: format!("{}T11:20:00", add_days(&today, -3)),
                body: format!("✉ {subject}\n\n{body}"),
                ..Default::default()
            });
        }
    }

    fn projects(&mut self, emps: &[Id], customers: &[Id]) {
        let e = |i: usize| emps.get(i).copied();
        let projects = [
            ("Northwind HQ smart lighting", customers.first().copied(), 5usize, -60, 45, 120_000.0, ProjectStatus::Active,
             "Retrofit of 6 floors with connected panels, sensors and a central dashboard."),
            ("Blue Harbor lobby concept", customers.get(1).copied(), 1, 10, 70, 35_000.0, ProjectStatus::Planned,
             "Concept and visualisation for the new hotel lobby lighting."),
            ("Aurora Pro v2 development", None, 8, -90, 120, 80_000.0, ProjectStatus::Active,
             "Next generation desk lamp with USB-C power delivery and app control."),
        ];
        let mut pids = Vec::new();
        for (name, customer_id, mgr, start, end, budget, status, desc) in projects {
            pids.push(self.db.add(Project {
                name: name.into(),
                customer_id,
                manager_id: e(mgr),
                start_date: add_days(&self.today, start),
                end_date: add_days(&self.today, end),
                budget,
                status,
                hourly_rate: if customer_id.is_some() { 125.0 } else { 0.0 },
                description: desc.into(),
                ..Default::default()
            }));
        }
        use Priority as P;
        use TaskStatus as T;
        let tasks = [
            (0usize, "Site survey floors 1–6", 6usize, T::Done, P::High, -40, 16.0),
            (0, "Lighting plan and lux calculation", 9, T::Done, P::High, -30, 24.0),
            (0, "Order panels and sensors", 7, T::Done, P::Medium, -20, 4.0),
            (0, "Install floors 1–3", 6, T::InProgress, P::High, 5, 60.0),
            (0, "Install floors 4–6", 6, T::Todo, P::Medium, 20, 60.0),
            (0, "Commissioning and handover", 5, T::Todo, P::Medium, 40, 12.0),
            (1, "Kick-off workshop", 1, T::Todo, P::Medium, 12, 4.0),
            (1, "3D visualisation", 9, T::Todo, P::Low, 30, 20.0),
            (2, "USB-C PD driver prototype", 9, T::Review, P::Urgent, 3, 40.0),
            (2, "Industrial design freeze", 8, T::InProgress, P::High, 10, 30.0),
            (2, "App pairing flow", 9, T::InProgress, P::Medium, 18, 24.0),
            (2, "EMC pre-compliance test", 6, T::Todo, P::High, 35, 16.0),
            (2, "Packaging design", 8, T::Todo, P::Low, 50, 12.0),
            (2, "Supplier quotes for housing", 5, T::Done, P::Medium, -15, 6.0),
        ];
        let mut tids = Vec::new();
        for (p, title, who, status, priority, due, est) in tasks {
            tids.push((
                p,
                who,
                self.db.add(Task {
                    project_id: pids.get(p).copied(),
                    title: title.into(),
                    assignee_id: e(who),
                    due_date: add_days(&self.today, due),
                    priority,
                    status,
                    estimate_hours: est,
                    ..Default::default()
                }),
            ));
        }
        for (i, (p, who, tid)) in tids.iter().enumerate() {
            let status = self.db.get::<Task>(*tid).map(|t| t.status).unwrap_or_default();
            if status == TaskStatus::Todo {
                continue;
            }
            for k in 0..2 {
                let _ = self.db.insert(TimeEntry {
                    employee_id: e(*who),
                    project_id: pids.get(*p).copied(),
                    task_id: Some(*tid),
                    date: add_days(&self.today, -((i * 3 + k * 2) as i64) - 1),
                    hours: 3.0 + ((i + k) % 5) as f64,
                    billable: *p != 2,
                    description: "Work on task".into(),
                    ..Default::default()
                });
            }
        }
        // Last week's hours still wait for the project managers.
        let week = add_days(&self.today, -7);
        self.db.time_entries.update_where(
            |t| t.date < week,
            |t| {
                t.status = Approval::Approved;
                t.approved_by = "hannah".into();
            },
        );
    }

    /// Contracts, price lists, returns, banking, budgets, planning, quality,
    /// maintenance, knowledge, quotas, reviews and comments.
    fn operations(&mut self, emps: &[Id], customers: &[Id], vendors: &[Id]) {
        let today = self.today.clone();
        let user = |db: &Database, name: &str| db.user_by_name(name).map(|u| u.id);
        let emp = |i: usize| emps.get(i).copied();
        let cust = |i: usize| customers.get(i % customers.len().max(1)).copied();

        // ── preferred vendors and lead times for planning ──
        for (sku, v, lead) in [
            ("ALU-SHEET", 0usize, 10u32),
            ("LED-MOD", 1, 14),
            ("BULB-E27", 1, 14),
            ("DRV-24V", 2, 7),
            ("CABLE-3M", 2, 7),
            ("SCREW-SET", 3, 5),
            ("PKG-BOX", 3, 5),
        ] {
            if let Some(p) = self.pid(sku).and_then(|p| self.db.get_mut::<Product>(p)) {
                p.vendor_id = vendors.get(v).copied();
                p.lead_time_days = lead;
            }
        }
        for sku in ["LAMP-PRO", "LAMP-MINI", "PANEL-60", "TRACK-SYS"] {
            if let Some(p) = self.pid(sku).and_then(|p| self.db.get_mut::<Product>(p)) {
                p.lead_time_days = 3;
            }
        }

        // ── price list for key accounts ──
        let pl_lines = [("LAMP-PRO", 229.0, 10.0), ("PANEL-60", 359.0, 5.0), ("BULB-E27", 21.9, 50.0)]
            .iter()
            .filter_map(|(sku, price, min)| {
                self.pid(sku).map(|p| PriceListLine { product_id: Some(p), unit_price: *price, discount_pct: 0.0, min_qty: *min })
            })
            .collect();
        let pl = self.db.add(PriceList {
            name: "Key accounts".into(),
            discount_pct: 5.0,
            valid_from: year_start(&today),
            valid_to: format!("{}-12-31", &today[..4]),
            active: true,
            lines: pl_lines,
            notes: "5 % on everything, better prices from the listed quantities.".into(),
            ..Default::default()
        });
        for i in [0usize, 4] {
            if let Some(c) = cust(i).and_then(|c| self.db.get_mut::<Customer>(c)) {
                c.price_list_id = Some(pl);
            }
        }

        // ── budgets for this year ──
        let year = today[..4].to_string();
        for (code, amount, cc) in [
            ("4000", 1_450_000.0, None),
            ("6000", 950_000.0, None),
            ("6100", 62_400.0, None),
            ("6200", 9_000.0, None),
            ("6300", 14_000.0, None),
            ("6600", 36_000.0, Some(2u64)),
            ("6700", 8_000.0, Some(3)),
        ] {
            let account_id = self.acct_opt(code);
            let name = account_id.map(|a| self.db.title_of(EntityKind::Account, a)).unwrap_or_default();
            let _ = self.db.insert(Budget {
                name: name.split_once(' ').map(|x| x.1.to_string()).unwrap_or(name),
                year: year.clone(),
                account_id,
                cost_center_id: cc,
                amount,
                ..Default::default()
            });
        }

        // ── contracts, billed automatically ──
        let contracts = [
            (0usize, "Lighting maintenance — head office", ContractKind::Maintenance, BillingCycle::Monthly, 850.0, 5, 12, true),
            (2, "Smart lighting software subscription", ContractKind::Subscription, BillingCycle::Yearly, 4_800.0, 3, 12, true),
            (4, "Premium support", ContractKind::Support, BillingCycle::Quarterly, 1_500.0, 11, 12, false),
            (6, "Track system service plan", ContractKind::Service, BillingCycle::Monthly, 320.0, 0, 24, true),
        ];
        let lukas = user(&self.db, "lukas");
        let mia = user(&self.db, "mia");
        for (i, (c, name, kind, billing, amount, months_ago, term, renew)) in contracts.iter().enumerate() {
            let start = month_start(&add_months(&today, -months_ago));
            let id = self.db.add(Contract {
                name: name.to_string(),
                customer_id: cust(*c),
                owner_id: if i % 2 == 0 { lukas } else { mia },
                kind: *kind,
                status: if i == 3 { ContractStatus::Draft } else { ContractStatus::Active },
                start_date: start.clone(),
                end_date: add_days(&add_months(&start, *term), -1),
                term_months: *term as u32,
                auto_renew: *renew,
                billing: *billing,
                amount: *amount,
                tax_rate: self.db.settings.default_tax_rate,
                description: "Standard terms. Billed in advance at the start of each period.".into(),
                ..Default::default()
            });
            let _ = id;
        }
        self.run(&today, Command::BillContracts { date: today.clone() });
        // customers paid the older contract invoices
        let paid: Vec<(Id, f64, String)> = self
            .db
            .invoices
            .iter()
            .filter(|i| i.contract_id.is_some() && i.open_amount() > 0.0 && days_between(&i.date, &today) > 20)
            .map(|i| (i.id, i.open_amount(), add_days(&i.date, 12)))
            .collect();
        for (id, amount, date) in paid {
            let date = self.clamp(date);
            let cmd = Command::RegisterPayment {
                direction: PaymentDirection::Incoming,
                doc_id: id,
                amount,
                method: "Bank transfer".into(),
                date: date.clone(),
                reference: String::new(),
            };
            self.run(&date, cmd);
        }

        // ── a payment reminder on an overdue invoice ──
        if let Some(inv) = self
            .db
            .invoices
            .iter_mut()
            .find(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial) && i.due_date < today && i.contract_id.is_none())
        {
            inv.reminder_level = 1;
            inv.last_reminder = add_days(&today, -5);
        }

        // ── customer returns: one credited, one waiting for the goods ──
        // Each comes from a line of a real invoice, as the rules require.
        let sold: Vec<(Id, Option<Id>, DocLine, String)> = self
            .db
            .invoices
            .iter()
            .rev() // the most recent sales
            .filter(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial | InvoiceStatus::Paid) && i.date < self.d(1, 10))
            .filter_map(|i| {
                let l = i.lines.iter().find(|l| l.product_id.is_some() && l.quantity >= 2.0)?;
                Some((i.id, i.customer_id, l.clone(), i.date.clone()))
            })
            .collect();
        // Credited last month, so this month's revenue is not reduced by it.
        let (d3, d4) = (self.d(1, 10), self.d(1, 12));
        let wh = self.db.warehouses.first().map(|w| w.id);
        let returned = |(invoice, customer, line, _): &(Id, Option<Id>, DocLine, String), qty: f64, reason: &str, notes: &str, date: &str| {
            serde_json::to_value(ReturnOrder {
                customer_id: *customer,
                invoice_id: Some(*invoice),
                date: date.to_string(),
                warehouse_id: wh,
                restock: true,
                reason: reason.into(),
                lines: vec![DocLine { quantity: qty, ..line.clone() }],
                notes: notes.into(),
                ..Default::default()
            })
            .unwrap_or_default()
        };
        if let Some(first) = sold.first() {
            let record = returned(first, 2.0, "Damaged", "Two units arrived with cracked shades.", &d3);
            if let Some(id) = self.run(&d3, Command::Save { kind: EntityKind::ReturnOrder, record }).and_then(|o| o.id) {
                self.run(&d4, Command::ReceiveReturn { id });
                self.run(&d4, Command::CreditReturn { id });
            }
        }
        if let Some(second) = sold.get(1) {
            let today = self.today.clone();
            let record = returned(second, 1.0, "Wrong item", "Ordered a different model; the customer sends this one back.", &today);
            self.run(&today, Command::Save { kind: EntityKind::ReturnOrder, record });
        }

        // ── bank statement: most payments are confirmed, a few lines are open ──
        let mut pays: Vec<Payment> = self.db.payments.to_vec();
        pays.sort_by(|a, b| a.date.cmp(&b.date));
        let recent: Vec<Payment> = pays.into_iter().filter(|p| days_between(&p.date, &today) <= 75).collect();
        let n = recent.len();
        for (i, p) in recent.into_iter().enumerate() {
            if i + 3 >= n {
                break; // the newest payments are not on the statement yet
            }
            let (partner, doc) = match (p.invoice_id, p.bill_id) {
                (Some(inv), _) => {
                    let i = self.db.get::<Invoice>(inv).cloned().unwrap_or_default();
                    (i.customer_id.map(|c| self.db.title_of(EntityKind::Customer, c)).unwrap_or_default(), i.number)
                }
                (_, Some(b)) => {
                    let b = self.db.get::<Bill>(b).cloned().unwrap_or_default();
                    (b.vendor_id.map(|v| self.db.title_of(EntityKind::Vendor, v)).unwrap_or_default(), b.number)
                }
                // the only payments without a document so far are salaries
                _ => ("employees".into(), p.reference.clone()),
            };
            let incoming = p.direction == PaymentDirection::Incoming;
            let date = self.clamp(add_days(&p.date, 1));
            self.db.add(BankTransaction {
                date,
                description: format!("{} {partner}", if incoming { "Transfer from" } else { "Transfer to" }),
                reference: doc,
                amount: if incoming { p.amount } else { -p.amount },
                status: BankStatus::Matched,
                payment_id: Some(p.id),
                ..Default::default()
            });
        }
        let fee_date = self.d(1, 28);
        let fee_old = self.db.add(BankTransaction {
            date: fee_date.clone(),
            description: "Account maintenance fee".into(),
            reference: "FEE".into(),
            amount: -18.4,
            ..Default::default()
        });
        if let Some(acc) = self.acct_opt("6800") {
            self.run(&fee_date, Command::BookBank { id: fee_old, account_id: acc });
        }
        for (day, text, reference, amount) in [
            (self.d(0, 1), "Account maintenance fee", "FEE", -18.4),
            (self.d(0, 2), "Interest credit", "INT", 3.12),
            (self.d(0, 6), "Card payment · design software subscription", "CARD 4471", -59.0),
        ] {
            self.db.add(BankTransaction {
                date: day,
                description: text.into(),
                reference: reference.into(),
                amount,
                ..Default::default()
            });
        }

        // ── purchase requests ──
        let paul = user(&self.db, "paul");
        let lea = user(&self.db, "lea");
        let hannah = user(&self.db, "hannah");
        let led = self.line("LED-MOD", 300.0, 6.4);
        let probes = DocLine {
            source_line: None,
            product_id: None,
            description: "Oscilloscope probe set 200 MHz".into(),
            quantity: 2.0,
            unit_price: 240.0,
            discount_pct: 0.0,
            tax_rate: self.db.settings.default_tax_rate,
            ..Default::default()
        };
        for (who, lines, vendor, status, reason, back) in [
            (paul, vec![probes], None, ReqStatus::Submitted, "EMC pre-compliance testing for Aurora Pro v2", 2),
            (lea, vec![led.clone()], vendors.get(1).copied(), ReqStatus::Approved, "Spring production run", 4),
            (hannah, vec![self.line("PKG-BOX", 400.0, 1.4)], vendors.get(3).copied(), ReqStatus::Draft, "New gift box for the Mini lamp", 0),
        ] {
            let id = self.db.add(Requisition {
                requested_by: who,
                date: add_days(&today, -back),
                needed_by: add_days(&today, 21),
                vendor_id: vendor,
                status,
                reason: reason.into(),
                lines,
                decided_by: if status == ReqStatus::Approved { "hannah".into() } else { String::new() },
                ..Default::default()
            });
            let _ = id;
        }
        // A request for quotation, sent to three vendors; two have answered.
        crate::rfq::demo(&mut self.db, &today, vendors);

        // ── equipment and maintenance ──
        let equipment = [
            ("CNC press brake", "Metal forming", "Production hall A", 90u32, 80i64, EquipmentStatus::Operational),
            ("SMT pick-and-place line", "Electronics", "Production hall B", 60, 70, EquipmentStatus::Operational),
            ("Forklift #2", "Logistics", "Warehouse Berlin", 180, 40, EquipmentStatus::Operational),
            ("Air compressor", "Utilities", "Production hall A", 30, 20, EquipmentStatus::Operational),
            ("EMC test bench", "Laboratory", "Engineering lab", 120, 100, EquipmentStatus::Down),
        ];
        let mut eq_ids = Vec::new();
        for (name, cat, loc, interval, last, status) in equipment {
            let last_service = add_days(&today, -last);
            eq_ids.push(self.db.add(Equipment {
                name: name.into(),
                category: cat.into(),
                location: loc.into(),
                interval_days: interval,
                next_service: add_days(&last_service, interval as i64),
                last_service,
                status,
                ..Default::default()
            }));
        }
        let (planned, done_on) = (self.d(1, 14), self.d(1, 15));
        let fix = self.db.add(MaintenanceOrder {
            equipment_id: eq_ids.first().copied(),
            kind: MaintenanceKind::Corrective,
            priority: Priority::High,
            planned_date: planned,
            assigned_to: emp(6),
            cost: 420.0,
            description: "Hydraulic leak at the left cylinder".into(),
            resolution: "Replaced seal kit and topped up oil.".into(),
            ..Default::default()
        });
        self.run(&done_on, Command::CompleteMaintenance { id: fix });
        // completing it reset the press brake's service date; put the plan back
        if let Some(e) = eq_ids.first().and_then(|e| self.db.get_mut::<Equipment>(*e)) {
            e.last_service = add_days(&today, -80);
            e.next_service = add_days(&today, 10);
        }
        self.db.add(MaintenanceOrder {
            equipment_id: eq_ids.get(1).copied(),
            kind: MaintenanceKind::Preventive,
            priority: Priority::Medium,
            planned_date: add_days(&today, -10),
            assigned_to: emp(6),
            description: "Preventive service (60 days)".into(),
            ..Default::default()
        });
        self.db.add(MaintenanceOrder {
            equipment_id: eq_ids.get(4).copied(),
            kind: MaintenanceKind::Corrective,
            priority: Priority::Urgent,
            planned_date: add_days(&today, -2),
            assigned_to: emp(9),
            status: WoStatus::InProgress,
            description: "Signal generator does not power on".into(),
            ..Default::default()
        });

        // ── work centers and routings (see `production`) ──
        {
            use crate::production::{Routing, RoutingOperation, WorkCenter, WorkCenterEquipment};
            let centers = [
                ("WC-PRESS", "Metal forming", 2u32, 85.0, 45.0, 38.0, eq_ids.first().copied()),
                ("WC-SMT", "Electronics assembly", 1, 90.0, 60.0, 36.0, eq_ids.get(1).copied()),
                ("WC-ASSY", "Final assembly and test", 3, 95.0, 8.0, 34.0, None),
            ];
            let mut wc = Vec::new();
            for (code, name, machines, efficiency_pct, machine_rate, labor_rate, eq) in centers {
                wc.push(self.db.add(WorkCenter {
                    code: code.into(),
                    name: name.into(),
                    mon: 8.0,
                    tue: 8.0,
                    wed: 8.0,
                    thu: 8.0,
                    fri: 6.0,
                    machines,
                    efficiency_pct,
                    machine_rate,
                    labor_rate,
                    equipment: eq.map(|e| WorkCenterEquipment { equipment_id: Some(e) }).into_iter().collect(),
                    ..Default::default()
                }));
            }
            // (sequence, name, work center, setup min, run min per unit, yield %, skill, quality check)
            let lamp = [
                (10, "Bend arm and base", 0, 30.0, 4.0, 98.0, "Press operator", false),
                (20, "Mount LED module and driver", 1, 20.0, 6.0, 99.0, "SMT technician", false),
                (30, "Assemble, test and pack", 2, 10.0, 12.0, 100.0, "Assembler", true),
            ];
            let panel = [
                (10, "Cut and bend frame", 0, 45.0, 6.0, 97.0, "Press operator", false),
                (20, "Place LED strips", 1, 30.0, 15.0, 98.0, "SMT technician", true),
                (30, "Assemble, burn-in test and pack", 2, 15.0, 20.0, 100.0, "Assembler", true),
            ];
            for (sku, steps) in [("LAMP-PRO", lamp), ("PANEL-60", panel)] {
                let product_id = self.pid(sku);
                let operations = steps
                    .iter()
                    .map(|(sequence, name, center, setup, run, yield_pct, skill, check)| RoutingOperation {
                        sequence: *sequence,
                        name: name.to_string(),
                        work_center_id: wc.get(*center).copied(),
                        setup_minutes: *setup,
                        run_minutes: *run,
                        yield_pct: *yield_pct,
                        skill: skill.to_string(),
                        quality_check: *check,
                        ..Default::default()
                    })
                    .collect();
                let name = format!("Routing {}", self.db.products.iter().find(|p| p.sku == sku).map(|p| p.name.clone()).unwrap_or_default());
                self.db.add(Routing { name, product_id, revision: 1, operations, ..Default::default() });
            }
        }

        // ── quality inspections ──
        let po_of = |db: &Database, v: Option<Id>| db.purchase_orders.iter().rev().find(|p| p.vendor_id == v && p.status != PoStatus::Draft).map(|p| p.id);
        let wo_done = self.db.work_orders.iter().rev().find(|w| w.status == WoStatus::Done).map(|w| w.id);
        for (kind, po, wo, sku, sample, defects, status, notes, back) in [
            (InspectionKind::Incoming, po_of(&self.db, vendors.get(1).copied()), None, "LED-MOD", 50.0, 1.0, InspectionStatus::Passed, "One module with a bent pin, within tolerance.", 30),
            (InspectionKind::Incoming, po_of(&self.db, vendors.get(2).copied()), None, "DRV-24V", 20.0, 3.0, InspectionStatus::Failed, "Three drivers out of spec (ripple too high). Supplier informed.", 8),
            (InspectionKind::Final, None, wo_done, "LAMP-PRO", 10.0, 0.0, InspectionStatus::Passed, "Light output, colour temperature and finish OK.", 20),
            (InspectionKind::InProcess, None, None, "PANEL-60", 8.0, 0.0, InspectionStatus::Planned, "", 0),
        ] {
            let product_id = self.pid(sku);
            self.db.add(Inspection {
                date: add_days(&today, -back),
                kind,
                product_id,
                purchase_order_id: po,
                work_order_id: wo,
                inspector_id: emp(6),
                sample_size: sample,
                defects,
                status,
                notes: notes.into(),
                ..Default::default()
            });
        }

        // ── knowledge base ──
        let articles = [
            ("Panel flickers after a firmware update", "Troubleshooting", Some("PANEL-60"), "flicker firmware update panel dimming",
             "1. Check the firmware version in the app (Settings → Device).\n2. Versions 2.4.0 and older can flicker at low dimming levels.\n3. Install 2.4.1 or newer, then power-cycle the panel for 10 seconds."),
            ("Pairing the Smart bulb E27 with the app", "How-to", Some("BULB-E27"), "pairing bluetooth app bulb reset",
             "Switch the bulb off and on three times. It blinks twice when ready. In the app tap + and choose Smart bulb."),
            ("Resetting the Aurora Pro desk lamp", "How-to", Some("LAMP-PRO"), "reset lamp factory settings touch",
             "Hold the touch ring for 12 seconds until the light pulses white. The lamp restarts with factory settings."),
            ("Warranty and returns", "Policies", None, "warranty return refund damaged defective",
             "All products have a 3-year warranty. Damaged or wrong items can be returned within 30 days for a full credit."),
            ("Maximum load per track rail", "Installation", Some("TRACK-SYS"), "track rail load spots installation",
             "Each 2 m rail carries up to 8 spots or 3.5 kW. Use a second feed point for longer runs."),
        ];
        for (i, (title, cat, sku, keywords, body)) in articles.iter().enumerate() {
            let product_id = sku.and_then(|s| self.pid(s));
            self.db.add(Article {
                title: title.to_string(),
                category: cat.to_string(),
                product_id,
                status: if i == 4 { ArticleStatus::Draft } else { ArticleStatus::Published },
                keywords: keywords.to_string(),
                body: body.to_string(),
                ..Default::default()
            });
        }

        // ── quotas ──
        for (who, amount) in [(lukas, 150_000.0), (mia, 90_000.0)] {
            for q in 1..=4u32 {
                let _ = self.db.insert(Quota { user_id: who, year: year.clone(), quarter: q, amount, ..Default::default() });
            }
        }

        // ── performance reviews ──
        for (e_idx, r_idx, status, rating, goals) in [
            (2usize, 1usize, ReviewStatus::Completed, 4u32, "Grow the hotel segment; close 3 new accounts."),
            (4, 3, ReviewStatus::InProgress, 0, "Take over the monthly closing; automate bank reconciliation."),
            (6, 5, ReviewStatus::Planned, 0, "Cut set-up time on the press brake by 20 %."),
            (9, 8, ReviewStatus::Planned, 0, "Ship the USB-C PD driver; mentor the new engineer."),
        ] {
            self.db.add(Review {
                employee_id: emp(e_idx),
                reviewer_id: emp(r_idx),
                period: year.clone(),
                due_date: format!("{year}-12-20"),
                status,
                rating,
                goals: goals.into(),
                strengths: if rating > 0 { "Strong customer relationships and reliable forecasting.".into() } else { String::new() },
                improvements: if rating > 0 { "Document deals in the CRM as they happen.".into() } else { String::new() },
                ..Default::default()
            });
        }

        // ── comments ──
        let opp = self.db.opportunities.iter().find(|o| !o.stage.is_closed()).map(|o| o.id);
        let case = self.db.cases.first().map(|c| c.id);
        let mut notes: Vec<(EntityKind, Option<Id>, &str, &str)> = vec![
            (EntityKind::Customer, cust(0), "lukas", "Renewal talk planned for January — they want sensors on floors 7–12 too."),
            (EntityKind::Customer, cust(0), "emma", "Payment terms stay at 30 days; credit limit reviewed, no change."),
        ];
        notes.push((EntityKind::Opportunity, opp, "mia", "Their legal team is reviewing the frame agreement. Decision expected next week."));
        notes.push((EntityKind::Case, case, "nina", "Firmware 2.4.1 fixes the flicker. Sent the knowledge article to the customer."));
        for (i, (kind, rid, author, body)) in notes.into_iter().enumerate() {
            if let Some(record_id) = rid {
                self.db.add(Comment {
                    record_kind: kind,
                    record_id,
                    author: author.into(),
                    at: format!("{}T{:02}:15:00", add_days(&today, -(i as i64) - 1), 9 + i),
                    body: body.into(),
                    ..Default::default()
                });
            }
        }
    }
}
