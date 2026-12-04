use crate::frame::FrameId;
use thiserror::Error;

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
}

pub type Result<T> = std::result::Result<T, CacheError>;
