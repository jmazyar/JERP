//! Fixed assets: depreciation limits and the register against the ledger.

use super::{amount, dsum, AreaReport, Finding, Ledger, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;

pub(super) const AREA: &str = "Fixed assets";

pub(super) fn check(db: &Database, ledger: &Ledger) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    for a in &db.assets {
        r.checked += 1;
        let depreciable = money::num(dsum([a.cost, -a.salvage_value.max(0.0)]));
        if a.accumulated_depreciation < 0.0 {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("{} has negative accumulated depreciation.", a.name))
                    .on(a)
                    .amounts(0.0, a.accumulated_depreciation)
                    .fix("Post a correcting journal entry between depreciation and accumulated depreciation (1590)."),
            );
        } else if money::cents(a.accumulated_depreciation) > money::cents(depreciable) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    AREA,
                    format!(
                        "{} is depreciated by {}, more than its depreciable value of {} (cost {} minus salvage value {}).",
                        a.name,
                        amount(a.accumulated_depreciation),
                        amount(depreciable),
                        amount(a.cost),
                        amount(a.salvage_value)
                    ),
                )
                .on(a)
                .values(format!("at most {}", amount(depreciable)), amount(a.accumulated_depreciation))
                .fix(format!(
                    "Post a correcting journal entry that takes back {} of depreciation (debit 1590, credit 6400).",
                    amount(a.accumulated_depreciation - depreciable)
                )),
            );
        }
        if a.cost <= 0.0 || a.salvage_value < 0.0 || a.salvage_value > a.cost {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("{} has an implausible cost ({}) or salvage value ({}).", a.name, amount(a.cost), amount(a.salvage_value)))
                    .on(a)
                    .fix("Correct the asset card; if the cost was booked wrongly, post a correcting journal entry to account 1500."),
            );
        }
        if a.accumulated_depreciation > 0.0 && a.last_depreciation_period.is_empty() {
            r.add(
                Finding::new(Severity::Info, AREA, format!("{} has depreciation but no record of the last depreciation run.", a.name))
                    .on(a)
                    .fix("Check that the next depreciation run does not charge months twice."),
            );
        }
    }

    // Register against the ledger, per account of the asset classes.
    // Purchases by hand are journal entries, so a difference is a warning.
    let in_use = || db.assets.iter().filter(|a| a.status != AssetStatus::Disposed);
    let mut costs: std::collections::BTreeMap<String, Vec<f64>> = std::collections::BTreeMap::new();
    let mut depreciation: std::collections::BTreeMap<String, Vec<f64>> = std::collections::BTreeMap::new();
    // The standard accounts are compared even without assets.
    let (asset, accumulated, _) = db.asset_class_codes("");
    costs.entry(asset).or_default();
    depreciation.entry(accumulated).or_default();
    for a in in_use() {
        let (asset, accumulated, _) = db.asset_class_codes(&a.asset_class);
        costs.entry(asset).or_default().push(a.cost);
        depreciation.entry(accumulated).or_default().push(a.accumulated_depreciation);
    }
    for (code, list) in costs {
        let Some(balance) = ledger.net_debit(&code) else { continue };
        r.checked += 1;
        let cost = money::num(dsum(list));
        if !money::same(cost, balance) {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("The asset register lists assets in use costing {} on account {code}, but the account shows {}.", amount(cost), amount(balance)),
                )
                .labelled(format!("Account {code}"))
                .amounts(cost, balance)
                .fix(format!("Book missing purchases or disposals with a journal entry to account {code}, or add the missing assets to the register (Capitalize on a bill line).")),
            );
        }
    }
    for (code, list) in depreciation {
        let Some(balance) = ledger.net_credit(&code) else { continue };
        r.checked += 1;
        let accumulated = money::num(dsum(list));
        if !money::same(accumulated, balance) {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("Accumulated depreciation of the assets in use is {}, but account {code} shows {}.", amount(accumulated), amount(balance)),
                )
                .labelled(format!("Account {code}"))
                .amounts(accumulated, balance)
                .fix(format!("Dispose of assets with Dispose on the asset, which takes their depreciation out; otherwise post a correcting journal entry to account {code}.")),
            );
        }
    }
    r
}
