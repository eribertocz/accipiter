//! The loop of one worker process: prepare the engine, then execute one query at a time until
//! the main process closes the channel (EXD-1.2, EXD-2.2, EXD-3).

use std::io::{Read, Write};

use crate::channel::{ChannelError, Frame, read_frame, write_batch, write_message};
use crate::engine::{Engine, ExecutionStop, OpenFailure};
use crate::messages::{Order, QueryFailure, Report, StartRefusal, Started, WorkerQuery};
use crate::temporary::empty_directory;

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
pub fn serve(input: &mut impl Read, output: &mut impl Write) -> WorkerExit {
    let Ok(Some(Frame::Message(Order::Start(start)))) = read_frame::<Order>(input) else {
        return WorkerExit::ChannelBroken;
    };
    let temporary = start.preparation.temporary_directory().clone();
    if empty_directory(&temporary).is_err() {
        return refuse(output, StartRefusal::Preparation);
    }
    let engine = match Engine::open(&start.preparation, &start.expected_engine_version) {
        Ok(engine) => engine,
        Err(OpenFailure::EngineVersion(_)) => return refuse(output, StartRefusal::EngineVersion),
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
    let exit = queries(&engine, input, output);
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

/// Executes the queries of the channel, one at a time, until it closes.
fn queries(engine: &Engine, input: &mut impl Read, output: &mut impl Write) -> WorkerExit {
    loop {
        match read_frame::<Order>(input) {
            Ok(None) => return WorkerExit::Closed,
            Ok(Some(Frame::Message(Order::Query(query)))) => {
                if answer(engine, &query, output).is_err() {
                    return WorkerExit::ChannelBroken;
                }
            }
            Ok(Some(_)) | Err(_) => return WorkerExit::ChannelBroken,
        }
    }
}

/// Executes `query` and writes its batches, then [`Report::Finished`] or [`Report::Failed`].
///
/// # Errors
///
/// [`ChannelError`] when the channel breaks.
pub fn answer(
    engine: &Engine,
    query: &WorkerQuery,
    output: &mut impl Write,
) -> Result<(), ChannelError> {
    if !query.parameters.is_empty() {
        let report = Report::Failed(QueryFailure::ParametersNotYetBound);
        return write_message(output, &report);
    }
    let mut deliver = |batch| write_batch(output, &batch);
    match engine.execute(&query.sql, &mut deliver) {
        Ok(()) => write_message(output, &Report::Finished),
        Err(ExecutionStop::Failed(failure)) => write_message(output, &Report::Failed(failure)),
        Err(ExecutionStop::Delivery(error)) => Err(error),
    }
}
