//! One worker process seen from the main process: started from the `accipiter-worker` binary,
//! reached only through its standard streams (EXD-1.1, EXD-1.4), and executing one query at a
//! time (EXD-1.2). The main process counts the rows and the time of the query and interrupts
//! it (EXD-6.1 to EXD-6.3).

use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use accipiter_ports::{Clock, MonotonicInstant};
use arrow::array::RecordBatch;

use crate::channel::{ChannelError, Frame, read_frame, write_message};
use crate::extension_directory;
use crate::failure::ExecutionError;
use crate::messages::{Order, QueryFailure, Report, StartOrder, StartRefusal, WorkerQuery};
use crate::meter::{Meter, POLL_INTERVAL};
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunFailure {
    /// The process ended or its channel broke during the query (EXD-1.5).
    Lost,
    /// The query failed inside the process, which keeps serving.
    Query(QueryFailure),
    /// The main process stopped the query, and the process confirmed the interruption.
    Stopped(ExecutionError),
    /// The main process stopped the query, and the process did not confirm the interruption
    /// within the grace period: it must be terminated and replaced (EXD-6.3).
    Unconfirmed(ExecutionError),
}

/// How long a process has to confirm an interruption (EXD-6.3), and whether the program stops
/// its processes, which ends the wait at once (ADM-10.3).
#[derive(Debug, Clone, Copy)]
pub struct Grace<'a> {
    /// The grace period.
    pub period: Duration,
    /// Set once the program stops its processes.
    pub stopping: &'a AtomicBool,
}

impl Grace<'_> {
    /// Whether a process asked `waited` ago may still confirm.
    fn lasts(self, waited: Duration) -> bool {
        !self.is_stopping() && waited <= self.period
    }

    /// Whether the program stops its processes.
    fn is_stopping(self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }
}

/// The frames read from a process that wait for the main process.
const FRAMES_AHEAD: usize = 1;

/// One frame read by the reader thread of a process.
type ReadFrame = Result<Option<Frame<Report>>, ChannelError>;

/// A started worker process.
#[derive(Debug)]
pub struct WorkerProcess {
    child: Child,
    input: BufWriter<ChildStdin>,
    frames: Receiver<ReadFrame>,
    process_id: u32,
    temporary_directory: PathBuf,
    extension_directory: PathBuf,
    queries: u64,
    started_at: MonotonicInstant,
}

impl WorkerProcess {
    /// Launches `program` and sends it `start`; returns once its engine is prepared. The
    /// process has no channel but its standard input and output, read on a thread of its own
    /// (EXD-1.4): what it writes on standard error is dropped, because it is no log line and
    /// could hold SQL or values (ADM-10.4, OPS-5.2). It is in a process group of its own, so that
    /// a stop signal sent to the group of the main process does not reach it: the main process
    /// ends it after the requests in progress (ADM-10.3).
    ///
    /// # Errors
    ///
    /// [`StartFailure`] when it cannot be launched or refuses to start.
    pub fn start(
        program: &Path,
        start: StartOrder,
        clock: &Arc<dyn Clock>,
    ) -> Result<Self, StartFailure> {
        let mut command = Command::new(program);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        in_own_group(&mut command);
        let mut child = command.spawn().map_err(|_| StartFailure::Launch)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            stop_child(&mut child);
            return Err(StartFailure::Launch);
        };
        let temporary_directory = start.preparation.temporary_directory().clone();
        let extension_directory =
            extension_directory::of_process(start.preparation.extension_root(), child.id());
        let mut process = Self {
            child,
            input: BufWriter::new(input),
            frames: read_frames(output),
            process_id: 0,
            temporary_directory,
            extension_directory,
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
        match self.frames.recv() {
            Ok(Ok(Some(Frame::Message(Report::Started(started))))) => Ok(started.process_id),
            Ok(Ok(Some(Frame::Message(Report::Refused(refusal))))) => {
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

    /// Sends `query` and hands each batch of its result to `deliver` as it arrives, counting its
    /// rows and its time with `meter`. When `meter` or `deliver` stops the query, the process is
    /// asked to interrupt it and given `grace` to confirm (EXD-6.1 to EXD-6.3).
    ///
    /// # Errors
    ///
    /// [`RunFailure`].
    pub fn run(
        &mut self,
        query: &WorkerQuery,
        meter: &mut Meter<'_>,
        grace: Grace<'_>,
        deliver: &mut dyn FnMut(RecordBatch) -> Result<(), ExecutionError>,
    ) -> Result<(), RunFailure> {
        self.queries += 1;
        write_message(&mut self.input, &Order::Query(query.clone()))
            .map_err(|_| RunFailure::Lost)?;
        loop {
            let stop = match self.frames.recv_timeout(POLL_INTERVAL) {
                Ok(Ok(Some(Frame::Batch(batch)))) => meter
                    .count(batch.num_rows())
                    .and_then(|()| deliver(batch))
                    .err(),
                Ok(Ok(Some(Frame::Message(Report::Finished)))) => return Ok(()),
                Ok(Ok(Some(Frame::Message(Report::Failed(failure))))) => {
                    return Err(RunFailure::Query(failure));
                }
                Err(RecvTimeoutError::Timeout) => meter.check().err(),
                Ok(_) | Err(RecvTimeoutError::Disconnected) => return Err(RunFailure::Lost),
            };
            let stopping = || grace.is_stopping().then_some(ExecutionError::Cancelled);
            if let Some(stop) = stop.or_else(stopping) {
                return Err(self.interrupt(stop, meter.clock(), grace));
            }
        }
    }

    /// Asks the process for the time-zone names of its engine with the one fixed request of
    /// SES-3.3, and waits at most `timeout` by `clock` for them.
    ///
    /// # Errors
    ///
    /// [`RunFailure::Query`] when the engine cannot read them, and [`RunFailure::Lost`] when the
    /// process ends, its channel breaks or it does not answer within `timeout`.
    pub fn time_zone_names(
        &mut self,
        timeout: Duration,
        clock: &dyn Clock,
    ) -> Result<Vec<String>, RunFailure> {
        write_message(&mut self.input, &Order::TimeZoneNames).map_err(|_| RunFailure::Lost)?;
        names_within(&self.frames, timeout, clock)
    }

    /// Asks the process to interrupt its query and waits `grace` for it to confirm, that is,
    /// to end the query; the batches that still arrive are dropped (EXD-6.3).
    fn interrupt(
        &mut self,
        stop: ExecutionError,
        clock: &dyn Clock,
        grace: Grace<'_>,
    ) -> RunFailure {
        if write_message(&mut self.input, &Order::Cancel).is_err() {
            return RunFailure::Unconfirmed(stop);
        }
        confirmation(&self.frames, stop, clock, grace)
    }

    /// Whether the process is still running: it has not exited.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Ends a free process: closes its channel, so that it empties its temporary directory and
    /// exits (EXD-3.5), waits for it, then removes its extension directory (EXD-3.5a).
    pub fn stop(self) {
        let Self {
            mut child,
            input,
            extension_directory,
            ..
        } = self;
        drop(input);
        let _ = child.wait();
        let _ = extension_directory::remove(&extension_directory);
    }

    /// Ends a process that was lost, failed or did not confirm an interruption: terminates it,
    /// waits for it, empties its temporary directory in its place and removes its extension
    /// directory (EXD-1.5, EXD-3.5, EXD-3.5a, EXD-6.3).
    pub fn kill(mut self) {
        stop_child(&mut self.child);
        let _ = empty_directory(&self.temporary_directory);
        let _ = extension_directory::remove(&self.extension_directory);
    }
}

/// Waits for the time-zone names among `frames`, at most `timeout` by `clock`.
fn names_within(
    frames: &Receiver<ReadFrame>,
    timeout: Duration,
    clock: &dyn Clock,
) -> Result<Vec<String>, RunFailure> {
    let asked = clock.now_monotonic();
    loop {
        match frames.recv_timeout(POLL_INTERVAL) {
            Ok(Ok(Some(Frame::Message(Report::TimeZoneNames(names))))) => return Ok(names),
            Ok(Ok(Some(Frame::Message(Report::Failed(failure))))) => {
                return Err(RunFailure::Query(failure));
            }
            Err(RecvTimeoutError::Timeout)
                if clock.now_monotonic().duration_since(asked) <= timeout => {}
            _ => return Err(RunFailure::Lost),
        }
    }
}

/// Waits, during `grace` by `clock`, for the end of the query stopped by `stop` among `frames`,
/// dropping the batches that still arrive (EXD-6.3).
fn confirmation(
    frames: &Receiver<ReadFrame>,
    stop: ExecutionError,
    clock: &dyn Clock,
    grace: Grace<'_>,
) -> RunFailure {
    let asked = clock.now_monotonic();
    loop {
        match frames.recv_timeout(POLL_INTERVAL) {
            Ok(Ok(Some(Frame::Batch(_)))) => {}
            Ok(Ok(Some(Frame::Message(Report::Finished | Report::Failed(_))))) => {
                return RunFailure::Stopped(stop);
            }
            Err(RecvTimeoutError::Timeout)
                if grace.lasts(clock.now_monotonic().duration_since(asked)) => {}
            _ => return RunFailure::Unconfirmed(stop),
        }
    }
}

/// Reads the frames of `output` on a thread of its own until the channel closes or breaks, at
/// most [`FRAMES_AHEAD`] ahead: the main process never holds more of a result (LIM-7.1).
fn read_frames(output: ChildStdout) -> Receiver<ReadFrame> {
    let (sender, receiver) = sync_channel(FRAMES_AHEAD);
    std::thread::spawn(move || {
        let mut output = BufReader::new(output);
        loop {
            let frame = read_frame::<Report>(&mut output);
            let last = !matches!(frame, Ok(Some(_)));
            if sender.send(frame).is_err() || last {
                return;
            }
        }
    });
    receiver
}

/// Puts the process of `command` in a process group of its own.
#[cfg(unix)]
fn in_own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

/// Puts the process of `command` in a process group of its own.
#[cfg(windows)]
fn in_own_group(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    /// `CREATE_NEW_PROCESS_GROUP` of the Windows API.
    const NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(NEW_PROCESS_GROUP);
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests;
