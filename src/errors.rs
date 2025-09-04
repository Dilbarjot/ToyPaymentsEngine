use rust_decimal::Decimal;
use thiserror::Error;

use crate::models::{ClientId, TransactionId};

#[derive(Debug, Error, PartialEq)]
pub enum ProcessingError {
    #[error("Account not found with client id: {client_id}")]
    AccountNotFound { client_id: ClientId },

    #[error("Client account {client_id} is locked")]
    AccountLocked { client_id: ClientId },

    #[error("Client account mismatch, expected: {expected_client_id} but found: {found_client_id}")]
    ClientMismatch {
        expected_client_id: ClientId,
        found_client_id: ClientId,
    },

    #[error("Client account {client_id} has insufficient funds")]
    InsufficientFunds { client_id: ClientId },

    #[error("Client account {client_id} has insufficient Held funds")]
    InsufficientHeldFunds { client_id: ClientId },

    #[error("Referenced transaction ID {transaction_id} not found")]
    TransactionNotFound { transaction_id: TransactionId },

    #[error("Transaction {transaction_id} is not a deposit and cannot be disputed")]
    InvalidDisputeTarget { transaction_id: TransactionId },

    #[error("Missing amount in transaction {transaction_id}")]
    MissingAmount { transaction_id: TransactionId },

    #[error("Transaction {transaction_id} is not currently under dispute")]
    TransactionNotDisputed { transaction_id: TransactionId },

    #[error("Transaction {transaction_id} is already under dispute")]
    TransactionAlreadyDisputed { transaction_id: TransactionId },

    #[error("Invalid transaction {transaction_id}: amount {amount} must be a positive number")]
    InvalidAmount {
        amount: Decimal,
        transaction_id: TransactionId,
    },
}
