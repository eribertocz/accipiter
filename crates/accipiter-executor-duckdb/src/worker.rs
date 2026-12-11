//! The loop of one worker process: prepare the engine, then execute one query or read the
//! time-zone names at a time until the main process closes the channel (EXD-1.2, EXD-2.2,
//! EXD-3, SES-3.3).

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

use duckdb::InterruptHandle;

use crate::channel::{ChannelError, Frame, read_frame, write_batch, write_message};
use crate::engine::{Engine, ExecutionStop, OpenFailure};
use crate::messages::{Order, QueryFailure, Report, StartRefusal, Started, WorkerQuery};
use crate::temporary::empty_directory;

/// One piece of work of the loop: a query, or the fixed request of the time-zone names.
enum Work {
    Query(WorkerQuery),
    TimeZoneNames,
}

/// How a worker process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerExit {
    /// The main process closed the channel; the temporary directory was emptied.
    Closed,
    /// The engine did not start (EXD-2.2, EXD-3).
    Refused(StartRefusal),
    /// The channel broke, or its first message was not a start order.
    ChannelBroken,
}

impl WorkerExit {
    /// The exit status of the process: 0 only when the main process closed the channel.
    #[must_use]
    pub const fn status(self) -> u8 {
        match self {
            Self::Closed => 0,
            Self::Refused(_) => 2,
            Self::ChannelBroken => 3,
        }
    }
}

/// Serves the main process on `input` and `output`, the standard streams of the worker process.
///
/// The first message prepares the engine (EXD-3) and checks its version (EXD-2.2); the
/// temporary directory is emptied before (EXD-3.5). Then each query is executed alone (EXD-1.2)
/// and its result written as Arrow batches (EXD-1.4). When the main process closes the channel,
/// the engine is closed and the temporary directory emptied (EXD-3.5).
pub fn serve(input: &mut (impl Read + Send), output: &mut impl Write) -> WorkerExit {
    let Ok(Some(Frame::Message(Order::Start(start)))) = read_frame::<Order>(input) else {
        return WorkerExit::ChannelBroken;
    };
    let temporary = start.preparation.temporary_directory().clone();
    if empty_directory(&temporary).is_err() {
        return refuse(output, StartRefusal::Preparation);
    }
    let mut engine = match Engine::open(&start.preparation, &start.expected_engine_version) {
        Ok(engine) => engine,
        Err(OpenFailure::EngineVersion(_) | OpenFailure::ExtensionHash) => {
            return refuse(output, StartRefusal::EngineVersion);
        }
        Err(OpenFailure::Preparation) => return refuse(output, StartRefusal::Preparation),
    };
    let started = engine.version().map(|engine_version| Started {
        process_id: std::process::id(),
        engine_version,
    });
    let Ok(started) = started else {
        return refuse(output, StartRefusal::Preparation);
    };
    if write_message(output, &Report::Started(started)).is_err() {
        return WorkerExit::ChannelBroken;
    }
    let exit = queries(&mut engine, input, output);
    drop(engine);
    if empty_directory(&temporary).is_err() {
        return WorkerExit::ChannelBroken;
    }
    exit
}

fn refuse(output: &mut impl Write, refusal: StartRefusal) -> WorkerExit {
    let _ = write_message(output, &Report::Refused(refusal));
    WorkerExit::Refused(refusal)
}

/// Executes the queries of the channel, one at a time, until it closes. The channel is read on
/// a thread of its own, so that a cancellation reaches the engine while a query runs
/// (EXD-6.3).
fn queries(
    engine: &mut Engine,
    input: &mut (impl Read + Send),
    output: &mut impl Write,
) -> WorkerExit {
    let running = AtomicBool::new(false);
    let interrupt = engine.interrupt_handle();
    let (orders, received) = channel();
    std::thread::scope(|scope| {
        let (running_flag, handle) = (&running, &*interrupt);
        let reader = scope.spawn(move || read_orders(input, &orders, running_flag, handle));
        let mut exit = WorkerExit::Closed;
        for work in received {
            running.store(true, Ordering::SeqCst);
            let answered = match &work {
                Work::Query(query) => answer(engine, query, output),
                Work::TimeZoneNames => answer_time_zones(engine, output),
            };
            running.store(false, Ordering::SeqCst);
            if answered.is_err() {
                exit = WorkerExit::ChannelBroken;
                break;
            }
        }
        if exit == WorkerExit::Closed && reader.join().unwrap_or(Err(ChannelError::Broken)).is_err()
        {
            exit = WorkerExit::ChannelBroken;
        }
        exit
    })
}

/// Reads the orders of the channel until it closes: a query or a request of the time-zone names
/// goes to the loop, a cancellation interrupts the query that runs, if any.
fn read_orders(
    input: &mut (impl Read + Send),
    orders: &Sender<Work>,
    running: &AtomicBool,
    interrupt: &InterruptHandle,
) -> Result<(), ChannelError> {
    loop {
        match read_frame::<Order>(input)? {
            None => return Ok(()),
            Some(Frame::Message(Order::Query(query))) => {
                if orders.send(Work::Query(query)).is_err() {
                    return Err(ChannelError::Broken);
                }
            }
            Some(Frame::Message(Order::TimeZoneNames)) => {
                if orders.send(Work::TimeZoneNames).is_err() {
                    return Err(ChannelError::Broken);
                }
            }
            Some(Frame::Message(Order::Cancel)) => {
                if running.load(Ordering::SeqCst) {
                    interrupt.interrupt();
                }
            }
            Some(_) => return Err(ChannelError::Broken),
        }
    }
}

/// Executes `query` and writes its batches, then [`Report::Finished`] or [`Report::Failed`].
///
/// # Errors
///
/// [`ChannelError`] when the channel breaks.
pub fn answer(
    engine: &mut Engine,
    query: &WorkerQuery,
    output: &mut impl Write,
) -> Result<(), ChannelError> {
    let mut deliver = |batch| write_batch(output, &batch);
    match engine.execute(query, &mut deliver) {
        Ok(()) => write_message(output, &Report::Finished),
        Err(ExecutionStop::Failed(failure)) => write_message(output, &Report::Failed(failure)),
        Err(ExecutionStop::Delivery(error)) => Err(error),
    }
}

/// Reads the time-zone names of the engine and writes [`Report::TimeZoneNames`], or
/// [`Report::Failed`] with the error of the engine (SES-3.3).
///
/// # Errors
///
/// [`ChannelError`] when the channel breaks.
fn answer_time_zones(engine: &Engine, output: &mut impl Write) -> Result<(), ChannelError> {
    match engine.time_zone_names() {
        Ok(names) => write_message(output, &Report::TimeZoneNames(names)),
        Err(error) => write_message(
            output,
            &Report::Failed(QueryFailure::Engine(error.to_string())),
        ),
    }
}
