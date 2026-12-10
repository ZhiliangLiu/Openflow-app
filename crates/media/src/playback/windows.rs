use std::sync::Arc;

use crate::contracts::MediaFactsBackend;

use super::{PlaybackBackend, PlaybackError, PlaybackEventSink};

pub(super) fn backend(_sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError> {
    Err(PlaybackError::BackendUnavailable)
}

pub(super) fn facts_backend() -> Result<Arc<dyn MediaFactsBackend>, PlaybackError> {
    Err(PlaybackError::BackendUnavailable)
}
