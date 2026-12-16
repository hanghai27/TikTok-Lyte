use super::*;

/// Locate FFmpeg in the executable folder, Tauri resources, then PATH.
fn ffmpeg_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["ffmpeg.exe", "ffmpeg"]
    } else {
        &["ffmpeg"]
    }
}

fn executable_adjacent_ffmpeg_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ffmpeg_names() {
                candidates.push(dir.join(name));
            }
            candidates.push(dir.join("resources").join(if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            }));
        }
    }
    candidates
}

fn ffmpeg_from_path() -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths) {
        for name in ffmpeg_names() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn ffmpeg_search_candidates_with_app(app: Option<&AppHandle>) -> Vec<PathBuf> {
    let mut candidates = executable_adjacent_ffmpeg_candidates();
    if let Some(app) = app {
        if let Ok(resource_dir) = app.path().resource_dir() {
            for name in ffmpeg_names() {
                candidates.push(resource_dir.join(name));
                candidates.push(resource_dir.join("resources").join(name));
            }
        }
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            for name in ffmpeg_names() {
                candidates.push(dir.join(name));
            }
        }
    }
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tools");
    for name in ffmpeg_names() {
        candidates.push(tools.join(name));
    }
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
    candidates.sort();
    candidates.dedup();
    candidates
}

fn log_ffmpeg_search_failure(candidates: &[PathBuf]) {
    eprintln!(
        "[TikTok-Lyte] FFmpeg not found. Searched paths:\n{}",
        candidates.iter().map(|path| format!("  - {}", path.display())).collect::<Vec<_>>().join("\n")
    );
}

pub fn find_ffmpeg_binary_with_app(app: &AppHandle) -> Option<PathBuf> {
    let candidates = ffmpeg_search_candidates_with_app(Some(app));
    let found = candidates.iter().find(|path| path.is_file()).cloned();
    if found.is_none() {
        log_ffmpeg_search_failure(&candidates);
    }
    found
}

pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    let candidates = ffmpeg_search_candidates_with_app(None);
    let found = candidates.iter().find(|path| path.is_file()).cloned();
    if found.is_none() {
        log_ffmpeg_search_failure(&candidates);
    }
    found
}

fn find_ffmpeg_binary_fallbacks() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tools");
    for name in ffmpeg_names() {
        candidates.push(tools.join(name));
    }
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
    candidates.into_iter().find(|path| path.is_file())
}

pub fn ffmpeg_available() -> bool {
    find_ffmpeg_binary().is_some()
}

fn run_ffmpeg_atomic(
    ffmpeg: &Path,
    args: &[std::ffi::OsString],
    target: &Path,
    tag: &str,
    extension: &str,
    operation: &str,
) -> Result<(), String> {
    let temp = unique_temp_media_path_near(target, tag, extension);
    let mut command = Command::new(ffmpeg);
    apply_no_window(&mut command);
    let output = command
        .args(args)
        .arg(&temp)
        .output()
        .map_err(|error| format!("Unable to start FFmpeg for {operation}: {error}"))?;
    if !output.status.success() {
        let _ = fs::remove_file(&temp);
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "FFmpeg {operation} failed ({}): {}",
            output.status,
            detail.trim()
        ));
    }
    let size = fs::metadata(&temp).map_or(0, |metadata| metadata.len());
    if size == 0 {
        let _ = fs::remove_file(&temp);
        return Err(format!("FFmpeg {operation} produced an empty file."));
    }
    replace_file_atomically(&temp, target)
}

/// Copy the first audio stream into an M4A container without re-encoding.
pub fn extract_audio_aac_m4a_ffmpeg(
    ffmpeg: &Path,
    input_mp4: &Path,
    output_m4a: &Path,
) -> Result<(), String> {
    let args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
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

/// Add a separate audio stream to a silent MP4, preserving both streams.
pub fn mux_video_audio_ffmpeg(
    ffmpeg: &Path,
    input_mp4: &Path,
    input_audio: &Path,
    output_mp4: &Path,
) -> Result<(), String> {
    let args: Vec<std::ffi::OsString> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        input_mp4.as_os_str().to_os_string(),
        "-i".into(),
        input_audio.as_os_str().to_os_string(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
        "-c:v".into(),
        "copy".into(),
        "-c:a".into(),
        "copy".into(),
        "-movflags".into(),
        "+faststart".into(),
    ];
    run_ffmpeg_atomic(ffmpeg, &args, output_mp4, "mux", "mp4", "video/audio mux")
}

/// Verify that a downloaded MP4 contains a decodable video track.
pub fn ffmpeg_has_video_stream(ffmpeg: &Path, input: &Path) -> bool {
    let mut command = Command::new(ffmpeg);
    apply_no_window(&mut command);
    command
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-map", "0:v:0", "-frames:v", "1", "-f", "null", "-"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Confirm the first audio stream can be copied into an AAC/ADTS stream.
pub fn ffmpeg_has_aac_audio_stream(ffmpeg: &Path, input: &Path) -> bool {
    let mut command = Command::new(ffmpeg);
    apply_no_window(&mut command);
    command
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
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

/// Probe one audio packet without decoding or rewriting the source file.
pub fn ffmpeg_has_audio_stream(ffmpeg: &Path, input: &Path) -> bool {
    let mut command = Command::new(ffmpeg);
    apply_no_window(&mut command);
    command
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-map", "0:a:0", "-frames:a", "1", "-f", "null", "-"])
        .output()
        .is_ok_and(|output| output.status.success())
}
