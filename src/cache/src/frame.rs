use common::{LogSequenceNumber, PageId, RelationId};
use storage::disk_manager::PageBuf;

pub(crate) type FrameId = u64;

pub(crate) struct Frame {
    data: Box<PageBuf>,
    page: Option<(RelationId, PageId)>,
    pin_count: u32,
    dirty: bool,
    page_lsn: LogSequenceNumber,
}
