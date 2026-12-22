//! Record lists that remember what a command changed.
//!
//! Each kind of record lives in a [`Table`]: it reads like a `Vec` (it
//! dereferences to one) and is cheap to copy (copies share the records until
//! one side changes them). While a command runs, every table keeps a journal
//! of how it was: its length and the old version of each record changed in
//! place, or, after any other change, the whole list as it was. Taking a
//! command back, validating it and storing it then cost what it changed, not
//! the size of the company.
//!
//! Records added with [`Table::push`] and changed through [`Table::at_mut`]
//! (as `Database::add` and `Database::get_mut` do) keep the journal small;
//! anything else done through `&mut Vec` copies the list once per command.
//! A table is never replaced while a command runs (its journal would go with
//! it): change it in place.

use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::db::Database;
use crate::model::*;
use crate::records::{with_type, Record};
use crate::store::kinds;

/// A list of records, with a journal while a command runs.
pub struct Table<T> {
    items: Arc<Vec<T>>,
    journal: Option<TableJournal<T>>,
}

/// How a table was before the running command.
pub(crate) enum TableJournal<T> {
    /// Only appended to and changed in place: the length before, and the
    /// records changed in place (by position) as they were.
    Records { len: usize, old: BTreeMap<usize, T> },
    /// The whole list as it was.
    Whole(Arc<Vec<T>>),
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Table { items: Arc::new(Vec::new()), journal: None }
    }
}

impl<T> From<Vec<T>> for Table<T> {
    fn from(v: Vec<T>) -> Self {
        Table { items: Arc::new(v), journal: None }
    }
}

impl<T> FromIterator<T> for Table<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

/// A copy shares the records (and has no journal).
impl<T> Clone for Table<T> {
    fn clone(&self) -> Self {
        Table { items: Arc::clone(&self.items), journal: None }
    }
}

impl<T: PartialEq> PartialEq for Table<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.items, &other.items) || self.items == other.items
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Table<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.items.fmt(f)
    }
}

impl<T: Serialize> Serialize for Table<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.items.serialize(s)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Table<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::deserialize(d).map(Table::from)
    }
}

impl<T> Deref for Table<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.items
    }
}

/// Any change through `&mut Vec` first keeps the whole list in the journal.
impl<T: Clone> DerefMut for Table<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        self.keep_whole();
        Arc::make_mut(&mut self.items)
    }
}

impl<'a, T> IntoIterator for &'a Table<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut Table<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.deref_mut().iter_mut()
    }
}

impl<T: Clone> Table<T> {
    /// Add a record at the end.
    pub fn push(&mut self, r: T) {
        Arc::make_mut(&mut self.items).push(r);
    }

    /// The record at position `i`, to change it in place.
    pub fn at_mut(&mut self, i: usize) -> &mut T {
        if let Some(TableJournal::Records { len, old }) = &mut self.journal {
            if i < *len {
                old.entry(i).or_insert_with(|| self.items[i].clone());
            }
        }
        &mut Arc::make_mut(&mut self.items)[i]
    }

    /// Change every record for which `wanted` is true; returns how many. Only
    /// those go into the journal (`iter_mut` keeps the whole list).
    pub fn update_where(&mut self, wanted: impl Fn(&T) -> bool, mut change: impl FnMut(&mut T)) -> usize {
        let at: Vec<usize> = self.items.iter().enumerate().filter(|(_, r)| wanted(r)).map(|(i, _)| i).collect();
        for &i in &at {
            change(self.at_mut(i));
        }
        at.len()
    }

    /// Keep only the records for which `keep` is true (asked once per record).
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let flags: Vec<bool> = self.items.iter().map(&mut keep).collect();
        if flags.iter().all(|k| *k) {
            return;
        }
        let mut flags = flags.into_iter();
        self.deref_mut().retain(|_| flags.next().unwrap_or(true));
    }

    /// Remove every record.
    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.deref_mut().clear();
        }
    }

    /// Whether `other` is this very list (a copy nobody changed since).
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.items, &other.items)
    }

    /// Start a journal (a command begins).
    pub(crate) fn begin(&mut self) {
        self.journal = Some(TableJournal::Records { len: self.items.len(), old: BTreeMap::new() });
    }

    /// From now on the journal keeps the whole list as it was.
    fn keep_whole(&mut self) {
        let whole = match &mut self.journal {
            None | Some(TableJournal::Whole(_)) => return,
            Some(TableJournal::Records { len, old }) if old.is_empty() && *len == self.items.len() => Arc::clone(&self.items),
            Some(TableJournal::Records { len, old }) => {
                let mut was = self.items[..*len].to_vec();
                for (i, r) in std::mem::take(old) {
                    was[i] = r;
                }
                Arc::new(was)
            }
        };
        self.journal = Some(TableJournal::Whole(whole));
    }

    /// Put back how the table was.
    pub(crate) fn restore(&mut self, j: TableJournal<T>) {
        self.journal = None;
        match j {
            TableJournal::Records { len, old } => {
                let items = Arc::make_mut(&mut self.items);
                items.truncate(len);
                for (i, r) in old {
                    items[i] = r;
                }
            }
            TableJournal::Whole(was) => self.items = was,
        }
    }
}

impl<T: Record> Table<T> {
    /// End the journal (the command is done): how the table was, if it
    /// changed at all.
    pub(crate) fn finish(&mut self) -> Option<TableJournal<T>> {
        let Some(j) = self.journal.take() else {
            // Replaced while the command ran: what it was is lost.
            debug_assert!(false, "the {} table was replaced during a command", T::FIELD);
            return None;
        };
        let new_ids = match &j {
            TableJournal::Records { len, old } if old.is_empty() && *len == self.items.len() => return None,
            TableJournal::Whole(was) if Arc::ptr_eq(was, &self.items) => return None,
            TableJournal::Records { old, .. } => old.iter().any(|(i, r)| r.id() != self.items[*i].id()),
            TableJournal::Whole(_) => false,
        };
        if !new_ids {
            return Some(j);
        }
        // A record whose id changed in place: compare the whole list.
        self.journal = Some(j);
        self.keep_whole();
        self.journal.take()
    }
}

/// Records that may differ from before: their positions now with the
/// version before (`None`: new), and the ids that are gone.
pub(crate) struct TableDiff<'a, T> {
    pub changed: Vec<(usize, Option<&'a T>)>,
    pub removed: Vec<Id>,
}

impl<'a, T> Default for TableDiff<'a, T> {
    fn default() -> Self {
        TableDiff { changed: Vec::new(), removed: Vec::new() }
    }
}

/// Compare two versions of a list. Records are matched by position while
/// the ids line up (the usual case: records changed in place or appended),
/// else by id.
pub(crate) fn diff_lists<'a, T: Record>(old: &'a [T], new: &[T]) -> TableDiff<'a, T> {
    let differ = differing(old, new);
    if new.len() >= old.len() && differ.iter().all(|&i| old[i].id() == new[i].id()) {
        let changed = differ.into_iter().map(|i| (i, Some(&old[i]))).chain((old.len()..new.len()).map(|i| (i, None))).collect();
        return TableDiff { changed, removed: Vec::new() };
    }
    let by_id: HashMap<Id, &T> = old.iter().map(|r| (r.id(), r)).collect();
    let now: HashSet<Id> = new.iter().map(|r| r.id()).collect();
    TableDiff {
        changed: new.iter().enumerate().map(|(i, r)| (i, by_id.get(&r.id()).copied())).collect(),
        removed: old.iter().map(|r| r.id()).filter(|id| !now.contains(id)).collect(),
    }
}

/// Positions (below the shorter length) where `old` and `new` differ. Long
/// lists are compared on several threads.
fn differing<T: PartialEq + Sync>(old: &[T], new: &[T]) -> Vec<usize> {
    let n = old.len().min(new.len());
    let scan = |from: usize, to: usize| (from..to).filter(|&i| old[i] != new[i]).collect::<Vec<usize>>();
    #[cfg(not(target_arch = "wasm32"))]
    {
        const PARALLEL_FROM: usize = 20_000;
        let threads = if n < PARALLEL_FROM { 1 } else { std::thread::available_parallelism().map_or(1, |t| t.get()).min(8) };
        if threads > 1 {
            let step = n.div_ceil(threads);
            return std::thread::scope(|s| {
                let parts: Vec<_> = (0..n).step_by(step).map(|from| s.spawn(move || scan(from, (from + step).min(n)))).collect();
                parts.into_iter().flat_map(|p| p.join().unwrap_or_else(|_| (0..n).collect())).collect()
            });
        }
    }
    scan(0, n)
}

/// Where the record with `id` is. Records are normally kept in id order (new
/// ones get the next id), so a binary search finds them; a list that is not in
/// order falls back to a scan.
pub(crate) fn position<T: Record>(list: &[T], id: Id) -> Option<usize> {
    list.binary_search_by_key(&id, |r| r.id()).ok().or_else(|| list.iter().position(|r| r.id() == id))
}

impl<T: Clone> TableJournal<T> {
    /// Take in the journal of changes made after this one ended (`later`):
    /// restoring then gives the table as it was before both.
    fn absorb(&mut self, later: TableJournal<T>) {
        let was = match (&mut *self, later) {
            // Already the whole list as it was before both.
            (TableJournal::Whole(_), _) => return,
            (TableJournal::Records { len, old }, TableJournal::Records { old: newer, .. }) => {
                // Records the first changes added go when it is restored anyway.
                for (i, r) in newer {
                    if i < *len {
                        old.entry(i).or_insert(r);
                    }
                }
                return;
            }
            (TableJournal::Records { len, old }, TableJournal::Whole(between)) => {
                let mut was = between[..(*len).min(between.len())].to_vec();
                for (i, r) in std::mem::take(old) {
                    if let Some(slot) = was.get_mut(i) {
                        *slot = r;
                    }
                }
                was
            }
        };
        *self = TableJournal::Whole(Arc::new(was));
    }
}

impl<T: Record> TableJournal<T> {
    /// What differs from `now`.
    fn diff<'a>(&'a self, now: &[T]) -> TableDiff<'a, T> {
        match self {
            TableJournal::Records { len, old } => TableDiff {
                changed: old.iter().map(|(i, r)| (*i, Some(r))).chain((*len..now.len()).map(|i| (i, None))).collect(),
                removed: Vec::new(),
            },
            TableJournal::Whole(was) => diff_lists(was, now),
        }
    }

    /// The record with `id` as it was.
    fn get<'a>(&'a self, now: &'a [T], id: Id) -> Option<&'a T> {
        match self {
            TableJournal::Records { len, old } => position(&now[..*len], id).map(|i| old.get(&i).unwrap_or(&now[i])),
            TableJournal::Whole(was) => position(was, id).map(|i| &was[i]),
        }
    }
}

/// How the data was before a command that changed it in place: the journals
/// of the tables it changed, and everything else.
pub(crate) struct Journal {
    tables: Vec<(EntityKind, Box<dyn Any + Send + Sync>)>,
    schema_version: u32,
    settings: Settings,
    next_ids: BTreeMap<String, Id>,
    /// What the workflow rules did (their log and notices).
    workflow_state: crate::workflows::WorkflowState,
}

impl Journal {
    /// Start journals on every table of `db` (a command begins). Everything
    /// but the tables and the audit log is small and simply copied.
    pub(crate) fn begin(db: &mut Database) -> Journal {
        for kind in kinds() {
            with_type!(kind, T => T::coll_mut(db).begin());
        }
        Journal {
            tables: Vec::new(),
            schema_version: db.schema_version,
            settings: db.settings.clone(),
            next_ids: db.next_ids.clone(),
            workflow_state: db.workflow_state.clone(),
        }
    }

    /// End the journals (the command is done) and keep those of the tables
    /// that changed.
    pub(crate) fn finish(mut self, db: &mut Database) -> Journal {
        for kind in kinds() {
            with_type!(kind, T => {
                if let Some(j) = T::coll_mut(db).finish() {
                    self.tables.push((kind, Box::new(j)));
                }
            });
        }
        self
    }

    /// Put `db` back as it was (the audit log is left alone).
    pub(crate) fn restore(self, db: &mut Database) {
        for (kind, j) in self.tables {
            with_type!(kind, T => {
                if let Ok(j) = j.downcast::<TableJournal<T>>() {
                    T::coll_mut(db).restore(*j);
                }
            });
        }
        db.schema_version = self.schema_version;
        db.settings = self.settings;
        db.next_ids = self.next_ids;
        db.workflow_state = self.workflow_state;
    }

    /// Take in the journal of changes made after this one ended (`later`,
    /// e.g. what a workflow rule did after the command), so that both are
    /// validated, stored and taken back as one.
    pub(crate) fn absorb(&mut self, later: Journal) {
        for (kind, j) in later.tables {
            with_type!(kind, T => {
                if let Ok(newer) = j.downcast::<TableJournal<T>>() {
                    match self.tables.iter().position(|(k, _)| *k == kind) {
                        Some(i) => {
                            if let Some(first) = self.tables[i].1.downcast_mut::<TableJournal<T>>() {
                                first.absorb(*newer);
                            }
                        }
                        None => self.tables.push((kind, newer)),
                    }
                }
            });
        }
    }

    fn table<T: Record>(&self) -> Option<&TableJournal<T>> {
        self.tables.iter().find(|(k, _)| *k == T::KIND).and_then(|(_, j)| j.downcast_ref())
    }
}

/// The data as it was before a command, from [`crate::db::Undo::before`].
pub struct Before(pub(crate) Was);

pub(crate) enum Was {
    /// All of it (commands that replace all data).
    All(Box<Database>),
    /// What changed in place.
    Changed(Box<Journal>),
}

impl Before {
    /// The company settings as they were.
    pub fn settings(&self) -> &Settings {
        match &self.0 {
            Was::All(db) => &db.settings,
            Was::Changed(j) => &j.settings,
        }
    }

    /// Read access to it, given the data now.
    pub(crate) fn view<'a>(&'a self, now: &'a Database) -> View<'a> {
        match &self.0 {
            Was::All(db) => View::all(db, now),
            Was::Changed(j) => View::changed(j, now),
        }
    }
}

/// Read access to the data before a command (as a whole, or through the
/// journals), next to the data `now`.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    now: &'a Database,
    was: Source<'a>,
}

#[derive(Clone, Copy)]
enum Source<'a> {
    All(&'a Database),
    Changed(&'a Journal),
}

impl<'a> View<'a> {
    /// `before` as a whole.
    pub(crate) fn all(before: &'a Database, now: &'a Database) -> Self {
        View { now, was: Source::All(before) }
    }

    pub(crate) fn changed(journal: &'a Journal, now: &'a Database) -> Self {
        View { now, was: Source::Changed(journal) }
    }

    pub(crate) fn settings(&self) -> &'a Settings {
        match self.was {
            Source::All(db) => &db.settings,
            Source::Changed(j) => &j.settings,
        }
    }

    /// Books closed up to this date, as they were.
    pub(crate) fn closed_until(&self) -> Option<chrono::NaiveDate> {
        crate::util::parse_date(&self.settings().books_closed_until)
    }

    /// The records of one kind that may differ now.
    pub(crate) fn diff<T: Record>(&self) -> TableDiff<'a, T> {
        match self.was {
            Source::All(db) if T::coll(db).same(T::coll(self.now)) => TableDiff::default(),
            Source::All(db) => diff_lists(T::coll(db), T::coll(self.now)),
            Source::Changed(j) => j.table::<T>().map(|t| t.diff(T::coll(self.now))).unwrap_or_default(),
        }
    }

    /// The record with `id` as it was.
    pub(crate) fn get<T: Record>(&self, id: Id) -> Option<&'a T> {
        match self.was {
            Source::All(db) => db.get::<T>(id),
            Source::Changed(j) => match j.table::<T>() {
                Some(t) => t.get(T::coll(self.now), id),
                None => self.now.get::<T>(id),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Customer;

    fn names(t: &Table<Customer>) -> Vec<String> {
        t.iter().map(|c| c.name.clone()).collect()
    }

    fn table() -> Table<Customer> {
        (1..=4).map(|id| Customer { id, name: format!("c{id}"), ..Default::default() }).collect()
    }

    #[test]
    fn update_where_journals_only_what_it_changes() {
        let mut t = table();
        t.begin();
        assert_eq!(t.update_where(|c| c.id > 2, |c| c.name.push('!')), 2);
        assert_eq!(names(&t), ["c1", "c2", "c3!", "c4!"]);
        let j = t.finish().unwrap();
        assert!(matches!(&j, TableJournal::Records { old, .. } if old.len() == 2));
        t.restore(j);
        assert!(t == table());
    }

    #[test]
    fn a_journal_restores_exactly_whatever_was_done() {
        type Change = fn(&mut Table<Customer>);
        let changes: [Change; 6] = [
            |t| t.at_mut(1).name = "x".into(),
            |t| t.push(Customer { id: 9, ..Default::default() }),
            |t| {
                t.at_mut(0).name = "y".into();
                t.push(Customer { id: 9, ..Default::default() });
                t.retain(|c| c.id != 3);
                t.at_mut(0).name = "z".into();
            },
            |t| t.reverse(),
            |t| t.clear(),
            |t| {
                t.at_mut(2).name = "x".into();
                t[3].name = "w".into();
            },
        ];
        for (n, change) in changes.iter().enumerate() {
            let mut t = table();
            let copy = t.clone();
            t.begin();
            change(&mut t);
            assert!(t != copy, "change {n}");
            assert_eq!(names(&copy), ["c1", "c2", "c3", "c4"], "a copy is not changed ({n})");
            let j = t.finish().unwrap();
            let d = j.diff(&t);
            assert!(!d.changed.is_empty() || !d.removed.is_empty(), "change {n}");
            t.restore(j);
            assert!(t == copy, "change {n}");
        }
        let mut t = table();
        t.begin();
        t.retain(|_| true);
        t.at_mut(1);
        assert!(t.finish().is_some_and(|j| j.diff(&t).changed.iter().all(|(i, o)| *o == Some(&t[*i]))), "nothing really changed");
    }

    #[test]
    fn two_journals_taken_in_as_one_restore_what_was_before_both() {
        type Change = fn(&mut Table<Customer>);
        let changes: [Change; 5] = [
            |t| t.at_mut(1).name = "x".into(),
            |t| t.push(Customer { id: 9, ..Default::default() }),
            |t| t.at_mut(0).name = "y".into(),
            |t| t.retain(|c| c.id != 3),
            |t| {
                t.at_mut(2).name = "w".into();
                t.push(Customer { id: 10, ..Default::default() });
            },
        ];
        for (a, first) in changes.iter().enumerate() {
            for (b, second) in changes.iter().enumerate() {
                let mut t = table();
                let copy = t.clone();
                t.begin();
                first(&mut t);
                let mut j = t.finish().expect("changed");
                t.begin();
                second(&mut t);
                if let Some(later) = t.finish() {
                    j.absorb(later);
                }
                t.restore(j);
                assert_eq!(names(&t), names(&copy), "changes {a} then {b}");
                assert!(t == copy, "changes {a} then {b}");
            }
        }
    }
}
