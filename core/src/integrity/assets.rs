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

    // Register against the ledger. Purchases and disposals are booked by hand,
    // so a difference is a warning.
    let in_use = || db.assets.iter().filter(|a| a.status != AssetStatus::Disposed);
    r.checked += 2;
    let cost = money::num(dsum(in_use().map(|a| a.cost)));
    let accumulated = money::num(dsum(in_use().map(|a| a.accumulated_depreciation)));
    if let Some(balance) = ledger.net_debit("1500") {
        if !money::same(cost, balance) {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("The asset register lists assets in use costing {}, but the fixed assets account 1500 shows {}.", amount(cost), amount(balance)),
                )
                .labelled("Account 1500")
                .amounts(cost, balance)
                .fix("Book missing purchases or disposals with a journal entry to account 1500, or add the missing assets to the register."),
            );
        }
    }
    if let Some(balance) = ledger.net_credit("1590") {
        if !money::same(accumulated, balance) {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!(
                        "Accumulated depreciation of the assets in use is {}, but account 1590 shows {}.",
                        amount(accumulated),
                        amount(balance)
                    ),
                )
                .labelled("Account 1590")
                .amounts(accumulated, balance)
                .fix("For disposed assets, post a journal entry that removes their accumulated depreciation and cost; otherwise post a correcting journal entry to account 1590."),
            );
        }
    }
    r
}
