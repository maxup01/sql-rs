use crate::frame::FrameId;
use storage::StorageError;
use thiserror::Error;
use wal::WALError;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("lru replacer is corrupted, frame {0} is linked as a neighbour but is not in the list")]
    CorruptionOfLruReplacer(FrameId),

    #[error(
        "scan ring of {slot_count} slots starting at frame {first_frame} does not fit in frame ids"
    )]
    ScanRingOverflow {
        first_frame: FrameId,
        slot_count: usize,
    },

    #[error("wal error: {0}")]
    Wal(#[from] WALError),

    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
}

pub type Result<T> = std::result::Result<T, CacheError>;
