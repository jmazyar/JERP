//! Context actions offered in the record drawer (Confirm, Deliver, Post …).

use jerp_core::money::SumExact;
use jerp_core::{Command, Database, EntityKind, Id, Module, PaymentDirection, Role, User};
use serde_json::{json, Value};

use crate::entity::{vid, vnum, vstr};
use crate::fmt;
use crate::state::{can_change, can_edit};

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
fn allowed(act: &ActKind, user: &User) -> bool {
    let role = user.role;
    match act {
        ActKind::Run(cmd) | ActKind::Confirm { cmd, .. } => match cmd {
            Command::Save { kind, .. } | Command::Delete { kind, .. } => can_edit(role, *kind),
            _ => cmd.module().is_none_or(|m| role.can(m)),
        },
        ActKind::Payment { .. } => role.can(Module::Finance),
        ActKind::Password { user_id, .. } => role == Role::Admin || user.id == *user_id,
        ActKind::Print { .. } | ActKind::Payslip(_) => true,
        ActKind::Open { kind, .. } => role.sees(*kind),
        ActKind::New { kind, prefill } => match kind {
            // For another employee: only who manages people.
            EntityKind::LeaveRequest | EntityKind::ExpenseClaim => can_change(user, *kind, prefill),
            _ => can_edit(role, *kind),
        },
        ActKind::Email { .. } | ActKind::Reject { .. } => role.can(EntityKind::Candidate.module()),
        // Offered only to who may (see `for_record`).
        ActKind::Feedback { .. } => true,
        ActKind::SendDocument { doc, .. } => role.can(doc.module()),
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
                a.push(cancel("quotation"));
            }
            "Confirmed" => {
                // Services only: nothing to ship, so the order is invoiced straight away.
                let lines: Vec<jerp_core::DocLine> = serde_json::from_value(v["lines"].clone()).unwrap_or_default();
                if d.stock_needs(&lines).is_empty() {
                    a.push(run("Create invoice", "receipt", true, Command::InvoiceSalesOrder { id }));
                } else {
                    a.push(run("Deliver", "truck", true, Command::DeliverSalesOrder { id }));
                }
                a.push(print());
                a.push(cancel("order"));
            }
            "Delivered" => {
                a.push(run("Create invoice", "receipt", true, Command::InvoiceSalesOrder { id }));
                a.push(print());
            }
            "Invoiced" => {
                if let Some(inv) = vid(v, "invoice_id") {
                    a.push(act("Open invoice", "arrow-right", true, ActKind::Open { kind: E::Invoice, id: inv }));
                }
                a.push(print());
            }
            _ => {}
        },
        E::PurchaseOrder => match status.as_str() {
            "Draft" => {
                a.push(run("Send to vendor", "send", true, Command::OrderPurchase { id }));
                a.push(print());
                a.push(cancel("purchase order"));
            }
            "Ordered" => {
                a.push(run("Receive goods", "box", true, Command::ReceivePurchase { id }));
                a.push(print());
                a.push(cancel("purchase order"));
            }
            "Received" => {
                a.push(run("Create bill", "file", true, Command::BillPurchase { id }));
                a.push(act("New inspection", "badge-check", false, ActKind::New {
                    kind: E::Inspection,
                    prefill: json!({"purchase_order_id": id, "kind": "Incoming"}),
                }));
                a.push(print());
            }
            "Billed" => {
                if let Some(b) = vid(v, "bill_id") {
                    a.push(act("Open bill", "arrow-right", true, ActKind::Open { kind: E::Bill, id: b }));
                }
                a.push(print());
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
                    let cur = d.settings.currency.clone();
                    a.push(Act {
                        primary: true,
                        ..confirm(
                            "Use against open bills",
                            "check",
                            Command::SettleVendorCredit { id, refund: false },
                            &format!("Sets the {} left of this credit against the vendor's open bills, the oldest due first.", fmt::money(left, &cur)),
                        )
                    });
                    a.push(confirm(
                        "Refund received",
                        "wallet",
                        Command::SettleVendorCredit { id, refund: true },
                        &format!("Records that the vendor paid the {} left of this credit back into the bank account today.", fmt::money(left, &cur)),
                    ));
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
                        let level = vnum(v, "reminder_level") as u32;
                        let label = match level {
                            0 => "Send reminder",
                            1 => "Send 2nd reminder",
                            2 => "Send final notice",
                            _ => "",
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
        E::WorkOrder => match status.as_str() {
            "Planned" => {
                a.push(run("Start", "play", false, Command::StartWorkOrder { id }));
                a.push(run("Complete", "check", true, Command::CompleteWorkOrder { id }));
                a.push(cancel("work order"));
            }
            "InProgress" => {
                a.push(run("Complete", "check", true, Command::CompleteWorkOrder { id }));
                a.push(cancel("work order"));
            }
            _ => {}
        },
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
            "Draft" | "Rejected" if can_change(user, kind, v) => {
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
                if can_change(user, kind, v) {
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
    a.retain(|x| allowed(&x.kind, user));
    a
}
