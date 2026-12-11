use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaQualityProbe {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub fps: Option<f64>,
    pub black_frame_ratio: Option<f32>,
    pub peak_audio_dbfs: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaProbeError {
    ToolUnavailable(String),
    IoFailure(String),
    CommandFailed { tool: String, stderr: String },
}

impl std::fmt::Display for MediaProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolUnavailable(tool) => write!(f, "required media tool unavailable: {tool}"),
            Self::IoFailure(msg) => write!(f, "media probe I/O error: {msg}"),
            Self::CommandFailed { tool, stderr } => {
                write!(f, "{tool} failed: {}", stderr.trim())
            }
        }
    }
}

impl std::error::Error for MediaProbeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcatSegment {
    pub visual_path: PathBuf,
    pub is_still_image: bool,
    pub duration_ms: u64,
    pub audio_path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct FfmpegQualityProber {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl FfmpegQualityProber {
    pub fn new(ffmpeg: PathBuf, ffprobe: PathBuf) -> Self {
        Self { ffmpeg, ffprobe }
    }

    pub fn from_system_path() -> Result<Self, MediaProbeError> {
        let ffmpeg = find_executable("ffmpeg")
            .ok_or_else(|| MediaProbeError::ToolUnavailable("ffmpeg".into()))?;
        let ffprobe = find_executable("ffprobe")
            .ok_or_else(|| MediaProbeError::ToolUnavailable("ffprobe".into()))?;
        Ok(Self::new(ffmpeg, ffprobe))
    }

    pub fn probe_media_quality(&self, path: &Path) -> Result<MediaQualityProbe, MediaProbeError> {
        let probe_out = Command::new(&self.ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,r_frame_rate:format=duration",
                "-of",
                "flat=s=_",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| MediaProbeError::IoFailure(e.to_string()))?;

        if !probe_out.status.success() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffprobe".into(),
                stderr: String::from_utf8_lossy(&probe_out.stderr).into_owned(),
            });
        }

        let stdout = String::from_utf8_lossy(&probe_out.stdout);
        let mut metrics = parse_ffprobe_flat(&stdout);

        if let Ok(black_out) = Command::new(&self.ffmpeg)
            .args(["-v", "info", "-i"])
            .arg(path)
            .args([
                "-vf",
                "blackdetect=d=0.1:pix_th=0.10",
                "-an",
                "-f",
                "null",
                "-",
            ])
            .stdin(Stdio::null())
            .output()
        {
            let stderr = String::from_utf8_lossy(&black_out.stderr);
            let total_black_s = parse_blackdetect_seconds(&stderr);
            if let Some(dur_ms) = metrics.duration_ms
                && dur_ms > 0
            {
                let ratio = (total_black_s / ((dur_ms as f64) / 1000.0)).clamp(0.0, 1.0) as f32;
                metrics.black_frame_ratio = Some(ratio);
            }
        }

        if let Ok(vol_out) = Command::new(&self.ffmpeg)
            .args(["-v", "info", "-i"])
            .arg(path)
            .args(["-vn", "-af", "volumedetect", "-f", "null", "-"])
            .stdin(Stdio::null())
            .output()
        {
            let stderr = String::from_utf8_lossy(&vol_out.stderr);
            metrics.peak_audio_dbfs = parse_volumedetect_max_db(&stderr);
        }

        Ok(metrics)
    }
}

pub fn parse_ffprobe_flat(output: &str) -> MediaQualityProbe {
    let mut probe = MediaQualityProbe::default();
    for line in output.lines() {
        let Some((key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let val = raw_val.trim().trim_matches('"');
        match key.trim() {
            "streams_stream_0_width" => probe.width = val.parse::<u32>().ok(),
            "streams_stream_0_height" => probe.height = val.parse::<u32>().ok(),
            "format_duration" => {
                if let Ok(secs) = val.parse::<f64>()
                    && secs.is_finite()
                    && secs >= 0.0
                {
                    probe.duration_ms = Some((secs * 1000.0).round() as u64);
                }
            }
            "streams_stream_0_r_frame_rate" => {
                probe.fps = parse_rational_fps(val);
            }
            _ => {}
        }
    }
    probe
}

pub fn parse_blackdetect_seconds(stderr: &str) -> f64 {
    let mut total = 0.0f64;
    for line in stderr.lines() {
        if let Some(idx) = line.find("black_duration:") {
            let tail = &line[idx + "black_duration:".len()..];
            let token = tail.split_whitespace().next().unwrap_or("");
            if let Ok(secs) = token.parse::<f64>()
                && secs.is_finite()
                && secs > 0.0
            {
                total += secs;
            }
        }
    }
    total
}

pub fn parse_volumedetect_max_db(stderr: &str) -> Option<f32> {
    for line in stderr.lines() {
        if let Some(idx) = line.find("max_volume:") {
            let tail = line[idx + "max_volume:".len()..].trim();
            let token = tail.split_whitespace().next()?;
            if let Ok(db) = token.parse::<f32>()
                && db.is_finite()
            {
                return Some(db);
            }
        }
    }
    None
}

pub fn build_rough_cut_ffmpeg_args(
    segments: &[ConcatSegment],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
) -> Vec<String> {
    let mut args = vec!["-y".to_string()];
    let safe_w = (width.max(2).saturating_add(1)) & !1;
    let safe_h = (height.max(2).saturating_add(1)) & !1;
    let safe_fps = fps.max(1);
    let mut video_inputs = Vec::with_capacity(segments.len());
    let mut audio_inputs: Vec<Option<usize>> = Vec::with_capacity(segments.len());
    let mut next_input = 0usize;

    for seg in segments {
        video_inputs.push(next_input);
        next_input += 1;
        let dur_s = ((seg.duration_ms.max(100)) as f64) / 1000.0;
        if seg.is_still_image {
            args.extend([
                "-loop".into(),
                "1".into(),
                "-t".into(),
                format!("{dur_s:.3}"),
                "-i".into(),
                seg.visual_path.display().to_string(),
            ]);
        } else {
            args.extend([
                "-t".into(),
                format!("{dur_s:.3}"),
                "-i".into(),
                seg.visual_path.display().to_string(),
            ]);
        }
        if let Some(audio_path) = &seg.audio_path {
            audio_inputs.push(Some(next_input));
            next_input += 1;
            args.extend([
                "-t".into(),
                format!("{dur_s:.3}"),
                "-i".into(),
                audio_path.display().to_string(),
            ]);
        } else {
            audio_inputs.push(None);
        }
    }

    if !segments.is_empty() {
        let mut filter_parts = Vec::with_capacity(segments.len() + 1);
        let mut concat_inputs = String::new();
        for (index, input) in video_inputs.iter().enumerate() {
            filter_parts.push(format!(
                "[{input}:v]scale={safe_w}:{safe_h}:force_original_aspect_ratio=decrease,pad={safe_w}:{safe_h}:(ow-iw)/2:(oh-ih)/2,fps={safe_fps},setsar=1[v{index}]"
            ));
            concat_inputs.push_str(&format!("[v{index}]"));
        }
        filter_parts.push(format!(
            "{concat_inputs}concat=n={}:v=1:a=0[vout]",
            segments.len()
        ));

        let has_audio = audio_inputs.iter().any(Option::is_some);
        if has_audio {
            let mut audio_concat_inputs = String::new();
            for (index, input) in audio_inputs.iter().enumerate() {
                let dur_s = ((segments[index].duration_ms.max(100)) as f64) / 1000.0;
                match input {
                    Some(input) => filter_parts.push(format!(
                        "[{input}:a]atrim=duration={dur_s:.3},asetpts=PTS-STARTPTS,aformat=sample_rates=48000:channel_layouts=stereo,apad=whole_dur={dur_s:.3}[a{index}]"
                    )),
                    None => filter_parts.push(format!(
                        "aevalsrc=0|0:d={dur_s:.3}:s=48000:c=stereo[a{index}]"
                    )),
                }
                audio_concat_inputs.push_str(&format!("[a{index}]"));
            }
            filter_parts.push(format!(
                "{audio_concat_inputs}concat=n={}:v=0:a=1[aout]",
                segments.len()
            ));
        }

        args.extend(["-filter_complex".into(), filter_parts.join(";")]);
        args.extend(["-map".into(), "[vout]".into()]);
        if has_audio {
            args.extend(["-map".into(), "[aout]".into()]);
        }
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ]);
        if has_audio {
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        }
        args.push(output_path.display().to_string());
    }

    args
}

fn parse_rational_fps(raw: &str) -> Option<f64> {
    if let Some((num, den)) = raw.split_once('/') {
        let n = num.trim().parse::<f64>().ok()?;
        let d = den.trim().parse::<f64>().ok()?;
        if d > 0.0 && n.is_finite() && d.is_finite() {
            return Some(n / d);
        }
        return None;
    }
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_blackdetect_and_volumedetect() {
        let flat = "\
streams_stream_0_width=1920
streams_stream_0_height=1080
streams_stream_0_r_frame_rate=\"24000/1001\"
format_duration=\"4.500000\"
";
        let probe = parse_ffprobe_flat(flat);
        assert_eq!(probe.width, Some(1920));
        assert_eq!(probe.height, Some(1080));
        assert_eq!(probe.duration_ms, Some(4500));
        assert!(probe.fps.is_some_and(|f| (f - 23.976).abs() < 0.01));

        let black = "[blackdetect @ 0x1] black_start:0 black_end:0.35 black_duration:0.35\n\
                     [blackdetect @ 0x1] black_start:4.2 black_end:4.5 black_duration:0.30\n";
        assert!((parse_blackdetect_seconds(black) - 0.65).abs() < 1e-6);

        let vol = "[Parsed_volumedetect_0 @ 0x1] mean_volume: -14.2 dB\n\
                   [Parsed_volumedetect_0 @ 0x1] max_volume: -0.3 dB\n";
        assert_eq!(parse_volumedetect_max_db(vol), Some(-0.3));
    }

    #[test]
    fn builds_rough_cut_concat_command() {
        let args = build_rough_cut_ffmpeg_args(
            &[
                ConcatSegment {
                    visual_path: PathBuf::from("shot_01.mp4"),
                    is_still_image: false,
                    duration_ms: 3000,
                    audio_path: Some(PathBuf::from("line_01.wav")),
                },
                ConcatSegment {
                    visual_path: PathBuf::from("shot_02.png"),
                    is_still_image: true,
                    duration_ms: 2000,
                    audio_path: None,
                },
            ],
            1920,
            1080,
            24,
            Path::new("rough_cut.mp4"),
        );
        assert!(args.iter().any(|a| a == "-loop"));
        assert!(args.iter().any(|a| a.contains("concat=n=2:v=1:a=0[vout]")));
        assert!(args.iter().any(|a| a.contains("[1:a]atrim=duration=3.000")));
        assert!(
            args.iter()
                .any(|a| a.contains("aformat=sample_rates=48000:channel_layouts=stereo"))
        );
        assert!(args.iter().any(|a| a.contains("apad=whole_dur=3.000")));
        assert!(
            args.iter()
                .any(|a| a.contains("aevalsrc=0|0:d=2.000:s=48000:c=stereo[a1]"))
        );
        assert!(args.iter().any(|a| a.contains("concat=n=2:v=0:a=1[aout]")));
        assert!(args.iter().any(|a| a == "[aout]"));
        assert!(args.iter().any(|a| a == "aac"));
    }

    #[test]
    fn rounds_odd_dimensions_to_even_for_yuv420p() {
        let args = build_rough_cut_ffmpeg_args(
            &[ConcatSegment {
                visual_path: PathBuf::from("shot_01.mp4"),
                is_still_image: false,
                duration_ms: 1000,
                audio_path: None,
            }],
            1081,
            721,
            24,
            Path::new("out.mp4"),
        );
        assert!(args.iter().any(|a| a.contains("scale=1082:722")));
    }
}
