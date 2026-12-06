//! The channel between the main process and a worker process: the standard input and output of
//! the worker process, pipes local to the machine that no network reaches (EXD-1.4).
//!
//! Each frame is one byte of kind, the length of its content as four little-endian bytes, and
//! the content. A message is JSON; the rows of a result are one Arrow IPC stream per batch, so
//! that results travel as Arrow batches (EXD-1.4).

use std::io::{self, Cursor, Read, Write};

use arrow::array::RecordBatch;
use arrow::ipc::reader::StreamReader;
use arrow::ipc::writer::StreamWriter;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The kind of a message frame.
const MESSAGE: u8 = 1;
/// The kind of a batch frame.
const BATCH: u8 = 2;
/// The largest frame either side accepts: 1 GiB.
const MAX_FRAME_BYTES: u32 = 1 << 30;

/// One frame read from the channel.
#[derive(Debug)]
pub enum Frame<M> {
    /// A message.
    Message(M),
    /// One Arrow batch of a result.
    Batch(RecordBatch),
}

/// What went wrong on the channel. It carries no content of the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    /// The other side closed the channel before a whole frame.
    Closed,
    /// A frame cannot be read or written, or is not what the protocol allows.
    Broken,
}

impl From<io::Error> for ChannelError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Self::Closed
        } else {
            Self::Broken
        }
    }
}

/// Writes `message` as one frame and flushes.
///
/// # Errors
///
/// [`ChannelError`] when it cannot be written.
pub fn write_message<M: Serialize>(
    output: &mut impl Write,
    message: &M,
) -> Result<(), ChannelError> {
    let content = serde_json::to_vec(message).map_err(|_| ChannelError::Broken)?;
    write_frame(output, MESSAGE, &content)
}

/// Writes `batch` as one frame and flushes.
///
/// # Errors
///
/// [`ChannelError`] when it cannot be encoded or written.
pub fn write_batch(output: &mut impl Write, batch: &RecordBatch) -> Result<(), ChannelError> {
    let mut content = Vec::new();
    let mut writer =
        StreamWriter::try_new(&mut content, &batch.schema()).map_err(|_| ChannelError::Broken)?;
    writer.write(batch).map_err(|_| ChannelError::Broken)?;
    writer.finish().map_err(|_| ChannelError::Broken)?;
    drop(writer);
    write_frame(output, BATCH, &content)
}

fn write_frame(output: &mut impl Write, kind: u8, content: &[u8]) -> Result<(), ChannelError> {
    let length = u32::try_from(content.len())
        .ok()
        .filter(|length| *length <= MAX_FRAME_BYTES)
        .ok_or(ChannelError::Broken)?;
    output.write_all(&[kind])?;
    output.write_all(&length.to_le_bytes())?;
    output.write_all(content)?;
    output.flush()?;
    Ok(())
}

/// Reads one frame, or `None` when the other side closed the channel between two frames.
///
/// # Errors
///
/// [`ChannelError`] when the channel closes inside a frame or a frame is not valid.
pub fn read_frame<M: DeserializeOwned>(
    input: &mut impl Read,
) -> Result<Option<Frame<M>>, ChannelError> {
    let mut kind = [0_u8; 1];
    if input.read(&mut kind)? == 0 {
        return Ok(None);
    }
    let mut length = [0_u8; 4];
    input.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > MAX_FRAME_BYTES {
        return Err(ChannelError::Broken);
    }
    let mut content = vec![0_u8; usize::try_from(length).map_err(|_| ChannelError::Broken)?];
    input.read_exact(&mut content)?;
    match kind[0] {
        MESSAGE => serde_json::from_slice(&content)
            .map(|message| Some(Frame::Message(message)))
            .map_err(|_| ChannelError::Broken),
        BATCH => decode_batch(content).map(|batch| Some(Frame::Batch(batch))),
        _ => Err(ChannelError::Broken),
    }
}

fn decode_batch(content: Vec<u8>) -> Result<RecordBatch, ChannelError> {
    let mut reader =
        StreamReader::try_new(Cursor::new(content), None).map_err(|_| ChannelError::Broken)?;
    match reader.next() {
        Some(Ok(batch)) => Ok(batch),
        _ => Err(ChannelError::Broken),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow::array::{Int64Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};

    use super::*;
    use crate::messages::{QueryFailure, Report};

    fn batch() -> RecordBatch {
        let schema = Schema::new(vec![
            Field::new("n", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
        ]);
        RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from(vec![1, 2])),
                Arc::new(StringArray::from(vec![Some("a"), None])),
            ],
        )
        .unwrap()
    }

    #[test]
    fn exd_1_4_results_travel_as_arrow_batches() {
        let mut channel = Vec::new();
        write_batch(&mut channel, &batch()).unwrap();
        write_message(&mut channel, &Report::Finished).unwrap();
        let mut input = Cursor::new(channel);
        let Some(Frame::Batch(read)) = read_frame::<Report>(&mut input).unwrap() else {
            panic!("a batch");
        };
        assert_eq!(read, batch());
        assert!(matches!(
            read_frame::<Report>(&mut input).unwrap(),
            Some(Frame::Message(Report::Finished))
        ));
        assert!(read_frame::<Report>(&mut input).unwrap().is_none());
    }

    #[test]
    fn exd_1_4_a_frame_cut_short_is_a_closed_channel() {
        let mut channel = Vec::new();
        write_message(&mut channel, &Report::Failed(QueryFailure::NotAQuery)).unwrap();
        channel.truncate(channel.len() - 1);
        let error = read_frame::<Report>(&mut Cursor::new(channel)).unwrap_err();
        assert_eq!(error, ChannelError::Closed);
    }

    #[test]
    fn exd_1_4_an_unknown_kind_is_refused() {
        let channel = vec![9, 0, 0, 0, 0];
        let error = read_frame::<Report>(&mut Cursor::new(channel)).unwrap_err();
        assert_eq!(error, ChannelError::Broken);
    }
}
