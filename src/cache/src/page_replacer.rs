use crate::frame::FrameId;

pub(crate) trait Replacer {
    fn record_access(&mut self, frame: FrameId);
    fn victim(&mut self) -> Option<FrameId>;
}

pub(crate) struct LruReplacer {
    // FrameId → its neighbours in recency order, None at the ends
    links: Vec<Option<(Option<FrameId>, Option<FrameId>)>>,
    head: Option<FrameId>, // most recently used
    tail: Option<FrameId>, // least recently used, the eviction candidate
}
