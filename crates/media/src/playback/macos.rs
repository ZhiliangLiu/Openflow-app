use std::sync::Arc;

use super::{PlaybackBackend, PlaybackError, PlaybackEventSink};

pub enum MacVideoSurface {}

pub(super) fn backend(_sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError> {
    Err(PlaybackError::BackendUnavailable)
}
