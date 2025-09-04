use std::error::Error;

use payments_engine::engine::PaymentEngine;
use payments_engine::models::InputTransaction;

fn main() -> Result<(), Box<dyn Error>> {
    let file_path = std::env::args()
        .nth(1)
        .ok_or("Please provide a CSV file path.")?;
    let mut engine = PaymentEngine::new();
    let mut rdr = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_path(file_path)?;
    for result in rdr.deserialize::<InputTransaction>() {
        match result {
            Ok(tx) => {
                if let Err(e) = engine.process(&tx) {
                    // In a real-world system, we might push these errors to a dead-letter queue
                    // or a structured logging service for alerting. For this exercise, printing
                    // to stderr is a simple and effective way to report issues without
                    // halting the entire batch process.
                    eprintln!(
                        "Warning: Failed to process transaction {} for client {}: {}",
                        tx.tx, tx.client, e
                    );
                }
            }
            Err(e) => {
                eprintln!("Warning: Skipping malformed CSV record: {e}");
            }
        }
    }
    let mut wtr = csv::Writer::from_writer(std::io::stdout());
    for account in engine.accounts.values() {
        wtr.serialize(account)?;
    }
    wtr.flush()?;
    Ok(())
}
