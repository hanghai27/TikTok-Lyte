use super::*;

/// Locate FFmpeg in the executable folder, Tauri resources, then PATH.
fn ffmpeg_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["ffmpeg.exe", "ffmpeg"]
    } else {
        &["ffmpeg"]
    }
}

fn push_ffmpeg_dir_candidates(candidates: &mut Vec<PathBuf>, dir: &Path) {
    for name in ffmpeg_names() {
        candidates.push(dir.join(name));
    }
}

fn executable_adjacent_ffmpeg_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            push_ffmpeg_dir_candidates(&mut candidates, dir);
            push_ffmpeg_dir_candidates(&mut candidates, &dir.join("resources"));
        }
    }
    candidates
}

pub(super) fn dedupe_paths_preserving_order(candidates: &mut Vec<PathBuf>) {
    let mut seen = HashSet::with_capacity(candidates.len());
    candidates.retain(|path| seen.insert(path.clone()));
}

pub(super) fn ffmpeg_search_candidates_with_app(app: Option<&AppHandle>) -> Vec<PathBuf> {
    let mut candidates = executable_adjacent_ffmpeg_candidates();
    if let Some(app) = app {
        if let Ok(resource_dir) = app.path().resource_dir() {
            push_ffmpeg_dir_candidates(&mut candidates, &resource_dir);
            push_ffmpeg_dir_candidates(&mut candidates, &resource_dir.join("resources"));
        }
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            push_ffmpeg_dir_candidates(&mut candidates, &dir);
        }
    }
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tools");
    push_ffmpeg_dir_candidates(&mut candidates, &tools);
    #[cfg(windows)]
    {
        candidates.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin\ffmpeg.exe"));
        if let Ok(local) = env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join(r"Microsoft\WinGet\Links\ffmpeg.exe"));
        }
        if let Ok(profile) = env::var("USERPROFILE") {
            candidates.push(PathBuf::from(profile).join(r"scoop\shims\ffmpeg.exe"));
        }
    }
    dedupe_paths_preserving_order(&mut candidates);
    candidates
}

fn is_usable_ffmpeg_file(path: &Path) -> bool {
    path.is_file() && fs::metadata(path).is_ok_and(|metadata| metadata.len() > 0)
}

static FFMPEG_CACHE: Mutex<Option<PathBuf>> = Mutex::new(None);
static FFMPEG_MISSING_LOGGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn find_ffmpeg_binary_inner(app: Option<&AppHandle>) -> Option<PathBuf> {
    if let Some(cached) = FFMPEG_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|path| is_usable_ffmpeg_file(path))
        .cloned()
    {
        return Some(cached);
    }
    let candidates = ffmpeg_search_candidates_with_app(app);
    let found = candidates
        .iter()
        .find(|path| is_usable_ffmpeg_file(path))
        .cloned();
    if let Some(ref path) = found {
        FFMPEG_MISSING_LOGGED.store(false, Ordering::Relaxed);
        *FFMPEG_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
    } else if !FFMPEG_MISSING_LOGGED.swap(true, Ordering::Relaxed) {
        eprintln!(
            "[TikTok-Lyte] FFmpeg not found. Searched paths:\n{}",
            candidates
                .iter()
                .map(|path| format!("  - {}", path.display()))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    found
}

pub fn find_ffmpeg_binary_with_app(app: &AppHandle) -> Option<PathBuf> {
    find_ffmpeg_binary_inner(Some(app))
}

pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    find_ffmpeg_binary_inner(None)
}

pub fn ffmpeg_available() -> bool {
    find_ffmpeg_binary().is_some()
}

pub(super) fn resolve_ffmpeg(override_path: Option<&Path>) -> Option<PathBuf> {
    override_path
        .map(Path::to_path_buf)
        .or_else(find_ffmpeg_binary)
}

fn ffmpeg_command(ffmpeg: &Path, input: Option<&Path>) -> Command {
    let mut command = Command::new(ffmpeg);
    apply_no_window(&mut command);
    command.args(["-hide_banner", "-loglevel", "error"]);
    if let Some(input_path) = input {
        command.arg("-i").arg(input_path);
    }
    command
}

fn run_ffmpeg_atomic(
    ffmpeg: &Path,
    args: &[std::ffi::OsString],
    target: &Path,
    tag: &str,
    extension: &str,
    operation: &str,
) -> Result<(), String> {
    let temp = TempFileGuard::new(unique_temp_media_path_near(target, tag, extension));
    let mut command = ffmpeg_command(ffmpeg, None);
    let output = command
        .arg("-y")
        .args(args)
        .arg(temp.path())
        .output()
        .map_err(|error| format!("Unable to start FFmpeg for {operation}: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "FFmpeg {operation} failed ({}): {}",
            output.status,
            detail.trim()
        ));
    }
    let size = fs::metadata(temp.path()).map_or(0, |metadata| metadata.len());
    if size == 0 {
        return Err(format!("FFmpeg {operation} produced an empty file."));
    }
    replace_file_atomically(temp.path(), target)?;
    let _ = temp.disarm();
    Ok(())
}

/// Detected video and audio codecs for a downloaded media file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ProbedMediaStreams {
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

impl ProbedMediaStreams {
    pub(super) fn is_h264_video(&self) -> bool {
        self.video_codec.as_deref().is_some_and(super::is_avc_codec)
    }

    pub(super) fn is_aac_audio(&self) -> bool {
        self.audio_codec.as_deref().is_some_and(super::is_aac_codec)
    }

    pub(super) fn has_video(&self) -> bool {
        self.video_codec.is_some()
    }

    pub(super) fn has_audio(&self) -> bool {
        self.audio_codec.is_some()
    }
}

fn extract_ffmpeg_stream_codec(line: &str, marker: &str) -> Option<String> {
    let idx = line.find(marker)?;
    let after = line[idx + marker.len()..].trim_start();
    let codec: String = after
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
        .collect();
    let normalized = codec.trim_matches('.').to_ascii_lowercase();
    (!normalized.is_empty()).then_some(normalized)
}

/// Parse codec names from `ffmpeg -hide_banner -i <file>` stderr lines.
pub(super) fn parse_ffmpeg_probe_output(output: &str) -> ProbedMediaStreams {
    let mut streams = ProbedMediaStreams::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("Stream #") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if streams.video_codec.is_none() && !lower.contains("(attached pic)") {
            streams.video_codec = extract_ffmpeg_stream_codec(trimmed, ": Video:");
            if streams.video_codec.is_some() {
                continue;
            }
        }
        if streams.audio_codec.is_none() {
            streams.audio_codec = extract_ffmpeg_stream_codec(trimmed, ": Audio:");
        }
    }
    streams
}

/// Parse `codec_type,codec_name` (or `codec_name,codec_type`) rows from `ffprobe -of csv=p=0`.
pub(super) fn parse_ffprobe_csv_output(output: &str) -> ProbedMediaStreams {
    let mut streams = ProbedMediaStreams::default();
    for line in output.lines() {
        let mut parts = line.split(',').map(str::trim);
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else {
            continue;
        };
        if a.eq_ignore_ascii_case("video") && !b.is_empty() && streams.video_codec.is_none() {
            streams.video_codec = Some(b.to_ascii_lowercase());
        } else if b.eq_ignore_ascii_case("video") && !a.is_empty() && streams.video_codec.is_none()
        {
            streams.video_codec = Some(a.to_ascii_lowercase());
        } else if a.eq_ignore_ascii_case("audio") && !b.is_empty() && streams.audio_codec.is_none()
        {
            streams.audio_codec = Some(b.to_ascii_lowercase());
        } else if b.eq_ignore_ascii_case("audio") && !a.is_empty() && streams.audio_codec.is_none()
        {
            streams.audio_codec = Some(a.to_ascii_lowercase());
        }
    }
    streams
}

fn ffprobe_sibling_binary(ffmpeg: &Path) -> Option<PathBuf> {
    let parent = ffmpeg.parent()?;
    let names: &[&str] = if cfg!(windows) {
        &["ffprobe.exe", "ffprobe"]
    } else {
        &["ffprobe"]
    };
    names
        .iter()
        .map(|name| parent.join(name))
        .find(|path| is_usable_ffmpeg_file(path))
}

/// Probe actual codecs using sibling `ffprobe` when available, otherwise parse `ffmpeg -i` stderr.
pub(super) fn probe_media_streams_ffmpeg(
    ffmpeg: &Path,
    input: &Path,
) -> Result<ProbedMediaStreams, String> {
    if let Some(ffprobe) = ffprobe_sibling_binary(ffmpeg) {
        let mut probe_cmd = Command::new(&ffprobe);
        apply_no_window(&mut probe_cmd);
        let probe_ok = probe_cmd
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(input)
            .output()
            .ok()
            .filter(|output| output.status.success());
        if let Some(output) = probe_ok {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let parsed = parse_ffprobe_csv_output(&stdout);
            if parsed.has_video() || parsed.has_audio() {
                return Ok(parsed);
            }
        }
    }

    let mut command = Command::new(ffmpeg);
    apply_no_window(&mut command);
    let output = command
        .args(["-hide_banner", "-i"])
        .arg(input)
        .output()
        .map_err(|error| format!("Không thể khởi chạy FFmpeg để kiểm tra codec: {error}"))?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let parsed = parse_ffmpeg_probe_output(&combined);
    if parsed.has_video() || parsed.has_audio() {
        return Ok(parsed);
    }
    let detail = combined.trim();
    Err(if detail.is_empty() {
        "FFmpeg không đọc được thông tin luồng media.".to_string()
    } else {
        format!("FFmpeg không đọc được thông tin luồng media: {detail}")
    })
}

/// Target H.264 video encoding strategy for MP4 finalization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VideoEncodeMode {
    Copy,
    #[cfg(target_os = "windows")]
    MediaFoundation,
    #[cfg(target_os = "macos")]
    VideoToolbox,
    Libx264,
}

impl VideoEncodeMode {
    fn operation_name(self) -> &'static str {
        match self {
            Self::Copy => "MP4 faststart remux",
            #[cfg(target_os = "windows")]
            Self::MediaFoundation => "H.264 MediaFoundation transcode",
            #[cfg(target_os = "macos")]
            Self::VideoToolbox => "H.264 VideoToolbox transcode",
            Self::Libx264 => "H.264 libx264 transcode",
        }
    }

    #[cfg(target_os = "windows")]
    fn supports_libx264_fallback(self) -> bool {
        matches!(self, Self::MediaFoundation)
    }

    #[cfg(target_os = "macos")]
    fn supports_libx264_fallback(self) -> bool {
        matches!(self, Self::VideoToolbox)
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
static PREFERRED_H264_ENCODER_FAILED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(super) fn preferred_transcode_mode_with_latch(preferred_failed: bool) -> VideoEncodeMode {
    #[cfg(target_os = "windows")]
    {
        if preferred_failed {
            VideoEncodeMode::Libx264
        } else {
            VideoEncodeMode::MediaFoundation
        }
    }
    #[cfg(target_os = "macos")]
    {
        if preferred_failed {
            VideoEncodeMode::Libx264
        } else {
            VideoEncodeMode::VideoToolbox
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = preferred_failed;
        VideoEncodeMode::Libx264
    }
}

fn preferred_transcode_mode() -> VideoEncodeMode {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let failed = PREFERRED_H264_ENCODER_FAILED.get().copied().unwrap_or(false);
        preferred_transcode_mode_with_latch(failed)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        preferred_transcode_mode_with_latch(false)
    }
}

fn push_video_encode_args(args: &mut Vec<std::ffi::OsString>, mode: VideoEncodeMode) {
    match mode {
        VideoEncodeMode::Copy => {
            args.extend(["-c:v".into(), "copy".into()]);
        }
        #[cfg(target_os = "windows")]
        VideoEncodeMode::MediaFoundation => {
            args.extend([
                "-c:v".into(),
                "h264_mf".into(),
                "-rate_control".into(),
                "vbr".into(),
                "-b:v".into(),
                "6000k".into(),
                "-maxrate".into(),
                "9000k".into(),
                "-bufsize".into(),
                "12000k".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
        #[cfg(target_os = "macos")]
        VideoEncodeMode::VideoToolbox => {
            args.extend([
                "-c:v".into(),
                "h264_videotoolbox".into(),
                "-b:v".into(),
                "6000k".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
        VideoEncodeMode::Libx264 => {
            args.extend([
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "veryfast".into(),
                "-crf".into(),
                "20".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
    }
}

/// Build FFmpeg arguments for an explicit `VideoEncodeMode` (`copy`, hardware H.264, or `libx264`).
pub(super) fn build_finalize_mp4_args_for_mode(
    input_mp4: &Path,
    optional_audio: Option<&Path>,
    mode: VideoEncodeMode,
    has_audio: bool,
    audio_is_aac: bool,
) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    args.push("-i".into());
    args.push(input_mp4.as_os_str().to_os_string());
    if let Some(audio_path) = optional_audio {
        args.push("-i".into());
        args.push(audio_path.as_os_str().to_os_string());
        args.push("-map".into());
        args.push("0:v:0".into());
        args.push("-map".into());
        args.push("1:a:0".into());
    } else {
        args.push("-map".into());
        args.push("0:v:0".into());
        if has_audio {
            args.push("-map".into());
            args.push("0:a:0".into());
        } else {
            args.push("-an".into());
        }
    }

    push_video_encode_args(&mut args, mode);

    if has_audio || optional_audio.is_some() {
        if audio_is_aac {
            args.push("-c:a".into());
            args.push("copy".into());
        } else {
            args.push("-c:a".into());
            args.push("aac".into());
            args.push("-b:a".into());
            args.push("192k".into());
        }
    }

    args.push("-movflags".into());
    args.push("+faststart".into());
    args
}

/// Build FFmpeg arguments using `-c:v copy` for H.264 or the current platform's H.264 encoder.
pub(super) fn build_finalize_mp4_args(
    input_mp4: &Path,
    optional_audio: Option<&Path>,
    video_is_h264: bool,
    has_audio: bool,
    audio_is_aac: bool,
) -> Vec<std::ffi::OsString> {
    let mode = if video_is_h264 {
        VideoEncodeMode::Copy
    } else {
        preferred_transcode_mode()
    };
    build_finalize_mp4_args_for_mode(input_mp4, optional_audio, mode, has_audio, audio_is_aac)
}

/// Remux H.264 instantly (`-c:v copy`) or transcode HEVC/AV1/VP9 to H.264 + AAC MP4,
/// trying platform-preferred hardware encoding first and falling back cleanly to `libx264`.
pub(super) fn finalize_mp4_ffmpeg(
    ffmpeg: &Path,
    input_mp4: &Path,
    optional_audio: Option<&Path>,
    video_probe: &ProbedMediaStreams,
    audio_probe: Option<&ProbedMediaStreams>,
    output_mp4: &Path,
) -> Result<(), String> {
    let video_is_h264 = video_probe.is_h264_video();
    let (has_audio, audio_is_aac) = if optional_audio.is_some() {
        (
            true,
            audio_probe.is_some_and(ProbedMediaStreams::is_aac_audio),
        )
    } else {
        (video_probe.has_audio(), video_probe.is_aac_audio())
    };
    let mode = if video_is_h264 {
        VideoEncodeMode::Copy
    } else {
        preferred_transcode_mode()
    };
    let args =
        build_finalize_mp4_args_for_mode(input_mp4, optional_audio, mode, has_audio, audio_is_aac);
    let primary_res = run_ffmpeg_atomic(
        ffmpeg,
        &args,
        output_mp4,
        "compat",
        "mp4",
        mode.operation_name(),
    );

    let Err(primary_err) = primary_res else {
        return Ok(());
    };

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    if mode.supports_libx264_fallback() {
        let fallback_args = build_finalize_mp4_args_for_mode(
            input_mp4,
            optional_audio,
            VideoEncodeMode::Libx264,
            has_audio,
            audio_is_aac,
        );
        return match run_ffmpeg_atomic(
            ffmpeg,
            &fallback_args,
            output_mp4,
            "compat",
            "mp4",
            VideoEncodeMode::Libx264.operation_name(),
        ) {
            Ok(()) => {
                let _ = PREFERRED_H264_ENCODER_FAILED.set(true);
                Ok(())
            }
            Err(fallback_err) => Err(format!(
                "{primary_err} (fallback libx264 failed: {fallback_err})"
            )),
        };
    }

    Err(primary_err)
}

/// Copy the first audio stream into an M4A container without re-encoding.
pub fn extract_audio_aac_m4a_ffmpeg(
    ffmpeg: &Path,
    input_mp4: &Path,
    output_m4a: &Path,
) -> Result<(), String> {
    let args: Vec<std::ffi::OsString> = vec![
        "-i".into(),
        input_mp4.as_os_str().to_os_string(),
        "-vn".into(),
        "-map".into(),
        "0:a:0".into(),
        "-c:a".into(),
        "copy".into(),
        "-shortest".into(),
        "-movflags".into(),
        "+faststart".into(),
    ];
    run_ffmpeg_atomic(ffmpeg, &args, output_m4a, "audio", "m4a", "M4A extraction")
}

/// Verify that a downloaded MP4 contains a decodable video track.
pub fn ffmpeg_has_video_stream(ffmpeg: &Path, input: &Path) -> bool {
    ffmpeg_command(ffmpeg, Some(input))
        .args(["-map", "0:v:0", "-frames:v", "1", "-f", "null", "-"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Confirm the first audio stream can be copied into an AAC/ADTS stream.
pub fn ffmpeg_has_aac_audio_stream(ffmpeg: &Path, input: &Path) -> bool {
    ffmpeg_command(ffmpeg, Some(input))
        .args([
            "-map",
            "0:a:0",
            "-frames:a",
            "1",
            "-c:a",
            "copy",
            "-f",
            "adts",
            "-",
        ])
        .output()
        .is_ok_and(|output| output.status.success())
}
