//! The test count of the use of the metrics and fields.

use std::sync::Mutex;

use accipiter_ports::UsageCounter;

/// Keeps what every counted request asked for: its metrics, then its dimensions.
#[derive(Debug, Default)]
pub struct TestUsage(pub Mutex<Vec<(Vec<String>, Vec<String>)>>);

impl UsageCounter for TestUsage {
    fn count(&self, metrics: &[String], dimensions: &[String]) {
        let asked = (metrics.to_vec(), dimensions.to_vec());
        self.0.lock().unwrap().push(asked);
    }
}
