use crate::{CacheError, frame::FrameId};

// Number of frames in one slot, which one scan cycles through
pub(crate) const FRAMES_PER_SLOT: usize = 4;

// Index of a slot in ScanRing, handed to the scan that owns the slot
pub(crate) type SlotId = usize;

// Frames set aside for sequential scans (AccessMode::Scan), divided into slots. Each
// running scan owns one slot and reads its pages into the slot's few frames, so a scan
// never pushes pages used repeatedly out of the rest of the pool
pub(crate) struct ScanRing {
    slots: Vec<ScanSlot>,
    // Slots not owned by any scan
    free_slots: Vec<SlotId>,
    // Most slots the ring can grow to
    max_slots: usize,
}

impl ScanRing {
    pub fn new(first_frame: FrameId, slot_count: usize, max_slots: usize) -> crate::Result<Self> {
        if slot_count > max_slots {
            return Err(CacheError::ScanSlotsExceedMax {
                slot_count,
                max_slots,
            });
        }

        slot_count
            .checked_mul(FRAMES_PER_SLOT)
            .and_then(|frame_count| FrameId::try_from(frame_count).ok())
            .and_then(|frame_count| first_frame.checked_add(frame_count))
            .ok_or(CacheError::ScanRingOverflow {
                first_frame,
                slot_count,
            })?;

        let slots = (0..slot_count)
            .map(|slot| {
                let first = slot
                    .checked_mul(FRAMES_PER_SLOT)
                    .and_then(|offset| FrameId::try_from(offset).ok())
                    .and_then(|offset| first_frame.checked_add(offset))
                    .ok_or(CacheError::ScanRingOverflow {
                        first_frame,
                        slot_count,
                    })?;

                let mut frames = [0; FRAMES_PER_SLOT];

                for (i, frame) in frames.iter_mut().enumerate() {
                    *frame = FrameId::try_from(i)
                        .ok()
                        .and_then(|i| first.checked_add(i))
                        .ok_or(CacheError::ScanRingOverflow {
                            first_frame,
                            slot_count,
                        })?;
                }

                Ok(ScanSlot::new(frames))
            })
            .collect::<crate::Result<_>>()?;

        Ok(Self {
            slots,
            // Reversed, so slots are handed out from the first one
            free_slots: (0..slot_count).rev().collect(),
            max_slots,
        })
    }

    // Adds a free slot made of the FRAMES_PER_SLOT frames starting at first_frame, which
    // the pool has just created, and returns its id. Fails when the ring already has
    // max_slots slots or the slot's frame ids would overflow
    pub fn add_slot(&mut self, first_frame: FrameId) -> crate::Result<SlotId> {
        let slot_count = self
            .slots
            .len()
            .checked_add(1)
            .ok_or(CacheError::ScanRingOverflow {
                first_frame,
                slot_count: self.slots.len(),
            })?;

        if slot_count > self.max_slots {
            return Err(CacheError::ScanSlotsExceedMax {
                slot_count,
                max_slots: self.max_slots,
            });
        }

        let mut frames = [0; FRAMES_PER_SLOT];

        for (i, frame) in frames.iter_mut().enumerate() {
            *frame = FrameId::try_from(i)
                .ok()
                .and_then(|i| first_frame.checked_add(i))
                .ok_or(CacheError::ScanRingOverflow {
                    first_frame,
                    slot_count,
                })?;
        }

        let slot = self.slots.len();
        self.slots.push(ScanSlot::new(frames));
        self.free_slots.push(slot);

        Ok(slot)
    }

    // Gives a free slot to a scan, starting from its first frame. None when every slot
    // is owned by a running scan
    pub fn acquire(&mut self) -> Option<SlotId> {
        let slot = self.free_slots.pop()?;
        self.slots[slot].reset();

        Some(slot)
    }

    // Returns the slot when its scan ends, so another scan can acquire it
    pub fn release(&mut self, slot: SlotId) {
        self.free_slots.push(slot);
    }

    // The frame the scan owning slot reads its next page into
    pub fn next_frame(&mut self, slot: SlotId) -> FrameId {
        self.slots[slot].next_frame()
    }

    pub fn contains(&self, frame: FrameId) -> bool {
        match (self.slots.first(), self.slots.last()) {
            (Some(first), Some(last)) => {
                first.frames[0] <= frame && frame <= last.frames[FRAMES_PER_SLOT - 1]
            }
            _ => false,
        }
    }
}

// Frames of one scan, reused in order, oldest first
pub(crate) struct ScanSlot {
    frames: [FrameId; FRAMES_PER_SLOT],
    // Frame reused for the next page the scan reads
    next: usize,
}

impl ScanSlot {
    pub fn new(frames: [FrameId; FRAMES_PER_SLOT]) -> Self {
        Self { frames, next: 0 }
    }

    // Starts again from the first frame, used when the slot is acquired by a new scan
    pub fn reset(&mut self) {
        self.next = 0;
    }

    pub fn next_frame(&mut self) -> FrameId {
        let frame = self.frames[self.next];
        self.next = (self.next + 1) % FRAMES_PER_SLOT;

        frame
    }
}
