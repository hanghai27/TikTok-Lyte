use super::*;

fn find_ffmpeg_in_paths_and_candidates(
    path_var: Option<&OsStr>,
    candidates: &[PathBuf],
) -> Option<PathBuf> {
    let names = if cfg!(windows) {
        &["ffmpeg.exe", "ffmpeg"][..]
    } else {
        &["ffmpeg"][..]
    };
    if let Some(paths) = path_var {
        for dir in env::split_paths(paths) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    candidates.iter().find(|c| c.is_file()).cloned()
}

pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    let extra = {
        let mut list = vec![
            PathBuf::from(r"C:\ProgramData\chocolatey\bin\ffmpeg.exe"),
            PathBuf::from(r"C:\ProgramData\HP\LCDDisplayHelper\bin\ffmpeg.exe"),
        ];
        if let Ok(local_app) = env::var("LOCALAPPDATA") {
            list.push(PathBuf::from(local_app).join(r"Microsoft\WinGet\Links\ffmpeg.exe"));
        }
        if let Ok(profile) = env::var("USERPROFILE") {
            list.push(PathBuf::from(profile).join(r"scoop\shims\ffmpeg.exe"));
        }
        // Bundled copy shipped with the app: <exe dir>/ffmpeg.exe and the
        // dev-layout <repo>/tools/ffmpeg.exe.
        if let Ok(exe) = env::current_exe() {
            if let Some(dir) = exe.parent() {
                list.push(dir.join("ffmpeg.exe"));
                list.push(dir.join("ffmpeg"));
            }
        }
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tools");
        list.push(bundled.join("ffmpeg.exe"));
        list.push(bundled.join("ffmpeg"));
        list
    };
    #[cfg(not(windows))]
    let extra = {
        let mut list = vec![
            PathBuf::from("/opt/homebrew/bin/ffmpeg"),
            PathBuf::from("/usr/local/bin/ffmpeg"),
            PathBuf::from("/opt/local/bin/ffmpeg"),
            PathBuf::from("/usr/bin/ffmpeg"),
        ];
        if let Ok(exe) = env::current_exe() {
            if let Some(dir) = exe.parent() {
                list.push(dir.join("ffmpeg"));
            }
        }
        list.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tools/ffmpeg"));
        list
    };
    find_ffmpeg_in_paths_and_candidates(env::var_os("PATH").as_deref(), &extra)
}

pub fn ffmpeg_available() -> bool {
    find_ffmpeg_binary().is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mp4AudioState {
    Aac,
    NonAac,
    Missing,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mp4Layout {
    pub is_mp4: bool,
    pub has_ftyp: bool,
    pub has_moov: bool,
    pub has_mdat: bool,
    pub is_fragmented: bool,
    pub moov_before_mdat: bool,
    pub is_faststart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaStreamsInfo {
    pub container: String,
    pub video_codec: String,
    pub pix_fmt: String,
    pub audio_codec: String,
    pub audio_state: Mp4AudioState,
    pub layout: Mp4Layout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormatKind {
    Jpg,
    Png,
    Gif,
    Webp,
    Avif,
    Heic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageFormat {
    pub kind: ImageFormatKind,
    pub ext: &'static str,
    pub is_lossless_or_alpha: bool,
}

/// Detect HTML error/challenge pages or JSON error payloads returned instead of binary media.
pub fn looks_like_html_error(bytes: &[u8]) -> bool {
    let trimmed = bytes
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace() || matches!(b, 0xEF | 0xBB | 0xBF))
        .take(64)
        .collect::<Vec<u8>>();
    if trimmed.is_empty() {
        return false;
    }
    let lower = String::from_utf8_lossy(&trimmed).to_ascii_lowercase();
    lower.starts_with("<!doctype")
        || lower.starts_with("<html")
        || lower.starts_with("<head")
        || lower.starts_with("<title")
        || lower.starts_with("<script")
        || lower.starts_with("<?xml")
}

pub fn is_valid_mp4_header(bytes: &[u8]) -> bool {
    bytes.len() >= 8
        && matches!(
            &bytes[4..8],
            b"ftyp" | b"styp" | b"wide" | b"free" | b"moov"
        )
}

pub fn is_valid_webm_header(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0..4] == [0x1a, 0x45, 0xdf, 0xa3]
}

pub fn is_valid_download_video_header(bytes: &[u8], allow_webm: bool) -> bool {
    !looks_like_html_error(bytes)
        && (is_valid_mp4_header(bytes) || (allow_webm && is_valid_webm_header(bytes)))
}

/// Validate an MP3 stream before saving it with an .mp3 extension.
pub fn is_valid_mp3_header(bytes: &[u8]) -> bool {
    if looks_like_html_error(bytes) {
        return false;
    }
    if bytes.len() >= 10 && bytes.starts_with(b"ID3") {
        return true;
    }
    bytes.len() >= 3
        && bytes[0] == 0xff
        && bytes[1] & 0xe0 == 0xe0
        && bytes[1] & 0x06 != 0
        && (bytes[2] >> 4) & 0x0f != 0x0f
        && (bytes[2] >> 2) & 0x03 != 0x03
}

pub fn detect_image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.len() < 6 || looks_like_html_error(bytes) {
        return None;
    }
    if bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(ImageFormat {
            kind: ImageFormatKind::Jpg,
            ext: "jpg",
            is_lossless_or_alpha: false,
        });
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Some(ImageFormat {
            kind: ImageFormatKind::Png,
            ext: "png",
            is_lossless_or_alpha: true,
        });
    }
    if &bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a" {
        return Some(ImageFormat {
            kind: ImageFormatKind::Gif,
            ext: "gif",
            is_lossless_or_alpha: true,
        });
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let chunk = bytes.get(12..16).unwrap_or(b"");
        let is_lossless_or_alpha =
            chunk == b"VP8L" || (chunk == b"VP8X" && bytes.len() >= 21 && (bytes[20] & 0x10) != 0);
        return Some(ImageFormat {
            kind: ImageFormatKind::Webp,
            ext: "webp",
            is_lossless_or_alpha,
        });
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        const IMAGE_BRANDS: &[&str] = &[
            "avif", "avis", "heic", "heix", "hevc", "hevx", "mif1", "msf1",
        ];
        let mut brands = vec![String::from_utf8_lossy(&bytes[8..12]).to_ascii_lowercase()];
        let limit = bytes.len().min(64);
        let mut i = 16;
        while i + 4 <= limit {
            brands.push(String::from_utf8_lossy(&bytes[i..i + 4]).to_ascii_lowercase());
            i += 4;
        }
        if !brands.iter().any(|b| IMAGE_BRANDS.contains(&b.as_str())) {
            return None;
        }
        let is_avif = brands.iter().any(|b| b == "avif" || b == "avis");
        return Some(if is_avif {
            ImageFormat {
                kind: ImageFormatKind::Avif,
                ext: "avif",
                is_lossless_or_alpha: false,
            }
        } else {
            ImageFormat {
                kind: ImageFormatKind::Heic,
                ext: "heic",
                is_lossless_or_alpha: false,
            }
        });
    }
    None
}

pub fn is_valid_image_header(bytes: &[u8]) -> bool {
    detect_image_format(bytes).is_some()
}

pub fn replace_path_extension(path: &Path, new_ext: &str) -> PathBuf {
    path.with_extension(new_ext.trim_start_matches('.'))
}

pub(super) fn read_file_head(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = vec![0_u8; max_bytes];
    let n = file.read(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(n);
    Ok(buf)
}

fn split_top_level_comma(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

pub fn inspect_mp4_layout(path: &Path) -> Mp4Layout {
    let mut result = Mp4Layout::default();
    let Ok(mut file) = fs::File::open(path) else {
        return result;
    };
    let Ok(meta) = file.metadata() else {
        return result;
    };
    let file_size = meta.len();
    let mut pos: u64 = 0;
    let mut first_box: Option<[u8; 4]> = None;
    let mut moov_pos: Option<u64> = None;
    let mut mdat_pos: Option<u64> = None;
    let mut header = [0_u8; 16];

    for _ in 0..4096 {
        if pos + 8 > file_size {
            break;
        }
        if file.seek(SeekFrom::Start(pos)).is_err() {
            break;
        }
        let Ok(n) = file.read(&mut header[..8]) else {
            break;
        };
        if n < 8 {
            break;
        }
        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let box_type: [u8; 4] = [header[4], header[5], header[6], header[7]];
        if !box_type.iter().all(|&b| (0x20..=0x7e).contains(&b)) {
            break;
        }
        let box_size: u64 = if size32 == 1 {
            if pos + 16 > file_size {
                break;
            }
            if file.read_exact(&mut header[8..16]).is_err() {
                break;
            }
            let big = u64::from_be_bytes([
                header[8], header[9], header[10], header[11], header[12], header[13], header[14],
                header[15],
            ]);
            if big < 16 || pos.saturating_add(big) > file_size {
                break;
            }
            big
        } else if size32 == 0 {
            file_size - pos
        } else {
            u64::from(size32)
        };

        if box_size < 8 || pos.saturating_add(box_size) > file_size {
            break;
        }
        if first_box.is_none() {
            first_box = Some(box_type);
        }
        if &box_type == b"ftyp" {
            result.has_ftyp = true;
        } else if &box_type == b"moov" && moov_pos.is_none() {
            result.has_moov = true;
            moov_pos = Some(pos);
        } else if &box_type == b"mdat" && mdat_pos.is_none() {
            result.has_mdat = true;
            mdat_pos = Some(pos);
        } else if &box_type == b"moof" {
            result.is_fragmented = true;
        }
        pos += box_size;
    }

    if first_box.as_ref() == Some(b"styp") {
        result.is_fragmented = true;
    }
    result.is_mp4 = result.has_ftyp
        || matches!(
            first_box.as_ref(),
            Some(b"styp" | b"moov" | b"wide" | b"free")
        );
    result.moov_before_mdat = match (moov_pos, mdat_pos) {
        (Some(moov), Some(mdat)) => moov < mdat,
        (Some(_), None) => true,
        _ => false,
    };
    result.is_faststart =
        result.has_ftyp && result.has_moov && !result.is_fragmented && result.moov_before_mdat;
    result
}

pub fn probe_media_streams(ffmpeg: &Path, path: &Path) -> MediaStreamsInfo {
    let mut layout = inspect_mp4_layout(path);
    let mut info = MediaStreamsInfo {
        container: String::new(),
        video_codec: String::new(),
        pix_fmt: String::new(),
        audio_codec: String::new(),
        audio_state: Mp4AudioState::Missing,
        layout: layout.clone(),
    };
    let mut cmd = Command::new(ffmpeg);
    apply_no_window(&mut cmd);
    let Ok(out) = cmd.arg("-i").arg(path).output() else {
        return info;
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    for line in stderr.lines() {
        let trimmed = line.trim_start();
        if info.container.is_empty() {
            if let Some(after) = trimmed.strip_prefix("Input #0,") {
                if let Some(from_idx) = after.find(" from ") {
                    info.container = after[..from_idx].trim().to_ascii_lowercase();
                }
            }
        }
        if info.video_codec.is_empty() {
            if let Some(v_pos) = line.find("Video:") {
                let parts = split_top_level_comma(line[v_pos + 6..].trim());
                if let Some(first) = parts.first() {
                    let codec: String = first
                        .to_ascii_lowercase()
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
                        .collect();
                    if !codec.is_empty() {
                        info.video_codec = codec;
                    }
                }
                if let Some(second) = parts.get(1) {
                    let pix: String = second
                        .to_ascii_lowercase()
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !pix.is_empty() {
                        info.pix_fmt = pix;
                    }
                }
            }
        }
        if info.audio_codec.is_empty() {
            if let Some(a_pos) = line.find("Audio:") {
                let tail = line[a_pos + 6..].trim().to_ascii_lowercase();
                let codec: String = tail
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
                    .collect();
                if !codec.is_empty() {
                    info.audio_state = if codec == "aac" {
                        Mp4AudioState::Aac
                    } else {
                        Mp4AudioState::NonAac
                    };
                    info.audio_codec = codec;
                }
            }
        }
    }
    if !layout.is_mp4 && (info.container.contains("mp4") || info.container.contains("mov")) {
        layout.is_mp4 = true;
    }
    info.layout = layout;
    info
}

fn run_ffmpeg_to_atomic_output<I, S>(
    ffmpeg: &Path,
    args: I,
    out_path: &Path,
    tag: &str,
    ext: &str,
    label: &str,
) -> Result<(), String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let temp_out = unique_temp_media_path_near(out_path, tag, ext);
    let mut cmd = Command::new(ffmpeg);
    apply_no_window(&mut cmd);
    let output = match cmd.args(args).arg(&temp_out).output() {
        Ok(output) => output,
        Err(error) => {
            let _ = fs::remove_file(&temp_out);
            return Err(format!("Không thể khởi chạy FFmpeg: {error}"));
        }
    };
    if !output.status.success() {
        let _ = fs::remove_file(&temp_out);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.lines().rev().take(4).collect::<Vec<_>>().join(" | ");
        return Err(format!(
            "ffmpeg {label} exited with status {}: {tail}",
            output.status
        ));
    }
    let meta = fs::metadata(&temp_out).map_err(|e| {
        let _ = fs::remove_file(&temp_out);
        e.to_string()
    })?;
    if meta.len() == 0 {
        let _ = fs::remove_file(&temp_out);
        return Err(format!("FFmpeg {label} tạo ra tệp đầu ra trống."));
    }
    replace_file_atomically(&temp_out, out_path)?;
    Ok(())
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if !b.exists() {
        return false;
    }
    matches!(
        (fs::canonicalize(a), fs::canonicalize(b)),
        (Ok(ca), Ok(cb)) if ca == cb
    )
}

/// Append `-c:v`: stream copy when the source is already H.264-compatible,
/// otherwise a visually lossless libx264 transcode.
fn push_video_codec_args(args: &mut Vec<std::ffi::OsString>, copy: bool) {
    if copy {
        args.extend(["-c:v".into(), "copy".into()]);
    } else {
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-crf".into(),
            "16".into(),
            "-preset".into(),
            "medium".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ]);
    }
}

/// Append `-c:a`: stream copy for AAC sources, otherwise 192k stereo AAC.
fn push_audio_codec_args(args: &mut Vec<std::ffi::OsString>, copy: bool) {
    if copy {
        args.extend(["-c:a".into(), "copy".into()]);
    } else {
        args.extend([
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
            "-ac".into(),
            "2".into(),
            "-ar".into(),
            "44100".into(),
        ]);
    }
}

pub fn mux_video_audio_ffmpeg_with_streams(
    ffmpeg: &Path,
    video_path: &Path,
    audio_path: &Path,
    out_path: &Path,
    preprobed_video: Option<&MediaStreamsInfo>,
) -> Result<(), String> {
    let owned_v;
    let v_streams = match preprobed_video {
        Some(s) => s,
        None => {
            owned_v = probe_media_streams(ffmpeg, video_path);
            &owned_v
        }
    };
    let a_streams = probe_media_streams(ffmpeg, audio_path);
    let video_ok = v_streams.video_codec == "h264" && v_streams.pix_fmt == "yuv420p";
    let audio_ok = a_streams.audio_state == Mp4AudioState::Aac;

    let mut args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-fflags".into(),
        "+genpts".into(),
        "-i".into(),
        video_path.as_os_str().to_os_string(),
        "-i".into(),
        audio_path.as_os_str().to_os_string(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
    ];
    push_video_codec_args(&mut args, video_ok);
    push_audio_codec_args(&mut args, audio_ok);
    args.extend(["-shortest".into(), "-movflags".into(), "+faststart".into()]);
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_path, "mux", "mp4", "muxing")
}

pub fn mux_video_audio_ffmpeg(
    ffmpeg: &Path,
    video_path: &Path,
    audio_path: &Path,
    out_path: &Path,
) -> Result<(), String> {
    mux_video_audio_ffmpeg_with_streams(ffmpeg, video_path, audio_path, out_path, None)
}

pub fn normalize_video_mp4_with_streams(
    ffmpeg: &Path,
    input_path: &Path,
    fallback_audio_path: Option<&Path>,
    out_path: &Path,
    preprobed: Option<&MediaStreamsInfo>,
) -> Result<Option<String>, String> {
    let owned;
    let streams = match preprobed {
        Some(s) => s,
        None => {
            owned = probe_media_streams(ffmpeg, input_path);
            &owned
        }
    };
    if streams.video_codec.is_empty() {
        return Err("Video tải xuống không chứa luồng video có thể giải mã.".to_string());
    }
    if streams.audio_state == Mp4AudioState::Missing {
        if let Some(aud) = fallback_audio_path {
            mux_video_audio_ffmpeg_with_streams(ffmpeg, input_path, aud, out_path, Some(streams))?;
            return Ok(None);
        }
    }

    let video_ok = streams.video_codec == "h264" && streams.pix_fmt == "yuv420p";
    let has_audio = streams.audio_state != Mp4AudioState::Missing;
    let audio_ok = streams.audio_state == Mp4AudioState::Aac;
    let container_ok =
        streams.layout.is_mp4 && !streams.layout.is_fragmented && streams.layout.is_faststart;
    let warning = if has_audio {
        None
    } else {
        Some("This TikTok video stream had no audio track.".to_string())
    };

    if video_ok && (audio_ok || !has_audio) && container_ok {
        if !paths_refer_to_same_file(input_path, out_path) {
            let temp_copy = unique_temp_media_path_near(out_path, "vcopy", "mp4");
            if let Err(err) = fs::copy(input_path, &temp_copy) {
                let _ = fs::remove_file(&temp_copy);
                return Err(err.to_string());
            }
            if let Err(err) = replace_file_atomically(&temp_copy, out_path) {
                let _ = fs::remove_file(&temp_copy);
                return Err(err);
            }
        }
        return Ok(warning);
    }

    let mut args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-fflags".into(),
        "+genpts".into(),
        "-i".into(),
        input_path.as_os_str().to_os_string(),
        "-map".into(),
        "0:v:0".into(),
    ];
    if has_audio {
        args.extend(["-map".into(), "0:a:0".into()]);
    }
    push_video_codec_args(&mut args, video_ok);
    if has_audio {
        push_audio_codec_args(&mut args, audio_ok);
    }
    args.extend(["-movflags".into(), "+faststart".into()]);
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_path, "vnorm", "mp4", "normalization")?;
    Ok(warning)
}

pub fn normalize_video_mp4(
    ffmpeg: &Path,
    input_path: &Path,
    fallback_audio_path: Option<&Path>,
    out_path: &Path,
) -> Result<Option<String>, String> {
    normalize_video_mp4_with_streams(ffmpeg, input_path, fallback_audio_path, out_path, None)
}

/// Extract or encode an audio-only `.m4a` (AAC stereo 192 kbps) track from any video or audio file.
pub fn extract_audio_aac_m4a_ffmpeg_with_streams(
    ffmpeg: &Path,
    input_path: &Path,
    out_path: &Path,
    preprobed: Option<&MediaStreamsInfo>,
) -> Result<(), String> {
    let owned;
    let streams = match preprobed {
        Some(s) => s,
        None => {
            owned = probe_media_streams(ffmpeg, input_path);
            &owned
        }
    };
    let mut args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-fflags".into(),
        "+genpts".into(),
        "-i".into(),
        input_path.as_os_str().to_os_string(),
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
        "-map".into(),
        "0:a:0".into(),
    ];
    push_audio_codec_args(
        &mut args,
        streams.audio_state == Mp4AudioState::Aac && streams.layout.is_mp4,
    );
    args.extend(["-movflags".into(), "+faststart".into()]);
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_path, "m4a", "m4a", "audio extraction")
}

pub fn extract_audio_aac_m4a_ffmpeg(
    ffmpeg: &Path,
    input_path: &Path,
    out_path: &Path,
) -> Result<(), String> {
    extract_audio_aac_m4a_ffmpeg_with_streams(ffmpeg, input_path, out_path, None)
}

/// Extract an audio-only MP3 track. Always encode to a real MPEG Layer III stream;
/// the output extension is never used as a substitute for transcoding.
pub fn extract_audio_mp3_ffmpeg_with_streams(
    ffmpeg: &Path,
    input_path: &Path,
    out_path: &Path,
    preprobed: Option<&MediaStreamsInfo>,
) -> Result<(), String> {
    let owned;
    let streams = match preprobed {
        Some(s) => s,
        None => {
            owned = probe_media_streams(ffmpeg, input_path);
            &owned
        }
    };
    if streams.audio_state == Mp4AudioState::Missing {
        return Err("Nguồn đã chọn không chứa luồng âm thanh.".to_string());
    }
    let args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-fflags".into(),
        "+genpts".into(),
        "-i".into(),
        input_path.as_os_str().to_os_string(),
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
        "-map".into(),
        "0:a:0".into(),
        "-c:a".into(),
        "libmp3lame".into(),
        "-b:a".into(),
        "192k".into(),
        "-ac".into(),
        "2".into(),
        "-ar".into(),
        "44100".into(),
        "-f".into(),
        "mp3".into(),
    ];
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_path, "mp3", "mp3", "MP3 audio extraction")
}

pub fn extract_audio_mp3_ffmpeg(
    ffmpeg: &Path,
    input_path: &Path,
    out_path: &Path,
) -> Result<(), String> {
    extract_audio_mp3_ffmpeg_with_streams(ffmpeg, input_path, out_path, None)
}

/// Export a video file as an infinite-loop animated GIF using a per-frame 256-color palette.
pub fn convert_mp4_to_gif_ffmpeg(
    ffmpeg: &Path,
    input_mp4: &Path,
    out_gif: &Path,
) -> Result<(), String> {
    let args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-i".into(),
        input_mp4.as_os_str().to_os_string(),
        "-vf".into(),
        "split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=floyd_steinberg".into(),
        "-loop".into(),
        "0".into(),
    ];
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_gif, "gif", "gif", "GIF conversion")
}

pub fn convert_image_ffmpeg(
    ffmpeg: &Path,
    input_path: &Path,
    out_path: &Path,
    target_ext: &str,
) -> Result<(), String> {
    let mut args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-i".into(),
        input_path.as_os_str().to_os_string(),
        "-frames:v".into(),
        "1".into(),
    ];
    if target_ext.eq_ignore_ascii_case("jpg") || target_ext.eq_ignore_ascii_case("jpeg") {
        args.extend([
            "-c:v".into(),
            "mjpeg".into(),
            "-q:v".into(),
            "1".into(),
            "-qmin".into(),
            "1".into(),
        ]);
    } else if target_ext.eq_ignore_ascii_case("png") {
        args.extend([
            "-c:v".into(),
            "png".into(),
            "-compression_level".into(),
            "6".into(),
        ]);
    }
    let ext = target_ext.trim_start_matches('.');
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_path, "imgconv", ext, "image conversion")
}

pub fn download_hls_to_mp4_ffmpeg(
    ffmpeg: &Path,
    hls_url: &str,
    out_mp4: &Path,
) -> Result<(), String> {
    if !is_safe_http_url(hls_url) || !is_tiktok_media_url(hls_url) {
        return Err("URL luồng HLS của TikTok không hợp lệ.".to_string());
    }
    let args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-user_agent".into(),
        DEFAULT_UA.into(),
        "-referer".into(),
        "https://www.tiktok.com/".into(),
        "-i".into(),
        hls_url.into(),
        "-c".into(),
        "copy".into(),
        "-bsf:a".into(),
        "aac_adtstoasc".into(),
        "-movflags".into(),
        "+faststart".into(),
    ];
    run_ffmpeg_to_atomic_output(ffmpeg, args, out_mp4, "hls", "mp4", "HLS download")
}

fn is_alpha_or_lossless_pix_fmt(pix_fmt: &str) -> bool {
    let lower = pix_fmt.to_ascii_lowercase();
    [
        "rgba", "bgra", "argb", "abgr", "yuva", "gbrap", "pal8", "ya8", "ya16",
    ]
    .iter()
    .any(|pat| lower.contains(pat))
}

/// Sniff downloaded image bytes and pass through JPG/PNG/GIF verbatim, converting WebP/AVIF/HEIC only when FFmpeg is present.
pub fn normalize_image_file(
    ffmpeg: Option<&Path>,
    input_path: &Path,
    target_path: &Path,
) -> Result<PathBuf, String> {
    let head = read_file_head(input_path, 64)?;
    let detected = detect_image_format(&head).ok_or_else(|| {
        "TikTok returned a non-image response (expired link or HTML error page).".to_string()
    })?;

    let passthrough = matches!(
        detected.kind,
        ImageFormatKind::Jpg | ImageFormatKind::Png | ImageFormatKind::Gif
    ) || ffmpeg.is_none();

    if passthrough {
        let final_path = replace_path_extension(target_path, detected.ext);
        if !paths_refer_to_same_file(input_path, &final_path) {
            let temp_copy = unique_temp_media_path_near(&final_path, "imgcopy", detected.ext);
            if let Err(err) = fs::copy(input_path, &temp_copy) {
                let _ = fs::remove_file(&temp_copy);
                return Err(err.to_string());
            }
            if let Err(err) = replace_file_atomically(&temp_copy, &final_path) {
                let _ = fs::remove_file(&temp_copy);
                return Err(err);
            }
        }
        return Ok(final_path);
    }

    let ff = ffmpeg.expect("checked above");
    let use_png = detected.is_lossless_or_alpha || {
        let streams = probe_media_streams(ff, input_path);
        is_alpha_or_lossless_pix_fmt(&streams.pix_fmt)
    };
    let out_ext = if use_png { "png" } else { "jpg" };
    let final_path = replace_path_extension(target_path, out_ext);
    convert_image_ffmpeg(ff, input_path, &final_path, out_ext)?;
    Ok(final_path)
}
