use common::{LogSequenceNumber, PageId, RelationId};

pub struct BufferPool {}

type FrameId = u64;

struct Frame {
    data: Box<PageBuf>,
    page: Option<(RelationId, PageId)>,
    pin_count: u32,
    dirty: bool,
    page_lsn: LogSequenceNumber,
}
