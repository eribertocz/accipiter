//! One worker process seen from the main process: started from the `accipiter-worker` binary,
//! reached only through its standard streams (EXD-1.1, EXD-1.4), and executing one query at a
//! time (EXD-1.2).

use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::{Clock, MonotonicInstant};
use arrow::array::RecordBatch;

use crate::channel::{Frame, read_frame, write_message};
use crate::messages::{Order, QueryFailure, Report, StartOrder, StartRefusal, WorkerQuery};
use crate::temporary::empty_directory;

/// Why a worker process did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartFailure {
    /// The process could not be launched, or ended before it answered.
    Launch,
    /// It refused to start (EXD-2.2, EXD-3).
    Refused(StartRefusal),
}

/// Why a query did not give a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunFailure {
    /// The process ended or its channel broke during the query (EXD-1.5).
    Lost,
    /// The query failed inside the process, which keeps serving.
    Query(QueryFailure),
}

/// A started worker process.
#[derive(Debug)]
pub struct WorkerProcess {
    child: Child,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
    process_id: u32,
    temporary_directory: PathBuf,
    queries: u64,
    started_at: MonotonicInstant,
}

impl WorkerProcess {
    /// Launches `program` and sends it `start`; returns once its engine is prepared. The
    /// process has no channel but its standard input and output; its standard error is that of
    /// the main process.
    ///
    /// # Errors
    ///
    /// [`StartFailure`] when it cannot be launched or refuses to start.
    pub fn start(
        program: &Path,
        start: StartOrder,
        clock: &Arc<dyn Clock>,
    ) -> Result<Self, StartFailure> {
        let mut child = Command::new(program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|_| StartFailure::Launch)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            stop_child(&mut child);
            return Err(StartFailure::Launch);
        };
        let temporary_directory = start.preparation.temporary_directory().clone();
        let mut process = Self {
            child,
            input: BufWriter::new(input),
            output: BufReader::new(output),
            process_id: 0,
            temporary_directory,
            queries: 0,
            started_at: clock.now_monotonic(),
        };
        match process.handshake(start) {
            Ok(process_id) => {
                process.process_id = process_id;
                Ok(process)
            }
            Err(failure) => {
                process.kill();
                Err(failure)
            }
        }
    }

    fn handshake(&mut self, start: StartOrder) -> Result<u32, StartFailure> {
        write_message(&mut self.input, &Order::Start(start)).map_err(|_| StartFailure::Launch)?;
        match read_frame::<Report>(&mut self.output) {
            Ok(Some(Frame::Message(Report::Started(started)))) => Ok(started.process_id),
            Ok(Some(Frame::Message(Report::Refused(refusal)))) => {
                Err(StartFailure::Refused(refusal))
            }
            _ => Err(StartFailure::Launch),
        }
    }

    /// The identifier the system gives the process.
    #[must_use]
    pub const fn process_id(&self) -> u32 {
        self.process_id
    }

    /// The number of queries it was sent.
    #[must_use]
    pub const fn queries(&self) -> u64 {
        self.queries
    }

    /// How long it has lived, by `clock`.
    #[must_use]
    pub fn lifetime(&self, clock: &Arc<dyn Clock>) -> Duration {
        clock.now_monotonic().duration_since(self.started_at)
    }

    /// Sends `query` and reads its whole result.
    ///
    /// # Errors
    ///
    /// [`RunFailure::Lost`] when the process ends or the channel breaks during the query, and
    /// [`RunFailure::Query`] when the query fails inside the process.
    pub fn run(&mut self, query: &WorkerQuery) -> Result<Vec<RecordBatch>, RunFailure> {
        self.queries += 1;
        write_message(&mut self.input, &Order::Query(query.clone()))
            .map_err(|_| RunFailure::Lost)?;
        let mut batches = Vec::new();
        loop {
            match read_frame::<Report>(&mut self.output) {
                Ok(Some(Frame::Batch(batch))) => batches.push(batch),
                Ok(Some(Frame::Message(Report::Finished))) => return Ok(batches),
                Ok(Some(Frame::Message(Report::Failed(failure)))) => {
                    return Err(RunFailure::Query(failure));
                }
                Ok(Some(Frame::Message(_)) | None) | Err(_) => return Err(RunFailure::Lost),
            }
        }
    }

    /// Ends a free process: closes its channel, so that it empties its temporary directory and
    /// exits (EXD-3.5), and waits for it.
    pub fn stop(self) {
        let Self {
            mut child,
            input,
            output,
            ..
        } = self;
        drop(input);
        drop(output);
        let _ = child.wait();
    }

    /// Ends a process that was lost or failed: terminates it, waits for it and empties its
    /// temporary directory in its place (EXD-1.5, EXD-3.5).
    pub fn kill(mut self) {
        stop_child(&mut self.child);
        let _ = empty_directory(&self.temporary_directory);
    }
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
