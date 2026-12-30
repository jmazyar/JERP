//! Context actions offered in the record drawer (Confirm, Deliver, Post …).

use jerp_core::money::SumExact;
use jerp_core::{Command, Database, EntityKind, Id, Module, PaymentDirection, Role, User};
use serde_json::{json, Value};

use crate::entity::{vid, vnum, vstr};
use crate::fmt;
use crate::state::{can_change, can_edit_as};

#[derive(Clone)]
pub enum ActKind {
    Run(Command),
    Confirm { cmd: Command, title: String, message: String, confirm: String },
    Payment { direction: PaymentDirection, doc_id: Id, number: String, amount: f64 },
    Password { user_id: Id, name: String },
    Print { kind: EntityKind, id: Id },
    Payslip(Id),
    Open { kind: EntityKind, id: Id },
    New { kind: EntityKind, prefill: Value },
    /// Compose a templated e-mail to a candidate.
    Email { candidate: Id },
    /// Disqualify a candidate with a reason.
    Reject { candidate: Id, name: String },
    /// The interviewer's scorecard and recommendation.
    Feedback { interview: Id },
    /// E-mail a document with its printable page.
    SendDocument { doc: jerp_core::DocMail, id: Id },
}

#[derive(Clone)]
pub struct Act {
    pub label: &'static str,
    pub icon: &'static str,
    pub primary: bool,
    pub kind: ActKind,
}

fn act(label: &'static str, icon: &'static str, primary: bool, kind: ActKind) -> Act {
    Act { label, icon, primary, kind }
}

fn run(label: &'static str, icon: &'static str, primary: bool, cmd: Command) -> Act {
    act(label, icon, primary, ActKind::Run(cmd))
}

fn confirm(label: &'static str, icon: &'static str, cmd: Command, message: &str) -> Act {
    act(
        label,
        icon,
        false,
        ActKind::Confirm { cmd, title: format!("{label}?"), message: message.to_string(), confirm: label.to_string() },
    )
}

/// Would the engine let this user do it? (same rules as the engine; opening a
/// record or a form needs access to its page)
fn allowed(act: &ActKind, user: &User, d: &Database) -> bool {
    let role = user.role;
    match act {
        ActKind::Run(cmd) | ActKind::Confirm { cmd, .. } => match cmd {
            Command::Save { kind, .. } | Command::Delete { kind, .. } => can_edit_as(user, d, *kind),
            _ => cmd.module().is_none_or(|m| role.can(m) && d.module_on(m)),
        },
        ActKind::Payment { .. } => role.can(Module::Finance),
        ActKind::Password { user_id, .. } => role == Role::Admin || user.id == *user_id,
        ActKind::Print { .. } | ActKind::Payslip(_) => true,
        ActKind::Open { kind, .. } => d.user_sees(user, *kind),
        ActKind::New { kind, prefill } => match kind {
            // For another employee: only who manages people.
            EntityKind::LeaveRequest | EntityKind::ExpenseClaim => can_change(user, d, *kind, prefill),
            _ => can_edit_as(user, d, *kind),
        },
        ActKind::Email { .. } | ActKind::Reject { .. } => role.can(Module::Recruiting) && d.module_on(Module::Recruiting),
        // Offered only to who may (see `for_record`).
        ActKind::Feedback { .. } => true,
        ActKind::SendDocument { doc, .. } => role.can(doc.module()) && d.module_on(doc.module()),
    }
}

/// Labels for capitalizing the lines of a bill.
const CAPITALIZE: [&str; 9] = [
    "Capitalize line 1",
    "Capitalize line 2",
    "Capitalize line 3",
    "Capitalize line 4",
    "Capitalize line 5",
    "Capitalize line 6",
    "Capitalize line 7",
    "Capitalize line 8",
    "Capitalize line 9",
];

/// Payments with the early-payment discount, write-offs, reversed payments,
/// fixed assets from bills and their disposal.
fn finance_actions(kind: EntityKind, v: &Value, d: &Database, status: &str, id: Id, a: &mut Vec<Act>) {
    use jerp_core::FinanceAction as F;
    use EntityKind as E;
    let today = crate::api::today();
    let finance = |action: F| Command::Finance { action };
    match kind {
        E::Invoice | E::Bill if matches!(status, "Posted" | "Partial") => {
            let incoming = kind == E::Invoice;
            let (open, discount) = if incoming {
                d.get::<jerp_core::Invoice>(id).map(|i| (i.open_amount(), Database::invoice_discount(i, &today))).unwrap_or_default()
            } else {
                d.get::<jerp_core::Bill>(id).map(|b| (b.open_amount(), Database::bill_discount(b, &today))).unwrap_or_default()
            };
            if discount > 0.0 && discount < open {
                let pay = ((open - discount) * 100.0).round() / 100.0;
                let (invoice_id, bill_id) = if incoming { (Some(id), None) } else { (None, Some(id)) };
                a.push(confirm(
                    "Pay less discount",
                    "wallet",
                    finance(F::PayDocument { invoice_id, bill_id, amount: pay, date: today.clone(), bank_account: String::new(), reference: String::new(), rest: jerp_core::ItemRest::Discount, amount_company: 0.0 }),
                    &format!("{} is paid today from the default bank account, and the early-payment discount of {} is booked with its VAT corrected.", fmt::num(pay), fmt::num(discount)),
                ));
            }
            let partly_paid = incoming && d.get::<jerp_core::Invoice>(id).is_some_and(|i| open < i.total() - 0.005);
            if partly_paid {
                a.push(confirm(
                    "Write off the rest",
                    "ban",
                    finance(F::WriteOffInvoice { id, date: today.clone(), bad_debt: false }),
                    &format!("The open {} is written off today, with its VAT corrected. Finance staff may write off up to {}; above that only managers and administrators.", fmt::num(open), fmt::num(d.settings.finance.max_write_off)),
                ));
            }
            if incoming {
                a.push(confirm(
                    "Bad debt",
                    "alert",
                    finance(F::WriteOffInvoice { id, date: today.clone(), bad_debt: true }),
                    "The customer will never pay: the open amount is written off as bad debt today and the VAT on it corrected.",
                ));
            }
        }
        _ => {}
    }
    match kind {
        E::Bill if matches!(status, "Posted" | "Partial" | "Paid") && vid(v, "purchase_order_id").is_none() && !v["credit_note"].as_bool().unwrap_or(false) => {
            let lines = v["lines"].as_array().map(|l| l.len()).unwrap_or(0);
            for (line, label) in CAPITALIZE.iter().copied().enumerate().take(lines) {
                let done = d.assets.iter().any(|x| x.bill_id == Some(id) && x.bill_line == Some(line as u32));
                if !done {
                    a.push(confirm(
                        label,
                        "building",
                        finance(F::CapitalizeBillLine { bill_id: id, line: line as u32, asset_class: String::new(), name: String::new() }),
                        "The line becomes a fixed asset: its cost moves from the expense account to the fixed assets, and it is depreciated from then on. Set its class and useful life on the asset afterwards.",
                    ));
                }
            }
        }
        E::Payment => {
            let reversed = vid(v, "reversed_by_payment").is_some() || vid(v, "reverses_payment").is_some();
            if !reversed && matches!(vstr(v, "kind").as_str(), "Bank" | "") {
                a.push(confirm(
                    "Reverse payment",
                    "undo",
                    finance(F::ReversePayment { id, date: today.clone() }),
                    "A mirror payment is posted today and the invoice or bill is open again (money returned by the bank, a payment booked to the wrong document). A statement line it settled is open again too.",
                ));
            }
        }
        E::Asset if status == "Active" => {
            let proceeds = vnum(v, "proceeds");
            let (label, message) = if proceeds > 0.0 {
                ("Sell asset", format!("The asset is sold today for {} (paid into the default bank account, without VAT): the depreciation still due up to this month is charged first, then its book value goes out and the gain or loss is booked.", fmt::num(proceeds)))
            } else {
                ("Scrap asset", "The asset is scrapped today: the depreciation still due up to this month is charged first, then its book value is booked as a loss. To sell it, enter the price in Proceeds first.".to_string())
            };
            a.push(confirm(label, "trash", finance(F::DisposeAsset { id, date: today.clone(), proceeds, tax_code: String::new(), bank_account: String::new() }), &message));
        }
        _ => {}
    }
}

/// The total of some hours.
pub fn hours(entries: &[&jerp_core::TimeEntry]) -> f64 {
    jerp_core::money::round2(entries.iter().map(|t| t.hours).sum_exact())
}

/// Actions `user` can take on a record in its current state.
pub fn for_record(kind: EntityKind, v: &Value, d: &Database, user: &User) -> Vec<Act> {
    use EntityKind as E;
    let role = user.role;
    let approver = role.can_approve(kind);
    let id = vid(v, "id").unwrap_or(0);
    let status = vstr(v, "status");
    let number = vstr(v, "number");
    let print = || act("Print", "printer", false, ActKind::Print { kind, id });
    let cancel = |what: &str| confirm("Cancel", "ban", Command::Cancel { kind, id }, &format!("The {what} will be cancelled. Posted amounts are reversed automatically."));
    let mut a = Vec::new();
    match kind {
        E::SalesOrder => match status.as_str() {
            "Quotation" => {
                a.push(run("Confirm order", "check", true, Command::ConfirmSalesOrder { id }));
                a.push(print());
                a.push(run("Revise (new version)", "rotate", false, Command::ReviseQuote { id }));
                if crate::api::is_server() && vstr(v, "accepted_at").is_empty() {
                    let shown = !vstr(v, "portal_shared_on").is_empty();
                    let label = if shown { "Hide from customer portal" } else { "Show in customer portal" };
                    a.push(run(label, "globe", false, Command::Portal { action: jerp_core::PortalAction::ShowQuote { id, shown: !shown } }));
                }
                a.push(cancel("quotation"));
            }
            "Expired" => {
                a.push(run("Revise (new version)", "rotate", true, Command::ReviseQuote { id }));
                a.push(print());
            }
            "Superseded" => {
                if let Some(newer) = vid(v, "superseded_by_id") {
                    a.push(act("Open newer version", "arrow-right", true, ActKind::Open { kind: E::SalesOrder, id: newer }));
                }
                a.push(print());
            }
            "Confirmed" | "Delivered" | "Invoiced" => {
                let Some(so) = d.get::<jerp_core::SalesOrder>(id) else { return a };
                let progress = d.so_progress(so);
                let goods: Vec<bool> = so.lines.iter().map(|l| d.is_stocked(l.product_id)).collect();
                let to_ship = !so.back_order_closed && so.lines.iter().zip(&progress).zip(&goods).any(|((_, p), g)| *g && p.open() > 0.0);
                let on_order = d.settings.stock.invoice_policy == jerp_core::InvoicePolicy::Ordered;
                let to_invoice = so.lines.iter().zip(&progress).zip(&goods).any(|((l, p), g)| {
                    let due = if !*g || on_order { if *g && so.back_order_closed { p.done } else { l.quantity.max(p.done) } } else { p.done };
                    due - p.invoiced > 1e-6
                });
                let draft = d.deliveries.iter().find(|x| x.sales_order_id == Some(id) && x.status == jerp_core::ShipStatus::Draft).map(|x| x.id);
                let started = progress.iter().zip(&goods).any(|(p, g)| *g && p.done > 0.0);
                match draft {
                    Some(dn) => a.push(act("Open delivery", "truck", true, ActKind::Open { kind: E::Delivery, id: dn })),
                    None if to_ship => {
                        a.push(run("Deliver all", "truck", !started, Command::DeliverSalesOrder { id }));
                        a.push(run("Deliver in parts", "truck", false, Command::CreateDelivery { id }));
                    }
                    None => {}
                }
                if to_invoice {
                    a.push(run("Create invoice", "receipt", !to_ship || started, Command::InvoiceSalesOrder { id }));
                }
                if let Some(inv) = vid(v, "invoice_id") {
                    a.push(act("Open invoice", "arrow-right", !to_ship && !to_invoice, ActKind::Open { kind: E::Invoice, id: inv }));
                }
                a.push(print());
                if status == "Confirmed" && started && to_ship {
                    a.push(confirm(
                        "Close back order",
                        "ban",
                        Command::Cancel { kind, id },
                        "What is left to deliver will not be delivered. What was delivered stays as it is and can still be invoiced.",
                    ));
                } else if status == "Confirmed" && !started {
                    a.push(cancel("order"));
                }
            }
            _ => {}
        },
        E::Delivery => {
            if status == "Draft" {
                a.push(Act {
                    primary: true,
                    ..confirm("Ship", "truck", Command::ShipDelivery { id }, "The goods on this delivery leave stock now, at their average cost. Lower a quantity to ship less; what is left stays on the back order.")
                });
                a.push(cancel("delivery"));
            }
            a.push(act("Print delivery note", "printer", false, ActKind::Print { kind, id }));
            if let Some(so) = vid(v, "sales_order_id") {
                a.push(act("Open order", "arrow-right", false, ActKind::Open { kind: E::SalesOrder, id: so }));
            }
        }
        E::Receipt => {
            let is_return = vid(v, "receipt_id").is_some();
            match status.as_str() {
                "Draft" => {
                    let note = if is_return {
                        "The goods leave stock now at what they cost when they came in. If they were billed, a draft credit note of the vendor is made."
                    } else {
                        "The goods come into stock now at the order's price (into quarantine when the company inspects goods on arrival)."
                    };
                    a.push(Act { primary: true, ..confirm(if is_return { "Send back" } else { "Validate" }, "check", Command::ValidateReceipt { id }, note) });
                    a.push(cancel(if is_return { "return" } else { "goods receipt" }));
                }
                "Done" if !is_return => {
                    if let Some(po) = vid(v, "purchase_order_id") {
                        a.push(run("Enter vendor bill", "file", true, Command::DraftVendorBill { id: po, receipt_id: Some(id) }));
                    }
                    a.push(run("Return to vendor", "rotate", false, Command::ReturnToVendor { id }));
                    a.push(confirm("Reverse", "undo", Command::ReverseReceipt { id }, "The goods of this receipt go out of stock again, as if they never came. Only while nothing of it is billed."));
                    a.push(act("New inspection", "badge-check", false, ActKind::New {
                        kind: E::Inspection,
                        prefill: json!({"purchase_order_id": vid(v, "purchase_order_id"), "receipt_id": id, "kind": "Incoming"}),
                    }));
                }
                "Done" => {
                    if let Some(b) = vid(v, "bill_id") {
                        a.push(act("Open credit note", "arrow-right", true, ActKind::Open { kind: E::Bill, id: b }));
                    }
                }
                _ => {}
            }
            a.push(print());
            if let Some(po) = vid(v, "purchase_order_id") {
                a.push(act("Open order", "arrow-right", false, ActKind::Open { kind: E::PurchaseOrder, id: po }));
            }
        }
        E::StockCount if status == "Counting" => {
            a.push(Act {
                primary: true,
                ..confirm("Post count", "check", Command::PostCount { id }, "Every difference between counted and expected is booked now, in one entry against inventory adjustments. Lines not counted are left as they are.")
            });
            a.push(print());
            a.push(cancel("stock count"));
        }
        E::StockCount => a.push(print()),
        E::PurchaseOrder => match status.as_str() {
            "Draft" => {
                a.push(run("Send to vendor", "send", true, Command::OrderPurchase { id }));
                a.push(print());
                a.push(cancel("purchase order"));
            }
            "Ordered" | "Received" | "Billed" => {
                let Some(po) = d.get::<jerp_core::PurchaseOrder>(id) else { return a };
                let progress = d.po_progress(po);
                let to_receive = status == "Ordered" && !po.back_order_closed && progress.iter().any(|p| p.open() > 0.0);
                let to_bill = progress.iter().any(|p| p.done - p.invoiced > 1e-6);
                let started = progress.iter().any(|p| p.done > 0.0);
                let draft = d.receipts.iter().find(|r| r.purchase_order_id == Some(id) && r.status == jerp_core::ShipStatus::Draft && !r.is_return()).map(|r| r.id);
                let draft_bill = d.bills.iter().find(|b| b.purchase_order_id == Some(id) && b.status == jerp_core::InvoiceStatus::Draft && !b.credit_note).map(|b| b.id);
                match draft {
                    Some(r) => a.push(act("Open goods receipt", "box", true, ActKind::Open { kind: E::Receipt, id: r })),
                    None if to_receive => {
                        a.push(run("Receive all", "box", !started, Command::ReceivePurchase { id }));
                        a.push(run("Receive in parts", "box", false, Command::CreateReceipt { id }));
                    }
                    None => {}
                }
                match draft_bill {
                    Some(b) => a.push(act("Open draft bill", "file", !to_receive, ActKind::Open { kind: E::Bill, id: b })),
                    None if to_bill => {
                        a.push(run("Enter vendor bill", "file", !to_receive || started, Command::DraftVendorBill { id, receipt_id: None }));
                        a.push(run("Bill at order prices", "file", false, Command::BillPurchase { id }));
                    }
                    None => {}
                }
                if let Some(b) = vid(v, "bill_id").filter(|_| draft_bill.is_none()) {
                    a.push(act("Open bill", "arrow-right", !to_receive && !to_bill, ActKind::Open { kind: E::Bill, id: b }));
                }
                if started {
                    a.push(act("New inspection", "badge-check", false, ActKind::New {
                        kind: E::Inspection,
                        prefill: json!({"purchase_order_id": id, "kind": "Incoming"}),
                    }));
                }
                a.push(print());
                if status == "Ordered" && started && to_receive {
                    a.push(confirm("Close back order", "ban", Command::Cancel { kind, id }, "What is left to receive will not come. What was received stays and can still be billed."));
                } else if status == "Ordered" && !started {
                    a.push(cancel("purchase order"));
                }
            }
            _ => {}
        },
        // A vendor's credit note: posted, then set against bills or paid back.
        E::Bill if v.get("credit_note").and_then(Value::as_bool).unwrap_or(false) => {
            let left = d.get::<jerp_core::Bill>(id).map(|b| b.credit_left()).unwrap_or(0.0);
            match status.as_str() {
                "Draft" => {
                    a.push(run("Post", "check", true, Command::PostBill { id }));
                    a.push(cancel("vendor credit note"));
                }
                "Posted" | "Partial" if left > 0.0 => {
                    // In the credit note's currency.
                    let cur = d.get::<jerp_core::Bill>(id).map(|b| d.currency_of(&b.currency).to_uppercase()).unwrap_or_else(|| d.settings.currency.clone());
                    a.push(Act {
                        primary: true,
                        ..confirm(
                            "Use against open bills",
                            "check",
                            Command::SettleVendorCredit { id, refund: false, bank: String::new() },
                            &format!("Sets the {} left of this credit against the vendor's open bills, the oldest due first.", fmt::money(left, &cur)),
                        )
                    });
                    // Of a credit note in another currency: into an account in
                    // that currency (the first by default), or another of them.
                    let foreign = d.is_foreign(&cur);
                    let accounts: Vec<(String, String)> = d
                        .settings
                        .finance
                        .bank_accounts
                        .iter()
                        .filter(|b| foreign && b.active && d.bank_currency(&b.code) == cur)
                        .map(|b| (b.code.trim().to_string(), b.label()))
                        .collect();
                    let into = accounts.first().map_or_else(|| d.bank_account("").label(), |(_, label)| label.clone());
                    a.push(confirm(
                        "Refund received",
                        "wallet",
                        Command::SettleVendorCredit { id, refund: true, bank: String::new() },
                        &format!("Records that the vendor paid the {} left of this credit back into {into} today.", fmt::money(left, &cur)),
                    ));
                    for (code, label) in accounts.into_iter().skip(1) {
                        a.push(confirm(
                            "Refund received into another account",
                            "wallet",
                            Command::SettleVendorCredit { id, refund: true, bank: code },
                            &format!("Records that the vendor paid the {} left of this credit back into {label} today.", fmt::money(left, &cur)),
                        ));
                    }
                    if status == "Posted" && vnum(v, "paid") == 0.0 {
                        a.push(cancel("vendor credit note"));
                    }
                }
                _ => {}
            }
            a.push(print());
        }
        E::Invoice | E::Bill => {
            let incoming = kind == E::Invoice;
            let open = if incoming {
                d.get::<jerp_core::Invoice>(id).map(|i| i.open_amount()).unwrap_or(0.0)
            } else {
                d.get::<jerp_core::Bill>(id).map(|b| b.open_amount()).unwrap_or(0.0)
            };
            match status.as_str() {
                "Draft" => {
                    let cmd = if incoming { Command::PostInvoice { id } } else { Command::PostBill { id } };
                    a.push(run("Post", "check", true, cmd));
                    if !incoming && vid(v, "purchase_order_id").is_some() && vstr(v, "variance_approved_by").is_empty() {
                        a.push(confirm(
                            "Approve price difference",
                            "badge-check",
                            Command::ApproveBillVariance { id },
                            "The prices on this bill may differ from the purchase order by more than the company's tolerance. Approve them as they are; the difference goes to purchase price variances.",
                        ));
                    }
                    a.push(cancel(if incoming { "invoice" } else { "bill" }));
                }
                "Posted" | "Partial" => {
                    a.push(act(
                        if incoming { "Register payment" } else { "Pay bill" },
                        "wallet",
                        true,
                        ActKind::Payment {
                            direction: if incoming { PaymentDirection::Incoming } else { PaymentDirection::Outgoing },
                            doc_id: id,
                            number: number.clone(),
                            amount: open,
                        },
                    ));
                    let today = crate::api::today();
                    let due = vstr(v, "due_date");
                    if incoming && !due.is_empty() && due < today && vstr(v, "last_reminder") != today {
                        let level = vnum(v, "reminder_level") as usize;
                        let levels = d.dunning_levels().len();
                        let label = if level >= levels {
                            ""
                        } else if level == 0 {
                            "Send reminder"
                        } else if level + 1 == levels {
                            "Send final notice"
                        } else {
                            "Send next reminder"
                        };
                        if !label.is_empty() {
                            a.push(confirm(
                                label,
                                "mail",
                                Command::RemindInvoice { id },
                                "The dunning level goes up by one and an email activity is logged on the customer. Print the invoice afterwards to get the reminder letter.",
                            ));
                        }
                    }
                    if status == "Posted" {
                        a.push(cancel(if incoming { "invoice (credit note)" } else { "bill" }));
                    }
                }
                _ => {}
            }
            if incoming && status == "Cancelled" && !vstr(v, "credit_note").is_empty() {
                a.push(act("Print credit note", "printer", false, ActKind::Print { kind, id }));
            } else {
                a.push(print());
            }
            // A credit note for amounts (a price reduction, a service not
            // delivered): the invoice's lines to adjust, no goods come back.
            if incoming && matches!(status.as_str(), "Posted" | "Partial" | "Paid") {
                let lines: Vec<jerp_core::DocLine> = serde_json::from_value(v["lines"].clone()).unwrap_or_default();
                let lines: Vec<jerp_core::DocLine> = lines.into_iter().map(|l| jerp_core::DocLine { source_line: None, ..l }).collect();
                a.push(act(
                    "Credit note",
                    "receipt",
                    false,
                    ActKind::New {
                        kind: E::ReturnOrder,
                        prefill: json!({"customer_id": vid(v, "customer_id"), "invoice_id": id, "credit_only": true, "restock": false, "reason": "Price reduction", "lines": lines}),
                    },
                ));
            }
            let returnable = if incoming && matches!(status.as_str(), "Posted" | "Partial" | "Paid") { d.returnable_lines(id) } else { Vec::new() };
            if !returnable.is_empty() {
                a.push(act(
                    "New return",
                    "rotate",
                    false,
                    ActKind::New { kind: E::ReturnOrder, prefill: json!({"customer_id": vid(v, "customer_id"), "invoice_id": id, "lines": returnable}) },
                ));
            }
        }
        E::JournalEntry => match status.as_str() {
            "Draft" => {
                a.push(run("Post", "check", true, Command::PostJournal { id }));
            }
            "Posted" if vstr(v, "source") == "Manual" => {
                a.push(confirm("Reverse", "refresh", Command::Cancel { kind, id }, "A mirror entry will be posted today and this entry marked cancelled."));
            }
            _ => {}
        },
        E::WorkOrder if status == "Done" => {
            a.push(act("New inspection", "badge-check", false, ActKind::New {
                kind: E::Inspection,
                prefill: json!({"work_order_id": id, "kind": "Final"}),
            }));
        }
        E::Transfer => {
            match status.as_str() {
                "Draft" if d.settings.transfers_in_transit => a.push(Act {
                    primary: true,
                    ..confirm("Ship", "truck", Command::ShipTransfer { id }, "The goods leave the source warehouse and are in transit until they are received. The transfer cannot be changed afterwards.")
                }),
                "Draft" => a.push(Act {
                    primary: true,
                    ..confirm("Complete transfer", "check", Command::CompleteTransfer { id }, "The goods move to the other warehouse now, at their average cost. The transfer cannot be changed afterwards; to undo it, reverse it.")
                }),
                "InTransit" => {
                    a.push(run("Receive", "box", true, Command::CompleteTransfer { id }));
                    a.push(confirm("Take back", "undo", Command::ReverseTransfer { id }, "The goods go back into the source warehouse and the transfer is cancelled."));
                }
                "Done" if vid(v, "reversed_by_id").is_none() => {
                    a.push(confirm("Reverse", "undo", Command::ReverseTransfer { id }, "A counter-transfer moves the goods back to the source warehouse now."));
                }
                _ => {}
            }
            a.push(act("Print transfer note", "printer", false, ActKind::Print { kind, id }));
            for key in ["reverses_id", "reversed_by_id"] {
                if let Some(other) = vid(v, key) {
                    let label = if key == "reverses_id" { "Open reversed transfer" } else { "Open counter-transfer" };
                    a.push(act(label, "arrow-right", false, ActKind::Open { kind, id: other }));
                }
            }
        }
        E::WorkOrder => {
            // Nothing reported on its operations: completing confirms them all
            // at standard times, so the user says so first.
            let complete = if d.completes_at_standard(id, &crate::api::today()) {
                confirm(
                    "Complete",
                    "check",
                    Command::CompleteWorkOrder { id, at_standard: true },
                    "No operations reported: confirm all at standard times? Every operation is then taken as done with its standard setup and run time, and all units as good.",
                )
            } else {
                run("Complete", "check", true, Command::CompleteWorkOrder { id, at_standard: false })
            };
            match status.as_str() {
                "Planned" => {
                    a.push(run("Start", "play", false, Command::StartWorkOrder { id }));
                    a.push(complete);
                    a.push(cancel("work order"));
                }
                "InProgress" => {
                    a.push(complete);
                    a.push(cancel("work order"));
                }
                _ => {}
            }
        }
        // Only to who may decide (a manager: their team, unless the settings say anyone).
        E::LeaveRequest if status == "Pending" && d.may_reject(user, kind, id) => {
            if d.may_approve(user, kind, id) {
                a.push(run("Approve", "check", true, Command::DecideLeave { id, approve: true }));
            }
            a.push(run("Reject", "x", false, Command::DecideLeave { id, approve: false }));
        }
        // Approved and booked, not paid yet: finance pays it out.
        E::ExpenseClaim if status == "Approved" && vstr(v, "paid_on").is_empty() && vid(v, "journal_id").is_some() => {
            let with_salaries = d.settings.expense_payout == jerp_core::ExpensePayout::WithSalaries;
            let message = if with_salaries {
                "The company pays claims with the next salary payment. Pay this one now instead, from the bank account, today?"
            } else {
                "Pays the claim to the employee from the bank account today (employee reimbursements against the bank)."
            };
            a.push(Act { primary: !with_salaries, ..confirm("Pay out", "wallet", Command::PayExpenses { ids: vec![id], date: String::new() }, message) });
        }
        E::ExpenseClaim if status == "Pending" && d.may_reject(user, kind, id) => {
            if d.may_approve(user, kind, id) {
                a.push(run("Approve", "check", true, Command::DecideExpense { id, approve: true }));
            }
            a.push(run("Reject", "x", false, Command::DecideExpense { id, approve: false }));
        }
        E::Lead => match status.as_str() {
            "Converted" => {
                if let Some(o) = vid(v, "opportunity_id") {
                    a.push(act("Open opportunity", "arrow-right", true, ActKind::Open { kind: E::Opportunity, id: o }));
                }
                if let Some(c) = vid(v, "customer_id") {
                    a.push(act("Open account", "building", false, ActKind::Open { kind: E::Customer, id: c }));
                }
            }
            "Unqualified" => {
                a.push(run("Reopen", "refresh", false, Command::SetStage { kind, id, stage: "Working".into() }));
            }
            _ => {
                a.push(run("Convert", "sparkles", true, Command::ConvertLead { id }));
                if status == "New" {
                    a.push(run("Start working", "play", false, Command::SetStage { kind, id, stage: "Working".into() }));
                }
                a.push(run("Disqualify", "ban", false, Command::SetStage { kind, id, stage: "Unqualified".into() }));
            }
        },
        E::Opportunity => {
            let stage = vstr(v, "stage");
            let closed = matches!(stage.as_str(), "ClosedWon" | "ClosedLost");
            let quote = vid(v, "quote_id").filter(|q| {
                d.get::<jerp_core::SalesOrder>(*q).map(|o| o.status != jerp_core::OrderStatus::Cancelled).unwrap_or(false)
            });
            match quote {
                Some(q) => a.push(act("Open quote", "cart", !closed, ActKind::Open { kind: E::SalesOrder, id: q })),
                None if !closed => a.push(run("Create quote", "cart", true, Command::QuoteOpportunity { id })),
                None => {}
            }
            if closed {
                a.push(run("Reopen", "refresh", false, Command::SetStage { kind, id, stage: "Negotiation".into() }));
            } else {
                a.push(run("Mark won", "check", false, Command::SetStage { kind, id, stage: "ClosedWon".into() }));
                a.push(run("Mark lost", "x", false, Command::SetStage { kind, id, stage: "ClosedLost".into() }));
            }
            if let Some(c) = vid(v, "customer_id") {
                a.push(act("Open account", "building", false, ActKind::Open { kind: E::Customer, id: c }));
            }
        }
        E::Contact => {
            let c = vid(v, "customer_id");
            a.push(act("New opportunity", "trending-up", true, ActKind::New { kind: E::Opportunity, prefill: json!({"customer_id": c, "contact_id": id}) }));
            a.push(act("New case", "headset", false, ActKind::New { kind: E::Case, prefill: json!({"customer_id": c, "contact_id": id}) }));
            if let Some(c) = c {
                a.push(act("Open account", "building", false, ActKind::Open { kind: E::Customer, id: c }));
            }
        }
        E::Case => match status.as_str() {
            "Resolved" => {
                a.push(run("Close", "lock", true, Command::SetStage { kind, id, stage: "Closed".into() }));
                a.push(run("Reopen", "refresh", false, Command::SetStage { kind, id, stage: "Working".into() }));
            }
            "Closed" => a.push(run("Reopen", "refresh", false, Command::SetStage { kind, id, stage: "Working".into() })),
            _ => {
                a.push(run("Resolve", "check", true, Command::SetStage { kind, id, stage: "Resolved".into() }));
                if status == "New" {
                    a.push(run("Start working", "play", false, Command::SetStage { kind, id, stage: "Working".into() }));
                }
                if status != "Waiting" {
                    a.push(run("Waiting on customer", "clock", false, Command::SetStage { kind, id, stage: "Waiting".into() }));
                }
            }
        },
        E::Activity => {
            if status == "Open" {
                a.push(run("Mark done", "check", true, Command::SetStage { kind, id, stage: "Done".into() }));
            } else {
                a.push(run("Reopen", "refresh", false, Command::SetStage { kind, id, stage: "Open".into() }));
            }
            for (key, k, label) in [
                ("opportunity_id", E::Opportunity, "Open opportunity"),
                ("case_id", E::Case, "Open case"),
                ("lead_id", E::Lead, "Open lead"),
                ("customer_id", E::Customer, "Open account"),
            ] {
                if let Some(rid) = vid(v, key) {
                    a.push(act(label, "arrow-right", false, ActKind::Open { kind: k, id: rid }));
                    break;
                }
            }
        }
        E::Campaign => {
            a.push(act("New lead", "target", true, ActKind::New { kind: E::Lead, prefill: json!({"campaign_id": id, "source": "Campaign"}) }));
        }
        E::Candidate => {
            let anonymized = v.get("anonymized").and_then(|x| x.as_bool()).unwrap_or(false);
            if anonymized {
                // nothing to do with an anonymized applicant
            } else if vid(v, "employee_id").is_none() {
                let name = format!("{} {}", vstr(v, "first_name"), vstr(v, "last_name")).trim().to_string();
                let stage = vstr(v, "stage");
                let offer = d.offers.iter().rfind(|o| o.candidate_id == Some(id));
                if stage != "Rejected" {
                    let ratings = serde_json::to_value(d.scorecard_template(id)).unwrap_or(json!([]));
                    a.push(act(
                        "Schedule interview",
                        "video",
                        stage == "Screening" || stage == "Applied",
                        ActKind::New { kind: E::Interview, prefill: json!({"candidate_id": id, "ratings": ratings}) },
                    ));
                    let open_offer = offer.filter(|o| !matches!(o.status.as_str(), "Declined" | "Withdrawn"));
                    match open_offer {
                        Some(o) => a.push(act("Open offer", "send", stage == "Offer", ActKind::Open { kind: E::Offer, id: o.id })),
                        None => a.push(act(
                            "Make offer",
                            "send",
                            stage == "Interview" || stage == "Offer",
                            ActKind::New {
                                kind: E::Offer,
                                prefill: json!({"candidate_id": id, "job_id": vid(v, "job_id"), "salary": vnum(v, "expected_salary")}),
                            },
                        )),
                    }
                }
                a.push(act("E-mail", "mail", false, ActKind::Email { candidate: id }));
                if stage == "Rejected" {
                    a.push(run("Reopen", "undo", false, Command::SetStage { kind, id, stage: "Screening".into() }));
                } else {
                    let ready = d.offer_to_hire(id);
                    if ready.as_ref().is_ok_and(|o| o.is_some() || stage == "Offer") {
                        a.push(confirm(
                            "Hire",
                            "sparkles",
                            Command::HireCandidate { id },
                            &format!("{name} will be marked as hired, an employee record will be created (using the accepted offer, if any) and the onboarding checklist is added as tasks."),
                        ));
                    }
                    a.push(act("Disqualify", "x", false, ActKind::Reject { candidate: id, name: name.clone() }));
                }
                a.push(act(
                    "Anonymize",
                    "shield",
                    false,
                    ActKind::Confirm {
                        cmd: Command::AnonymizeCandidate { id },
                        title: "Anonymize candidate?".into(),
                        message: format!("Personal data of {name} (name, contact details, résumé, cover letter, answers, notes and e-mails) is removed for good. Pipeline statistics are kept."),
                        confirm: "Anonymize".into(),
                    },
                ));
            } else if let Some(e) = vid(v, "employee_id") {
                a.push(act("Open employee", "arrow-right", true, ActKind::Open { kind: E::Employee, id: e }));
                a.push(act("E-mail", "mail", false, ActKind::Email { candidate: id }));
            }
        }
        E::Interview if status != "Cancelled" && d.may_give_feedback(user, id) => {
            let label = if vstr(v, "feedback_by").is_empty() { "Record feedback" } else { "Change feedback" };
            a.push(act(label, "star", status == "Scheduled", ActKind::Feedback { interview: id }));
        }
        E::Offer => {
            let cand = vid(v, "candidate_id");
            let change_offer = || {
                let again = if d.settings.require_reapproval_on_change { " It has to be approved again before it is sent." } else { "" };
                confirm("Change offer", "undo", Command::ReviseOffer { id }, &format!("The offer becomes a draft, so that you can change its terms.{again}"))
            };
            match status.as_str() {
                "Draft" => {
                    let direct = !d.settings.require_offer_approval;
                    a.push(run("Submit for approval", "send", !direct, Command::SubmitOffer { id }));
                    if direct {
                        a.push(run("Mark as sent", "send", true, Command::SendOffer { id }));
                    }
                    a.push(print());
                    a.push(confirm("Withdraw", "ban", Command::Cancel { kind, id }, "The offer will be withdrawn."));
                }
                "PendingApproval" => {
                    if approver {
                        if d.may_approve(user, kind, id) {
                            a.push(run("Approve", "check", true, Command::DecideOffer { id, approve: true }));
                        }
                        a.push(run("Return to draft", "undo", false, Command::DecideOffer { id, approve: false }));
                    }
                    a.push(print());
                }
                "Approved" => {
                    a.push(act("Print offer letter", "printer", false, ActKind::Print { kind, id }));
                    a.push(run("Mark as sent", "send", true, Command::SendOffer { id }));
                    a.push(change_offer());
                    a.push(confirm("Withdraw", "ban", Command::Cancel { kind, id }, "The offer will be withdrawn."));
                }
                "Sent" => {
                    a.push(run("Mark accepted", "check", true, Command::RespondOffer { id, accept: true }));
                    a.push(confirm(
                        "Mark declined",
                        "x",
                        Command::RespondOffer { id, accept: false },
                        "The candidate declined. They are moved to Rejected with the reason “Offer declined”.",
                    ));
                    a.push(act("Print offer letter", "printer", false, ActKind::Print { kind, id }));
                    a.push(change_offer());
                    a.push(confirm("Withdraw", "ban", Command::Cancel { kind, id }, "The offer will be withdrawn."));
                }
                "Accepted" => {
                    if let Some(c) = cand {
                        let hired = d.get::<jerp_core::Candidate>(c).map(|c| c.employee_id.is_some()).unwrap_or(false);
                        if !hired {
                            a.push(confirm(
                                "Hire",
                                "sparkles",
                                Command::HireCandidate { id: c },
                                "Creates the employee with this salary and start date and adds the onboarding checklist as tasks.",
                            ));
                        }
                    }
                    a.push(act("Print offer letter", "printer", false, ActKind::Print { kind, id }));
                }
                _ => a.push(print()),
            }
            if let Some(c) = cand {
                a.push(act("Open candidate", "arrow-right", false, ActKind::Open { kind: E::Candidate, id: c }));
            }
        }
        E::Job => {
            let mut rec = v.clone();
            match status.as_str() {
                "Draft" | "Closed" => {
                    rec["status"] = json!("Published");
                    a.push(run("Publish", "globe", true, Command::Save { kind, record: rec }));
                }
                _ => {
                    rec["status"] = json!("Closed");
                    a.push(run("Close job", "lock", false, Command::Save { kind, record: rec }));
                }
            }
            a.push(act("Add candidate", "user-plus", false, ActKind::New { kind: E::Candidate, prefill: json!({"job_id": id}) }));
        }
        E::ReturnOrder => match status.as_str() {
            "Draft" => {
                a.push(run("Receive goods", "box", true, Command::ReceiveReturn { id }));
                a.push(confirm("Issue credit note", "receipt", Command::CreditReturn { id }, "Posts a credit note for the returned lines (services only — goods must be received first). It first settles what the invoice still has open; the rest is kept as customer credit, which a manager can refund separately."));
                a.push(cancel("return"));
            }
            "Received" => {
                a.push(confirm("Issue credit note", "receipt", Command::CreditReturn { id }, "Posts a credit note for the returned lines. It first settles what the invoice still has open; the rest is kept as customer credit, which a manager can refund separately."));
            }
            "Credited" => {
                a.push(act("Print credit note", "printer", true, ActKind::Print { kind, id }));
                let to_refund = vnum(v, "customer_credit") - vnum(v, "refunded");
                if to_refund > 0.005 && d.may_refund(user, id) {
                    a.push(confirm(
                        "Refund to customer",
                        "wallet",
                        Command::RefundReturn { id },
                        &format!("Pays the customer's remaining credit of {} from the bank account. This cannot be undone.", fmt::money(to_refund, &d.settings.currency)),
                    ));
                }
            }
            _ => {}
        },
        E::Contract => {
            match status.as_str() {
                "Draft" => {
                    a.push(run("Activate", "play", true, Command::SetStage { kind, id, stage: "Active".into() }));
                    a.push(cancel("contract"));
                }
                "Active" => {
                    a.push(confirm(
                        "Bill all due contracts",
                        "receipt",
                        Command::BillContracts { date: String::new() },
                        "Creates invoices for every active contract with a period that has started, not only this one, and renews or ends contracts that reach their end date.",
                    ));
                    a.push(confirm("Renew", "refresh", Command::RenewContract { id }, "The end date moves forward by one term."));
                    a.push(cancel("contract"));
                }
                "Expired" => a.push(confirm("Renew", "refresh", Command::RenewContract { id }, "The contract becomes active again for one more term.")),
                _ => {}
            }
            if let Some(c) = vid(v, "customer_id") {
                a.push(act("Open account", "building", false, ActKind::Open { kind: E::Customer, id: c }));
            }
        }
        E::Requisition => match status.as_str() {
            "Draft" | "Rejected" if can_change(user, d, kind, v) => {
                a.push(run("Submit for approval", "send", true, Command::SubmitRequisition { id }));
            }
            "Submitted" if approver => {
                if d.may_approve(user, kind, id) {
                    a.push(run("Approve", "check", true, Command::DecideRequisition { id, approve: true }));
                }
                a.push(run("Reject", "x", false, Command::DecideRequisition { id, approve: false }));
            }
            "Approved" => {
                a.push(run("Create purchase order", "clipboard", true, Command::OrderRequisition { id }));
                match d.open_rfq_of(id) {
                    Some(q) => a.push(act("Open request for quotation", "send", false, ActKind::Open { kind: E::Rfq, id: q.id })),
                    None => a.push(run("Request quotations", "send", false, Command::RequestQuotes { ids: vec![id] })),
                }
                if can_change(user, d, kind, v) {
                    a.push(cancel("request"));
                }
            }
            "Ordered" => {
                if let Some(po) = vid(v, "purchase_order_id") {
                    a.push(act("Open purchase order", "arrow-right", true, ActKind::Open { kind: E::PurchaseOrder, id: po }));
                }
            }
            _ => {}
        },
        E::Rfq => {
            let unsent = v.get("vendors").and_then(Value::as_array).is_some_and(|l| l.iter().any(|x| vid(x, "vendor_id").is_some() && vstr(x, "sent_on").is_empty()));
            match status.as_str() {
                "Draft" => a.push(confirm(
                    "Send to vendors",
                    "send",
                    Command::SendRfq { id },
                    "The request gets its number and is marked as sent to every vendor on it. Then print it, or e-mail it to each vendor. Its items can no longer be changed.",
                )),
                "Sent" if unsent => a.push(confirm(
                    "Send to new vendors",
                    "send",
                    Command::SendRfq { id },
                    "The request is marked as sent to the vendors added since. Print it or e-mail it to them.",
                )),
                _ => {}
            }
            a.push(print());
            if matches!(status.as_str(), "Draft" | "Sent") {
                a.push(confirm("Cancel", "ban", Command::Cancel { kind, id }, "The request is cancelled and the quotes received for it are declined."));
            }
        }
        E::VendorQuote => {
            if let Some(rfq) = vid(v, "rfq_id") {
                a.push(act("Open request for quotation", "send", true, ActKind::Open { kind: E::Rfq, id: rfq }));
            }
            if status == "Received" {
                a.push(confirm("Decline", "x", Command::Cancel { kind, id }, "The quote is declined: it can no longer be awarded."));
            }
        }
        E::Inspection if status == "Planned" => {
            a.push(run("Mark passed", "check", true, Command::SetStage { kind, id, stage: "Passed".into() }));
            a.push(run("Mark failed", "x", false, Command::SetStage { kind, id, stage: "Failed".into() }));
        }
        E::MaintenanceOrder => match status.as_str() {
            "Planned" => {
                a.push(run("Start", "play", false, Command::SetStage { kind, id, stage: "InProgress".into() }));
                a.push(confirm("Complete", "check", Command::CompleteMaintenance { id }, "The order is closed, any cost is posted and the equipment's next service date is updated."));
                a.push(cancel("maintenance order"));
            }
            "InProgress" => {
                a.push(confirm("Complete", "check", Command::CompleteMaintenance { id }, "The order is closed, any cost is posted and the equipment's next service date is updated."));
                a.push(cancel("maintenance order"));
            }
            _ => {}
        },
        E::Equipment => {
            a.push(act("Report a fault", "wrench", true, ActKind::New { kind: E::MaintenanceOrder, prefill: json!({"equipment_id": id, "kind": "Corrective", "priority": "High"}) }));
            a.push(act("Plan service", "calendar", false, ActKind::New { kind: E::MaintenanceOrder, prefill: json!({"equipment_id": id, "kind": "Preventive", "planned_date": vstr(v, "next_service")}) }));
        }
        E::Review => {
            if let Some(e) = vid(v, "employee_id") {
                a.push(act("Open employee", "arrow-right", false, ActKind::Open { kind: E::Employee, id: e }));
            }
        }
        E::Customer => {
            a.push(act("New opportunity", "trending-up", true, ActKind::New { kind: E::Opportunity, prefill: json!({"customer_id": id}) }));
            a.push(act("New contract", "file-text", false, ActKind::New { kind: E::Contract, prefill: json!({"customer_id": id}) }));
            a.push(act("New return", "rotate", false, ActKind::New { kind: E::ReturnOrder, prefill: json!({"customer_id": id}) }));
            a.push(act("New contact", "user", false, ActKind::New { kind: E::Contact, prefill: json!({"customer_id": id}) }));
            a.push(act("New case", "headset", false, ActKind::New { kind: E::Case, prefill: json!({"customer_id": id}) }));
            a.push(act("New quote", "cart", false, ActKind::New { kind: E::SalesOrder, prefill: json!({"customer_id": id}) }));
            a.push(act("New invoice", "receipt", false, ActKind::New { kind: E::Invoice, prefill: json!({"customer_id": id}) }));
        }
        E::Vendor => {
            a.push(act("New purchase order", "clipboard", true, ActKind::New { kind: E::PurchaseOrder, prefill: json!({"vendor_id": id}) }));
            a.push(act("New request for quotation", "send", false, ActKind::New { kind: E::Rfq, prefill: json!({"vendors": [{"vendor_id": id}]}) }));
        }
        E::Product if vstr(v, "kind") != "Service" => {
            a.push(act(
                "Adjust stock",
                "arrows",
                false,
                ActKind::New { kind: E::StockMove, prefill: json!({"product_id": id, "unit_cost": vnum(v, "cost_price")}) },
            ));
        }
        E::Bom => {
            a.push(act("New work order", "factory", true, ActKind::New { kind: E::WorkOrder, prefill: json!({"bom_id": id}) }));
            // The same components as a new revision, replacing this one from today.
            let mut copy = v.clone();
            if let Some(o) = copy.as_object_mut() {
                o.insert("id".into(), 0.into());
                o.insert("revision".into(), 0.into());
                o.insert("valid_from".into(), crate::api::today().into());
            }
            a.push(act("New revision", "plus", false, ActKind::New { kind: E::Bom, prefill: copy }));
        }
        E::Project => {
            a.push(act("New task", "check-square", true, ActKind::New { kind: E::Task, prefill: json!({"project_id": id}) }));
            a.push(act("Log time", "clock", false, ActKind::New { kind: E::TimeEntry, prefill: json!({"project_id": id}) }));
            let waiting = hours(&d.hours_to_approve(user, id));
            if waiting > 0.0 {
                let text = format!("{} waiting on this project. Approved hours can be invoiced and no longer be changed. To look at them first, open Timesheets.", crate::fmt::hours(waiting));
                a.push(confirm("Approve hours", "check", Command::ApproveProjectTime { id, hours: waiting }, &text));
            }
            if vid(v, "customer_id").is_some() && d.may_invoice_project(user, id) && d.hours_to_invoice(id) > 0.0 {
                a.push(confirm("Invoice time", "receipt", Command::InvoiceProject { id }, "Creates a draft invoice with one line per task for all approved billable hours not invoiced yet."));
            }
        }
        E::TimeEntry if vid(v, "invoice_id").is_none() && d.may_reject(user, kind, id) => {
            if status == "Pending" && d.may_approve(user, kind, id) {
                a.push(run("Approve", "check", true, Command::DecideTime { id, approve: true }));
            }
            if status != "Rejected" {
                a.push(confirm("Return", "undo", Command::DecideTime { id, approve: false }, "The employee can correct these hours. They then wait for approval again."));
            }
        }
        E::Employee => {
            a.push(act("Request time off", "calendar", false, ActKind::New { kind: E::LeaveRequest, prefill: json!({"employee_id": id}) }));
            a.push(act("New review", "award", false, ActKind::New { kind: E::Review, prefill: json!({"employee_id": id, "reviewer_id": vid(v, "manager_id")}) }));
            a.push(act("New pay item", "coins", false, ActKind::New { kind: E::PayItem, prefill: json!({"employee_id": id}) }));
            // A new entry of the employment history starts from today's terms.
            let mut terms = json!({"employee_id": id, "valid_from": crate::api::today()});
            for key in jerp_core::hr::TRACKED {
                terms[key] = v.get(key).cloned().unwrap_or(serde_json::Value::Null);
            }
            a.push(act("Contract change", "history", false, ActKind::New { kind: E::Employment, prefill: terms }));
            a.push(act("Add certificate", "badge-check", false, ActKind::New { kind: E::Training, prefill: json!({"employee_id": id}) }));
            a.push(act("Record time", "clock", false, ActKind::New { kind: E::Attendance, prefill: json!({"employee_id": id}) }));
            if !d.terminations.iter().any(|t| t.employee_id == Some(id)) {
                a.push(act("Record termination", "logout", false, ActKind::New { kind: E::Termination, prefill: json!({"employee_id": id}) }));
            }
        }
        E::PayrollRules => {
            // Next year's rates start from this year's.
            let mut next = v.clone();
            next["id"] = json!(0);
            for key in ["valid_from", "valid_to"] {
                let date = vstr(v, key);
                next[key] = json!(if date.is_empty() { date } else { jerp_core::util::add_months(&date, 12) });
            }
            a.push(act("Rates of the next year", "plus", false, ActKind::New { kind, prefill: next }));
        }
        E::Payslip => a.push(act("Print payslip", "printer", true, ActKind::Payslip(id))),
        E::User => {
            let name = vstr(v, "username");
            a.push(act("Set password", "key", false, ActKind::Password { user_id: id, name }));
        }
        _ => {}
    }
    finance_actions(kind, v, d, &status, id, &mut a);
    // E-mail the document (the dialog explains what to do without a company server).
    let mail = |doc: jerp_core::DocMail| d.check_mailable(doc, id, &crate::api::today()).is_ok();
    let mailable: &[(jerp_core::DocMail, &'static str)] = match kind {
        E::SalesOrder => &[(jerp_core::DocMail::Quote, "E-mail quote"), (jerp_core::DocMail::Order, "E-mail order confirmation")],
        E::Invoice => &[
            (jerp_core::DocMail::Invoice, "E-mail invoice"),
            (jerp_core::DocMail::CreditNote, "E-mail credit note"),
            (jerp_core::DocMail::Reminder, "E-mail payment reminder"),
        ],
        E::PurchaseOrder => &[(jerp_core::DocMail::PurchaseOrder, "E-mail to vendor")],
        _ => &[],
    };
    for (doc, label) in mailable.iter().copied().filter(|(doc, _)| mail(*doc)) {
        a.push(act(label, "mail", false, ActKind::SendDocument { doc, id }));
    }
    if kind == E::SalesOrder {
        if let Some(o) = vid(v, "opportunity_id") {
            a.push(act("Open opportunity", "trending-up", false, ActKind::Open { kind: E::Opportunity, id: o }));
        }
    }
    a.retain(|x| allowed(&x.kind, user, d));
    a
}
