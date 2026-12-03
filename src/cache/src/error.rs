use crate::frame::FrameId;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("lru replacer is corrupted, a neighbour of frame {0} is not in the list")]
    CorruptionOfLruReplacer(FrameId),
}

pub type Result<T> = std::result::Result<T, CacheError>;
