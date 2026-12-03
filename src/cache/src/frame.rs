use common::{LogSequenceNumber, PageId, RelationId};
use std::sync::atomic::AtomicU32;
use storage::disk_manager::PageBuf;

pub(crate) type FrameId = u64;

pub(crate) struct Frame {
    pub data: Box<PageBuf>,
    pub page: Option<(RelationId, PageId)>,
    // Atomic, so guards can unpin through a shared BufferPool
    pub pin_count: AtomicU32,
    pub dirty: bool,
    pub page_lsn: LogSequenceNumber,
}
