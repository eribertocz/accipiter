//! The executor of the tests: what it answers, when, and what it was asked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_ports::{
    ConcurrencySlot, Execution, ExecutionFailure, ExecutionLimits, Executor, PlanDocument,
    PortFuture,
};
use arrow::array::{RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema};

use super::{Pace, TestAudit, batch};

/// What the test executor does.
#[derive(Debug, Clone)]
pub enum Behavior {
    /// Gives a batch whose column is not of the type of the plan.
    OtherType,
    /// Delivers these batches, then succeeds.
    Rows(Vec<Vec<i64>>),
    /// Delivers one batch of texts, then succeeds.
    Texts(Vec<Option<&'static str>>),
    /// Delivers these batches, then fails.
    Fail(Vec<Vec<i64>>, ExecutionFailure),
    /// Delivers one batch, then waits until it is cancelled.
    UntilCancelled,
    /// Delivers the first batches, waits until its gate opens or it is cancelled, then delivers
    /// the others and ends as the failure says, if any.
    Gated(Vec<Vec<i64>>, Vec<Vec<i64>>, Option<ExecutionFailure>),
    /// Panics: an unexpected failure (ERR-1.9).
    Panic,
}

/// A batch of `texts`, the column `n` of a list of values.
fn texts_batch(texts: &[Option<&str>]) -> RecordBatch {
    let schema = Schema::new(vec![Field::new("n", DataType::Utf8, true)]);
    let column = Arc::new(StringArray::from(texts.to_vec()));
    RecordBatch::try_new(Arc::new(schema), vec![column]).unwrap()
}

/// An executor of the dialect `test` over `warehouse`.
pub struct TestExecutor {
    audit: Arc<TestAudit>,
    pub behavior: Mutex<Behavior>,
    /// Behaviors taken one per execution, before `behavior`.
    pub sequence: Mutex<std::collections::VecDeque<Behavior>>,
    /// The `manifest_id` of the publication of each execution.
    pub manifests: Mutex<Vec<String>>,
    pub documents: Mutex<Vec<Vec<u8>>>,
    pub limits: Mutex<Vec<ExecutionLimits>>,
    pub started_before_execution: AtomicBool,
    pub cancelled: AtomicBool,
    /// Whether the executions of [`Behavior::Gated`] go on.
    pub gate: AtomicBool,
    pub pace: Pace,
}

impl TestExecutor {
    pub fn new(audit: Arc<TestAudit>) -> Self {
        Self {
            audit,
            behavior: Mutex::new(Behavior::Rows(vec![vec![1, 2], vec![3]])),
            sequence: Mutex::new(std::collections::VecDeque::new()),
            manifests: Mutex::new(Vec::new()),
            documents: Mutex::new(Vec::new()),
            limits: Mutex::new(Vec::new()),
            started_before_execution: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            gate: AtomicBool::new(false),
            pace: Pace::default(),
        }
    }

    pub fn set(&self, behavior: Behavior) {
        *self.behavior.lock().unwrap() = behavior;
    }

    /// Lets the executions of [`Behavior::Gated`] go on.
    pub fn open_gate(&self) {
        self.gate.store(true, Ordering::SeqCst);
    }

    /// Waits for the gate: whether the execution was not cancelled meanwhile.
    fn pass_gate(&self, execution: &Execution<'_>) -> bool {
        // At most five seconds, so that a test that failed ends.
        for _ in 0..5_000 {
            if self.gate.load(Ordering::SeqCst) {
                return true;
            }
            if execution.cancellation.is_cancelled() {
                self.cancelled.store(true, Ordering::SeqCst);
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    pub fn executions(&self) -> usize {
        self.documents.lock().unwrap().len()
    }
}

/// A batch whose column `n` is not of the type of the plan.
fn batch_of_another_type() -> RecordBatch {
    let column: arrow::array::ArrayRef = Arc::new(arrow::array::Float64Array::from(vec![1.5]));
    RecordBatch::try_from_iter([("n", column)]).unwrap()
}

/// Delivers a batch of each of `rows`.
fn give(rows: &[Vec<i64>], deliver: &mut dyn FnMut(RecordBatch)) {
    for values in rows {
        deliver(batch(values));
    }
}

impl Executor for TestExecutor {
    fn serves(&self, dialect: &str, data_source: &str) -> bool {
        dialect == self.dialect() && data_source == "warehouse"
    }

    fn dialect(&self) -> &'static str {
        "test"
    }

    fn engine_version(&self) -> &'static str {
        "1.0.0"
    }

    fn execute(
        &self,
        execution: &Execution<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionFailure> {
        self.pace.pass();
        self.started_before_execution
            .store(self.audit.starts() > 0, Ordering::SeqCst);
        let (document, manifest) = (execution.plan.document.bytes(), execution.publication);
        self.documents.lock().unwrap().push(document.to_vec());
        self.limits.lock().unwrap().push(*execution.limits);
        let manifest = manifest.manifest_id().as_str().to_owned();
        self.manifests.lock().unwrap().push(manifest);
        let next = self.sequence.lock().unwrap().pop_front();
        let behavior = next.unwrap_or_else(|| self.behavior.lock().unwrap().clone());
        match behavior {
            Behavior::Rows(rows) => {
                give(&rows, deliver);
                Ok(())
            }
            Behavior::OtherType => {
                deliver(batch_of_another_type());
                Ok(())
            }
            Behavior::Texts(texts) => {
                deliver(texts_batch(&texts));
                Ok(())
            }
            Behavior::Fail(rows, failure) => {
                give(&rows, deliver);
                Err(failure)
            }
            Behavior::UntilCancelled => {
                deliver(batch(&[1]));
                while !execution.cancellation.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                self.cancelled.store(true, Ordering::SeqCst);
                Err(ExecutionFailure::Cancelled)
            }
            Behavior::Gated(before, after, failure) => {
                give(&before, deliver);
                if !self.pass_gate(execution) {
                    return Err(ExecutionFailure::Cancelled);
                }
                give(&after, deliver);
                failure.map_or(Ok(()), Err)
            }
            Behavior::Panic => panic!("disk /var/lib/accipiter/x.db is corrupt"),
        }
    }
}
