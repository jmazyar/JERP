//! Warehouse mode, the planning side: where to put goods away, which bins
//! to pick confirmed sales orders from (one order or a wave of several,
//! along the bins, first expiring lots first), and the packages of a
//! delivery. The commands that act on them are in [`crate::scanning`].
//!
//! Bins are free text on the stock moves: a bin is known once goods were
//! booked into it. They are walked in natural order (A-2 before A-10).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::model::*;
use crate::stock::{r4, EPS, QUARANTINE_BIN};

/// Why a bin is suggested for putting goods away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PutAwayReason {
    /// The product is there already.
    SameProduct,
    /// Products of the same category are there.
    SameCategory,
    /// A known bin that is empty now.
    EmptyBin,
    /// No bin: the warehouse's general area.
    NoBin,
}

/// Where to put a product away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PutAwaySuggestion {
    /// Empty: no bin.
    pub bin: String,
    pub reason: PutAwayReason,
}

/// Goods to take from one bin for one or more order lines.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickLine {
    /// Empty: goods without a bin (picked last).
    pub bin: String,
    pub product_id: Id,
    /// The lot or serial number to take (empty: untracked).
    pub lot: String,
    pub expiry_date: String,
    /// Stock units to take.
    pub quantity: f64,
    /// The order lines they are for.
    pub orders: Vec<PickFor>,
}

/// Part of a pick line for one order line, in stock units.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickFor {
    pub sales_order_id: Id,
    /// The position of the line on the order (from 0).
    pub order_line: u32,
    pub quantity: f64,
}

/// What cannot be picked of an order line: not enough stock out of
/// quarantine (in lots, for tracked products).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickShortage {
    pub sales_order_id: Id,
    pub order_line: u32,
    pub product_id: Id,
    /// Stock units still to deliver, and of them missing.
    pub needed: f64,
    pub missing: f64,
}

/// A pick list for one or several confirmed sales orders of a warehouse,
/// in the order of the bins.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickList {
    pub warehouse_id: Id,
    pub orders: Vec<Id>,
    pub lines: Vec<PickLine>,
    pub shortages: Vec<PickShortage>,
}

/// What was picked for an order line (warehouse mode: picking).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PickedLine {
    pub sales_order_id: Id,
    pub order_line: u32,
    pub product_id: Id,
    pub lot: String,
    pub bin: String,
    /// Stock units.
    pub quantity: f64,
}

/// A package of a delivery: its weight and size, and what it holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Package {
    /// Weight in kg.
    pub weight: f64,
    /// Length, width and height in cm (0: not measured).
    pub length: f64,
    pub width: f64,
    pub height: f64,
    pub contents: Vec<PackedItem>,
}

/// Goods of one line of the delivery in a package, in the line's unit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackedItem {
    /// The position of the line on the delivery (from 0).
    pub line: u32,
    pub quantity: f64,
}

/// The most packages one delivery has.
pub const MAX_PACKAGES: usize = 500;

/// Compare bin names as people read them: numbers by their value (A-2
/// before A-10), letters ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some(last) if last.0 == digit => last.1.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (x, y) = (chunks(a), chunks(b));
    for (p, q) in x.iter().zip(&y) {
        let o = if p.0 && q.0 {
            let (s, t) = (p.1.trim_start_matches('0'), q.1.trim_start_matches('0'));
            s.len().cmp(&t.len()).then_with(|| s.cmp(t))
        } else {
            p.1.to_lowercase().cmp(&q.1.to_lowercase())
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

/// The order bins are walked in: by name, goods without a bin last.
fn route_cmp(a: &str, b: &str) -> Ordering {
    a.is_empty().cmp(&b.is_empty()).then_with(|| natural_cmp(a, b))
}

/// The packages of a delivery against its lines: what they hold is on the
/// delivery, measures are not negative.
pub fn check_packages(lines: &[ShipLine], packages: &[Package]) -> Result<(), String> {
    if packages.len() > MAX_PACKAGES {
        return Err(format!("A delivery has {MAX_PACKAGES} packages at most"));
    }
    let mut packed = vec![0.0; lines.len()];
    for (n, p) in packages.iter().enumerate() {
        for x in [p.weight, p.length, p.width, p.height] {
            if !x.is_finite() || !(0.0..=1e6).contains(&x) {
                return Err(format!("Package {}: weight and size cannot be negative", n + 1));
            }
        }
        for c in &p.contents {
            let i = c.line as usize;
            if i >= lines.len() {
                return Err(format!("Package {}: holds a line that is not on the delivery", n + 1));
            }
            if !c.quantity.is_finite() || c.quantity <= 0.0 {
                return Err(format!("Package {}: enter a quantity above 0 for what it holds", n + 1));
            }
            packed[i] += c.quantity;
        }
    }
    for (i, (l, q)) in lines.iter().zip(&packed).enumerate() {
        if *q > l.quantity + EPS {
            return Err(format!("Line {}: {} packed, but {} are on the delivery", i + 1, r4(*q), r4(l.quantity)));
        }
    }
    Ok(())
}

impl Database {
    /// The bins of a warehouse goods were ever booked into, in natural
    /// order (quarantine left out).
    pub fn bins(&self, warehouse: Id) -> Vec<String> {
        let set: BTreeSet<&str> = self
            .stock_moves
            .iter()
            .filter(|m| m.warehouse_id == Some(warehouse) && !m.bin.is_empty() && m.bin != QUARANTINE_BIN)
            .map(|m| m.bin.as_str())
            .collect();
        let mut v: Vec<String> = set.into_iter().map(String::from).collect();
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }

    /// Where to put a product away in a warehouse: the bin that holds most
    /// of it already, else the emptiest bin with products of its category,
    /// else a known bin that is empty now, else no bin.
    pub fn suggest_bin(&self, product: Id, warehouse: Id) -> PutAwaySuggestion {
        let suggest = |bin: String, reason| PutAwaySuggestion { bin, reason };
        let rows: Vec<_> = self.lots(None, Some(warehouse)).into_iter().filter(|r| !r.bin.is_empty() && r.bin != QUARANTINE_BIN).collect();
        let mut by_bin: BTreeMap<&str, f64> = BTreeMap::new();
        for r in rows.iter().filter(|r| r.product_id == product) {
            *by_bin.entry(r.bin.as_str()).or_default() += r.quantity;
        }
        let most = by_bin.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| natural_cmp(b.0, a.0)));
        if let Some((bin, _)) = most {
            return suggest(bin.to_string(), PutAwayReason::SameProduct);
        }
        let category = self.get::<Product>(product).map(|p| p.category.trim().to_lowercase()).unwrap_or_default();
        if !category.is_empty() {
            let same = |id: Id| self.get::<Product>(id).is_some_and(|p| p.category.trim().to_lowercase() == category);
            let mut fill: BTreeMap<&str, f64> = BTreeMap::new();
            for r in &rows {
                *fill.entry(r.bin.as_str()).or_default() += r.quantity;
            }
            let bins: BTreeSet<&str> = rows.iter().filter(|r| same(r.product_id)).map(|r| r.bin.as_str()).collect();
            let emptiest = bins.into_iter().min_by(|a, b| {
                let (x, y) = (fill.get(a).copied().unwrap_or(0.0), fill.get(b).copied().unwrap_or(0.0));
                x.total_cmp(&y).then_with(|| natural_cmp(a, b))
            });
            if let Some(bin) = emptiest {
                return suggest(bin.to_string(), PutAwayReason::SameCategory);
            }
        }
        let used: BTreeSet<&str> = rows.iter().map(|r| r.bin.as_str()).collect();
        if let Some(bin) = self.bins(warehouse).into_iter().find(|b| !used.contains(b.as_str())) {
            return suggest(bin, PutAwayReason::EmptyBin);
        }
        suggest(String::new(), PutAwayReason::NoBin)
    }

    /// A pick list for confirmed sales orders shipped from `warehouse`:
    /// what is left to deliver of their goods, taken from the lots that
    /// expire first (lots without a date last), then along the bins, never
    /// from quarantine. Lines of the same bin, product and lot are picked
    /// once for all orders. What the stock does not cover is a shortage.
    pub fn pick_list(&self, orders: &[Id], warehouse: Id) -> Result<PickList, String> {
        if self.get::<Warehouse>(warehouse).is_none() {
            return Err("Choose the warehouse to pick in".into());
        }
        let mut ids: Vec<Id> = Vec::new();
        for id in orders {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
        if ids.is_empty() {
            return Err("Choose the orders to pick".into());
        }
        if ids.len() > 200 {
            return Err("Pick 200 orders at most at once".into());
        }
        let first = self.warehouses.first().map(|w| w.id);
        // What is left in each place, as the wave takes from it.
        let mut left: BTreeMap<Id, Vec<crate::stock::LotRow>> = BTreeMap::new();
        let mut taken: BTreeMap<(String, Id, String), PickLine> = BTreeMap::new();
        let mut shortages = Vec::new();
        for id in &ids {
            let so = self.get::<SalesOrder>(*id).ok_or("Sales order not found")?;
            if so.status != OrderStatus::Confirmed || so.back_order_closed {
                return Err(format!("{} is not waiting for delivery", so.number));
            }
            if so.warehouse_id.or(first) != Some(warehouse) {
                return Err(format!("{} ships from another warehouse", so.number));
            }
            let progress = self.so_progress(so);
            for (i, (l, p)) in so.lines.iter().zip(&progress).enumerate() {
                let Some(pid) = l.product_id.filter(|_| self.is_stocked(l.product_id)) else { continue };
                let need = r4(p.open() * l.factor());
                if need <= EPS {
                    continue;
                }
                let tracking = self.get::<Product>(pid).map(|p| p.tracking).unwrap_or_default();
                let rows = left.entry(pid).or_insert_with(|| {
                    let mut rows: Vec<_> = self
                        .lots(Some(pid), Some(warehouse))
                        .into_iter()
                        .filter(|r| r.bin != QUARANTINE_BIN && (tracking == Tracking::None || !r.lot.is_empty()))
                        .collect();
                    rows.sort_by(|a, b| {
                        (a.expiry_date.is_empty(), &a.expiry_date)
                            .cmp(&(b.expiry_date.is_empty(), &b.expiry_date))
                            .then_with(|| route_cmp(&a.bin, &b.bin))
                            .then_with(|| natural_cmp(&a.lot, &b.lot))
                    });
                    rows
                });
                let mut want = need;
                for r in rows.iter_mut() {
                    if want <= EPS {
                        break;
                    }
                    // Serial numbers go whole.
                    let take = if tracking == Tracking::Serial {
                        if r.quantity < 1.0 - EPS || want < 1.0 - EPS {
                            continue;
                        }
                        1.0
                    } else {
                        r.quantity.min(want)
                    };
                    if take <= EPS {
                        continue;
                    }
                    r.quantity = r4(r.quantity - take);
                    want = r4(want - take);
                    let line = taken.entry((r.bin.clone(), pid, r.lot.clone())).or_insert_with(|| PickLine {
                        bin: r.bin.clone(),
                        product_id: pid,
                        lot: r.lot.clone(),
                        expiry_date: r.expiry_date.clone(),
                        ..Default::default()
                    });
                    line.quantity = r4(line.quantity + take);
                    match line.orders.iter_mut().find(|o| o.sales_order_id == so.id && o.order_line == i as u32) {
                        Some(o) => o.quantity = r4(o.quantity + take),
                        None => line.orders.push(PickFor { sales_order_id: so.id, order_line: i as u32, quantity: take }),
                    }
                }
                if want > EPS {
                    shortages.push(PickShortage { sales_order_id: so.id, order_line: i as u32, product_id: pid, needed: need, missing: want });
                }
            }
        }
        let sku = |p: Id| self.get::<Product>(p).map(|p| p.sku.clone()).unwrap_or_default();
        let mut lines: Vec<PickLine> = taken.into_values().collect();
        lines.sort_by(|a, b| route_cmp(&a.bin, &b.bin).then_with(|| sku(a.product_id).cmp(&sku(b.product_id))).then_with(|| natural_cmp(&a.lot, &b.lot)));
        Ok(PickList { warehouse_id: warehouse, orders: ids, lines, shortages })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_sort_as_people_read_them() {
        let mut v = vec!["A-10", "a-2", "B-1", "A-2-03", "A-02"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["A-02", "a-2", "A-2-03", "A-10", "B-1"]);
        assert_eq!(route_cmp("", "A-1"), Ordering::Greater, "goods without a bin last");
    }

    #[test]
    fn packages_hold_what_is_on_the_delivery() {
        let lines = vec![ShipLine { quantity: 3.0, ..Default::default() }, ShipLine { quantity: 1.0, ..Default::default() }];
        let item = |line, quantity| PackedItem { line, quantity };
        let ok = vec![
            Package { weight: 2.5, contents: vec![item(0, 2.0)], ..Default::default() },
            Package { weight: 1.0, contents: vec![item(0, 1.0), item(1, 1.0)], ..Default::default() },
        ];
        assert!(check_packages(&lines, &ok).is_ok());
        let too_much = vec![Package { contents: vec![item(0, 2.0), item(0, 2.0)], ..Default::default() }];
        assert!(check_packages(&lines, &too_much).unwrap_err().contains("4 packed"));
        assert!(check_packages(&lines, &[Package { contents: vec![item(2, 1.0)], ..Default::default() }]).is_err());
        assert!(check_packages(&lines, &[Package { weight: -1.0, ..Default::default() }]).is_err());
        assert!(check_packages(&lines, &[Package { weight: f64::NAN, ..Default::default() }]).is_err());
    }
}
