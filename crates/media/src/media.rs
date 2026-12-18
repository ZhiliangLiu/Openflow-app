pub mod audio;
pub mod clip;
pub mod contracts;
pub mod playback;
pub mod probe;

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "media.decode_failed",
    "media.encode_failed",
    "media.playback_failed",
    "media.probe_completed",
    "media.probe_failed",
    "media.render_assembled_film_completed",
    "media.render_assembled_film_failed",
])
.with_numeric_fields(&["sample_rate", "channels", "width", "height"]);
