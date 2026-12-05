use crate::{
    CacheError,
    frame::{Frame, FrameId},
    page_replacer::{LruReplacer, Replacer},
    page_ring::{FRAMES_PER_SLOT, ScanRing},
};
use common::{AccessMode, LogSequenceNumber, PAGE_SIZE, PageId, RelationId};
use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU32, Ordering},
};
use storage::disk_manager::{DiskManager, PageBuf};
use wal::{PageChange, PageWALManager, TransactionId, WALRecord};

// Transaction of records the pool writes on its own, not on behalf of any user transaction
const SYSTEM_TRANSACTION: TransactionId = TransactionId(0);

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

    fn fetch_page(
        &self,
        rel_id: RelationId,
        page: PageId,
        mode: AccessMode,
    ) -> crate::Result<Self::ReadGuard<'_>>;

    fn fetch_page_mut(
        &self,
        rel_id: RelationId,
        page: PageId,
        mode: AccessMode,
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
    // Frames for normal access, managed by the replacer
    frame_count: usize,
    // Most frames for normal access, managed by the replacer, the pool can grow to
    max_frames: usize,
    page_table: HashMap<(RelationId, PageId), FrameId>,
    replacer: R,
    // Reserved for sequential scans
    scan_ring: ScanRing,
    disk: DiskManager,
    wal: PageWALManager,
}

impl<R: Replacer> BufferPool<R> {
    // Creates a pool of frame_count frames for normal access, followed by
    // scan_slots * FRAMES_PER_SLOT frames for the scan ring, all free.
    // The frames for normal access are handed to the replacer as victims, the scan ring's
    // ones never are.
    // max_frames and max_scan_slots are the most the two parts can grow to
    pub fn new(
        frame_count: usize,
        max_frames: usize,
        scan_slots: usize,
        max_scan_slots: usize,
        mut replacer: R,
        disk: DiskManager,
        wal: PageWALManager,
    ) -> crate::Result<Self> {
        if frame_count > max_frames {
            return Err(CacheError::FramesExceedMax {
                frame_count,
                max_frames,
            });
        }

        // Scan frames are used once and thrown away, so the scan ring may hold at most as
        // many frames as normal access, both at the start and at the maximum.
        if max_scan_slots > max_frames / FRAMES_PER_SLOT {
            return Err(CacheError::ScanRingExceedsHalf {
                scan_slots: max_scan_slots,
                frame_count: max_frames,
            });
        }

        if scan_slots > frame_count / FRAMES_PER_SLOT {
            return Err(CacheError::ScanRingExceedsHalf {
                scan_slots,
                frame_count,
            });
        }

        let first_scan_frame =
            FrameId::try_from(frame_count).map_err(|_| CacheError::ScanRingOverflow {
                first_frame: frame_count as FrameId,
                slot_count: scan_slots,
            })?;

        let scan_ring = ScanRing::new(first_scan_frame, scan_slots, max_scan_slots)?;

        let total_frames = scan_slots
            .checked_mul(FRAMES_PER_SLOT)
            .and_then(|scan_frames| frame_count.checked_add(scan_frames))
            .ok_or(CacheError::ScanRingOverflow {
                first_frame: frame_count as FrameId,
                slot_count: scan_slots,
            })?;

        let frames = (0..total_frames)
            .map(|_| Frame {
                data: Box::new(PageBuf([0; PAGE_SIZE])),
                page: None,
                pin_count: AtomicU32::new(0),
                dirty: false,
                page_lsn: LogSequenceNumber(0),
            })
            .collect();

        // first_scan_frame is frame_count as a FrameId, so every id below it fits too
        for frame_id in 0..first_scan_frame {
            replacer.add_frame(frame_id)?;
        }

        Ok(Self {
            frames,
            dirty_frames: 0,
            frame_count,
            max_frames,
            page_table: HashMap::with_capacity(total_frames),
            replacer,
            scan_ring,
            disk,
            wal,
        })
    }

    // Creates one more frame for normal access at the end of frames and hands it to the
    // replacer as the next victim, since it holds no page. Fails when the pool already
    // has number of frames that equal to Replacer's max capacity
    fn add_frame(&mut self) -> crate::Result<FrameId> {
        let frame_count = self
            .frame_count
            .checked_add(1)
            .ok_or(CacheError::FramesExceedMax {
                frame_count: self.frame_count,
                max_frames: self.max_frames,
            })?;

        if frame_count > self.max_frames {
            return Err(CacheError::FramesExceedMax {
                frame_count,
                max_frames: self.max_frames,
            });
        }

        let frame_id = self.frames.len() as FrameId;

        self.replacer.add_frame(frame_id)?;
        self.frames.push(Frame {
            data: Box::new(PageBuf([0; PAGE_SIZE])),
            page: None,
            pin_count: AtomicU32::new(0),
            dirty: false,
            page_lsn: LogSequenceNumber(0),
        });
        self.frame_count = frame_count;

        Ok(frame_id)
    }

    // Returns a frame for normal access that holds no page, so the caller fills it and
    // records the access. Takes the replacer's victim, emptying it first, and when every
    // frame is pinned adds a new one, up to max_frames. A victim is out of the replacer,
    // a new frame stays at its tail until record_access moves it to head
    fn take_frame(&mut self) -> crate::Result<FrameId> {
        let Some(frame_id) = self.unpinned_victim()? else {
            // A new frame holds no page, so there is nothing to evict
            return self.add_frame().map_err(|e| match e {
                CacheError::FramesExceedMax { .. } => CacheError::NoFreeFrame,
                e => e,
            });
        };

        if let Some((rel_id, page)) = self.frames[frame_id as usize].page {
            // The victim still holds its page, so like a pinned victim it is recorded
            // again, otherwise the replacer would never hand it out anymore
            if let Err(e) = self.inner_flush_page(rel_id, page) {
                self.replacer.record_access(frame_id)?;
                return Err(e);
            }

            self.page_table.remove(&(rel_id, page));
            self.frames[frame_id as usize].page = None;
        }

        Ok(frame_id)
    }

    // The replacer's victim that is not pinned, None when every frame is. The LRU does
    // not know about pins, so pinned victims are recorded again, which keeps them in it
    fn unpinned_victim(&mut self) -> crate::Result<Option<FrameId>> {
        let mut pinned = Vec::new();

        let victim = loop {
            match self.replacer.victim()? {
                Some(frame_id)
                    if self.frames[frame_id as usize]
                        .pin_count
                        .load(Ordering::Acquire)
                        > 0 =>
                {
                    pinned.push(frame_id)
                }
                victim => break victim,
            }
        };

        for frame_id in pinned {
            self.replacer.record_access(frame_id)?;
        }

        Ok(victim)
    }

    // Logs the whole page as a FullPage record, flushes the WAL up to it and only then
    // writes the page to disk, so the log always reaches disk before the page does.
    // Does nothing when the page is not in the pool or is not dirty.
    // Used by the Pool::flush_page implementation
    fn inner_flush_page(&mut self, rel_id: RelationId, page: PageId) -> crate::Result<()> {
        let Some(&frame_id) = self.page_table.get(&(rel_id, page)) else {
            return Ok(());
        };

        let frame = &mut self.frames[frame_id as usize];

        if !frame.dirty {
            return Ok(());
        }

        let lsn = self.wal.append(WALRecord::Data {
            transaction_id: SYSTEM_TRANSACTION,
            change: PageChange::FullPage {
                rel_id,
                page,
                image: frame.data.to_vec(),
            },
        })?;

        self.wal.flush(lsn)?;
        self.disk.write_page(rel_id, page, &frame.data)?;

        frame.dirty = false;
        frame.page_lsn = lsn;

        assert!(
            self.dirty_frames > 0,
            "frame {frame_id} is dirty but dirty_frames is 0"
        );

        self.dirty_frames -= 1;

        Ok(())
    }

    // Logs n new pages as an AllocateExtent record and flushes the WAL, and only then
    // allocates them zeroed on disk, so the log always covers what is on disk. n and the
    // relation's size are checked first, so an allocation that cannot happen is never
    // logged. The pages are not read into the pool.
    // Used by the Pool::new_pages implementation
    fn inner_new_pages(&mut self, rel_id: RelationId, n: u64) -> crate::Result<PageId> {
        if !self.disk.can_allocate_extent(rel_id, n) {
            return Err(CacheError::CannotAllocateExtent { rel_id, n });
        }

        let first_page = self.disk.number_of_pages(rel_id);
        let first_page = PageId(first_page);

        let lsn = self.wal.append(WALRecord::Data {
            transaction_id: SYSTEM_TRANSACTION,
            change: PageChange::AllocateExtent {
                rel_id,
                first_page,
                n,
            },
        })?;

        self.wal.flush(lsn)?;

        let allocated = self.disk.allocate_extent(rel_id, n)?;

        assert_eq!(
            allocated, first_page,
            "extent was logged at a different page than it was allocated at"
        );

        Ok(first_page)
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
