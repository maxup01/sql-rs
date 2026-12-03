use crate::{
    frame::{Frame, FrameId},
    page_replacer::{LruReplacer, Replacer},
};
use common::{LogSequenceNumber, PAGE_SIZE, PageId, RelationId};
use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU32, Ordering},
};
use storage::disk_manager::{DiskManager, PageBuf};
use wal::PageWALManager;

// Gives access to pages cached in memory. A page stays pinned, so it cannot be evicted,
// for as long as a guard returned for it exists, and is unpinned when the guard is dropped.
// Methods take &self, so many threads can hold guards of different pages at the same time
pub trait Pool {
    type ReadGuard<'a>: Deref<Target = PageBuf>
    where
        Self: 'a;

    type WriteGuard<'a>: DerefMut<Target = PageBuf>
    where
        Self: 'a;

    // Returns the page pinned for reading
    fn fetch_page(&self, rel_id: RelationId, page: PageId) -> crate::Result<Self::ReadGuard<'_>>;

    // Returns the page pinned for changing it
    fn fetch_page_mut(
        &self,
        rel_id: RelationId,
        page: PageId,
    ) -> crate::Result<Self::WriteGuard<'_>>;

    // Allocates a zeroed page at the end of the relation and returns it pinned for changing it
    fn new_page(&self, rel_id: RelationId) -> crate::Result<(PageId, Self::WriteGuard<'_>)>;

    // Allocates n contiguous zeroed pages at the end of the relation and returns the first
    // one. The pages are not pinned, since an extent can be larger than the pool, and are
    // fetched when they are used. Either all n pages are allocated or none
    fn new_pages(&self, rel_id: RelationId, n: u64) -> crate::Result<PageId>;

    // Writes the page to disk if it is dirty, after flushing the WAL up to its page LSN
    fn flush_page(&self, rel_id: RelationId, page: PageId) -> crate::Result<()>;

    // Writes every dirty page to disk and syncs the data files, as a checkpoint needs
    fn flush_all(&self) -> crate::Result<()>;
}

pub struct BufferPool<R: Replacer> {
    // Allocated once when BufferPool instance created
    frames: Vec<Frame>,
    dirty_frames: usize,
    page_table: HashMap<(RelationId, PageId), FrameId>,
    replacer: R,
    disk: DiskManager,
    wal: PageWALManager,
}

impl<R: Replacer> BufferPool<R> {
    // Creates a pool of frame_count frames, all free.
    // The replacer must track the same number of frames
    pub fn new(frame_count: usize, replacer: R, disk: DiskManager, wal: PageWALManager) -> Self {
        let frames = (0..frame_count)
            .map(|_| Frame {
                data: Box::new(PageBuf([0; PAGE_SIZE])),
                page: None,
                pin_count: AtomicU32::new(0),
                dirty: false,
                page_lsn: LogSequenceNumber(0),
            })
            .collect();

        Self {
            frames,
            dirty_frames: 0,
            page_table: HashMap::with_capacity(frame_count),
            replacer,
            disk,
            wal,
        }
    }
}

pub struct ReadGuard<'a> {
    frame: &'a Frame,
}

impl Deref for ReadGuard<'_> {
    type Target = PageBuf;
    fn deref(&self) -> &PageBuf {
        &self.frame.data
    }
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        self.frame.pin_count.fetch_sub(1, Ordering::Release);
    }
}

pub struct WriteGuard<'a> {
    frame: &'a mut Frame,
}

impl Deref for WriteGuard<'_> {
    type Target = PageBuf;
    fn deref(&self) -> &PageBuf {
        &self.frame.data
    }
}

impl DerefMut for WriteGuard<'_> {
    fn deref_mut(&mut self) -> &mut PageBuf {
        &mut self.frame.data
    }
}

impl WriteGuard<'_> {
    // Only the pool marks pages dirty, with the LSN returned by its own WAL, so callers
    // cannot set a page_lsn that does not match the log. Keeps the greatest LSN, so
    // marking with an older record never lowers it
    pub(crate) fn mark_dirty(&mut self, lsn: LogSequenceNumber) {
        self.frame.dirty = true;
        self.frame.page_lsn = self.frame.page_lsn.max(lsn);
    }
}

impl Drop for WriteGuard<'_> {
    fn drop(&mut self) {
        self.frame.pin_count.fetch_sub(1, Ordering::Release);
    }
}
