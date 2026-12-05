use crate::frame::FrameId;
use common::RelationId;
use storage::StorageError;
use thiserror::Error;
use wal::WALError;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("lru replacer is corrupted, frame {0} is linked as a neighbour but is not in the list")]
    CorruptionOfLruReplacer(FrameId),

    #[error("frame {0} cannot be tracked, its id does not fit in memory indexes")]
    FrameIdOverflow(FrameId),

    #[error(
        "scan ring of {slot_count} slots starting at frame {first_frame} does not fit in frame ids"
    )]
    ScanRingOverflow {
        first_frame: FrameId,
        slot_count: usize,
    },

    #[error("pool of {frame_count} frames exceeds its maximum of {max_frames} frames")]
    FramesExceedMax {
        frame_count: usize,
        max_frames: usize,
    },

    #[error(
        "scan ring of {scan_slots} slots has more frames than the {frame_count} frames for normal access"
    )]
    ScanRingExceedsHalf {
        scan_slots: usize,
        frame_count: usize,
    },

    #[error("scan ring of {slot_count} slots exceeds its maximum of {max_slots} slots")]
    ScanSlotsExceedMax { slot_count: usize, max_slots: usize },

    #[error(
        "extent of {n} pages cannot be allocated for relation id {}, its size is invalid or the relation is full",
        .rel_id.0
    )]
    CannotAllocateExtent { rel_id: RelationId, n: u64 },

    #[error("every frame of the pool is pinned, there is no frame to evict")]
    NoFreeFrame,

    #[error("wal error: {0}")]
    Wal(#[from] WALError),

    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
}

pub type Result<T> = std::result::Result<T, CacheError>;
