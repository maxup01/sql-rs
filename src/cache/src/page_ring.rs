use crate::frame::FrameId;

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
