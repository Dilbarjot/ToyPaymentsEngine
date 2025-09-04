//! Payment engine that processes transactions and maintains client account state.
//!
//! # Design Decisions
//! - Only deposit transactions can be disputed (withdrawals are final)
//! - Transactions are processed chronologically as they appear in the file
//! - Invalid transactions are logged but don't halt processing

use std::collections::HashMap;

use rust_decimal::Decimal;

use crate::errors::ProcessingError;
use crate::models::{
    Account, ClientId, InputTransaction, StoredTransaction, TransactionId, TransactionType,
};

pub struct PaymentEngine {
    pub accounts: HashMap<ClientId, Account>,
    transactions: HashMap<TransactionId, StoredTransaction>,
}

impl Default for PaymentEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PaymentEngine {
    pub fn new() -> Self {
        PaymentEngine {
            accounts: HashMap::new(),
            transactions: HashMap::new(),
        }
    }

    /// Processes a single transaction, updating account states as needed.
    ///
    /// Transactions are processed based on their type:
    /// - Deposits and withdrawals modify account balances
    /// - Disputes, resolves, and chargebacks affect transaction states
    ///
    /// # Errors
    /// Returns specific errors for invalid operations (insufficient funds,
    /// locked accounts, missing transactions, etc.)
    pub fn process(&mut self, tx: &InputTransaction) -> Result<(), ProcessingError> {
        match tx.tx_type {
            TransactionType::Chargeback => self.handle_chargeback(tx),
            TransactionType::Deposit => self.handle_deposit(tx),
            TransactionType::Dispute => self.handle_dispute(tx),
            TransactionType::Resolve => self.handle_resolve(tx),
            TransactionType::Withdrawal => self.handle_withdrawal(tx),
        }
    }

    fn get_disputed_transaction_mut<'a>(
        transactions: &'a mut HashMap<TransactionId, StoredTransaction>,
        client_id: &ClientId,
        tx_id: &TransactionId,
    ) -> Result<&'a mut StoredTransaction, ProcessingError> {
        let stored_tx =
            transactions
                .get_mut(tx_id)
                .ok_or(ProcessingError::TransactionNotFound {
                    transaction_id: *tx_id,
                })?;

        if stored_tx.client_id != *client_id {
            return Err(ProcessingError::ClientMismatch {
                expected_client_id: stored_tx.client_id,
                found_client_id: *client_id,
            });
        }

        if !stored_tx.is_disputed {
            return Err(ProcessingError::TransactionNotDisputed {
                transaction_id: *tx_id,
            });
        }

        Ok(stored_tx)
    }

    fn handle_chargeback(&mut self, tx: &InputTransaction) -> Result<(), ProcessingError> {
        let InputTransaction {
            client: client_id,
            tx: tx_id,
            ..
        } = tx;

        let stored_tx =
            Self::get_disputed_transaction_mut(&mut self.transactions, client_id, tx_id)?;

        let amount = stored_tx.amount;

        let account =
            self.accounts
                .get_mut(&tx.client)
                .ok_or(ProcessingError::AccountNotFound {
                    client_id: tx.client,
                })?;

        account.chargeback(amount)?;

        Ok(())
    }

    fn handle_deposit(&mut self, tx: &InputTransaction) -> Result<(), ProcessingError> {
        let amount = tx.amount.ok_or(ProcessingError::MissingAmount {
            transaction_id: tx.tx,
        })?;

        if amount <= Decimal::ZERO {
            return Err(ProcessingError::InvalidAmount {
                amount,
                transaction_id: tx.tx,
            });
        }

        let account = self
            .accounts
            .entry(tx.client)
            .or_insert_with(|| Account::new(tx.client));

        account.deposit(amount)?;

        // NOTE: This is a key memory optimization. We only store deposit transactions because,
        // in this model, they are the only transaction type that can be disputed. This is based
        // on the real-world assumption that customers dispute charges, not their own withdrawals.
        // If business requirements were to change to allow disputing withdrawals, this logic
        // would need to be expanded.
        self.transactions.insert(
            tx.tx,
            StoredTransaction {
                client_id: tx.client,
                amount,
                is_disputed: false,
            },
        );

        Ok(())
    }

    fn handle_dispute(&mut self, tx: &InputTransaction) -> Result<(), ProcessingError> {
        let stored_tx =
            self.transactions
                .get_mut(&tx.tx)
                .ok_or(ProcessingError::TransactionNotFound {
                    transaction_id: tx.tx,
                })?;

        if stored_tx.client_id != tx.client {
            return Err(ProcessingError::ClientMismatch {
                expected_client_id: stored_tx.client_id,
                found_client_id: tx.client,
            });
        }

        if stored_tx.is_disputed {
            return Err(ProcessingError::TransactionAlreadyDisputed {
                transaction_id: tx.tx,
            });
        }

        let account =
            self.accounts
                .get_mut(&tx.client)
                .ok_or(ProcessingError::AccountNotFound {
                    client_id: tx.client,
                })?;

        account.dispute(stored_tx.amount)?;
        stored_tx.is_disputed = true;

        Ok(())
    }

    fn handle_resolve(&mut self, tx: &InputTransaction) -> Result<(), ProcessingError> {
        let InputTransaction {
            client: client_id,
            tx: tx_id,
            ..
        } = tx;

        let stored_tx =
            Self::get_disputed_transaction_mut(&mut self.transactions, client_id, tx_id)?;

        let amount = stored_tx.amount;

        let account =
            self.accounts
                .get_mut(&tx.client)
                .ok_or(ProcessingError::AccountNotFound {
                    client_id: tx.client,
                })?;

        account.resolve(amount)?;

        stored_tx.is_disputed = false;

        Ok(())
    }

    fn handle_withdrawal(&mut self, tx: &InputTransaction) -> Result<(), ProcessingError> {
        let amount = tx.amount.ok_or(ProcessingError::MissingAmount {
            transaction_id: tx.tx,
        })?;

        if amount <= Decimal::ZERO {
            return Err(ProcessingError::InvalidAmount {
                amount,
                transaction_id: tx.tx,
            });
        }

        let account =
            self.accounts
                .get_mut(&tx.client)
                .ok_or(ProcessingError::AccountNotFound {
                    client_id: tx.client,
                })?;
        account.withdraw(amount)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;
    fn setup_engine_with_deposit(
        tx_id: u32,
        client_id: u16,
        amount: Decimal,
    ) -> (PaymentEngine, InputTransaction) {
        let mut engine = PaymentEngine::new();
        let deposit_tx = InputTransaction {
            tx_type: TransactionType::Deposit,
            client: client_id,
            tx: tx_id,
            amount: Some(amount),
        };
        engine.process(&deposit_tx).unwrap();
        (engine, deposit_tx)
    }

    #[test]
    fn test_dispute_resolve_total_unchanged() {
        let mut account = Account::new(1);
        account.deposit(dec!(100.0)).unwrap();

        let initial_total = account.total;

        account.dispute(dec!(50.0)).unwrap();
        assert_eq!(account.total, initial_total);
        assert_eq!(account.available, dec!(50.0));
        assert_eq!(account.held, dec!(50.0));

        account.resolve(dec!(50.0)).unwrap();
        assert_eq!(account.total, initial_total);
        assert_eq!(account.available, dec!(100.0));
        assert_eq!(account.held, dec!(0.0));
    }

    #[test]
    fn test_withdrawal_fails_with_insufficient_funds() {
        let (mut engine, _) = setup_engine_with_deposit(1, 1, dec!(10.0));
        let withdrawal_tx = InputTransaction {
            tx_type: TransactionType::Withdrawal,
            client: 1,
            tx: 2,
            amount: Some(dec!(20.0)),
        };

        let result = engine.process(&withdrawal_tx);
        assert!(matches!(
            result,
            Err(ProcessingError::InsufficientFunds { client_id: 1 })
        ));
        assert_eq!(engine.accounts.get(&1).unwrap().available, dec!(10.0));
    }

    #[test]
    fn test_full_dispute_chargeback_cycle() {
        let (mut engine, _) = setup_engine_with_deposit(1, 1, dec!(100.0));
        let dispute_tx = InputTransaction {
            tx_type: TransactionType::Dispute,
            client: 1,
            tx: 1,
            amount: None,
        };
        engine.process(&dispute_tx).unwrap();
        let account = engine.accounts.get(&1).unwrap();
        assert_eq!(account.available, dec!(0.0));
        assert_eq!(account.held, dec!(100.0));
        assert_eq!(account.total, dec!(100.0));
        let chargeback_tx = InputTransaction {
            tx_type: TransactionType::Chargeback,
            client: 1,
            tx: 1,
            amount: None,
        };
        engine.process(&chargeback_tx).unwrap();
        let account = engine.accounts.get(&1).unwrap();
        assert_eq!(account.available, dec!(0.0));
        assert_eq!(account.held, dec!(0.0));
        assert_eq!(account.total, dec!(0.0));
        assert!(account.locked);
    }

    #[test]
    fn test_disputing_a_non_existent_transaction_is_ignored() {
        let mut engine = PaymentEngine::new();
        let dispute_tx = InputTransaction {
            tx_type: TransactionType::Dispute,
            client: 1,
            tx: 999,
            amount: None,
        };
        let result = engine.process(&dispute_tx);
        assert!(matches!(
            result,
            Err(ProcessingError::TransactionNotFound {
                transaction_id: 999,
            })
        ));
        assert!(!engine.accounts.contains_key(&1));
    }

    #[test]
    fn all_mutating_operations_fail_on_a_locked_account() {
        let (mut engine, _) = setup_engine_with_deposit(1, 1, dec!(100.0));
        engine
            .process(&InputTransaction {
                tx_type: TransactionType::Dispute,
                client: 1,
                tx: 1,
                amount: None,
            })
            .unwrap();
        engine
            .process(&InputTransaction {
                tx_type: TransactionType::Chargeback,
                client: 1,
                tx: 1,
                amount: None,
            })
            .unwrap();
        let account = engine.accounts.get(&1).unwrap();
        assert!(account.locked);
        let initial_account_state = account.total;
        let deposit_tx = InputTransaction {
            tx_type: TransactionType::Deposit,
            client: 1,
            tx: 2,
            amount: Some(dec!(50.0)),
        };
        let withdraw_tx = InputTransaction {
            tx_type: TransactionType::Withdrawal,
            client: 1,
            tx: 3,
            amount: Some(dec!(1.0)),
        };
        assert!(matches!(
            engine.process(&deposit_tx),
            Err(ProcessingError::AccountLocked { client_id: 1 })
        ));

        assert!(matches!(
            engine.process(&withdraw_tx),
            Err(ProcessingError::AccountLocked { client_id: 1 })
        ));
        assert_eq!(
            engine.accounts.get(&1).unwrap().total,
            initial_account_state
        );
    }

    #[cfg(test)]
    mod edge_case_tests {
        use super::*;
        use rust_decimal_macros::dec;

        #[test]
        fn test_negative_amount_deposit_rejected() {
            let mut engine = PaymentEngine::new();
            let amount = dec!(-10.0);
            let tx = InputTransaction {
                tx_type: TransactionType::Deposit,
                client: 1,
                tx: 1,
                amount: Some(amount),
            };
            assert!(matches!(
                engine.process(&tx),
                Err(ProcessingError::InvalidAmount {
                    amount: error_amount,
                    transaction_id: 1,
                }) if error_amount == amount
            ));
        }

        #[test]
        fn test_zero_amount_deposit_rejected() {
            let mut engine = PaymentEngine::new();
            let amount = dec!(0.0);

            let tx = InputTransaction {
                tx_type: TransactionType::Deposit,
                client: 1,
                tx: 1,
                amount: Some(amount),
            };
            assert!(matches!(
                engine.process(&tx),
                Err(ProcessingError::InvalidAmount {
                    amount: error_amount,
                    transaction_id: 1
                }) if error_amount == amount
            ));
        }

        #[test]
        fn test_negative_amount_withdrawal_rejected() {
            let mut engine = PaymentEngine::new();
            let amount = dec!(-10.0);

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            let tx = InputTransaction {
                tx_type: TransactionType::Withdrawal,
                client: 1,
                tx: 2,
                amount: Some(amount),
            };
            assert!(matches!(
                engine.process(&tx),
                Err(ProcessingError::InvalidAmount {
                    amount: error_amount,
                    transaction_id: 2
                })if error_amount == amount
            ));
        }

        #[test]
        fn test_dispute_nonexistent_transaction() {
            let mut engine = PaymentEngine::new();
            let tx = InputTransaction {
                tx_type: TransactionType::Dispute,
                client: 1,
                tx: 999,
                amount: None,
            };
            assert!(matches!(
                engine.process(&tx),
                Err(ProcessingError::TransactionNotFound {
                    transaction_id: 999,
                })
            ));
        }

        #[test]
        fn test_dispute_wrong_client() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            let tx = InputTransaction {
                tx_type: TransactionType::Dispute,
                client: 2,
                tx: 1,
                amount: None,
            };
            assert!(matches!(
                engine.process(&tx),
                Err(ProcessingError::ClientMismatch {
                    expected_client_id: 1,
                    found_client_id: 2
                })
            ));
        }

        #[test]
        fn test_dispute_can_create_negative_available_balance() {
            let mut engine = PaymentEngine::new();

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Withdrawal,
                    client: 1,
                    tx: 2,
                    amount: Some(dec!(75.0)),
                })
                .unwrap();

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();

            let account = engine.accounts.get(&1).unwrap();
            assert_eq!(account.available, dec!(-75.0));
            assert_eq!(account.held, dec!(100.0));
            assert_eq!(account.total, dec!(25.0));
        }

        #[test]
        fn test_withdrawal_fails_with_negative_available_balance() {
            let mut engine = PaymentEngine::new();

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Withdrawal,
                    client: 1,
                    tx: 2,
                    amount: Some(dec!(75.0)),
                })
                .unwrap();

            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();

            let result = engine.process(&InputTransaction {
                tx_type: TransactionType::Withdrawal,
                client: 1,
                tx: 3,
                amount: Some(dec!(10.0)),
            });

            assert!(matches!(
                result,
                Err(ProcessingError::InsufficientFunds { .. })
            ));
        }

        #[test]
        fn test_double_dispute_same_transaction() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            let result = engine.process(&InputTransaction {
                tx_type: TransactionType::Dispute,
                client: 1,
                tx: 1,
                amount: None,
            });
            assert!(matches!(
                result,
                Err(ProcessingError::TransactionAlreadyDisputed { transaction_id: 1 })
            ));
        }

        #[test]
        fn test_resolve_without_dispute() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            let result = engine.process(&InputTransaction {
                tx_type: TransactionType::Resolve,
                client: 1,
                tx: 1,
                amount: None,
            });
            assert!(matches!(
                result,
                Err(ProcessingError::TransactionNotDisputed { transaction_id: 1 })
            ));
        }

        #[test]
        fn test_chargeback_without_dispute() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            let result = engine.process(&InputTransaction {
                tx_type: TransactionType::Chargeback,
                client: 1,
                tx: 1,
                amount: None,
            });
            assert!(matches!(
                result,
                Err(ProcessingError::TransactionNotDisputed { transaction_id: 1 })
            ));
        }

        #[test]
        fn test_operations_on_locked_account() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Chargeback,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            assert!(engine.accounts.get(&1).unwrap().locked);
            assert!(matches!(
                engine.process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 2,
                    amount: Some(dec!(50.0)),
                }),
                Err(ProcessingError::AccountLocked { client_id: 1 })
            ));
            assert!(matches!(
                engine.process(&InputTransaction {
                    tx_type: TransactionType::Withdrawal,
                    client: 1,
                    tx: 3,
                    amount: Some(dec!(1.0)),
                }),
                Err(ProcessingError::AccountLocked { client_id: 1 })
            ));
        }

        #[test]
        fn test_withdrawal_on_new_account_fails() {
            let mut engine = PaymentEngine::new();
            let tx = InputTransaction {
                tx_type: TransactionType::Withdrawal,
                client: 1,
                tx: 1,
                amount: Some(dec!(10.0)),
            };
            assert!(matches!(
                engine.process(&tx),
                Err(ProcessingError::AccountNotFound { client_id: 1 })
            ));
        }

        #[test]
        fn test_precision_four_decimal_places() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(10.1234)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Withdrawal,
                    client: 1,
                    tx: 2,
                    amount: Some(dec!(5.5678)),
                })
                .unwrap();
            let account = engine.accounts.get(&1).unwrap();
            assert_eq!(account.available, dec!(4.5556));
            assert_eq!(account.total, dec!(4.5556));
        }

        #[test]
        fn test_dispute_withdrawal_naturally_fails() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Withdrawal,
                    client: 1,
                    tx: 2,
                    amount: Some(dec!(50.0)),
                })
                .unwrap();
            let result = engine.process(&InputTransaction {
                tx_type: TransactionType::Dispute,
                client: 1,
                tx: 2,
                amount: None,
            });
            assert!(matches!(
                result,
                Err(ProcessingError::TransactionNotFound { transaction_id: 2 })
            ));
        }

        #[test]
        fn test_multiple_disputes_different_transactions() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 2,
                    amount: Some(dec!(50.0)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 2,
                    amount: None,
                })
                .unwrap();
            let account = engine.accounts.get(&1).unwrap();
            assert_eq!(account.available, dec!(0.0));
            assert_eq!(account.held, dec!(150.0));
            assert_eq!(account.total, dec!(150.0));
        }

        #[test]
        fn test_resolve_then_dispute_again() {
            let mut engine = PaymentEngine::new();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Deposit,
                    client: 1,
                    tx: 1,
                    amount: Some(dec!(100.0)),
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Resolve,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            engine
                .process(&InputTransaction {
                    tx_type: TransactionType::Dispute,
                    client: 1,
                    tx: 1,
                    amount: None,
                })
                .unwrap();
            let account = engine.accounts.get(&1).unwrap();
            assert_eq!(account.available, dec!(0.0));
            assert_eq!(account.held, dec!(100.0));
        }

        #[test]
        fn test_max_client_id() {
            let mut engine = PaymentEngine::new();
            let tx = InputTransaction {
                tx_type: TransactionType::Deposit,
                client: u16::MAX,
                tx: 1,
                amount: Some(dec!(100.0)),
            };
            engine.process(&tx).unwrap();
            assert!(engine.accounts.contains_key(&u16::MAX));
        }

        #[test]
        fn test_max_transaction_id() {
            let mut engine = PaymentEngine::new();
            let tx = InputTransaction {
                tx_type: TransactionType::Deposit,
                client: 1,
                tx: u32::MAX,
                amount: Some(dec!(100.0)),
            };
            engine.process(&tx).unwrap();
            assert!(engine.transactions.contains_key(&u32::MAX));
        }
    }
}
