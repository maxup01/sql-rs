use common::{LogSequenceNumber, PageId, RelationId};
use storage::disk_manager::PageBuf;

pub(crate) type FrameId = u64;

pub(crate) struct Frame {
    pub data: Box<PageBuf>,
    pub page: Option<(RelationId, PageId)>,
    pub pin_count: u32,
    pub dirty: bool,
    pub page_lsn: LogSequenceNumber,
}
