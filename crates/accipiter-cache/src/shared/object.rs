//! The bytes of an entry of the shared tier (CCH-4.2a): the header, and encrypted after it the
//! length of the metadata, the metadata and the Arrow IPC stream of the result.

use std::ops::Range;

use accipiter_ports::{ByteSize, CachedResult, ResultKey};
use arrow::array::RecordBatch;
use arrow::buffer::{Buffer, MutableBuffer};
use arrow::ipc::reader::StreamDecoder;
use arrow::ipc::writer::StreamEncoder;

use super::metadata::Metadata;
use super::sealing::{CacheKey, HEADER, NonceBytes, TAG};

/// The bytes that state the length of the metadata.
const LENGTH: usize = 4;

/// The most bytes of the metadata.
const MAX_METADATA: usize = 1 << 20;

/// The mark that ends an Arrow IPC stream, which is the whole stream of a result without batches.
const END_OF_STREAM: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];

/// The most bytes of the object of an entry whose Arrow IPC stream has at most `max_entry`.
pub(crate) fn max_object(max_entry: ByteSize) -> u64 {
    let around = HEADER + LENGTH + MAX_METADATA + TAG;
    let around = u64::try_from(around).unwrap_or(u64::MAX);
    max_entry.bytes().saturating_add(around)
}

/// An entry about to be encrypted, whose object has a known size.
pub(crate) struct Clear {
    pub(crate) place: ResultKey,
    metadata: String,
    stream: usize,
}

impl Clear {
    /// The entry of `place` with `metadata` and a stream of `stream` bytes; `None` when its
    /// metadata is too large.
    pub(crate) fn new(place: ResultKey, metadata: &Metadata, stream: u64) -> Option<Self> {
        let metadata = metadata.text(&place)?;
        let stream = usize::try_from(stream).ok()?;
        (metadata.len() <= MAX_METADATA).then_some(Self {
            place,
            metadata,
            stream,
        })
    }

    /// The bytes of the object.
    pub(crate) const fn size(&self) -> usize {
        HEADER + LENGTH + self.metadata.len() + self.stream + TAG
    }

    /// The object, with the batches of `result` encrypted by `key`; `None` when they do not have
    /// the size announced or cannot be encrypted.
    pub(crate) fn seal(
        &self,
        result: &CachedResult,
        key: &CacheKey,
        nonce: NonceBytes,
    ) -> Option<Vec<u8>> {
        let mut object = Vec::with_capacity(self.size());
        object.extend_from_slice(&key.header(&nonce));
        let length = u32::try_from(self.metadata.len()).ok()?;
        object.extend_from_slice(&length.to_be_bytes());
        object.extend_from_slice(self.metadata.as_bytes());
        let batches = result.batches.iter().map(|gathered| &gathered.batch);
        write_stream(batches, &mut object, self.size() - TAG)?;
        key.seal(&mut object, nonce, &self.place)?;
        (object.len() == self.size()).then_some(object)
    }
}

/// Writes the Arrow IPC stream of `batches` after what `object` has, up to `limit` bytes.
fn write_stream<'a>(
    batches: impl Iterator<Item = &'a RecordBatch>,
    object: &mut Vec<u8>,
    limit: usize,
) -> Option<()> {
    let mut encoder: Option<StreamEncoder> = None;
    for batch in batches {
        if encoder.is_none() {
            encoder = Some(StreamEncoder::try_new(&batch.schema()).ok()?);
        }
        let parts = encoder.as_mut()?.encode(batch).ok()?;
        append(parts, object, limit)?;
    }
    let end = match encoder {
        Some(encoder) => encoder.finish().ok()?,
        // A result with no rows has no batch, and its schema is known to nobody here.
        None => vec![Buffer::from(&END_OF_STREAM)],
    };
    append(end, object, limit)
}

fn append(parts: Vec<Buffer>, object: &mut Vec<u8>, limit: usize) -> Option<()> {
    for part in parts {
        if object.len() + part.len() > limit {
            return None;
        }
        object.extend_from_slice(part.as_slice());
    }
    Some(())
}

/// The metadata and the batches of `object`, once the whole of it is verified as the entry of
/// `place`; `None` when anything in it is not what was written there (CCH-4.3). The batches are
/// read over the memory of `object`, without a copy.
pub(crate) fn open(
    mut object: MutableBuffer,
    place: &ResultKey,
    key: &CacheKey,
) -> Option<(Metadata, Vec<RecordBatch>)> {
    let content = key.open(object.as_slice_mut(), place)?;
    let (metadata, stream) = parts(object.as_slice(), content)?;
    // Arrow reads without a copy only what is aligned.
    let length = stream.len();
    object.as_slice_mut().copy_within(stream, 0);
    object.truncate(length);
    let batches = read_stream(object.into())?;
    let rows: usize = batches.iter().map(RecordBatch::num_rows).sum();
    let whole = batches.len() == metadata.batch_bytes.len()
        && u64::try_from(rows).ok()? == metadata.facts.rows;
    whole.then_some((metadata, batches))
}

/// The metadata at the start of `content` in `object`, and where the stream after it is.
fn parts(object: &[u8], content: Range<usize>) -> Option<(Metadata, Range<usize>)> {
    let clear = object.get(content.clone())?;
    let (length, rest) = clear.split_first_chunk::<LENGTH>()?;
    let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
    let metadata = Metadata::parse(rest.get(..length)?)?;
    Some((metadata, content.start + LENGTH + length..content.end))
}

/// The batches of the Arrow IPC stream `stream`.
fn read_stream(mut stream: Buffer) -> Option<Vec<RecordBatch>> {
    let mut decoder = StreamDecoder::new();
    let mut batches = Vec::new();
    while let Some(batch) = decoder.decode(&mut stream).ok()? {
        batches.push(batch);
    }
    decoder.finish().ok()?;
    stream.is_empty().then_some(batches)
}
