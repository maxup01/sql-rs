use crate::{CacheError, frame::FrameId};

pub(crate) trait Replacer {
    fn record_access(&mut self, frame: FrameId) -> crate::Result<()>;
    fn victim(&mut self) -> crate::Result<Option<FrameId>>;
    fn add_frame(&mut self, frame: FrameId) -> crate::Result<()>;
}

pub(crate) struct LruReplacer {
    links: Vec<Option<(Option<FrameId>, Option<FrameId>)>>,
    head: Option<FrameId>, // most recently used
    tail: Option<FrameId>, // least recently used, the eviction candidate
}

impl LruReplacer {
    // Tracks frames 0..frame_count, all of them start outside the list,
    // so there is no victim until a frame is accessed
    pub(crate) fn new(frame_count: usize) -> Self {
        Self {
            links: vec![None; frame_count],
            head: None,
            tail: None,
        }
    }

    // Links are (newer, older): the neighbour towards head and the one towards tail.
    // Only called for neighbours, which are always in the list unless it is corrupted
    fn links_of(
        &mut self,
        frame: FrameId,
    ) -> crate::Result<&mut (Option<FrameId>, Option<FrameId>)> {
        self.links[frame as usize]
            .as_mut()
            .ok_or(CacheError::CorruptionOfLruReplacer(frame))
    }

    // Takes frame out of the list, does nothing when it is not in it
    fn unlink(&mut self, frame: FrameId) -> crate::Result<()> {
        let Some((newer, older)) = self.links[frame as usize].take() else {
            return Ok(());
        };

        match newer {
            Some(newer) => self.links_of(newer)?.1 = older,
            None => self.head = older,
        }

        match older {
            Some(older) => self.links_of(older)?.0 = newer,
            None => self.tail = newer,
        }

        Ok(())
    }

    // Puts frame at head as the most recently used, it must not be in the list
    fn push_front(&mut self, frame: FrameId) -> crate::Result<()> {
        self.links[frame as usize] = Some((None, self.head));

        match self.head {
            Some(head) => self.links_of(head)?.0 = Some(frame),
            None => self.tail = Some(frame),
        }

        self.head = Some(frame);

        Ok(())
    }

    // Puts frame at tail as the least recently used, it must not be in the list
    fn push_back(&mut self, frame: FrameId) -> crate::Result<()> {
        self.links[frame as usize] = Some((self.tail, None));

        match self.tail {
            Some(tail) => self.links_of(tail)?.1 = Some(frame),
            None => self.head = Some(frame),
        }

        self.tail = Some(frame);

        Ok(())
    }
}

impl Replacer for LruReplacer {
    // Moves frame to head, adding it to the list if it is not there yet
    fn record_access(&mut self, frame: FrameId) -> crate::Result<()> {
        self.unlink(frame)?;
        self.push_front(frame)
    }

    // Takes the least recently used frame out of the list, None when it is empty
    fn victim(&mut self) -> crate::Result<Option<FrameId>> {
        let Some(frame) = self.tail else {
            return Ok(None);
        };

        self.unlink(frame)?;

        Ok(Some(frame))
    }

    fn add_frame(&mut self, frame: FrameId) -> crate::Result<()> {
        let frame_count = usize::try_from(frame)
            .ok()
            .and_then(|frame| frame.checked_add(1))
            .ok_or(CacheError::FrameIdOverflow(frame))?;

        if frame_count > self.links.len() {
            self.links.resize(frame_count, None);
        }

        self.unlink(frame)?;
        self.push_back(frame)
    }
}
