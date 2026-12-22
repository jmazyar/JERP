//! Strong idempotency: a request id belongs to exactly one command.
//!
//! The server remembers each request id with a fingerprint of its command
//! (SHA-256 of the command as JSON). Sending the same id again with the same
//! command returns the first result; with a different command it is refused.
//! Commands that move money or stock must carry a request id, so a lost reply
//! can never turn into a double booking.

use jerp_core::{Command, EntityKind};
use sha2::{Digest, Sha256};

/// The fingerprint of a command: SHA-256 of its JSON, in hex.
pub fn command_hash(cmd: &Command) -> String {
    let json = serde_json::to_vec(cmd).unwrap_or_default();
    Sha256::digest(&json).iter().map(|b| format!("{b:02x}")).collect()
}

/// Records whose changes affect money or stock.
fn money_or_stock(kind: EntityKind) -> bool {
    use EntityKind as K;
    matches!(
        kind,
        K::Invoice
            | K::Bill
            | K::Payment
            | K::JournalEntry
            | K::Account
            | K::BankTransaction
            | K::Budget
            | K::Asset
            | K::Payslip
            | K::ExpenseClaim
            | K::StockMove
            | K::Transfer
            | K::Delivery
            | K::Receipt
            | K::StockCount
            | K::Product
            | K::SalesOrder
            | K::PurchaseOrder
            | K::ReturnOrder
            | K::WorkOrder
            | K::Contract
    )
}

/// Must this command carry a request id? Every command that affects money
/// or stock: running it twice by accident would book twice. (No wildcard: a
/// new command has to be decided here.)
pub fn needs_request_id(cmd: &Command) -> bool {
    use Command as C;
    match cmd {
        C::Save { kind, .. } | C::Delete { kind, .. } | C::SetStage { kind, .. } | C::Cancel { kind, .. } => {
            money_or_stock(*kind)
        }
        C::ConfirmSalesOrder { .. }
        | C::DeliverSalesOrder { .. }
        | C::InvoiceSalesOrder { .. }
        | C::OrderPurchase { .. }
        | C::ReceivePurchase { .. }
        | C::BillPurchase { .. }
        | C::ShipDelivery { .. }
        | C::ValidateReceipt { .. }
        | C::ReverseReceipt { .. }
        | C::DraftVendorBill { .. }
        | C::PostCount { .. }
        | C::ScanItem { .. }
        | C::RunMrpFor { .. }
        | C::PostInvoice { .. }
        | C::PostBill { .. }
        | C::SettleVendorCredit { .. }
        | C::PostJournal { .. }
        | C::RegisterPayment { .. }
        | C::RunDepreciation { .. }
        | C::CloseBooks { .. }
        | C::ImportBank { .. }
        | C::AutoReconcile
        | C::MatchBank { .. }
        | C::BookBank { .. }
        | C::UnmatchBank { .. }
        | C::ReceiveReturn { .. }
        | C::CreditReturn { .. }
        | C::RefundReturn { .. }
        | C::BillContracts { .. }
        | C::RenewContract { .. }
        | C::OrderRequisition { .. }
        // Purchase orders from the quotes: twice would order twice.
        | C::AwardRfq { .. }
        | C::RunMrp
        | C::InvoiceProject { .. }
        | C::StartWorkOrder { .. }
        | C::CompleteWorkOrder { .. }
        | C::ShipTransfer { .. }
        | C::CompleteTransfer { .. }
        | C::ReverseTransfer { .. }
        | C::DecideExpense { .. }
        | C::PayExpenses { .. }
        | C::RunPayroll { .. }
        | C::ImportPayroll { .. }
        | C::PayPayroll { .. }
        | C::UndoPayroll { .. }
        | C::ResetDemo { .. }
        | C::ClearAll { .. }
        | C::Import { .. }
        // Sent twice by accident, the customer would get it twice.
        | C::SendDocument { .. } => true,
        // Opening stock and balances, open invoices and bills; a dry run changes nothing.
        C::ImportRecords { dry_run, .. } => !*dry_run,
        C::Finance { action } => action.books_money(),
        // Reports of operations move stock and post; starting one or planning does not.
        C::Production { action } => action.moves_stock(),
        // Scanning twice would receive, move or ship twice.
        C::Warehouse { action } => action.moves_stock(),
        // Prepared documents and an approval: nothing is booked yet.
        C::CreateDelivery { .. }
        | C::CreateReceipt { .. }
        | C::ReturnToVendor { .. }
        | C::ApproveBillVariance { .. }
        | C::ConvertLead { .. }
        | C::QuoteOpportunity { .. }
        | C::RemindInvoice { .. }
        | C::SubmitRequisition { .. }
        | C::DecideRequisition { .. }
        | C::RequestQuotes { .. }
        | C::SendRfq { .. }
        | C::PlanMaintenance { .. }
        | C::CompleteMaintenance { .. }
        | C::RejectCandidate { .. }
        | C::SubmitOffer { .. }
        | C::DecideOffer { .. }
        | C::ReviseOffer { .. }
        | C::SendOffer { .. }
        | C::RespondOffer { .. }
        | C::EmailCandidate { .. }
        | C::AnonymizeCandidate { .. }
        | C::PurgeCandidates { .. }
        | C::RecordFeedback { .. }
        | C::DecideLeave { .. }
        | C::DecideTime { .. }
        | C::ApproveProjectTime { .. }
        | C::HireCandidate { .. }
        | C::Apply { .. }
        | C::Attach { .. }
        | C::SetPassword { .. }
        | C::SetNotifyPrefs { .. }
        | C::SetPrefs { .. }
        | C::MergeRecords { .. }
        | C::ReviseQuote { .. }
        | C::ExpireQuotes { .. }
        | C::AnonymizePerson { .. }
        | C::PurgePersonalData { .. }
        // The customer portal: answers, requests and accounts, no money or stock.
        | C::Portal { .. }
        // The supplier portal: answers and notices; an invoice becomes a draft only.
        | C::SupplierPortal { .. }
        // Workflow rules acting on dates: once per rule, record and date.
        | C::RunDateRules { .. }
        | C::UpdateSettings { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jerp_core::PaymentDirection;
    use serde_json::json;

    fn pay(amount: f64) -> Command {
        Command::RegisterPayment {
            direction: PaymentDirection::Incoming,
            doc_id: 7,
            amount,
            method: "Bank transfer".into(),
            date: "2026-12-14".into(),
            reference: String::new(),
        }
    }

    #[test]
    fn same_command_same_hash() {
        assert_eq!(command_hash(&pay(1.0)), command_hash(&pay(1.0)));
        assert_ne!(command_hash(&pay(1.0)), command_hash(&pay(2.0)));
        assert_eq!(command_hash(&pay(1.0)).len(), 64);
        // Key order in a record does not matter (parsed into the same command).
        let a: Command = serde_json::from_value(json!({"type": "Save", "kind": "Customer", "record": {"name": "A", "id": 0}})).unwrap();
        let b: Command = serde_json::from_value(json!({"type": "Save", "kind": "Customer", "record": {"id": 0, "name": "A"}})).unwrap();
        assert_eq!(command_hash(&a), command_hash(&b));
    }

    #[test]
    fn money_and_stock_need_a_request_id() {
        assert!(needs_request_id(&pay(1.0)));
        assert!(needs_request_id(&Command::PostInvoice { id: 1 }));
        assert!(needs_request_id(&Command::Delete { kind: EntityKind::Invoice, id: 1 }));
        assert!(needs_request_id(&Command::Save { kind: EntityKind::StockMove, record: json!({}) }));
        assert!(needs_request_id(&Command::RunPayroll { period: "2026-12".into() }));
        assert!(needs_request_id(&Command::CompleteTransfer { id: 1 }));
        assert!(!needs_request_id(&Command::Save { kind: EntityKind::Customer, record: json!({}) }));
        assert!(!needs_request_id(&Command::DecideLeave { id: 1, approve: true }));
        assert!(needs_request_id(&Command::AwardRfq { id: 1, awards: Vec::new(), update_prices: false }));
        assert!(!needs_request_id(&Command::SendRfq { id: 1 }));
        let report = jerp_core::ProductionAction::ReportOperation { work_order_id: 1, operation: 0, report: Default::default() };
        assert!(needs_request_id(&Command::Production { action: report }));
        assert!(!needs_request_id(&Command::Production { action: jerp_core::ProductionAction::Reschedule }));
    }
}
