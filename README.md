# Payments Engine

This is an implementation of a simple toy payments engine in Rust. It processes financial transactions from a CSV file
and outputs the final state of all client accounts.

The primary focus of this implementation is on **correctness, robustness, and a maintainable design** that reflects
production-quality software engineering principles.

## Features

- Processes deposits, withdrawals, disputes, resolutions, and chargebacks
- Maintains account balances with 4 decimal place precision
- Handles transaction disputes that may result in negative available balances
- Locks accounts after chargebacks to prevent further transactions
- Streams input data for memory efficiency with large datasets

## Example

Given this input:

```csv
type, client, tx, amount
deposit, 1, 1, 100.0
deposit, 2, 2, 200.0
deposit, 3, 3, 300.0
withdrawal, 2, 4, 50.0
dispute, 1, 1,
deposit, 4, 5, 400.0
dispute, 3, 3,
resolve, 1, 1,
chargeback, 3, 3,
withdrawal, 4, 6, 100.0
```

The engine produces:

```csv
client,available,held,total,locked
1,100.0000,0.0000,100.0000,false
4,300.0000,0.0000,300.0000,false
2,150.0000,0.0000,150.0000,false
3,0.0000,0.0000,0.0000,true
```

## How to Run

### Build

```bash
cargo build --release
```

### Test

The comprehensive test suite, including all unit and edge-case tests, can be run with:

```bash
cargo test --all-features
```

### Execute

The engine reads from a file path (the first argument) and writes to `stdout`:

```bash
cargo run --release -- transactions.csv > accounts.csv
```

## Design Philosophy

My approach was to build this engine as if it were a core service in a real production environment. This led to several
key architectural and design decisions:

1. **Architecture: A Library-First Approach**
   The project is structured as a Rust library (`payments_engine`) with a
   thin binary wrapper. This is a deliberate choice to enforce a clean separation of concerns. The core business logic
   is completely decoupled from the I/O layer, making it highly testable, reusable, and easier to reason about.

2. **Correctness is Non-Negotiable**
   In a payments system, correctness is the highest priority.
    - **Financial Precision:** All monetary calculations use the `rust_decimal` crate to prevent floating-point errors.
    - **Typed Error Handling:** All possible business logic failures are modeled as a typed `ProcessingError` enum using
      `thiserror`. This makes invalid state transitions a compile-time impossibility where possible and ensures that all
      error paths are explicitly handled.

3. **Efficiency by Design**
   The engine is designed for efficiency and robustness against large datasets, addressing the hints in the
   specification.
    - **Streaming:** The input CSV is processed as a stream, never loading the entire file into memory. This ensures a
      low, constant memory footprint.
    - **Strategic Caching:** To handle disputes, **only deposit transactions are stored in the history**. This is a key
      assumption based on the problem domain (clients dispute charges, not their own withdrawals). This choice
      effectively halves the potential memory usage for the transaction log, a critical optimization given the `u32`
      transaction ID space.

4. **Maintainability and Idiomatic Rust**
   The code should be as clear as possible for the next engineer.
    - **Disjoint Borrows:** A good example of this focus is the shared validation logic for resolves and chargebacks. To
      avoid code duplication while satisfying the borrow checker, the helper function uses a **"split borrow"** pattern,
      taking direct references to the internal `HashMap`s instead of a mutable reference to the entire `PaymentEngine`.
      This is a deliberate choice that makes the function's dependencies explicit, prevents complex lifetime issues, and
      is a hallmark of idiomatic, maintainable Rust.
    - **Encapsulation:** All logic for modifying an account's state is encapsulated in methods on the `Account` struct,
      preventing uncontrolled state changes.

5. **Defensive Account Creation**
   The specification states "If a client doesn't exist create a new record". I have
   interpreted this rule defensively. An account is only created upon the first deposit transaction. Any other
   transaction type for a non-existent client ID is treated as an error and ignored. This prevents state pollution from
   invalid or malicious withdrawal attempts on non-existent accounts and ensures that the final output only contains
   accounts that have legitimately held a balance.

6. **Real-World Banking Semantics**
   Disputes are allowed even when they would create negative available balances,
   matching real-world banking behavior where you can dispute a transaction even after spending some of the deposited
   funds. This creates an "overdraft-like" state where:
    - Available balance can be negative
    - Total balance remains accurate (available + held)
    - Withdrawals are still blocked when available < 0

## Input Format Requirements

The csv parser expects a **strictly well-formed CSV** as input, adhering to the following rules:

1. **Header:** A header row (`type,client,tx,amount`) must be present.
2. **Consistent Record Length:** Every record (row) must contain exactly four fields, corresponding to the header.

### Handling Transactions Without an Amount

For transaction types that do not logically have an `amount` (e.g., `dispute`, `resolve`, `chargeback`), the `amount`
field must still be present in the record but should be left empty.

**Correct Format:**

```csv 
type,client,tx,amount
dispute,1,1,
```

**Incorrect Format:**

```csv
type,client,tx,amount
dispute,1,1
```

## Future Considerations

- **Memory Management:** For a system running indefinitely, the `transactions` map could grow very large. A
  production-ready version would likely evict non-disputed transactions older than a business-defined chargeback
  window (e.g., 90 days).
- **Concurrency Model:** The current single-threaded engine is perfect for CLI batch processing. To adapt this for a
  server environment handling multiple concurrent requests, the PaymentEngine instance could be wrapped in an
  `Arc<Mutex>`. This would make it thread-safe, allowing it to be shared across an async runtime like Tokio or a thread
  pool. No changes to the core engine logic would be needed, which is a benefit of the current encapsulated design.
- **Taking it to Production:** If this engine were to go live, the next step would be observability. Right now, it runs
  silently. To operate it safely, we'd need to answer a few key questions in real-time:
    - **"Is the system healthy?"** We would need basic metrics on transaction throughput and error rates. If we suddenly
      start seeing a spike in `TransactionNotFound` errors, we would know an upstream partner is sending us bad data.
    - **"Are we making money?"** We would want business metrics tracking the total volume of deposits and withdrawals.
    - **"Are we being defrauded?"** This is the most critical one. We would build a dashboard to monitor the rate of
      disputes and chargebacks. A sudden increase in chargebacks would trigger an alert for our risk team to investigate
      potential fraud, like the deposit-withdraw-chargeback cycle mentioned in the original problem description.

---
