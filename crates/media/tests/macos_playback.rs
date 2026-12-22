#[cfg(target_os = "macos")]
mod macos {

    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use media::playback::{
        ExtractionId, ExtractionRequest, ExtractionResult, FrameStep, OpenRequest, PixelSize,
        PlaybackBackend, PlaybackEvent, PlaybackEventSink, PlaybackStatus, SeekMode, SessionId,
        VideoPixels, live_resource_counts, native_backend,
    };
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, ClassType};
    use objc2_av_foundation::{
        AVAssetReader, AVAssetReaderTrackOutput, AVAssetTrack, AVAssetWriter, AVAssetWriterInput,
        AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus, AVURLAsset,
    };
    use objc2_core_foundation::{CFRetained, CFRunLoop, CFString};
    use objc2_core_media::CMTime;
    use objc2_core_video::{
        CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane,
        CVPixelBufferGetIOSurface, CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount,
        CVPixelBufferGetWidth, CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress,
        CVPixelBufferLockFlags, CVPixelBufferPool, CVPixelBufferUnlockBaseAddress,
        kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    };
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

    type TestResult = Result<(), String>;

    static FIXTURE_INDEX: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> io::Result<Self> {
            let path = std::env::temp_dir().join(format!(
                "openflow-media-t4-1-main-{}-{}",
                std::process::id(),
                FIXTURE_INDEX.fetch_add(1, Ordering::SeqCst)
            ));
            if path.exists() {
                fs::remove_dir_all(&path)?;
            }
            fs::create_dir_all(&path)?;
            Ok(Self(path))
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0) {
                eprintln!("temporary media fixture cleanup failed: {error}");
            }
        }
    }

    struct Recorder {
        events: Arc<Mutex<Vec<PlaybackEvent>>>,
    }

    impl Recorder {
        fn new() -> (Self, PlaybackEventSink) {
            let events = Arc::new(Mutex::new(Vec::new()));
            let captured = events.clone();
            let sink: PlaybackEventSink = Arc::new(move |event| {
                captured
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(event);
            });
            (Self { events }, sink)
        }

        fn take(&self) -> Vec<PlaybackEvent> {
            let mut events = self
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *events)
        }

        fn wait_for(
            &self,
            timeout: Duration,
            predicate: impl Fn(&[PlaybackEvent]) -> bool,
        ) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                {
                    let events = self
                        .events
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if predicate(&events) {
                        return true;
                    }
                }
                if Instant::now() >= deadline {
                    return false;
                }
                pump(Duration::from_millis(5));
            }
        }

        fn wait_state(
            &self,
            session: SessionId,
            status: PlaybackStatus,
            timeout: Duration,
        ) -> bool {
            self.wait_for(timeout, |events| {
                events.iter().any(|event| {
                    matches!(
                        event,
                        PlaybackEvent::State(id, snapshot) if *id == session && snapshot.status == status
                    )
                })
            })
        }

        fn wait_closed(&self, session: SessionId, timeout: Duration) -> bool {
            self.wait_for(timeout, |events| {
                events
                    .iter()
                    .any(|event| matches!(event, PlaybackEvent::Closed(id) if *id == session))
            })
        }

        fn wait_seeked(&self, revision: u64, timeout: Duration) -> bool {
            self.wait_for(timeout, |events| {
                events.iter().any(|event| {
                    matches!(event, PlaybackEvent::Seeked { revision: seen, .. } if *seen == revision)
                })
            })
        }
    }

    fn pump(duration: Duration) {
        let mode = CFString::from_str("kCFRunLoopDefaultMode");
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            CFRunLoop::run_in_mode(Some(&mode), 0.01, true);
        }
    }

    fn session(id: u64) -> SessionId {
        SessionId(id)
    }

    fn extraction(id: u64) -> ExtractionId {
        ExtractionId(id)
    }

    fn open_backend(sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, String> {
        native_backend(sink).map_err(|error| format!("{error:?}"))
    }

    fn prepare(
        backend: &Arc<dyn PlaybackBackend>,
        recorder: &Recorder,
        id: SessionId,
        path: &Path,
        video: bool,
    ) -> TestResult {
        let mut request = OpenRequest::default();
        request.path = path.to_path_buf();
        request.video_size = video.then_some(PixelSize(640, 360));
        request.muted = true;
        backend
            .open(id, request)
            .map_err(|error| format!("{error:?}"))?;
        if !recorder.wait_state(id, PlaybackStatus::Ready, Duration::from_secs(10)) {
            return Err("playback did not become ready".to_owned());
        }
        Ok(())
    }

    fn collect_extracted(
        recorder: &Recorder,
        id: ExtractionId,
        timeout: Duration,
    ) -> Option<ExtractionResult> {
        let deadline = Instant::now() + timeout;
        loop {
            let mut remaining = recorder.take();
            if let Some(index) = remaining
                .iter()
                .position(|event| matches!(event, PlaybackEvent::Extracted(seen, _) if *seen == id))
            {
                match remaining.swap_remove(index) {
                    PlaybackEvent::Extracted(_, Ok(result)) => return Some(result),
                    PlaybackEvent::Extracted(_, Err(error)) => {
                        eprintln!("extraction {id:?} failed: {error:?}");
                        return None;
                    }
                    PlaybackEvent::State(..)
                    | PlaybackEvent::Frame { .. }
                    | PlaybackEvent::Seeked { .. }
                    | PlaybackEvent::SeekFailed { .. }
                    | PlaybackEvent::CommandFailed(..)
                    | PlaybackEvent::Closed(..) => {}
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
            pump(Duration::from_millis(5));
        }
    }

    fn is_black(PixelSize(width, height): PixelSize, bytes: &[u8]) -> bool {
        let mut black = 0usize;
        let mut sampled = 0usize;
        let count = width as usize * height as usize;
        let stride = (count / 4096).max(1);
        for index in (0..count).step_by(stride) {
            let offset = index * 4;
            let Some(pixel) = bytes.get(offset..offset + 4) else {
                continue;
            };
            let luma =
                (pixel[0] as u32 * 114 + pixel[1] as u32 * 587 + pixel[2] as u32 * 299) / 1000;
            sampled += 1;
            if luma <= 8 {
                black += 1;
            }
        }
        sampled > 0 && black * 100 >= sampled * 98
    }

    #[derive(Clone, Copy)]
    enum Codec {
        H264,
        Hevc,
    }

    struct ClipSpec {
        path: PathBuf,
        codec: Codec,
        width: u32,
        height: u32,
        frame_times: Vec<Duration>,
        audio: bool,
    }

    fn clip(codec: Codec, width: u32, height: u32, frames: u32, fps: u32, audio: bool) -> ClipSpec {
        ClipSpec {
            path: PathBuf::new(),
            codec,
            width,
            height,
            frame_times: (0..frames)
                .map(|index| Duration::from_millis(index as u64 * 1000 / fps as u64))
                .collect(),
            audio,
        }
    }

    fn generate_clip(spec: &ClipSpec) -> io::Result<()> {
        let audio_path = spec.path.with_extension("wav");
        let duration =
            spec.frame_times.last().copied().unwrap_or(Duration::ZERO) + Duration::from_millis(50);
        if spec.audio {
            write_wav(&audio_path, 48_000, 2, duration)?;
        }
        let path = spec
            .path
            .to_str()
            .ok_or_else(|| io::Error::other("fixture path"))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let file_type = NSString::from_str("public.mpeg-4");
        let writer = unsafe {
            AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), &url, &file_type)
        }
        .map_err(|error| io::Error::other(format!("asset writer {}", error.code())))?;
        let codec = match spec.codec {
            Codec::H264 => NSString::from_str("avc1"),
            Codec::Hevc => NSString::from_str("hvc1"),
        };
        let width = NSNumber::new_u32(spec.width);
        let height = NSNumber::new_u32(spec.height);
        let profile = NSString::from_str("H264_Baseline_AutoLevel");
        let compression = object_dictionary(&[("ProfileLevel", erase_object(&profile))]);
        let video_settings = if matches!(spec.codec, Codec::H264) {
            object_dictionary(&[
                ("AVVideoCodecKey", erase_object(&codec)),
                ("AVVideoWidthKey", erase_object(&width)),
                ("AVVideoHeightKey", erase_object(&height)),
                (
                    "AVVideoCompressionPropertiesKey",
                    erase_object(&compression),
                ),
            ])
        } else {
            object_dictionary(&[
                ("AVVideoCodecKey", erase_object(&codec)),
                ("AVVideoWidthKey", erase_object(&width)),
                ("AVVideoHeightKey", erase_object(&height)),
            ])
        };
        let media_video = NSString::from_str("vide");
        let video_input = unsafe {
            AVAssetWriterInput::initWithMediaType_outputSettings(
                AVAssetWriterInput::alloc(),
                &media_video,
                Some(&video_settings),
            )
        };
        if !unsafe { writer.canAddInput(&video_input) } {
            return Err(io::Error::other("video input rejected"));
        }
        unsafe {
            video_input.setExpectsMediaDataInRealTime(true);
        }
        unsafe {
            writer.addInput(&video_input);
        }
        let pixel_format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
        let source_width = NSNumber::new_u32(spec.width);
        let source_height = NSNumber::new_u32(spec.height);
        let source_attributes = object_dictionary(&[
            ("PixelFormatType", erase_object(&pixel_format)),
            ("Width", erase_object(&source_width)),
            ("Height", erase_object(&source_height)),
        ]);
        let adaptor = unsafe {
            AVAssetWriterInputPixelBufferAdaptor::initWithAssetWriterInput_sourcePixelBufferAttributes(
                AVAssetWriterInputPixelBufferAdaptor::alloc(),
                &video_input,
                Some(&source_attributes),
            )
        };
        let audio_input = if spec.audio {
            let format = NSNumber::new_u32(0x6161_6320);
            let rate = NSNumber::new_f64(48_000.0);
            let channels = NSNumber::new_u32(2);
            let bit_rate = NSNumber::new_u32(128_000);
            let audio_settings = object_dictionary(&[
                ("AVFormatIDKey", erase_object(&format)),
                ("AVSampleRateKey", erase_object(&rate)),
                ("AVNumberOfChannelsKey", erase_object(&channels)),
                ("AVEncoderBitRateKey", erase_object(&bit_rate)),
            ]);
            let media_audio = NSString::from_str("soun");
            let input = unsafe {
                AVAssetWriterInput::initWithMediaType_outputSettings(
                    AVAssetWriterInput::alloc(),
                    &media_audio,
                    Some(&audio_settings),
                )
            };
            if !unsafe { writer.canAddInput(&input) } {
                return Err(io::Error::other("audio input rejected"));
            }
            unsafe {
                input.setExpectsMediaDataInRealTime(true);
            }
            unsafe {
                writer.addInput(&input);
            }
            Some(input)
        } else {
            None
        };
        let audio_reader = if spec.audio {
            Some(audio_reader(&audio_path)?)
        } else {
            None
        };
        if !unsafe { writer.startWriting() } {
            return Err(io::Error::other("writer did not start"));
        }
        unsafe {
            writer.startSessionAtSourceTime(cm_time(Duration::ZERO));
        }
        let mut audio_samples = Vec::new();
        if let Some((reader, output)) = audio_reader.as_ref() {
            if !unsafe { reader.startReading() } {
                return Err(io::Error::other("audio reader did not start"));
            }
            while let Some(sample) = unsafe { output.copyNextSampleBuffer() } {
                audio_samples.push(sample);
            }
        }
        let pool = unsafe { adaptor.pixelBufferPool() }
            .ok_or_else(|| io::Error::other("pixel buffer pool missing"))?;
        let mut audio_index = 0;
        for (index, time) in spec.frame_times.iter().copied().enumerate() {
            if index % 6 == 0
                && let (Some(input), Some(sample)) =
                    (audio_input.as_ref(), audio_samples.get(audio_index))
            {
                wait_ready(input)?;
                if !unsafe { input.appendSampleBuffer(sample) } {
                    return Err(io::Error::other("audio append failed"));
                }
                audio_index += 1;
            }
            wait_ready(&video_input)?;
            let buffer = pixel_buffer(&pool, spec.width, spec.height, index)?;
            if !unsafe { adaptor.appendPixelBuffer_withPresentationTime(&buffer, cm_time(time)) } {
                return Err(io::Error::other(format!(
                    "video append failed with status {}",
                    unsafe { writer.status() }.0
                )));
            }
        }
        if let Some(input) = audio_input.as_ref() {
            while let Some(sample) = audio_samples.get(audio_index) {
                wait_ready(input)?;
                if !unsafe { input.appendSampleBuffer(sample) } {
                    return Err(io::Error::other("audio append failed"));
                }
                audio_index += 1;
            }
            unsafe {
                input.markAsFinished();
            }
        }
        unsafe {
            video_input.markAsFinished();
        }
        finish_writer(&writer)?;
        if spec.audio
            && let Err(error) = fs::remove_file(&audio_path)
        {
            eprintln!("temporary audio fixture cleanup failed: {error}");
        }
        if unsafe { writer.status() } != AVAssetWriterStatus::Completed {
            return Err(io::Error::other("writer did not complete"));
        }
        Ok(())
    }

    fn wait_ready(input: &AVAssetWriterInput) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !unsafe { input.isReadyForMoreMediaData() } {
            if Instant::now() >= deadline {
                return Err(io::Error::other("writer input readiness timed out"));
            }
            pump(Duration::from_millis(1));
        }
        Ok(())
    }

    fn finish_writer(writer: &AVAssetWriter) -> io::Result<()> {
        let handler: RcBlock<dyn Fn()> = RcBlock::new(|| {});
        unsafe {
            writer.finishWritingWithCompletionHandler(&handler);
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while unsafe { writer.status() } == AVAssetWriterStatus::Writing {
            if Instant::now() >= deadline {
                return Err(io::Error::other("writer finish timed out"));
            }
            pump(Duration::from_millis(2));
        }
        Ok(())
    }

    fn audio_reader(
        path: &Path,
    ) -> io::Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)> {
        let path = path
            .to_str()
            .ok_or_else(|| io::Error::other("audio fixture path"))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        let track = audio_track(asset.as_super()).ok_or_else(|| io::Error::other("audio track"))?;
        let reader =
            unsafe { AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset.as_super()) }
                .map_err(|_| io::Error::other("audio reader"))?;
        let output = unsafe {
            AVAssetReaderTrackOutput::initWithTrack_outputSettings(
                AVAssetReaderTrackOutput::alloc(),
                &track,
                None,
            )
        };
        unsafe {
            reader.addOutput(output.as_super());
        }
        Ok((reader, output))
    }

    #[expect(
        deprecated,
        reason = "synchronous track access stays available for local fixture files"
    )]
    fn audio_track(asset: &objc2_av_foundation::AVAsset) -> Option<Retained<AVAssetTrack>> {
        let media_type = NSString::from_str("soun");
        let tracks = unsafe { asset.tracksWithMediaType(&media_type) };
        tracks.iter().next()
    }

    fn pixel_buffer(
        pool: &CVPixelBufferPool,
        width: u32,
        height: u32,
        index: usize,
    ) -> io::Result<CFRetained<CVPixelBuffer>> {
        let mut pointer: *mut CVPixelBuffer = std::ptr::null_mut();
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut pointer))
        };
        if status != 0 {
            return Err(io::Error::other("pixel buffer allocation failed"));
        }
        let pointer =
            NonNull::new(pointer).ok_or_else(|| io::Error::other("pixel buffer missing"))?;
        let buffer: CFRetained<CVPixelBuffer> = unsafe { CFRetained::from_raw(pointer) };
        unsafe {
            CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        }
        let base = CVPixelBufferGetBaseAddress(&buffer);
        if base.is_null() {
            unsafe {
                CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
            }
            return Err(io::Error::other("pixel buffer base missing"));
        }
        let stride = CVPixelBufferGetBytesPerRow(&buffer);
        let red = ((index * 23) % 200 + 30) as u8;
        let green = ((index * 41) % 180 + 40) as u8;
        let blue = ((index * 17) % 160 + 60) as u8;
        for row in 0..height as usize {
            for column in 0..width as usize {
                let offset = row * stride + column * 4;
                let pixel = unsafe { base.cast::<u8>().add(offset) };
                unsafe {
                    pixel.write(blue);
                    pixel.add(1).write(green);
                    pixel.add(2).write(red);
                    pixel.add(3).write(255);
                }
            }
        }
        unsafe {
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        }
        Ok(buffer)
    }

    fn write_wav(
        path: &Path,
        sample_rate: u32,
        channels: u16,
        duration: Duration,
    ) -> io::Result<()> {
        let frames = (sample_rate as f64 * duration.as_secs_f64()) as u32;
        let data_length = frames * channels as u32 * 2;
        let mut file = fs::File::create(path)?;
        file.write_all(b"RIFF")?;
        file.write_all(&(36 + data_length).to_le_bytes())?;
        file.write_all(b"WAVEfmt ")?;
        file.write_all(&16u32.to_le_bytes())?;
        file.write_all(&1u16.to_le_bytes())?;
        file.write_all(&channels.to_le_bytes())?;
        file.write_all(&sample_rate.to_le_bytes())?;
        file.write_all(&(sample_rate * channels as u32 * 2).to_le_bytes())?;
        file.write_all(&(channels * 2).to_le_bytes())?;
        file.write_all(&16u16.to_le_bytes())?;
        file.write_all(b"data")?;
        file.write_all(&data_length.to_le_bytes())?;
        for frame in 0..frames {
            let time = frame as f64 / sample_rate as f64;
            let amplitude = if frame >= frames * 3 / 5 {
                (0.6 * (2.0 * std::f64::consts::PI * 440.0 * time).sin() * i16::MAX as f64) as i16
            } else {
                0
            };
            for _ in 0..channels {
                file.write_all(&amplitude.to_le_bytes())?;
            }
        }
        Ok(())
    }

    fn cm_time(time: Duration) -> CMTime {
        unsafe { CMTime::with_seconds(time.as_secs_f64(), 600) }
    }

    fn object_dictionary(
        entries: &[(&str, &AnyObject)],
    ) -> Retained<NSDictionary<NSString, AnyObject>> {
        let keys: Vec<Retained<NSString>> = entries
            .iter()
            .map(|(key, _)| NSString::from_str(key))
            .collect();
        let key_refs: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
        let objects: Vec<&AnyObject> = entries.iter().map(|(_, object)| *object).collect();
        NSDictionary::from_slices(&key_refs, &objects)
    }

    fn erase_object<T: objc2::Message>(object: &Retained<T>) -> &AnyObject {
        unsafe { &*(Retained::as_ptr(object) as *const AnyObject) }
    }

    fn avfoundation_plays_h264_aac_and_hevc() -> TestResult {
        let dir = TempDir::new().map_err(|error| error.to_string())?;
        let h264 = dir.path("h264.mp4");
        let mut h264_spec = clip(Codec::H264, 320, 240, 24, 24, true);
        h264_spec.path = h264.clone();
        generate_clip(&h264_spec).map_err(|error| error.to_string())?;
        let hevc = dir.path("hevc.mp4");
        let mut hevc_spec = clip(Codec::Hevc, 320, 240, 12, 24, true);
        hevc_spec.path = hevc.clone();
        generate_clip(&hevc_spec).map_err(|error| error.to_string())?;
        let portrait = dir.path("portrait.mp4");
        let mut portrait_spec = clip(Codec::H264, 240, 320, 12, 24, false);
        portrait_spec.path = portrait.clone();
        generate_clip(&portrait_spec).map_err(|error| error.to_string())?;

        for (path, codec, has_audio, expected_size) in [
            (h264, "h264", true, PixelSize(320, 240)),
            (hevc, "hevc", true, PixelSize(320, 240)),
            (portrait, "h264", false, PixelSize(240, 320)),
        ] {
            let (recorder, sink) = Recorder::new();
            let backend = open_backend(sink)?;
            let id = session(1);
            prepare(&backend, &recorder, id, &path, true)?;
            let events = recorder.take();
            let metadata = events
                .iter()
                .find_map(|event| match event {
                    PlaybackEvent::State(_, snapshot) => snapshot.metadata.clone(),
                    PlaybackEvent::Frame { .. }
                    | PlaybackEvent::Seeked { .. }
                    | PlaybackEvent::SeekFailed { .. }
                    | PlaybackEvent::CommandFailed(..)
                    | PlaybackEvent::Closed(..)
                    | PlaybackEvent::Extracted(..) => None,
                })
                .ok_or_else(|| "metadata missing".to_owned())?;
            let video = metadata
                .video
                .as_ref()
                .ok_or_else(|| "video metadata missing".to_owned())?;
            if video.codec.as_deref() != Some(codec) {
                return Err(format!("unexpected codec {:?}", video.codec));
            }
            if video.size != Some(expected_size) {
                return Err(format!("unexpected video size {:?}", video.size));
            }
            let rate = video.frame_rate.unwrap_or_default();
            if (rate - 24.0).abs() >= 0.5 {
                return Err(format!("unexpected frame rate {rate}"));
            }
            if has_audio {
                let audio = metadata
                    .audio
                    .as_ref()
                    .ok_or_else(|| "audio metadata missing".to_owned())?;
                if audio.codec.as_deref() != Some("aac") {
                    return Err(format!("unexpected audio codec {:?}", audio.codec));
                }
                if audio.sample_rate != Some(48_000) || audio.channels != Some(2) {
                    return Err(format!("unexpected audio format {audio:?}"));
                }
            }
            if !backend.pulls_display_frames() {
                return Err("display frames are not pull-driven".to_owned());
            }
            backend.play(id).map_err(|error| format!("{error:?}"))?;
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut points = Vec::new();
            let mut surface = None;
            while Instant::now() < deadline {
                pump(Duration::from_millis(5));
                let Some((pts, pixels)) = backend.pull_display_frame(id) else {
                    continue;
                };
                let frame = match pixels {
                    VideoPixels::MacSurface(surface) => surface,
                    VideoPixels::Bgra(_) => return Err("unexpected BGRA frame".to_owned()),
                };
                if surface.is_none() {
                    surface = Some(frame.into_pixel_buffer());
                }
                points.push(pts);
                if points.iter().filter(|point| !point.is_zero()).count() >= 2 {
                    break;
                }
            }
            if points.iter().all(|point| point.is_zero()) {
                return Err("playback frame missing".to_owned());
            }
            if points.windows(2).any(|pair| pair[1] <= pair[0]) {
                return Err(format!("frame PTS is not increasing: {points:?}"));
            }
            let frame_interval = 1000.0 / 24.0;
            for point in &points {
                let steps = point.as_secs_f64() * 1000.0 / frame_interval;
                if (steps - steps.round()).abs() * frame_interval > 2.0 {
                    return Err(format!(
                        "frame PTS is not on the 24 fps lattice: {points:?}"
                    ));
                }
            }
            let buffer = surface.ok_or_else(|| "surface missing".to_owned())?;
            if CVPixelBufferGetPixelFormatType(&buffer)
                != kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
            {
                return Err("surface is not 420f".to_owned());
            }
            if CVPixelBufferGetPlaneCount(&buffer) != 2 {
                return Err("surface is not biplanar".to_owned());
            }
            if CVPixelBufferGetWidth(&buffer) != expected_size.0 as usize
                || CVPixelBufferGetHeight(&buffer) != expected_size.1 as usize
            {
                return Err("surface size mismatch".to_owned());
            }
            if CVPixelBufferGetWidthOfPlane(&buffer, 0) != expected_size.0 as usize
                || CVPixelBufferGetHeightOfPlane(&buffer, 0) != expected_size.1 as usize
                || CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0) < expected_size.0 as usize
                || CVPixelBufferGetBytesPerRowOfPlane(&buffer, 1)
                    < (expected_size.0 as usize).div_ceil(2)
            {
                return Err("surface plane geometry mismatch".to_owned());
            }
            if CVPixelBufferGetIOSurface(Some(&buffer)).is_none() {
                return Err("surface is not IOSurface backed".to_owned());
            }
            backend.close(id);
            if !recorder.wait_closed(id, Duration::from_secs(5)) {
                return Err("close acknowledgement missing".to_owned());
            }
        }
        Ok(())
    }

    fn avfoundation_extracts_poster_scrub_and_pcm() -> TestResult {
        let dir = TempDir::new().map_err(|error| error.to_string())?;
        let path = dir.path("extract.mp4");
        let mut spec = clip(Codec::H264, 320, 240, 72, 24, true);
        spec.path = path.clone();
        generate_clip(&spec).map_err(|error| error.to_string())?;

        let (recorder, sink) = Recorder::new();
        let backend = open_backend(sink)?;
        let id = session(1);
        prepare(&backend, &recorder, id, &path, true)?;
        backend
            .seek(id, 1, Duration::from_millis(1000), SeekMode::Accurate)
            .map_err(|error| format!("{error:?}"))?;
        if !recorder.wait_seeked(1, Duration::from_secs(5)) {
            return Err("seek acknowledgement missing".to_owned());
        }
        recorder.take();

        backend
            .extract(extraction(1), path.clone(), ExtractionRequest::Metadata)
            .map_err(|error| format!("{error:?}"))?;
        let metadata = collect_extracted(&recorder, extraction(1), Duration::from_secs(15))
            .ok_or_else(|| "metadata extraction missing".to_owned())?;
        let ExtractionResult::Metadata(metadata) = metadata else {
            return Err("wrong metadata result".to_owned());
        };
        if !metadata
            .duration
            .is_some_and(|duration| duration >= Duration::from_millis(900))
        {
            return Err(format!("unexpected duration {:?}", metadata.duration));
        }
        if metadata
            .video
            .as_ref()
            .and_then(|video| video.codec.clone())
            .as_deref()
            != Some("h264")
        {
            return Err("metadata video codec mismatch".to_owned());
        }
        if metadata
            .audio
            .as_ref()
            .and_then(|audio| audio.codec.clone())
            .as_deref()
            != Some("aac")
        {
            return Err("metadata audio codec mismatch".to_owned());
        }

        backend
            .extract(
                extraction(2),
                path.clone(),
                ExtractionRequest::Poster {
                    max_size: PixelSize(160, 160),
                },
            )
            .map_err(|error| format!("{error:?}"))?;
        let poster = collect_extracted(&recorder, extraction(2), Duration::from_secs(15))
            .ok_or_else(|| "poster extraction missing".to_owned())?;
        let ExtractionResult::Poster(time, poster) = poster else {
            return Err("wrong poster result".to_owned());
        };
        let (poster_size, poster_bytes) = poster.into_parts();
        if is_black(poster_size, &poster_bytes) {
            return Err(format!("poster at {time:?} is black"));
        }
        if poster_size.0 > 160 || poster_size.1 > 160 {
            return Err(format!("poster too large {poster_size:?}"));
        }
        let clip_duration = metadata.duration.unwrap_or_default();
        let poster_target = Duration::from_secs(1).min(clip_duration / 10);
        if time.abs_diff(poster_target) > Duration::from_millis(60) {
            return Err(format!("poster at {time:?} instead of {poster_target:?}"));
        }

        backend
            .extract(
                extraction(3),
                path.clone(),
                ExtractionRequest::ScrubFrames {
                    count: 10,
                    max_size: PixelSize(128, 128),
                },
            )
            .map_err(|error| format!("{error:?}"))?;
        let scrub = collect_extracted(&recorder, extraction(3), Duration::from_secs(15))
            .ok_or_else(|| "scrub extraction missing".to_owned())?;
        let ExtractionResult::ScrubFrames(frames) = scrub else {
            return Err("wrong scrub result".to_owned());
        };
        if frames.len() != 10 {
            return Err(format!("unexpected scrub frame count {}", frames.len()));
        }
        for pair in frames.windows(2) {
            if pair[0].0 >= pair[1].0 {
                return Err("scrub frames not ordered".to_owned());
            }
        }
        for (index, (time, _)) in frames.iter().enumerate() {
            let fraction = (2 * index as u64 + 1) as f64 / 20.0;
            let expected = Duration::try_from_secs_f64(clip_duration.as_secs_f64() * fraction)
                .unwrap_or_default();
            if time.abs_diff(expected) > Duration::from_millis(60) {
                return Err(format!(
                    "scrub frame {index} at {time:?} instead of the bin centre {expected:?}"
                ));
            }
        }
        for (_, frame) in frames {
            let (size, _) = frame.into_parts();
            if size.0 > 128 || size.1 > 128 {
                return Err(format!("scrub frame too large {size:?}"));
            }
        }

        backend
            .extract(
                extraction(4),
                path.clone(),
                ExtractionRequest::Waveform { bins: 32 },
            )
            .map_err(|error| format!("{error:?}"))?;
        let waveform = collect_extracted(&recorder, extraction(4), Duration::from_secs(15))
            .ok_or_else(|| "waveform extraction missing".to_owned())?;
        let ExtractionResult::Waveform(peaks) = waveform else {
            return Err("wrong waveform result".to_owned());
        };
        if peaks.len() != 64 {
            return Err(format!("unexpected waveform length {}", peaks.len()));
        }
        for bin in 0..16 {
            let (minimum, maximum) = (peaks[bin * 2], peaks[bin * 2 + 1]);
            if minimum.abs() >= 0.02 || maximum.abs() >= 0.02 {
                return Err(format!(
                    "waveform bin {bin} before the marker should be silent, found {minimum}..{maximum}"
                ));
            }
        }
        for bin in 22..32 {
            let (minimum, maximum) = (peaks[bin * 2], peaks[bin * 2 + 1]);
            if minimum > -0.2 || maximum < 0.2 {
                return Err(format!(
                    "waveform bin {bin} after the marker should carry the tone, found {minimum}..{maximum}"
                ));
            }
        }

        backend
            .set_volume(id, 0.5)
            .map_err(|error| format!("{error:?}"))?;
        if !recorder.wait_for(Duration::from_secs(5), |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    PlaybackEvent::State(seen, snapshot)
                        if *seen == id && (snapshot.position.as_millis() as i64 - 1000).abs() < 20
                )
            })
        }) {
            return Err("extraction changed playback position".to_owned());
        }
        backend.close(id);
        if !recorder.wait_closed(id, Duration::from_secs(5)) {
            return Err("close acknowledgement missing".to_owned());
        }
        Ok(())
    }

    fn avfoundation_seek_preroll_is_revision_scoped() -> TestResult {
        let dir = TempDir::new().map_err(|error| error.to_string())?;
        let path = dir.path("vfr.mp4");
        let mut spec = clip(Codec::H264, 320, 240, 1, 1, false);
        spec.path = path.clone();
        spec.frame_times = [0, 100, 250, 450, 700, 1000, 1400, 1900]
            .into_iter()
            .map(Duration::from_millis)
            .collect();
        generate_clip(&spec).map_err(|error| error.to_string())?;

        let (recorder, sink) = Recorder::new();
        let backend = open_backend(sink)?;
        let id = session(1);
        prepare(&backend, &recorder, id, &path, true)?;
        recorder.take();

        backend
            .seek(id, 1, Duration::from_millis(200), SeekMode::Keyframe)
            .map_err(|error| format!("{error:?}"))?;
        backend
            .seek(id, 2, Duration::from_millis(1400), SeekMode::Accurate)
            .map_err(|error| format!("{error:?}"))?;
        if !recorder.wait_seeked(2, Duration::from_secs(10)) {
            return Err("latest seek acknowledgement missing".to_owned());
        }
        pump(Duration::from_millis(600));
        let events = recorder.take();
        let seeked: Vec<(u64, Duration)> = events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::Seeked {
                    revision, position, ..
                } => Some((*revision, *position)),
                PlaybackEvent::State(..)
                | PlaybackEvent::Frame { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect();
        if seeked != vec![(2, Duration::from_millis(1400))] {
            return Err(format!("unexpected seeked events {seeked:?}"));
        }
        let frames: Vec<u64> = events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::Frame { revision, .. } if *revision != 0 => Some(*revision),
                PlaybackEvent::Frame { .. } => None,
                PlaybackEvent::State(..)
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect();
        if frames != vec![2] {
            return Err(format!("unexpected preroll frames {frames:?}"));
        }
        pump(Duration::from_millis(300));
        if !recorder.take().is_empty() {
            return Err("frames continued while paused".to_owned());
        }

        let steps = [
            (3, FrameStep::Next, Duration::from_millis(1900)),
            (4, FrameStep::Previous, Duration::from_millis(1400)),
            (5, FrameStep::Previous, Duration::from_millis(1000)),
        ];
        for (revision, step, expected) in steps {
            backend
                .step(id, revision, step)
                .map_err(|error| format!("{error:?}"))?;
            if !recorder.wait_seeked(revision, Duration::from_secs(10)) {
                return Err(format!("step {revision} acknowledgement missing"));
            }
            let events = recorder.take();
            let found = events.iter().any(|event| {
                matches!(
                    event,
                    PlaybackEvent::Seeked { revision: seen, position, .. }
                        if *seen == revision && *position == expected
                )
            });
            if !found {
                let seen: Vec<Duration> = events
                    .iter()
                    .filter_map(|event| match event {
                        PlaybackEvent::Seeked { position, .. } => Some(*position),
                        _ => None,
                    })
                    .collect();
                return Err(format!("step {revision} landed on the wrong PTS: {seen:?}"));
            }
        }
        backend.close(id);
        if !recorder.wait_closed(id, Duration::from_secs(5)) {
            return Err("close acknowledgement missing".to_owned());
        }
        Ok(())
    }

    fn avfoundation_steps_through_every_displayed_frame() -> TestResult {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/two_cuts.mov");
        let (recorder, sink) = Recorder::new();
        let backend = open_backend(sink)?;
        let id = session(1);
        prepare(&backend, &recorder, id, &path, true)?;

        let steps = [
            (1, 62_500),
            (2, 125_000),
            (3, 187_500),
            (4, 250_000),
            (5, 290_000),
            (6, 352_500),
            (7, 415_000),
            (8, 477_500),
        ];
        for (step, expected) in steps {
            let expected = Duration::from_micros(expected);
            backend
                .step(id, step, FrameStep::Next)
                .map_err(|error| format!("{error:?}"))?;
            let shown = recorder.wait_for(Duration::from_secs(5), |events| {
                events.iter().any(|event| {
                    matches!(
                        event,
                        PlaybackEvent::Frame { revision, pts, .. }
                            if *revision == step
                                && pts.abs_diff(expected) <= Duration::from_millis(1)
                    )
                })
            });
            if !shown {
                return Err(format!("step {step} did not show the frame at {expected:?}"));
            }
        }
        backend.close(id);
        if !recorder.wait_closed(id, Duration::from_secs(5)) {
            return Err("close acknowledgement missing".to_owned());
        }
        Ok(())
    }

    fn avfoundation_releases_on_repeated_close() -> TestResult {
        let dir = TempDir::new().map_err(|error| error.to_string())?;
        let path = dir.path("repeat.mp4");
        let mut spec = clip(Codec::H264, 160, 120, 12, 24, false);
        spec.path = path.clone();
        generate_clip(&spec).map_err(|error| error.to_string())?;
        let baseline = live_resource_counts();

        let (recorder, sink) = Recorder::new();
        let backend = open_backend(sink)?;
        for index in 0..25u64 {
            let id = session(index + 1);
            let mut request = OpenRequest::default();
            request.path = path.clone();
            request.video_size = Some(PixelSize(320, 240));
            request.muted = true;
            backend
                .open(id, request)
                .map_err(|error| format!("{error:?}"))?;
            if index % 5 == 0 {
                backend.close(id);
            } else {
                if !recorder.wait_state(id, PlaybackStatus::Ready, Duration::from_secs(10)) {
                    return Err(format!("open {index} did not become ready"));
                }
                backend.play(id).map_err(|error| format!("{error:?}"))?;
                pump(Duration::from_millis(20));
                backend.close(id);
            }
            if !recorder.wait_closed(id, Duration::from_secs(5)) {
                return Err(format!("close {index} acknowledgement missing"));
            }
            pump(Duration::from_millis(30));
            let trailing = recorder.take();
            let after_close = trailing
                .iter()
                .position(|event| matches!(event, PlaybackEvent::Closed(seen) if *seen == id))
                .map(|index| &trailing[index + 1..])
                .unwrap_or(&[]);
            if after_close.iter().any(|event| {
                matches!(
                    event,
                    PlaybackEvent::State(seen, _)
                        | PlaybackEvent::Frame { session: seen, .. }
                        | PlaybackEvent::Seeked { session: seen, .. }
                        if *seen == id
                )
            }) {
                return Err(format!("events after close for session {id:?}"));
            }
            drop(trailing);
            let counts = live_resource_counts();
            if counts != baseline {
                return Err(format!(
                    "resources not released after close {index}: {counts:?} vs {baseline:?}"
                ));
            }
        }
        Ok(())
    }

    pub fn run() {
        if MainThreadMarker::new().is_none() {
            eprintln!("macos playback tests must run on the main thread");
            std::process::exit(1);
        }
        type TestCase = (&'static str, fn() -> TestResult);
        let tests: [TestCase; 5] = [
            (
                "avfoundation_plays_h264_aac_and_hevc",
                avfoundation_plays_h264_aac_and_hevc,
            ),
            (
                "avfoundation_extracts_poster_scrub_and_pcm",
                avfoundation_extracts_poster_scrub_and_pcm,
            ),
            (
                "avfoundation_seek_preroll_is_revision_scoped",
                avfoundation_seek_preroll_is_revision_scoped,
            ),
            (
                "avfoundation_steps_through_every_displayed_frame",
                avfoundation_steps_through_every_displayed_frame,
            ),
            (
                "avfoundation_releases_on_repeated_close",
                avfoundation_releases_on_repeated_close,
            ),
        ];
        let mut failed = false;
        for (name, test) in tests {
            let result = objc2::rc::autoreleasepool(|_| std::panic::catch_unwind(test))
                .unwrap_or_else(|_| Err("panicked".to_owned()));
            match result {
                Ok(()) => println!("test {name} ... ok"),
                Err(error) => {
                    failed = true;
                    println!("test {name} ... FAILED: {error}");
                }
            }
        }
        if failed {
            std::process::exit(1);
        }
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}
