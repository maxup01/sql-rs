use common::{PageId, RelationId};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("table directory \"{}\" does not exist", .0.display())]
    TableDirectoryNotFound(PathBuf),

    #[error("page {} of relation id {} does not exist", .page.0, .rel_id.0)]
    PageNotFound { rel_id: RelationId, page: PageId },

    #[error("extent of {0} pages is invalid, it must be between 1 and pages per segment")]
    InvalidExtentSize(u64),

    #[error("relation id {} cannot have more pages, its page count would exceed u64::MAX", .0.0)]
    RelationFull(RelationId),
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
