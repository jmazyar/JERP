//! Production routings, work centers, capacity planning and production costing.
//!
//! * A [`WorkCenter`] is where operations run: its hours per weekday, the
//!   machines or people working side by side, their efficiency, the hourly
//!   machine and labour rates, and the equipment whose breakdowns and
//!   services take capacity away. Days off of the company (the public
//!   holidays of its region and its own holidays, see [`crate::holidays`])
//!   have no capacity; half days have half.
//! * A [`Routing`] lists the operations that make a product (or one bill of
//!   materials): sequence, work center, setup time, run time per unit, the
//!   skill needed, yield, instructions and whether a quality check follows.
//!   A routing that work orders use is not changed: a new revision, valid
//!   from a date, replaces it (the history stays).
//! * A bill of materials has revisions too: a new revision (the same
//!   product and name) with a valid-from date replaces the ones before it
//!   for work orders that start from that day on. One that a started work
//!   order uses is not changed, so the order keeps the revision it started
//!   with. A bill of materials without a date replaces none (alternatives of
//!   the same product stay side by side).
//! * Starting a work order copies the operations of the routing valid then
//!   and fixes its standard cost. Standard cost: materials and run time are
//!   divided by the yield (more units are started to make the good ones),
//!   setup is once a lot and spread over the lot's good units (no yield
//!   division: a lost unit needs no second setup). Operators start
//!   operations and report their time and the good, scrapped and reworked quantities. Good units of
//!   the last operation go into stock at once (partial completion);
//!   scrapped units use up their materials.
//! * Costs run through work in progress (WIP): materials leave the inventory
//!   into WIP, time is absorbed into WIP at the work center's rates, finished
//!   goods leave WIP at their standard cost. Completing the order confirms
//!   what was not reported at standard and posts what is left in WIP
//!   (actual − standard) as the production variance. When no operation was
//!   reported at all, completing confirms everything at standard only when
//!   asked to explicitly (the screen asks first).
//! * [`forward_schedule`] plans operations from a start date through the
//!   finite capacity of the work centers, day by day;
//!   [`Database::capacity_board`] shows the planned load against what is
//!   available.
//!
//! Work orders made without a routing (and all data from before routings)
//! work as before: components out and the product in at their cost, in one
//! step, with no posting.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, Days, NaiveDate, Weekday};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::accounting::AccountRole;
use crate::custom_fields::CustomValues;
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money;
use crate::records::Hooks;
use crate::stock::r4;
use crate::util::{fmt_iso, parse_date, round2};

/// The source of the journal entries of production.
pub const PRODUCTION_SOURCE: &str = "Manufacturing";
/// How far ahead operations are planned (days).
pub const PLANNING_HORIZON_DAYS: u32 = 730;
/// Hours and quantities below this are nothing.
const EPS: f64 = 1e-6;
/// The largest time or quantity reported at once.
const MAX_REPORT: f64 = 1e9;

// ───────────────────────────── work centers ─────────────────────────────

/// A piece of equipment that belongs to a work center.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkCenterEquipment {
    pub equipment_id: Option<Id>,
}

/// Where operations run: a machine group, a line or a team.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkCenter {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: CustomValues,
    pub id: Id,
    pub code: String,
    pub name: String,
    /// Working hours of each weekday, Monday to Sunday.
    pub mon: f64,
    pub tue: f64,
    pub wed: f64,
    pub thu: f64,
    pub fri: f64,
    pub sat: f64,
    pub sun: f64,
    /// Machines or people working side by side (0 counts as 1).
    pub machines: u32,
    /// The share of the hours that is productive (0 counts as 100).
    pub efficiency_pct: f64,
    /// Cost of an hour of machine time.
    pub machine_rate: f64,
    /// Cost of an hour of labour.
    pub labor_rate: f64,
    /// Equipment of the work center: a breakdown (status Down or Retired)
    /// takes one machine away, and so does open maintenance on its day.
    pub equipment: Vec<WorkCenterEquipment>,
    pub notes: String,
}

impl WorkCenter {
    /// Working hours of a weekday (one machine, before efficiency).
    pub fn hours_on(&self, day: Weekday) -> f64 {
        match day {
            Weekday::Mon => self.mon,
            Weekday::Tue => self.tue,
            Weekday::Wed => self.wed,
            Weekday::Thu => self.thu,
            Weekday::Fri => self.fri,
            Weekday::Sat => self.sat,
            Weekday::Sun => self.sun,
        }
    }

    pub fn machine_count(&self) -> u32 {
        self.machines.max(1)
    }

    /// Efficiency as a factor (1.0 = 100 %).
    pub fn efficiency(&self) -> f64 {
        if self.efficiency_pct > 0.0 {
            self.efficiency_pct / 100.0
        } else {
            1.0
        }
    }

    /// Cost of an hour: machine and labour.
    pub fn hourly_rate(&self) -> f64 {
        self.machine_rate + self.labor_rate
    }
}

impl Hooks for WorkCenter {
    fn title(&self) -> String {
        if self.code.trim().is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.code, self.name)
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Name is required".into());
        }
        for h in [self.mon, self.tue, self.wed, self.thu, self.fri, self.sat, self.sun] {
            if !(0.0..=24.0).contains(&h) {
                return Err("Hours per day must be between 0 and 24".into());
            }
        }
        if self.machines == 0 {
            self.machines = 1;
        }
        if self.machines > 10_000 {
            return Err("Enter at most 10,000 machines or people working side by side".into());
        }
        if self.efficiency_pct == 0.0 {
            self.efficiency_pct = 100.0;
        }
        if !(1.0..=300.0).contains(&self.efficiency_pct) {
            return Err("Efficiency must be between 1 and 300 %".into());
        }
        if self.machine_rate < 0.0 || self.labor_rate < 0.0 {
            return Err("Rates cannot be negative".into());
        }
        let mut seen = HashSet::new();
        self.equipment.retain(|e| e.equipment_id.is_some_and(|id| seen.insert(id)));
        let code = self.code.trim().to_string();
        if !code.is_empty() && db.work_centers.iter().any(|w| w.id != self.id && w.code.trim().eq_ignore_ascii_case(&code)) {
            return Err(format!("Another work center has the code {code}"));
        }
        self.code = code;
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        if self.code.trim().is_empty() {
            self.code = format!("WC-{id:03}");
        }
    }
}

// ───────────────────────────── routings ─────────────────────────────

/// One step of a routing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutingOperation {
    /// The order of the operations (10, 20, 30 …).
    pub sequence: u32,
    pub name: String,
    pub work_center_id: Option<Id>,
    /// Minutes to set up, once per work order.
    pub setup_minutes: f64,
    /// Minutes per unit.
    pub run_minutes: f64,
    /// The skill the operator needs.
    pub skill: String,
    /// Good units out of 100 started (0 counts as 100).
    pub yield_pct: f64,
    /// A quality inspection is planned when the operation is done.
    pub quality_check: bool,
    pub instructions: String,
}

impl RoutingOperation {
    /// Yield as a factor (1.0 = everything good).
    pub fn yield_factor(&self) -> f64 {
        if self.yield_pct > 0.0 && self.yield_pct <= 100.0 {
            self.yield_pct / 100.0
        } else {
            1.0
        }
    }
}

/// The operations that make a product, in one revision.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: CustomValues,
    pub id: Id,
    pub name: String,
    /// The product it makes.
    pub product_id: Option<Id>,
    /// Only for this bill of materials (empty: for every one of the product).
    pub bom_id: Option<Id>,
    /// The engineering revision (given when empty: the next one).
    pub revision: u32,
    /// Used for work orders started from this day on (empty: always).
    pub valid_from: String,
    pub operations: Vec<RoutingOperation>,
    pub notes: String,
}

impl Routing {
    /// Do two routings stand for the same thing (product and bill of materials)?
    fn same_item(&self, other: &Routing) -> bool {
        self.product_id == other.product_id && self.bom_id == other.bom_id
    }
}

impl Hooks for Routing {
    fn title(&self) -> String {
        format!("{} · rev. {}", self.name, self.revision)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        if let Some(b) = self.bom_id {
            let made = db.get::<Bom>(b).ok_or("The bill of materials no longer exists")?.product_id;
            if self.product_id.is_some() && self.product_id != made {
                return Err("The bill of materials makes another product".into());
            }
            self.product_id = made;
        }
        let product = self.product_id.ok_or("Product is required")?;
        self.operations.retain(|o| !o.name.trim().is_empty() || o.work_center_id.is_some());
        if self.operations.is_empty() {
            return Err("Add at least one operation".into());
        }
        for (i, o) in self.operations.iter_mut().enumerate() {
            if o.sequence == 0 {
                o.sequence = (i as u32 + 1) * 10;
            }
            if o.name.trim().is_empty() {
                o.name = format!("Operation {}", o.sequence);
            }
            if o.work_center_id.is_none() {
                return Err(format!("{}: choose the work center it runs on", o.name));
            }
            if o.setup_minutes < 0.0 || o.run_minutes < 0.0 {
                return Err(format!("{}: times cannot be negative", o.name));
            }
            if o.yield_pct == 0.0 {
                o.yield_pct = 100.0;
            }
            if o.yield_pct <= 0.0 || o.yield_pct > 100.0 {
                return Err(format!("{}: the yield must be between 1 and 100 %", o.name));
            }
        }
        self.operations.sort_by_key(|o| o.sequence);
        if let Some(w) = self.operations.windows(2).find(|w| w[0].sequence == w[1].sequence) {
            return Err(format!("Two operations have the sequence {}", w[0].sequence));
        }
        let same: Vec<&Routing> = db.routings.iter().filter(|r| r.id != self.id && r.same_item(self)).collect();
        if self.revision == 0 {
            self.revision = same.iter().map(|r| r.revision).max().unwrap_or(0) + 1;
        }
        if same.iter().any(|r| r.revision == self.revision) {
            return Err(format!("Revision {} of this routing exists already", self.revision));
        }
        if self.name.trim().is_empty() {
            let p = db.get::<Product>(product).map(|p| p.name.clone()).unwrap_or_default();
            self.name = format!("Routing {p}");
        }
        // Engineering changes: what work orders were made by stays as it was.
        if let Some(old) = db.get::<Routing>(self.id) {
            let changed = old.operations != self.operations || !old.same_item(self) || old.revision != self.revision || old.valid_from != self.valid_from;
            if changed {
                if let Some(w) = db.work_orders.iter().find(|w| w.routing_id == Some(self.id) && !w.operations.is_empty()) {
                    return Err(format!(
                        "{} is in use on work order {}: make a new revision (New revision, with the date it is valid from) instead of changing it",
                        old.title(),
                        w.number
                    ));
                }
            }
        }
        Ok(())
    }
}

// ───────────────────────────── operations of work orders ─────────────────────────────

/// Where an operation of a work order stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum OpStatus {
    /// The operation before it has not given any good units yet.
    #[default]
    Waiting,
    Ready,
    Running,
    Done,
}

impl OpStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            OpStatus::Waiting => "Waiting",
            OpStatus::Ready => "Ready",
            OpStatus::Running => "Running",
            OpStatus::Done => "Done",
        }
    }
}

/// Time and quantities reported on an operation by an operator.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpEntry {
    pub date: String,
    /// The user who reported it (`auto`: confirmed at standard when the
    /// order was completed).
    pub by: String,
    pub setup_minutes: f64,
    pub run_minutes: f64,
    pub good: f64,
    pub scrap: f64,
    /// Units that go through the operation again (neither good nor scrap).
    pub rework: f64,
    /// The time at the work center's rates, absorbed into work in progress.
    pub cost: f64,
    pub note: String,
}

/// An operation of a work order, copied from its routing when it started.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WoOperation {
    pub step: RoutingOperation,
    pub status: OpStatus,
    /// Planned by [`forward_schedule`] (empty: not planned).
    pub start_date: String,
    pub end_date: String,
    pub entries: Vec<OpEntry>,
    /// The quality inspection planned when it was done.
    pub inspection_id: Option<Id>,
}

impl WoOperation {
    pub fn good(&self) -> f64 {
        r4(self.entries.iter().map(|e| e.good).sum::<f64>())
    }
    pub fn scrap(&self) -> f64 {
        r4(self.entries.iter().map(|e| e.scrap).sum::<f64>())
    }
    pub fn rework(&self) -> f64 {
        r4(self.entries.iter().map(|e| e.rework).sum::<f64>())
    }
    /// Units through the operation: good and scrapped.
    pub fn processed(&self) -> f64 {
        r4(self.good() + self.scrap())
    }
    /// Minutes reported (setup and run).
    pub fn minutes(&self) -> f64 {
        self.entries.iter().map(|e| e.setup_minutes + e.run_minutes).sum()
    }
    pub fn cost(&self) -> f64 {
        money::sum(self.entries.iter().map(|e| e.cost))
    }
}

/// What an operator reports on an operation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OperationReport {
    pub setup_minutes: f64,
    pub run_minutes: f64,
    pub good: f64,
    pub scrap: f64,
    pub rework: f64,
    /// The operation is done.
    pub finish: bool,
    pub note: String,
}

/// Planned units into each operation (yield of the ones after it included)
/// to make `quantity` good units.
fn planned_inputs<'a>(steps: impl Iterator<Item = &'a RoutingOperation>, quantity: f64) -> Vec<f64> {
    let yields: Vec<f64> = steps.map(RoutingOperation::yield_factor).collect();
    let mut out = vec![0.0; yields.len()];
    let mut need = quantity;
    for (i, y) in yields.iter().enumerate().rev() {
        need /= y;
        out[i] = need;
    }
    out
}

/// Ready: the first operation, and those after an operation with good units.
fn refresh_statuses(ops: &mut [WoOperation]) {
    let mut ready = true;
    for op in ops.iter_mut() {
        if !matches!(op.status, OpStatus::Running | OpStatus::Done) {
            op.status = if ready { OpStatus::Ready } else { OpStatus::Waiting };
        }
        ready = op.status == OpStatus::Done || op.good() > EPS;
    }
}

impl WorkOrder {
    /// Made by operations of a routing (started after routings came).
    pub fn is_routed(&self) -> bool {
        !self.operations.is_empty()
    }

    /// What is still to make: neither in stock nor scrapped.
    pub fn open_quantity(&self) -> f64 {
        (self.quantity - self.produced - self.scrapped).max(0.0)
    }

    /// What only production commands change stays as stored (`None`: a new
    /// order starts without any).
    pub(crate) fn keep_production(&mut self, old: Option<&WorkOrder>) {
        match old {
            Some(o) => {
                self.operations = o.operations.clone();
                self.produced = o.produced;
                self.scrapped = o.scrapped;
                self.standard_cost = o.standard_cost;
                self.standard_material = o.standard_material;
                // What its costs and operations were planned for.
                if o.is_routed() {
                    self.routing_id = o.routing_id;
                    self.bom_id = o.bom_id;
                    self.quantity = o.quantity;
                }
            }
            None => {
                self.operations.clear();
                self.produced = 0.0;
                self.scrapped = 0.0;
                self.standard_cost = 0.0;
                self.standard_material = 0.0;
            }
        }
    }
}

/// A routing chosen for a work order must make its product (a routing of
/// one bill of materials fits its other revisions too).
pub(crate) fn check_wo_routing(w: &WorkOrder, db: &Database) -> Result<(), String> {
    let Some(r) = w.routing_id.and_then(|r| db.get::<Routing>(r)) else { return Ok(()) };
    let bom = w.bom_id.and_then(|b| db.get::<Bom>(b));
    let fits = match r.bom_id {
        Some(b) => bom.is_some_and(|mine| db.get::<Bom>(b).is_some_and(|x| x.same_bom(mine))),
        None => bom.is_some_and(|b| b.product_id == r.product_id),
    };
    if fits {
        Ok(())
    } else {
        Err(format!("{} is not a routing of this bill of materials", r.title()))
    }
}

// ───────────────────────────── revisions of bills of materials ─────────────────────────────

impl Bom {
    /// Revisions of the same bill of materials: the same product and name.
    pub fn same_bom(&self, other: &Bom) -> bool {
        self.product_id == other.product_id && self.name.trim().eq_ignore_ascii_case(other.name.trim())
    }

    /// The revision as shown (data from before revisions counts as the first).
    pub fn rev(&self) -> u32 {
        self.revision.max(1)
    }
}

/// Revisions of a bill of materials (see [`Database::bom_for`]): numbered
/// within the same product and name, and one that a started work order uses
/// stays as it is (a new revision, valid from a date, replaces it).
pub(crate) fn check_bom_revision(b: &mut Bom, db: &Database) -> Result<(), String> {
    b.valid_from = b.valid_from.trim().to_string();
    if !b.valid_from.is_empty() && parse_date(&b.valid_from).is_none() {
        return Err("Valid from must be a date (YYYY-MM-DD)".into());
    }
    let same: Vec<&Bom> = db.boms.iter().filter(|o| o.id != b.id && o.same_bom(b)).collect();
    if b.revision == 0 {
        b.revision = same.iter().map(|o| o.rev()).max().unwrap_or(0) + 1;
    }
    if same.iter().any(|o| o.rev() == b.revision) {
        return Err(format!("Revision {} of this bill of materials exists already", b.revision));
    }
    // Engineering changes: a work order in progress keeps what it started with.
    if let Some(old) = db.get::<Bom>(b.id) {
        let changed = old.components != b.components
            || (old.quantity - b.quantity).abs() > EPS
            || old.product_id != b.product_id
            || old.revision != b.revision
            || old.valid_from != b.valid_from;
        if changed {
            if let Some(w) = db.work_orders.iter().find(|w| w.bom_id == Some(b.id) && w.status == WoStatus::InProgress) {
                return Err(format!(
                    "{} is in use on work order {}, which started with it: make a new revision (New revision, with the date it is valid from) instead of changing it",
                    old.title(),
                    w.number
                ));
            }
        }
    }
    Ok(())
}

/// The day a work order starts as far as revisions go: its planned date, or
/// today when that has passed.
fn start_day(wo: &WorkOrder, today: &str) -> String {
    if wo.planned_date.as_str() > today {
        wo.planned_date.clone()
    } else {
        today.to_string()
    }
}

// ───────────────────────────── commands ─────────────────────────────

/// The production commands (inside [`crate::db::Command::Production`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum ProductionAction {
    /// An operator starts an operation (its index in the work order).
    StartOperation { work_order_id: Id, operation: usize },
    /// Time and quantities of an operation; `finish`: it is done.
    ReportOperation {
        work_order_id: Id,
        operation: usize,
        #[serde(default)]
        report: OperationReport,
    },
    /// Plan the open work orders again against the work centers' capacity.
    Reschedule,
}

impl ProductionAction {
    pub fn label(&self) -> String {
        match self {
            ProductionAction::StartOperation { .. } => "Start operation",
            ProductionAction::ReportOperation { .. } => "Report operation",
            ProductionAction::Reschedule => "Plan production",
        }
        .into()
    }

    /// The record it works on (see [`crate::db::Command::target`]).
    pub fn target(&self) -> Option<(EntityKind, Id)> {
        match self {
            ProductionAction::StartOperation { work_order_id, .. } | ProductionAction::ReportOperation { work_order_id, .. } => {
                Some((EntityKind::WorkOrder, *work_order_id))
            }
            ProductionAction::Reschedule => None,
        }
    }

    /// Whether it moves stock or books money (and so needs a request id on a server).
    pub fn moves_stock(&self) -> bool {
        matches!(self, ProductionAction::ReportOperation { .. })
    }
}

// ───────────────────────────── scheduling ─────────────────────────────

/// The hours an operation needs on its work center.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OpLoad {
    pub center: Option<Id>,
    pub hours: f64,
}

/// When an operation is planned: `end` is `None` when the capacity within
/// the horizon was not enough.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Slot {
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
}

/// Forward scheduling with finite capacity: the operations one after the
/// other from `start`, each taking the earliest free hours of its work
/// center day by day (`capacity` minus what is `booked` already, which it
/// adds to). An operation may start on the day the one before ends. Once one
/// does not fit within `horizon_days`, the ones after it are not planned.
pub fn forward_schedule(
    start: NaiveDate,
    ops: &[OpLoad],
    capacity: impl Fn(Id, NaiveDate) -> f64,
    booked: &mut HashMap<(Id, NaiveDate), f64>,
    horizon_days: u32,
) -> Vec<Slot> {
    let last = start.checked_add_days(Days::new(u64::from(horizon_days))).unwrap_or(start);
    let mut day = start;
    let mut blocked = false;
    let mut out = Vec::with_capacity(ops.len());
    for op in ops {
        if blocked {
            out.push(Slot::default());
            continue;
        }
        let Some(center) = op.center.filter(|_| op.hours > EPS) else {
            out.push(Slot { start: Some(day), end: Some(day) });
            continue;
        };
        let mut left = op.hours;
        let mut first = None;
        let mut d = day;
        loop {
            let used = booked.get(&(center, d)).copied().unwrap_or(0.0);
            let free = capacity(center, d) - used;
            if free > EPS {
                let take = free.min(left);
                *booked.entry((center, d)).or_insert(0.0) += take;
                left -= take;
                if first.is_none() {
                    first = Some(d);
                }
            }
            if left <= EPS || d >= last {
                break;
            }
            match d.succ_opt() {
                Some(next) => d = next,
                None => break,
            }
        }
        if left > EPS {
            blocked = true;
            out.push(Slot { start: first, end: None });
        } else {
            out.push(Slot { start: first, end: Some(d) });
            day = d;
        }
    }
    out
}

/// The capacity of the work centers per day.
struct Capacity<'a> {
    centers: HashMap<Id, &'a WorkCenter>,
    /// Days off of the company: `true` for half days.
    off: BTreeMap<NaiveDate, bool>,
    /// Equipment out of order (down or retired).
    down: HashSet<Id>,
    /// Equipment with open maintenance planned on a day.
    service: HashSet<(Id, NaiveDate)>,
}

impl<'a> Capacity<'a> {
    fn new(db: &'a Database, from: NaiveDate, to: NaiveDate) -> Self {
        let region = db.settings.hr.holiday_region.trim().to_string();
        let off = db.holidays_between(&region, from, to).into_iter().map(|(d, (_, half))| (d, half)).collect();
        let down = db.equipment.iter().filter(|e| matches!(e.status, EquipmentStatus::Down | EquipmentStatus::Retired)).map(|e| e.id).collect();
        let service = db
            .maintenance_orders
            .iter()
            .filter(|m| matches!(m.status, WoStatus::Planned | WoStatus::InProgress))
            .filter_map(|m| Some((m.equipment_id?, parse_date(&m.planned_date)?)))
            .collect();
        Capacity { centers: db.work_centers.iter().map(|w| (w.id, w)).collect(), off, down, service }
    }

    /// Productive hours of a work center on a day.
    fn hours(&self, center: Id, day: NaiveDate) -> f64 {
        let Some(wc) = self.centers.get(&center) else { return 0.0 };
        let share = match self.off.get(&day) {
            Some(true) => 0.5,
            Some(false) => 0.0,
            None => 1.0,
        };
        if share == 0.0 {
            return 0.0;
        }
        let out = wc
            .equipment
            .iter()
            .filter_map(|e| e.equipment_id)
            .filter(|e| self.down.contains(e) || self.service.contains(&(*e, day)))
            .count();
        let machines = (wc.machine_count() as usize).saturating_sub(out) as f64;
        wc.hours_on(day.weekday()) * share * machines * wc.efficiency()
    }
}

/// An operation in the production plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlannedOp {
    /// Its index in the work order (or routing).
    pub index: usize,
    pub name: String,
    pub work_center_id: Option<Id>,
    pub hours: f64,
    /// `YYYY-MM-DD`; empty: not planned.
    pub start: String,
    pub end: String,
}

/// A work order in the production plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlannedOrder {
    pub work_order_id: Id,
    pub number: String,
    /// Started (its operations are its own) or still planned (the routing's).
    pub started: bool,
    pub ops: Vec<PlannedOp>,
}

impl PlannedOrder {
    /// Every remaining operation found its hours within the horizon.
    pub fn planned(&self) -> bool {
        self.ops.iter().all(|o| !o.end.is_empty())
    }
    /// The day the last operation ends (empty: not planned).
    pub fn end(&self) -> String {
        if self.planned() {
            self.ops.iter().map(|o| o.end.clone()).max().unwrap_or_default()
        } else {
            String::new()
        }
    }
}

/// A work order waiting to be planned: its operations (index, name and
/// load; no load: done).
struct ToPlan {
    start: NaiveDate,
    id: Id,
    number: String,
    started: bool,
    ops: Vec<(usize, String, Option<OpLoad>)>,
}

/// The open work orders planned against the capacity of the work centers.
#[derive(Debug, Clone, Default)]
pub struct ProductionPlan {
    pub orders: Vec<PlannedOrder>,
    /// Hours planned per work center and day.
    pub booked: HashMap<(Id, NaiveDate), f64>,
}

/// Planned and available hours of a work center on a day (or in a week).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadCell {
    /// The day, or the Monday of the week.
    pub date: String,
    pub available: f64,
    pub planned: f64,
}

impl LoadCell {
    /// Planned hours as a percentage of the available ones (`None`: nothing available).
    pub fn utilization(&self) -> Option<f64> {
        if self.available > EPS {
            Some(self.planned / self.available * 100.0)
        } else {
            None
        }
    }
}

/// The load of one work center.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CenterLoad {
    pub work_center_id: Id,
    pub name: String,
    pub cells: Vec<LoadCell>,
}

impl CenterLoad {
    pub fn total(&self) -> LoadCell {
        LoadCell {
            date: String::new(),
            available: self.cells.iter().map(|c| c.available).sum(),
            planned: self.cells.iter().map(|c| c.planned).sum(),
        }
    }
}

/// Work centers × days: hours planned against hours available.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CapacityBoard {
    pub days: Vec<String>,
    pub rows: Vec<CenterLoad>,
    pub orders: Vec<PlannedOrder>,
}

impl CapacityBoard {
    /// The same by week (each week from its Monday).
    pub fn weeks(&self) -> CapacityBoard {
        let monday = |d: &str| parse_date(d).map(|d| fmt_iso(d - chrono::Duration::days(i64::from(d.weekday().num_days_from_monday())))).unwrap_or_default();
        let mut days: Vec<String> = self.days.iter().map(|d| monday(d)).collect();
        days.dedup();
        let rows = self
            .rows
            .iter()
            .map(|r| {
                let mut cells: Vec<LoadCell> = days.iter().map(|d| LoadCell { date: d.clone(), ..Default::default() }).collect();
                for c in &r.cells {
                    let week = monday(&c.date);
                    if let Some(w) = cells.iter_mut().find(|w| w.date == week) {
                        w.available += c.available;
                        w.planned += c.planned;
                    }
                }
                CenterLoad { cells, ..r.clone() }
            })
            .collect();
        CapacityBoard { days, rows, orders: self.orders.clone() }
    }
}

/// A day as the board heads its column: `Mon 14 Dec` (empty: not a date).
pub fn short_day(date: &str) -> String {
    parse_date(date).map(|d| d.format("%a %d %b").to_string()).unwrap_or_default()
}

// ───────────────────────────── costing ─────────────────────────────

/// The standard cost of one good unit.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StdCost {
    /// Materials (the bill of materials at cost), yield losses included.
    pub material: f64,
    /// Setup (spread over the lot) and run time at the work centers' rates.
    pub conversion: f64,
    pub unit: f64,
}

/// Standard against actual cost of a work order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WoCosts {
    pub produced: f64,
    pub scrapped: f64,
    /// Standard cost of the good units made.
    pub standard_material: f64,
    pub standard_conversion: f64,
    pub standard_total: f64,
    /// Materials consumed (scrapped units included) and time at the rates.
    pub actual_material: f64,
    pub actual_conversion: f64,
    /// The part of the materials that went into scrapped units.
    pub scrap_cost: f64,
    pub actual_total: f64,
    /// Actual − standard (positive: it cost more than planned).
    pub variance: f64,
    /// Still in work in progress.
    pub wip: f64,
    /// Posted to the variance account when it was completed.
    pub posted_variance: f64,
}

// ───────────────────────────── the database ─────────────────────────────

impl Database {
    // ───────── routings and standard costs ─────────

    /// The routing a work order of this bill of materials uses when it starts
    /// on `date`: one of this bill of materials before one of its product,
    /// then the newest revision valid on that day.
    pub fn routing_for(&self, bom: &Bom, date: &str) -> Option<&Routing> {
        self.routings
            .iter()
            .filter(|r| !r.operations.is_empty())
            .filter(|r| match r.bom_id {
                // A routing of one revision fits the others too.
                Some(b) => b == bom.id || self.get::<Bom>(b).is_some_and(|x| x.same_bom(bom)),
                None => bom.product_id.is_some() && r.product_id == bom.product_id,
            })
            .filter(|r| r.valid_from.trim().is_empty() || r.valid_from.as_str() <= date)
            .max_by_key(|r| (r.bom_id.is_some(), r.revision, r.valid_from.clone(), r.id))
    }

    fn center_rate(&self, center: Option<Id>) -> f64 {
        center.and_then(|c| self.get::<WorkCenter>(c)).map_or(0.0, WorkCenter::hourly_rate)
    }

    /// Minutes at the work center's rates, to the cent.
    fn time_cost(&self, center: Option<Id>, minutes: f64) -> f64 {
        round2(minutes / 60.0 * self.center_rate(center))
    }

    /// The revision of `bom` a work order starting on `date` uses: the
    /// newest revision of it with a valid-from date up to that day, never an
    /// older one than `bom` itself.
    pub fn bom_for<'a>(&'a self, bom: &'a Bom, date: &str) -> &'a Bom {
        self.boms
            .iter()
            .filter(|b| b.same_bom(bom) && b.rev() > bom.rev() && !b.valid_from.is_empty() && b.valid_from.as_str() <= date)
            .max_by_key(|b| (b.rev(), b.id))
            .unwrap_or(bom)
    }

    /// The standard cost of a good unit made by `steps` from `bom`, in lots
    /// of `lot` good units. Lost units are made good by starting more: the
    /// materials go into the first operation and are divided by the yield
    /// of all operations, the run time of each operation by the yield of it
    /// and those after it (the units it processes, as [`planned_inputs`]
    /// plans them). Setup is once a lot whatever the yield, so it is spread
    /// over the lot's good units and not divided by a yield (the usual
    /// standard costing: a scrapped unit needs no second setup).
    pub fn standard_of(&self, bom: &Bom, steps: &[RoutingOperation], lot: f64) -> StdCost {
        let per = 1.0 / bom.quantity.max(0.0001);
        let material: f64 = bom
            .components
            .iter()
            .filter_map(|c| {
                let p = self.get::<Product>(c.product_id?)?;
                if p.kind == ProductKind::Service {
                    None
                } else {
                    Some(c.quantity * per * p.cost_price)
                }
            })
            .sum();
        // Units into each operation for one good unit.
        let inputs = planned_inputs(steps.iter(), 1.0);
        let run: f64 = steps.iter().zip(&inputs).map(|(s, input)| s.run_minutes / 60.0 * self.center_rate(s.work_center_id) * input).sum();
        let setup: f64 = steps.iter().map(|s| s.setup_minutes / 60.0 * self.center_rate(s.work_center_id)).sum();
        let material = material * inputs.first().copied().unwrap_or(1.0);
        let conversion = run + setup / lot.max(0.0001);
        StdCost { material, conversion, unit: material + conversion }
    }

    /// The standard cost of a unit by a routing (its lot: the quantity of
    /// the bill of materials).
    pub fn routing_cost(&self, routing: &Routing) -> Option<StdCost> {
        let bom = match routing.bom_id {
            Some(b) => self.get::<Bom>(b)?,
            None => self.boms.iter().find(|b| b.product_id.is_some() && b.product_id == routing.product_id)?,
        };
        Some(self.standard_of(bom, &routing.operations, bom.quantity))
    }

    /// The routing a work order uses: its own, or the one valid when it starts.
    fn wo_routing(&self, wo: &WorkOrder, today: &str) -> Option<Routing> {
        if let Some(r) = wo.routing_id {
            return self.get::<Routing>(r).filter(|r| !r.operations.is_empty()).cloned();
        }
        let bom = wo.bom_id.and_then(|b| self.get::<Bom>(b))?;
        let day = start_day(wo, today);
        // A planned order starts on the revision valid then.
        let bom = if wo.status == WoStatus::Planned { self.bom_for(bom, &day) } else { bom };
        self.routing_for(bom, &day).cloned()
    }

    /// A planned work order that starts takes the newest revision of its
    /// bill of materials valid that day; returns a note when it changed.
    fn take_bom_revision(&mut self, ctx: &Ctx, id: Id) -> String {
        let Some(wo) = self.get::<WorkOrder>(id) else { return String::new() };
        if wo.status != WoStatus::Planned {
            return String::new();
        }
        let Some(bom) = wo.bom_id.and_then(|b| self.get::<Bom>(b)) else { return String::new() };
        let newer = self.bom_for(bom, &start_day(wo, &ctx.today));
        if newer.id == bom.id {
            return String::new();
        }
        let (to, note) = (newer.id, format!(" · bill of materials {} (rev. {})", newer.name, newer.rev()));
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            w.bom_id = Some(to);
        }
        note
    }

    /// Would completing this work order confirm every operation at standard
    /// times because none was reported? (Its routing's, for a planned one.)
    /// Completing it then needs `at_standard` (see
    /// [`crate::db::Command::CompleteWorkOrder`]).
    pub fn completes_at_standard(&self, id: Id, today: &str) -> bool {
        let Some(wo) = self.get::<WorkOrder>(id) else { return false };
        match wo.status {
            WoStatus::Planned if !wo.is_routed() => self.wo_routing(wo, today).is_some(),
            WoStatus::Planned | WoStatus::InProgress => wo.is_routed() && wo.operations.iter().all(|o| o.entries.is_empty()),
            WoStatus::Done | WoStatus::Cancelled => false,
        }
    }

    // ───────── starting and completing work orders ─────────

    /// Start a work order: with a routing, its operations are copied, its
    /// standard cost fixed and its operations planned.
    pub(crate) fn start_work_order(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let revision = self.take_bom_revision(ctx, id);
        let mut out = self.start_wo(id)?;
        out.message.push_str(&revision);
        out.message.push_str(&self.release_operations(ctx, id)?);
        Ok(out)
    }

    fn release_operations(&mut self, ctx: &Ctx, id: Id) -> Result<String, String> {
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        if wo.is_routed() {
            return Ok(String::new());
        }
        let Some(routing) = self.wo_routing(&wo, &ctx.today) else { return Ok(String::new()) };
        let bom = wo.bom_id.and_then(|b| self.get::<Bom>(b)).cloned().ok_or("Bill of materials not found")?;
        let std = self.standard_of(&bom, &routing.operations, wo.quantity);
        let mut ops: Vec<WoOperation> = routing.operations.iter().map(|s| WoOperation { step: s.clone(), ..Default::default() }).collect();
        refresh_statuses(&mut ops);
        let n = ops.len();
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            w.routing_id = Some(routing.id);
            w.operations = ops;
            w.standard_cost = std.unit;
            w.standard_material = std.material;
        }
        self.store_plan(&ctx.today, Some(id));
        let end = self.get::<WorkOrder>(id).and_then(|w| w.operations.iter().map(|o| o.end_date.clone()).max()).unwrap_or_default();
        let when = if end.is_empty() { String::new() } else { format!(", planned to finish {end}") };
        Ok(format!(" · {n} operations from {}{when}", routing.title()))
    }

    /// Complete a work order. Without a routing as always; with one, what was
    /// not reported is confirmed at standard and the variance is posted.
    /// When no operation was reported at all, only with `at_standard`.
    pub(crate) fn complete_work_order(&mut self, ctx: &Ctx, id: Id, at_standard: bool) -> Result<Outcome, String> {
        if self.completes_at_standard(id, &ctx.today) && !at_standard {
            let number = self.get::<WorkOrder>(id).map(|w| w.number.clone()).unwrap_or_default();
            return Err(format!("No operations of {number} are reported: confirm that all of them ran at standard times, or report them first"));
        }
        self.take_bom_revision(ctx, id);
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        if wo.status == WoStatus::Planned && !wo.is_routed() && self.wo_routing(&wo, &ctx.today).is_some() {
            self.start_wo(id)?;
            self.release_operations(ctx, id)?;
        }
        if !self.get::<WorkOrder>(id).is_some_and(WorkOrder::is_routed) {
            return self.complete_wo(ctx, id);
        }
        self.complete_routed(ctx, id)
    }

    fn complete_routed(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        if wo.status != WoStatus::InProgress {
            return Err("This work order is closed".into());
        }
        let mut ops = wo.operations.clone();
        let last = ops.len().saturating_sub(1);
        let mut auto_cost = 0.0;
        let mut made = 0.0;
        let mut finished = Vec::new();
        let mut came: Option<f64> = None;
        for (i, op) in ops.iter_mut().enumerate() {
            if op.status != OpStatus::Done {
                let missing = r4(came.unwrap_or(wo.quantity) - op.processed());
                if missing > EPS {
                    let setup = if op.entries.is_empty() { op.step.setup_minutes } else { 0.0 };
                    let run = op.step.run_minutes * missing;
                    let cost = self.time_cost(op.step.work_center_id, setup + run);
                    auto_cost = money::add(auto_cost, cost);
                    op.entries.push(OpEntry {
                        date: ctx.today.clone(),
                        by: "auto".into(),
                        setup_minutes: setup,
                        run_minutes: run,
                        good: missing,
                        cost,
                        note: "Confirmed at standard when the order was completed".into(),
                        ..Default::default()
                    });
                    if i == last {
                        made = missing;
                    }
                }
                op.status = OpStatus::Done;
                finished.push(i);
            }
            came = Some(op.good());
        }
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            w.operations = ops;
            w.produced = r4(w.produced + made);
        }
        self.absorb(&ctx.today, &wo.number, "confirmed at standard", auto_cost)?;
        if made > EPS {
            self.post_production(ctx, id, 0.0, made)?;
        }
        let mut note = String::new();
        for i in finished {
            note.push_str(&self.plan_inspection(ctx, id, i)?);
        }
        let variance = self.close_wip(&ctx.today, &wo.number, "Production variance")?;
        let w = self.get_mut::<WorkOrder>(id).ok_or("Work order not found")?;
        w.status = WoStatus::Done;
        let produced = w.produced;
        let name = wo.bom_id.and_then(|b| self.get::<Bom>(b)).and_then(|b| b.product_id).map(|p| self.title_of(EntityKind::Product, p)).unwrap_or_default();
        let cur = self.settings.currency.clone();
        Ok(Outcome::new(
            format!("{} done: {} × {name} produced · variance {cur} {variance:.2}{note}", wo.number, crate::integrity::quantity(produced)),
            Some(EntityKind::WorkOrder),
            Some(id),
        ))
    }

    /// Cancelling a work order with a routing: what is in work in progress
    /// is written off as a variance. Goods already made stay in stock.
    pub(crate) fn cancel_routed_wo(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        if wo.status == WoStatus::Done {
            return Err("Completed work orders cannot be cancelled".into());
        }
        if wo.status == WoStatus::Cancelled {
            return Err("This work order is cancelled already".into());
        }
        let written_off = self.close_wip(&ctx.today, &wo.number, "Work in progress written off")?;
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            w.status = WoStatus::Cancelled;
        }
        let cur = self.settings.currency.clone();
        let note = if money::cents(written_off) != 0 { format!(" · {cur} {written_off:.2} of work in progress written off") } else { String::new() };
        Ok(Outcome::new(format!("{} cancelled{note}", wo.number), Some(EntityKind::WorkOrder), Some(id)))
    }

    // ───────── operators ─────────

    /// Carry out a production command.
    pub(crate) fn apply_production(&mut self, ctx: &Ctx, action: ProductionAction) -> Result<Outcome, String> {
        match action {
            ProductionAction::StartOperation { work_order_id, operation } => self.start_operation(work_order_id, operation),
            ProductionAction::ReportOperation { work_order_id, operation, report } => self.report_operation(ctx, work_order_id, operation, report),
            ProductionAction::Reschedule => {
                let n = self.store_plan(&ctx.today, None);
                Ok(Outcome::new(format!("{n} work orders planned against the capacity of the work centers"), None, None))
            }
        }
    }

    fn start_operation(&mut self, id: Id, index: usize) -> Result<Outcome, String> {
        let w = self.get_mut::<WorkOrder>(id).ok_or("Work order not found")?;
        if w.status != WoStatus::InProgress {
            return Err("Start the work order first".into());
        }
        let number = w.number.clone();
        let op = w.operations.get_mut(index).ok_or("This work order has no such operation")?;
        match op.status {
            OpStatus::Waiting => return Err(format!("{} waits for the operation before it", op.step.name)),
            OpStatus::Running => return Err(format!("{} is running already", op.step.name)),
            OpStatus::Done => return Err(format!("{} is done already", op.step.name)),
            OpStatus::Ready => op.status = OpStatus::Running,
        }
        Ok(Outcome::new(format!("{number} · {} started", op.step.name), Some(EntityKind::WorkOrder), Some(id)))
    }

    fn report_operation(&mut self, ctx: &Ctx, id: Id, index: usize, r: OperationReport) -> Result<Outcome, String> {
        for x in [r.setup_minutes, r.run_minutes, r.good, r.scrap, r.rework] {
            if !x.is_finite() || !(0.0..=MAX_REPORT).contains(&x) {
                return Err("Times and quantities must be zero or more".into());
            }
        }
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        if wo.status != WoStatus::InProgress {
            return Err("Start the work order first".into());
        }
        let op = wo.operations.get(index).cloned().ok_or("This work order has no such operation")?;
        match op.status {
            OpStatus::Done => return Err(format!("{} is done already", op.step.name)),
            OpStatus::Waiting => return Err(format!("{} waits for the operation before it", op.step.name)),
            OpStatus::Ready | OpStatus::Running => {}
        }
        if r.setup_minutes + r.run_minutes + r.good + r.scrap + r.rework <= 0.0 && !r.finish {
            return Err("Enter the time worked or the quantities".into());
        }
        let came = match index {
            0 => planned_inputs(wo.operations.iter().map(|o| &o.step), wo.quantity).first().copied().unwrap_or(wo.quantity),
            i => wo.operations[i - 1].good(),
        };
        if r.good + r.scrap > 0.0 && op.processed() + r.good + r.scrap > came + crate::validation::QTY_EPS {
            return Err(format!(
                "{} units have reached {} and {} are reported already",
                crate::integrity::quantity(r4(came)),
                op.step.name,
                crate::integrity::quantity(op.processed())
            ));
        }
        let last = index + 1 == wo.operations.len();
        let cost = self.time_cost(op.step.work_center_id, r.setup_minutes + r.run_minutes);
        let good = r4(r.good);
        let scrap = r4(r.scrap);
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            if let Some(o) = w.operations.get_mut(index) {
                o.entries.push(OpEntry {
                    date: ctx.today.clone(),
                    by: ctx.user.clone(),
                    setup_minutes: r.setup_minutes,
                    run_minutes: r.run_minutes,
                    good,
                    scrap,
                    rework: r4(r.rework),
                    cost,
                    note: r.note.trim().to_string(),
                });
                o.status = if r.finish { OpStatus::Done } else { OpStatus::Running };
            }
            refresh_statuses(&mut w.operations);
            w.scrapped = r4(w.scrapped + scrap);
            if last {
                w.produced = r4(w.produced + good);
            }
        }
        self.absorb(&ctx.today, &wo.number, &op.step.name, cost)?;
        let into_stock = if last { good } else { 0.0 };
        if scrap > EPS || into_stock > EPS {
            self.post_production(ctx, id, scrap, into_stock)?;
        }
        let mut msg = format!("{} · {}: reported", wo.number, op.step.name);
        if into_stock > EPS {
            msg.push_str(&format!(" · {} into stock", crate::integrity::quantity(into_stock)));
        }
        if scrap > EPS {
            msg.push_str(&format!(" · {} scrapped", crate::integrity::quantity(scrap)));
        }
        if r.finish {
            msg.push_str(" · done");
            msg.push_str(&self.plan_inspection(ctx, id, index)?);
        }
        Ok(Outcome::new(msg, Some(EntityKind::WorkOrder), Some(id)))
    }

    /// A quality inspection after an operation that asks for one.
    fn plan_inspection(&mut self, ctx: &Ctx, id: Id, index: usize) -> Result<String, String> {
        let Some(wo) = self.get::<WorkOrder>(id).cloned() else { return Ok(String::new()) };
        let Some(op) = wo.operations.get(index).filter(|o| o.step.quality_check && o.inspection_id.is_none()) else { return Ok(String::new()) };
        let product = wo.bom_id.and_then(|b| self.get::<Bom>(b)).and_then(|b| b.product_id);
        let kind = if index + 1 == wo.operations.len() { InspectionKind::Final } else { InspectionKind::InProcess };
        let qi = self.insert(Inspection {
            date: ctx.today.clone(),
            kind,
            product_id: product,
            work_order_id: Some(id),
            sample_size: op.good(),
            notes: format!("Check after {} of {}", op.step.name, wo.number),
            ..Default::default()
        })?;
        if let Some(o) = self.get_mut::<WorkOrder>(id).and_then(|w| w.operations.get_mut(index)) {
            o.inspection_id = Some(qi);
        }
        Ok(format!(" · inspection {} planned", self.title_of(EntityKind::Inspection, qi)))
    }

    // ───────── postings ─────────

    /// Time absorbed into work in progress.
    fn absorb(&mut self, date: &str, number: &str, what: &str, cost: f64) -> Result<(), String> {
        if money::cents(cost) == 0 {
            return Ok(());
        }
        let wip = self.role_acct(AccountRole::WorkInProgress)?;
        let absorbed = self.role_acct(AccountRole::ProductionAbsorbed)?;
        self.post_je(date, &format!("Production time {number} · {what}"), PRODUCTION_SOURCE, number, vec![(wip, cost, 0.0), (absorbed, 0.0, cost)])?;
        Ok(())
    }

    /// The value of the production and consumption moves of a work order,
    /// rounded the way the inventory check rounds them.
    fn production_value(&self, number: &str) -> f64 {
        let total = self
            .stock_moves
            .iter()
            .filter(|m| m.reference == number && m.product_id.is_some() && matches!(m.kind, MoveKind::Production | MoveKind::Consumption))
            .fold(Decimal::ZERO, |a, m| a + money::dec(m.quantity * m.unit_cost));
        money::num(money::round_dp(total, 2))
    }

    /// Materials of `scrap + good` units out of stock into work in progress,
    /// and `good` finished units into stock at standard cost.
    fn post_production(&mut self, ctx: &Ctx, id: Id, scrap: f64, good: f64) -> Result<(), String> {
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        let bom = wo.bom_id.and_then(|b| self.get::<Bom>(b)).cloned().ok_or("Bill of materials not found")?;
        let finished = bom.product_id.ok_or("The BOM has no finished product")?;
        if self.get::<Product>(finished).is_some_and(|p| p.kind == ProductKind::Service) {
            return Err(format!("{} is a service and cannot be produced into stock", self.title_of(EntityKind::Product, finished)));
        }
        let wh = self.warehouse_or_first(wo.warehouse_id)?;
        let factor = (scrap + good) / bom.quantity.max(0.0001);
        let parts: Vec<DocLine> = bom
            .components
            .iter()
            .map(|c| DocLine { product_id: c.product_id, quantity: c.quantity * factor, ..Default::default() })
            .collect();
        let need = self.stock_needs(&parts);
        self.ensure_stock(&need, wh)?;
        let before = self.production_value(&wo.number);
        let mut material = Decimal::ZERO;
        for (pid, qty) in need {
            let cost = self.get::<Product>(pid).map(|p| p.cost_price).unwrap_or(0.0);
            material += money::dec(qty * cost);
            self.add(StockMove {
                date: ctx.today.clone(),
                product_id: Some(pid),
                warehouse_id: Some(wh),
                quantity: -qty,
                unit_cost: cost,
                kind: MoveKind::Consumption,
                reference: wo.number.clone(),
                ..Default::default()
            });
        }
        if good > EPS {
            self.add(StockMove {
                date: ctx.today.clone(),
                product_id: Some(finished),
                warehouse_id: Some(wh),
                quantity: good,
                unit_cost: wo.standard_cost,
                kind: MoveKind::Production,
                reference: wo.number.clone(),
                ..Default::default()
            });
            self.average_in(finished, good, wo.standard_cost);
        }
        // The inventory account moves by exactly what the moves are worth
        // (rounded per work order, as the inventory check does); the cent
        // left over stays in work in progress and ends in the variance.
        let delta = money::add(self.production_value(&wo.number), -before);
        let material = money::num(money::round_dp(material, 2));
        let output = money::add(delta, material);
        let wip = self.role_acct(AccountRole::WorkInProgress)?;
        let inv = self.role_acct(AccountRole::Inventory)?;
        let mut lines = vec![(wip, material, 0.0), (inv, 0.0, material)];
        if output >= 0.0 {
            lines.extend([(inv, output, 0.0), (wip, 0.0, output)]);
        } else {
            lines.extend([(wip, -output, 0.0), (inv, 0.0, -output)]);
        }
        let memo = match (scrap > EPS, good > EPS) {
            (true, true) => format!("Production {}: materials issued, finished goods at standard, scrap", wo.number),
            (true, false) => format!("Production {}: materials of scrapped units", wo.number),
            _ => format!("Production {}: materials issued, finished goods at standard", wo.number),
        };
        self.post_je(&ctx.today, &memo, PRODUCTION_SOURCE, &wo.number, lines)?;
        Ok(())
    }

    /// Debits less credits on a role's account by the production entries of a work order.
    fn production_balance(&self, number: &str, role: AccountRole) -> f64 {
        let Ok(account) = self.acct(crate::accounting::role_info(role).standard) else { return 0.0 };
        let mut t = money::Total::default();
        for je in self.journal_entries.iter().filter(|j| j.counts() && j.source == PRODUCTION_SOURCE && j.reference == number) {
            for l in je.lines.iter().filter(|l| l.account_id == Some(account)) {
                t.push(l.debit);
                t.push(-l.credit);
            }
        }
        t.value()
    }

    /// The work in progress of a work order.
    pub fn wip_balance(&self, number: &str) -> f64 {
        self.production_balance(number, AccountRole::WorkInProgress)
    }

    /// Post what is left in work in progress to the variance account.
    fn close_wip(&mut self, date: &str, number: &str, memo: &str) -> Result<f64, String> {
        let left = round2(self.wip_balance(number));
        if money::cents(left) == 0 {
            return Ok(0.0);
        }
        let wip = self.role_acct(AccountRole::WorkInProgress)?;
        let variance = self.role_acct(AccountRole::ProductionVariance)?;
        let lines = if left > 0.0 { vec![(variance, left, 0.0), (wip, 0.0, left)] } else { vec![(wip, -left, 0.0), (variance, 0.0, -left)] };
        self.post_je(date, &format!("{memo} {number}"), PRODUCTION_SOURCE, number, lines)?;
        Ok(left)
    }

    /// Standard against actual cost of a work order.
    pub fn wo_costs(&self, id: Id) -> Option<WoCosts> {
        let wo = self.get::<WorkOrder>(id)?;
        let consumed = money::sum(
            self.stock_moves
                .iter()
                .filter(|m| m.reference == wo.number && m.kind == MoveKind::Consumption)
                .map(|m| -m.quantity * m.unit_cost),
        );
        let actual_material = round2(consumed);
        let actual_conversion = money::sum(wo.operations.iter().map(WoOperation::cost));
        let units = wo.produced + wo.scrapped;
        let scrap_cost = if units > EPS { round2(actual_material * wo.scrapped / units) } else { 0.0 };
        let standard_total = round2(wo.standard_cost * wo.produced);
        let standard_material = round2(wo.standard_material * wo.produced);
        let actual_total = money::add(actual_material, actual_conversion);
        Some(WoCosts {
            produced: wo.produced,
            scrapped: wo.scrapped,
            standard_material,
            standard_conversion: money::add(standard_total, -standard_material),
            standard_total,
            actual_material,
            actual_conversion,
            scrap_cost,
            actual_total,
            variance: money::add(actual_total, -standard_total),
            wip: round2(self.wip_balance(&wo.number)),
            posted_variance: round2(self.production_balance(&wo.number, AccountRole::ProductionVariance)),
        })
    }

    // ───────── planning ─────────

    /// The hours still to do of each operation of a started work order
    /// (`None`: done).
    fn remaining_loads(wo: &WorkOrder) -> Vec<Option<OpLoad>> {
        let inputs = planned_inputs(wo.operations.iter().map(|o| &o.step), wo.quantity);
        wo.operations
            .iter()
            .zip(inputs)
            .map(|(o, input)| {
                if o.status == OpStatus::Done {
                    return None;
                }
                let setup = if o.entries.is_empty() { o.step.setup_minutes } else { 0.0 };
                let run = o.step.run_minutes * (input - o.processed()).max(0.0);
                Some(OpLoad { center: o.step.work_center_id, hours: (setup + run) / 60.0 })
            })
            .collect()
    }

    /// The open work orders planned one after the other (by planned date)
    /// against the capacity of the work centers, from `today` on: the
    /// remaining operations of started orders and the routing of planned ones.
    pub fn production_plan(&self, today: &str) -> ProductionPlan {
        let Some(day) = parse_date(today) else { return ProductionPlan::default() };
        let mut todo: Vec<ToPlan> = Vec::new();
        for wo in self.work_orders.iter() {
            let start = parse_date(&wo.planned_date).filter(|d| *d > day).unwrap_or(day);
            let ops: Vec<(usize, String, Option<OpLoad>)> = match wo.status {
                WoStatus::InProgress if wo.is_routed() => {
                    let loads = Self::remaining_loads(wo);
                    wo.operations.iter().zip(loads).enumerate().map(|(i, (o, l))| (i, o.step.name.clone(), l)).collect()
                }
                WoStatus::Planned => {
                    let Some(r) = self.wo_routing(wo, &fmt_iso(start)) else { continue };
                    let inputs = planned_inputs(r.operations.iter(), wo.quantity);
                    r.operations
                        .iter()
                        .zip(inputs)
                        .enumerate()
                        .map(|(i, (s, input))| (i, s.name.clone(), Some(OpLoad { center: s.work_center_id, hours: (s.setup_minutes + s.run_minutes * input) / 60.0 })))
                        .collect()
                }
                _ => continue,
            };
            todo.push(ToPlan { start, id: wo.id, number: wo.number.clone(), started: wo.status == WoStatus::InProgress, ops });
        }
        todo.sort_by_key(|t| (t.start, t.id));
        let latest = todo.iter().map(|t| t.start).max().unwrap_or(day);
        let to = latest.checked_add_days(Days::new(u64::from(PLANNING_HORIZON_DAYS))).unwrap_or(latest);
        let to = to.min(day.checked_add_days(Days::new(3000)).unwrap_or(to));
        let cap = Capacity::new(self, day, to);
        let mut booked = HashMap::new();
        let mut orders = Vec::new();
        for t in todo {
            let loads: Vec<OpLoad> = t.ops.iter().filter_map(|(_, _, l)| *l).collect();
            let mut slots = forward_schedule(t.start, &loads, |c, d| cap.hours(c, d), &mut booked, PLANNING_HORIZON_DAYS).into_iter();
            let ops = t
                .ops
                .into_iter()
                .filter_map(|(index, name, load)| {
                    let load = load?;
                    let slot = slots.next().unwrap_or_default();
                    Some(PlannedOp {
                        index,
                        name,
                        work_center_id: load.center,
                        hours: load.hours,
                        start: slot.start.map(fmt_iso).unwrap_or_default(),
                        end: slot.end.map(fmt_iso).unwrap_or_default(),
                    })
                })
                .collect();
            orders.push(PlannedOrder { work_order_id: t.id, number: t.number, started: t.started, ops });
        }
        ProductionPlan { orders, booked }
    }

    /// Write the planned days into the operations of started work orders
    /// (one of them, or all); returns how many orders were planned.
    fn store_plan(&mut self, today: &str, only: Option<Id>) -> usize {
        let plan = self.production_plan(today);
        let mut n = 0;
        for o in plan.orders.iter().filter(|o| o.started && only.is_none_or(|id| id == o.work_order_id)) {
            let Some(w) = self.get_mut::<WorkOrder>(o.work_order_id) else { continue };
            for (i, op) in w.operations.iter_mut().enumerate() {
                let p = o.ops.iter().find(|p| p.index == i);
                op.start_date = p.map(|p| p.start.clone()).unwrap_or_default();
                op.end_date = p.filter(|p| !p.start.is_empty()).map(|p| p.end.clone()).unwrap_or_default();
            }
            n += 1;
        }
        n
    }

    /// The capacity board: per work center and day from `from`, the hours
    /// available and planned (see [`Database::production_plan`]).
    pub fn capacity_board(&self, today: &str, from: &str, days: u32) -> CapacityBoard {
        let (Some(first), plan) = (parse_date(from), self.production_plan(today)) else { return CapacityBoard::default() };
        let days = days.min(400);
        let last = first.checked_add_days(Days::new(u64::from(days.saturating_sub(1)))).unwrap_or(first);
        let cap = Capacity::new(self, first, last);
        let dates: Vec<NaiveDate> = first.iter_days().take(days as usize).collect();
        let mut centers: Vec<&WorkCenter> = self.work_centers.iter().collect();
        centers.sort_by(|a, b| a.code.cmp(&b.code).then(a.id.cmp(&b.id)));
        let rows = centers
            .into_iter()
            .map(|w| CenterLoad {
                work_center_id: w.id,
                name: w.title(),
                cells: dates
                    .iter()
                    .map(|d| LoadCell { date: fmt_iso(*d), available: cap.hours(w.id, *d), planned: plan.booked.get(&(w.id, *d)).copied().unwrap_or(0.0) })
                    .collect(),
            })
            .collect();
        CapacityBoard { days: dates.into_iter().map(fmt_iso).collect(), rows, orders: plan.orders }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-14"; // a Monday

    fn day(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    #[test]
    fn operations_take_the_earliest_free_hours_day_by_day() {
        // 8 hours on weekdays, nothing at weekends.
        let cap = |_: Id, d: NaiveDate| if d.weekday().num_days_from_monday() < 5 { 8.0 } else { 0.0 };
        let mut booked = HashMap::new();
        let ops = [OpLoad { center: Some(1), hours: 12.0 }, OpLoad { center: Some(2), hours: 2.0 }, OpLoad { center: Some(1), hours: 30.0 }];
        let slots = forward_schedule(day(TODAY), &ops, cap, &mut booked, 30);
        assert_eq!(slots[0], Slot { start: Some(day("2026-12-14")), end: Some(day("2026-12-15")) });
        // The next operation starts on the day the one before ends.
        assert_eq!(slots[1], Slot { start: Some(day("2026-12-15")), end: Some(day("2026-12-15")) });
        // 4 hours left on Tuesday, then Wednesday to Friday and Monday (the weekend has none).
        assert_eq!(slots[2], Slot { start: Some(day("2026-12-15")), end: Some(day("2026-12-21")) });
        assert_eq!(booked[&(1, day("2026-12-15"))], 8.0);
        assert!(!booked.contains_key(&(1, day("2026-12-19"))));

        // A second order finds the hours the first one took.
        let slots = forward_schedule(day(TODAY), &[OpLoad { center: Some(1), hours: 4.0 }], cap, &mut booked, 30);
        assert_eq!(slots[0], Slot { start: Some(day("2026-12-21")), end: Some(day("2026-12-21")) });
        assert!(booked.values().all(|h| *h <= 8.0 + 1e-9), "never more than the capacity");
    }

    #[test]
    fn what_does_not_fit_in_the_horizon_is_not_planned() {
        let mut booked = HashMap::new();
        let ops = [OpLoad { center: Some(1), hours: 100.0 }, OpLoad { center: Some(1), hours: 1.0 }, OpLoad { center: None, hours: 5.0 }];
        let slots = forward_schedule(day(TODAY), &ops, |_, _| 8.0, &mut booked, 5);
        assert_eq!(slots[0].start, Some(day(TODAY)));
        assert_eq!((slots[0].end, slots[1], slots[2]), (None, Slot::default(), Slot::default()));
        // No capacity at all: nothing is planned and the loop ends.
        let slots = forward_schedule(day(TODAY), &ops[1..2], |_, _| 0.0, &mut HashMap::new(), PLANNING_HORIZON_DAYS);
        assert_eq!(slots[0], Slot::default());
    }

    #[test]
    fn yield_raises_what_goes_into_the_first_operations() {
        let steps = [RoutingOperation { yield_pct: 50.0, ..Default::default() }, RoutingOperation { yield_pct: 80.0, ..Default::default() }];
        assert_eq!(planned_inputs(steps.iter(), 40.0), vec![100.0, 50.0]);
        assert_eq!(RoutingOperation::default().yield_factor(), 1.0);
    }

    #[test]
    fn capacity_counts_holidays_machines_efficiency_and_breakdowns() {
        let mut db = Database::fresh(TODAY);
        let press = db.add(Equipment { name: "Press".into(), ..Default::default() });
        let wc = db.add(WorkCenter {
            name: "Pressing".into(),
            mon: 8.0,
            tue: 8.0,
            machines: 2,
            efficiency_pct: 50.0,
            equipment: vec![WorkCenterEquipment { equipment_id: Some(press) }],
            ..Default::default()
        });
        db.add(Holiday { date: "2026-12-15".into(), name: "Company day".into(), half_day: true, ..Default::default() });
        let cap = Capacity::new(&db, day(TODAY), day("2026-12-31"));
        assert_eq!(cap.hours(wc, day("2026-12-14")), 8.0, "2 machines × 8 h × 50 %");
        assert_eq!(cap.hours(wc, day("2026-12-15")), 4.0, "half a day");
        assert_eq!(cap.hours(wc, day("2026-12-16")), 0.0, "no hours on Wednesdays");
        db.add(MaintenanceOrder { equipment_id: Some(press), planned_date: "2026-12-21".into(), ..Default::default() });
        let cap = Capacity::new(&db, day(TODAY), day("2026-12-31"));
        assert_eq!(cap.hours(wc, day("2026-12-21")), 4.0, "one machine is serviced");
        assert_eq!(cap.hours(wc, day("2026-12-28")), 8.0);
        db.get_mut::<Equipment>(press).unwrap().status = EquipmentStatus::Down;
        let cap = Capacity::new(&db, day(TODAY), day("2026-12-31"));
        assert_eq!(cap.hours(wc, day("2026-12-28")), 4.0, "broken down");
    }

    #[test]
    fn the_board_by_week_adds_up_the_days() {
        let cell = |d: &str, a: f64, p: f64| LoadCell { date: d.into(), available: a, planned: p };
        let board = CapacityBoard {
            days: vec!["2026-12-20".into(), "2026-12-21".into(), "2026-12-22".into()],
            rows: vec![CenterLoad { work_center_id: 1, name: "A".into(), cells: vec![cell("2026-12-20", 0.0, 0.0), cell("2026-12-21", 8.0, 6.0), cell("2026-12-22", 8.0, 2.0)] }],
            orders: Vec::new(),
        };
        let weeks = board.weeks();
        assert_eq!(weeks.days, vec!["2026-12-14".to_string(), "2026-12-21".to_string()]);
        assert_eq!(weeks.rows[0].cells[1], cell("2026-12-21", 16.0, 8.0));
        assert_eq!(weeks.rows[0].cells[1].utilization(), Some(50.0));
        assert_eq!(weeks.rows[0].cells[0].utilization(), None);
    }
}
