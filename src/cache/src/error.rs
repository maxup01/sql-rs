use crate::frame::FrameId;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("lru replacer is corrupted, frame {0} is linked as a neighbour but is not in the list")]
    CorruptionOfLruReplacer(FrameId),
}

pub type Result<T> = std::result::Result<T, CacheError>;
