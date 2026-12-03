use crate::frame::FrameId;

pub(crate) trait Replacer {
    fn record_access(&mut self, frame: FrameId);
    fn victim(&mut self) -> Option<FrameId>;
}
