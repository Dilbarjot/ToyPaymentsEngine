//! Data models for the payment engine.
//!
//! This module contains the core types used throughout the payment system:
//! - Transaction types and their representations
//! - Account state and operations
//! - Type aliases for IDs

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::errors::ProcessingError;

pub type ClientId = u16;
pub type TransactionId = u32;

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum TransactionType {
    Deposit,
    Withdrawal,
    Dispute,
    Resolve,
    Chargeback,
}

/// Represents a transaction as received from the input CSV.
#[derive(Clone, Debug, Deserialize)]
pub struct InputTransaction {
    #[serde(rename = "type")]
    pub tx_type: TransactionType,

    pub client: ClientId,

    pub tx: TransactionId,

    #[serde(default)]
    pub amount: Option<Decimal>,
}

/// Represents a stored transaction that can be disputed.
/// Only deposits are stored as they are the only disputable transactions.
#[derive(Debug, Clone)]
pub struct StoredTransaction {
    pub client_id: ClientId,

    pub amount: Decimal,

    pub is_disputed: bool,
}

/// Represents a client's account state including balances and lock status.
#[derive(Debug, Serialize)]
pub struct Account {
    #[serde(rename = "client")]
    pub id: ClientId,

    #[serde(serialize_with = "serialize_decimal")]
    pub available: Decimal,

    #[serde(serialize_with = "serialize_decimal")]
    pub held: Decimal,

    #[serde(serialize_with = "serialize_decimal")]
    pub total: Decimal,

    pub locked: bool,
}

impl Account {
    /// Creates a new account with zero balances and unlocked status.
    pub fn new(id: ClientId) -> Self {
        Account {
            id,
            available: Decimal::ZERO,
            held: Decimal::ZERO,
            total: Decimal::ZERO,
            locked: false,
        }
    }

    /// Deposits funds into the account.
    ///
    /// # Errors
    /// - `AccountLocked` if the account is frozen due to a chargeback
    pub fn deposit(&mut self, amount: Decimal) -> Result<(), ProcessingError> {
        if self.locked {
            return Err(ProcessingError::AccountLocked { client_id: self.id });
        }

        self.available += amount;
        self.total += amount;

        Ok(())
    }

    /// Withdraws funds from the account.
    ///
    /// # Errors
    /// - `AccountLocked` if the account is frozen
    /// - `InsufficientFunds` if available balance is less than withdrawal amount
    pub fn withdraw(&mut self, amount: Decimal) -> Result<(), ProcessingError> {
        if self.locked {
            return Err(ProcessingError::AccountLocked { client_id: self.id });
        }

        if self.available < amount {
            return Err(ProcessingError::InsufficientFunds { client_id: self.id });
        }

        self.available -= amount;
        self.total -= amount;

        Ok(())
    }

    /// Dispute a transaction amount, moving it from available to held.
    ///
    /// # Design Decision
    /// Disputes are allowed even if they would result in negative available funds.
    /// This matches real-world banking where you can dispute a transaction even after
    /// spending some of the deposited money. The total funds remain unchanged during
    /// a dispute, only the allocation between available and held changes.
    pub fn dispute(&mut self, amount: Decimal) -> Result<(), ProcessingError> {
        if self.locked {
            return Err(ProcessingError::AccountLocked { client_id: self.id });
        }

        self.available -= amount;
        self.held += amount;

        Ok(())
    }

    /// Resolves a dispute, releasing held funds back to available.
    ///
    /// # Errors
    /// - `AccountLocked` if the account is frozen
    /// - `InsufficientHeldFunds` if held balance is less than the resolution amount
    pub fn resolve(&mut self, amount: Decimal) -> Result<(), ProcessingError> {
        if self.locked {
            return Err(ProcessingError::AccountLocked { client_id: self.id });
        }

        if self.held < amount {
            return Err(ProcessingError::InsufficientHeldFunds { client_id: self.id });
        }

        self.held -= amount;
        self.available += amount;

        Ok(())
    }

    /// Processes a chargeback, removing held funds and locking the account.
    ///
    /// Once an account is locked due to a chargeback, no further transactions
    /// can be processed on it.
    ///
    /// # Errors
    /// - `AccountLocked` if the account is already frozen
    /// - `InsufficientHeldFunds` if held balance is less than the chargeback amount
    pub fn chargeback(&mut self, amount: Decimal) -> Result<(), ProcessingError> {
        if self.locked {
            return Err(ProcessingError::AccountLocked { client_id: self.id });
        }

        if self.held < amount {
            return Err(ProcessingError::InsufficientHeldFunds { client_id: self.id });
        }

        self.held -= amount;
        self.total -= amount;
        self.locked = true;

        Ok(())
    }
}

/// Serializes a Decimal value to a string with exactly 4 decimal places.
///
/// This ensures consistent output format regardless of the internal precision
/// of the decimal value.
fn serialize_decimal<S>(x: &Decimal, s: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    // Round to 4 decimal places to ensure consistency
    let rounded = x.round_dp(4);
    s.serialize_str(&format!("{rounded:.4}"))
}
