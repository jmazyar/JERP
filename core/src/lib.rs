//! # jerp-core
//!
//! The heart of JERP. Everything that is *business* lives here, in plain Rust,
//! with no UI and no I/O:
//!
//! * [`model`]   – all entities (customers, invoices, employees, candidates …)
//! * [`records`] – validation and workflow guards for each entity
//! * [`db`]      – the [`Database`] aggregate, the command processor and
//!   reading data files
//! * [`validation`] – the rules every write must pass; [`integrity`] – a
//!   full health check of the books and records
//! * [`table`]   – record lists that journal what a command changed, so it
//!   can be validated, stored ([`store`]) and taken back cheaply
//! * [`finance`], [`sales`], [`supply`], [`people`], [`hiring`] – the
//!   workflows of each business area (posting, order to cash, purchasing and
//!   manufacturing, payroll, recruiting)
//! * [`payroll`] – payroll by the rules of a country, templates and payment
//!   files; [`payroll_import`] reads the results of a payroll provider
//! * [`money`]   – exact decimal arithmetic and rounding for amounts
//! * [`store`]   – saving the data as individual records (SQLite on desktop);
//!   [`sync`] – sending a screen only what changed
//! * [`util`]    – ISO dates and accounting periods
//! * [`reports`] – financial statements, aging, KPIs, stock levels
//! * [`crm`]     – lead conversion, quotes from opportunities, forecasts
//!   and service cases
//! * [`ops`]     – bank reconciliation, dunning, budgets, VAT, price lists,
//!   returns, contracts, requisitions, MRP, maintenance, project billing
//! * [`import`]  – bringing master data and opening balances over from a
//!   previous system (CSV files)
//! * [`files`]   – documents attached to records: checking uploaded files,
//!   who may see them, and which stored contents a command released
//! * [`schema`]  – field metadata used to render generic forms and tables
//! * [`seed`]    – realistic demo data
//! * [`auth`]    – password hashing, role based access control and the
//!   data each role may see
//!
//! The same crate is compiled natively (inside the Tauri backend) and to
//! WebAssembly (inside the browser build), so every platform runs the exact
//! same rules.

pub mod auth;
pub mod crm;
pub mod db;
pub mod files;
pub mod finance;
pub mod hiring;
pub mod import;
pub mod integrity;
pub mod model;
pub mod money;
pub mod ops;
pub mod payroll;
pub mod payroll_import;
pub mod people;
pub mod records;
pub mod reports;
pub mod sales;
pub mod schema;
pub mod seed;
pub mod store;
pub mod supply;
pub mod sync;
pub mod table;
pub mod util;
pub mod validation;

pub use auth::*;
pub use crm::*;
pub use db::*;
pub use files::{FileLimits, NewFile};
pub use hiring::*;
pub use import::{read_csv, CellType, ColumnMatch, CsvTable, ImportColumn, ImportKind, ImportReport, RowAction, RowResult, MAX_IMPORT_ROWS, OPENING_ACCOUNT};
pub use model::*;
pub use ops::*;
pub use payroll::{iban, payroll_templates, PayrollRun, SalaryTransfer};
pub use payroll_import::{PayrollFile, PayrollInput, PayrollLine};
pub use records::{Hooks, Record};
pub use reports::*;
pub use schema::*;
pub use sync::{Delta, SyncResult};
pub use integrity::{AreaReport, Finding, IntegrityReport, Severity};
