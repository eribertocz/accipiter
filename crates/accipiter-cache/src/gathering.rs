//! The gathering of a result while it passes (CCH-2.1a): each batch is written as its part of the
//! Arrow IPC stream of the result, in memory reserved first, and read back over those bytes
//! without a copy.

use std::sync::Arc;

use accipiter_ports::{
    ByteSize, CachedResult, DataVersions, GatheredBatch, MemoryHold, ResultFacts, ResultGathering,
    ResultKey,
};
use arrow::array::RecordBatch;
use arrow::buffer::{Buffer, MutableBuffer};
use arrow::ipc::reader::StreamDecoder;
use arrow::ipc::writer::StreamEncoder;

use crate::budget::Reservation;
use crate::entries::Entry;
use crate::memory::Memory;
use crate::metrics::{self, Discarded, Tier};
use crate::rules::Verdict;
use crate::shared::{Finished, SharedTier};

/// The bytes of the mark that ends an Arrow IPC stream.
const END_OF_STREAM: u64 = 8;

/// The memory that a result takes around its batches and its texts, of fixed size.
const SURROUNDINGS: u64 = 1024;

/// What a result is gathered for.
pub(crate) enum Purpose {
    /// To be stored, and shared.
    Store(Storing),
    /// Only for the requests that share its execution (REC-9.1b).
    Share,
}

/// How a result is stored.
pub(crate) struct Storing {
    /// Its list of versions (CCH-2.4c).
    pub(crate) versions: DataVersions,
    /// The number of the last mark known when its execution began (CCH-7.4).
    pub(crate) mark: u64,
    /// The tier where it is stored besides the memory, if there is one.
    pub(crate) shared: Option<Arc<SharedTier>>,
}

/// What was gathered so far.
struct Gathered {
    encoder: Option<StreamEncoder>,
    decoder: StreamDecoder,
    batches: Vec<GatheredBatch>,
    surroundings: Reservation,
    /// The size of the Arrow IPC stream, with its end.
    size: u64,
}

/// The gathering of one result.
pub(crate) struct Gathering {
    memory: Arc<Memory>,
    key: ResultKey,
    purpose: Purpose,
    max_entry: ByteSize,
    /// `None` once it was dropped.
    gathered: Option<Gathered>,
}

/// Why a batch was not gathered.
enum Refused {
    /// The result is not stored for this reason.
    Discarded(Discarded),
    /// The batch has a type the IPC format cannot write.
    NotEncoded,
}

impl Gathering {
    /// Nothing gathered yet of the result of `key`, of at most `max_entry`, in `memory`.
    pub(crate) fn begin(
        memory: Arc<Memory>,
        key: ResultKey,
        purpose: Purpose,
        max_entry: ByteSize,
    ) -> Self {
        let mut gathering = Self {
            memory,
            key,
            purpose,
            max_entry,
            gathered: None,
        };
        let surroundings = gathering.surroundings();
        match gathering.memory.reserve(surroundings) {
            Some(surroundings) => {
                gathering.gathered = Some(Gathered {
                    encoder: None,
                    decoder: StreamDecoder::new(),
                    batches: Vec::new(),
                    surroundings,
                    size: END_OF_STREAM,
                });
            }
            None => gathering.discarded(Discarded::NoRoom),
        }
        gathering
    }

    /// The memory of what surrounds the batches.
    fn surroundings(&self) -> u64 {
        match &self.purpose {
            Purpose::Store(storing) => surroundings(&self.key, &storing.versions),
            Purpose::Share => surroundings(&self.key, &DataVersions::default()),
        }
    }

    /// Counts that the result is not stored, if it was to be.
    fn discarded(&self, reason: Discarded) {
        if matches!(self.purpose, Purpose::Store(_)) {
            metrics::discarded(Tier::Memory, reason);
        }
    }
}

impl Gathered {
    /// Gathers `batch`, of `bytes` bytes for LIM-6.2, in `memory`, while the stream has at most
    /// `max_entry` bytes.
    fn add(
        &mut self,
        batch: &RecordBatch,
        bytes: u64,
        memory: &Memory,
        max_entry: ByteSize,
    ) -> Result<GatheredBatch, Refused> {
        let parts = self.encode(batch).ok_or(Refused::NotEncoded)?;
        let written = parts.iter().map(Buffer::len).sum::<usize>();
        self.size = self.size.saturating_add(length(written));
        if self.size > max_entry.bytes() {
            return Err(Refused::Discarded(Discarded::TooLarge));
        }
        // The memory is taken before it is used.
        let taken = length(written).saturating_add(around(batch));
        let hold = memory
            .reserve(taken)
            .ok_or(Refused::Discarded(Discarded::NoRoom))?;
        let mut stream = MutableBuffer::with_capacity(written);
        for part in &parts {
            stream.extend_from_slice(part.as_slice());
        }
        let batch = self
            .decoder
            .decode(&mut Buffer::from(stream))
            .ok()
            .flatten()
            .ok_or(Refused::NotEncoded)?;
        let gathered = GatheredBatch {
            batch,
            bytes,
            hold: MemoryHold::new(hold),
        };
        self.batches.push(gathered.clone());
        Ok(gathered)
    }

    /// The part of the stream that `batch` adds, over its own buffers.
    fn encode(&mut self, batch: &RecordBatch) -> Option<Vec<Buffer>> {
        if self.encoder.is_none() {
            self.encoder = Some(StreamEncoder::try_new(&batch.schema()).ok()?);
        }
        self.encoder.as_mut()?.encode(batch).ok()
    }
}

impl ResultGathering for Gathering {
    fn add(&mut self, batch: &RecordBatch, bytes: u64) -> Option<GatheredBatch> {
        let gathered = self.gathered.as_mut()?;
        match gathered.add(batch, bytes, &self.memory, self.max_entry) {
            Ok(batch) => Some(batch),
            Err(refused) => {
                self.gathered = None;
                match refused {
                    Refused::Discarded(reason) => self.discarded(reason),
                    Refused::NotEncoded => {
                        tracing::warn!("a result could not be written in the Arrow IPC format");
                    }
                }
                None
            }
        }
    }

    fn finish(self: Box<Self>, facts: ResultFacts) -> Option<Arc<CachedResult>> {
        let gathered = self.gathered?;
        let result = Arc::new(CachedResult {
            facts,
            batches: gathered.batches,
        });
        if let Purpose::Store(storing) = self.purpose {
            let entry = Entry {
                result: Arc::clone(&result),
                versions: storing.versions.clone(),
                mark: storing.mark,
                _surroundings: gathered.surroundings,
            };
            let verdict = self.memory.insert(self.key.clone(), entry);
            if verdict == Verdict::Usable
                && let Some(shared) = storing.shared
            {
                shared.store(Finished {
                    key: self.key,
                    result: Arc::clone(&result),
                    versions: storing.versions,
                    mark: storing.mark,
                    stream: gathered.size,
                });
            }
        }
        Some(result)
    }
}

/// The memory of what surrounds the batches of the result of `key`, computed from `versions`.
pub(crate) fn surroundings(key: &ResultKey, versions: &DataVersions) -> u64 {
    let versions = versions.as_slice().iter();
    let texts = versions
        .map(|version| version.table.len() + version.token.len() + size_of_val(version))
        .sum::<usize>()
        + key.key.len();
    SURROUNDINGS.saturating_add(length(texts))
}

/// The memory that the arrays of `batch` take apart from their buffers.
pub(crate) fn around(batch: &RecordBatch) -> u64 {
    let arrays = batch.columns().iter().map(|column| {
        column
            .get_array_memory_size()
            .saturating_sub(column.get_buffer_memory_size())
    });
    length(arrays.sum::<usize>() + size_of::<GatheredBatch>())
}

/// `length` as the counter holds it.
pub(crate) fn length(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}
