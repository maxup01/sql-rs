use crate::{
    frame::{Frame, FrameId},
    page_replacer::{LruReplacer, Replacer},
};
use common::{PageId, RelationId};
use std::collections::HashMap;
use storage::disk_manager::DiskManager;
use wal::PageWALManager;

pub struct BufferPool<R: Replacer> {
    // Allocated once when BufferPool instance created
    frames: Vec<Frame>,
    page_table: HashMap<(RelationId, PageId), FrameId>,
    replacer: R,
    disk: DiskManager,
    wal: PageWALManager,
}
