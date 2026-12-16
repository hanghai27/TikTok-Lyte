use super::*;

/// Return the User-Agent string used by the downloader's HTTP requests.
pub fn default_user_agent() -> &'static str {
    DEFAULT_UA
}

pub fn build_curl_stdin_headers(cookie_header: Option<&str>) -> Vec<u8> {
    let mut buf = String::new();
    if let Some(cookie) = cookie_header {
        if let Some(line) = escape_curl_config_header("Cookie", cookie) {
            buf.push_str(&line);
        }
    }
    buf.into_bytes()
}

fn run_curl_with_auth_stdin(
    cmd: &mut Command,
    url: &str,
    cookie_header: Option<&str>,
) -> std::io::Result<Output> {
    spawn_curl_child(cmd, url, cookie_header, false)?.wait_with_output()
}

pub(super) fn should_disable_redirects_for_auth(url: &str, cookie_header: Option<&str>) -> bool {
    is_tiktok_app_host(url) && cookie_header.is_some_and(|cookie| !cookie.trim().is_empty())
}

fn is_tiktok_play_mirror_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    matches!(
        parsed.path(),
        path if path.starts_with("/aweme/v1/play/") || path.starts_with("/aweme/v1/playwm/")
    )
}

pub(super) fn should_attach_media_cookie(url: &str, cookie_header: Option<&str>) -> bool {
    if !is_tiktok_media_url(url) || tiktok_media_cookie_header(cookie_header).is_none() {
        return false;
    }
    if is_tiktok_play_mirror_url(url) {
        return Url::parse(url).is_ok_and(|parsed| {
            parsed
                .query_pairs()
                .any(|(key, value)| key == "tk" && value == "tt_chain_token")
        });
    }
    !is_tiktok_app_host(url)
}

fn spawn_curl_child(
    cmd: &mut Command,
    url: &str,
    cookie_header: Option<&str>,
    media_download: bool,
) -> std::io::Result<std::process::Child> {
    let media_cookie = if media_download && should_attach_media_cookie(url, cookie_header) {
        tiktok_media_cookie_header(cookie_header)
    } else {
        None
    };
    let config_bytes = if media_download {
        media_cookie
            .as_deref()
            .map(|cookie| build_curl_stdin_headers(Some(cookie)))
            .unwrap_or_default()
    } else if is_tiktok_app_host(url) {
        build_curl_stdin_headers(cookie_header)
    } else {
        Vec::new()
    };
    if !config_bytes.is_empty() {
        if media_download || should_disable_redirects_for_auth(url, cookie_header) {
            cmd.args(["--max-redirs", "0"]);
        }
        cmd.args(["--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            if let Err(error) = stdin.write_all(&config_bytes) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
        return Ok(child);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn run_curl_download(
    cmd: &mut Command,
    url: &str,
    cookie_header: Option<&str>,
    output_path: &Path,
) -> std::io::Result<Output> {
    let sink = PROGRESS_SINK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(_, sink)| sink.clone());
    let mut child = spawn_curl_child(cmd, url, cookie_header, true)?;
    if let Some(sink) = sink {
        let mut last_bytes = 0u64;
        let mut last_tick = Instant::now();
        let mut speed_ema = 0.0f64;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    std::thread::sleep(Duration::from_millis(250));
                    let done = fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
                    let now = Instant::now();
                    let dt = now.duration_since(last_tick).as_secs_f64();
                    if dt > 0.0 {
                        let instant = done.saturating_sub(last_bytes) as f64 / dt;
                        speed_ema = if speed_ema <= 0.0 {
                            instant
                        } else {
                            speed_ema * 0.6 + instant * 0.4
                        };
                        emit_byte_progress(&sink, done, speed_ema);
                    }
                    last_bytes = done;
                    last_tick = now;
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
        }
    }
    child.wait_with_output()
}

fn curl_command(fail_on_http_error: bool, max_redirs: &str) -> (String, Command) {
    let curl = system_curl_bin();
    let mut cmd = Command::new(&curl);
    apply_no_window(&mut cmd);
    if fail_on_http_error {
        cmd.arg("--fail");
    }
    cmd.args([
        "--location",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--max-redirs",
        max_redirs,
        "--silent",
        "--show-error",
    ]);
    (curl, cmd)
}

fn parse_curl_redirect_report(stdout: &[u8]) -> (Option<u16>, Option<String>) {
    let report = String::from_utf8_lossy(stdout);
    let http_code = report
        .lines()
        .find_map(|line| line.strip_prefix("__TTNOW_HTTP_CODE__"))
        .and_then(|value| value.trim().parse::<u16>().ok());
    let redirect_url = report
        .lines()
        .find_map(|line| line.strip_prefix("__TTNOW_REDIRECT__"))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    (http_code, redirect_url)
}

fn validate_downloaded_media_file(target_path: &Path) -> Result<u64, String> {
    let metadata = fs::metadata(target_path).map_err(|error| error.to_string())?;
    if metadata.len() == 0 {
        return Err("Tệp nội dung tải xuống bị trống.".to_string());
    }
    let head = read_file_head(target_path, 64)?;
    if looks_like_html_error(&head) {
        return Err("TikTok trả về trang lỗi HTML thay vì nội dung đa phương tiện.".to_string());
    }
    Ok(metadata.len())
}

fn format_curl_download_error(curl: &str, output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("403") {
        return "TikTok/CDN từ chối URL media (HTTP 403). Ứng dụng đã thử URL mới và chỉ gửi \
                cookie tt_chain_token cho CDN; nếu vẫn bị từ chối, TikTok có thể đang khóa \
                luồng theo phiên đăng nhập hoặc mạng hiện tại. Hãy đăng nhập lại TikTok rồi \
                thử lại."
            .to_string();
    }
    format!(
        "{curl} exited with status {}: {}",
        output.status,
        stderr.trim()
    )
}

pub fn curl_download_file(
    url: &str,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<u64, String> {
    if !is_tiktok_media_url(url) {
        return Err("TikTok không cung cấp URL HTTPS hợp lệ cho nội dung.".to_string());
    }

    let has_session_token = should_attach_media_cookie(url, cookie_header);
    let mut current_url = url.to_string();

    for redirect_count in 0..=5 {
        let max_redirs = if has_session_token { "0" } else { "5" };
        let (curl, mut cmd) = curl_command(true, max_redirs);
        cmd.args([
            "--retry",
            "2",
            "--connect-timeout",
            "20",
            "--max-time",
            "300",
            "--user-agent",
        ])
        .arg(ua)
        .arg("--referer")
        .arg(referer)
        .args([
            "--header",
            "Origin: https://www.tiktok.com",
            "--header",
            "Accept: */*",
            "--output",
        ])
        .arg(target_path);
        if has_session_token {
            cmd.args([
                "--write-out",
                "\n__TTNOW_HTTP_CODE__%{http_code}\n__TTNOW_REDIRECT__%{redirect_url}",
            ]);
        }
        cmd.arg(&current_url);

        let output = match run_curl_download(&mut cmd, &current_url, cookie_header, target_path) {
            Ok(output) => output,
            Err(error) => {
                let _ = fs::remove_file(target_path);
                return Err(format!("Không thể chạy {curl}: {error}"));
            }
        };

        if has_session_token {
            let (http_code, redirect_url) = parse_curl_redirect_report(&output.stdout);
            if http_code.is_some_and(|code| (300..400).contains(&code)) {
                let _ = fs::remove_file(target_path);
                let Some(next_url) = redirect_url else {
                    return Err(
                        "TikTok media URL chuyển hướng nhưng không cung cấp đích đến hợp lệ."
                            .to_string(),
                    );
                };
                if redirect_count >= 5 {
                    return Err("TikTok media URL chuyển hướng quá nhiều lần.".to_string());
                }
                if !is_tiktok_media_url(&next_url) {
                    return Err(
                        "TikTok media URL chuyển hướng đến máy chủ không thuộc CDN TikTok; \
                         đã chặn để bảo vệ cookie phiên."
                            .to_string(),
                    );
                }
                current_url = next_url;
                continue;
            }
        }

        if !output.status.success() {
            let _ = fs::remove_file(target_path);
            return Err(format_curl_download_error(&curl, &output));
        }

        return validate_downloaded_media_file(target_path).inspect_err(|_| {
            let _ = fs::remove_file(target_path);
        });
    }

    let _ = fs::remove_file(target_path);
    Err("Không thể theo dõi chuyển hướng CDN TikTok.".to_string())
}

pub fn run_curl_text(
    url: &str,
    cookie_header: Option<&str>,
    referer: Option<&str>,
) -> Result<String, String> {
    if !is_safe_http_url(url) {
        return Err("URL TikTok không hợp lệ.".to_string());
    }
    let (curl, mut cmd) = curl_command(true, "5");
    cmd.args([
        "--compressed",
        "--connect-timeout",
        "10",
        "--max-time",
        "15",
        "--user-agent",
        DEFAULT_UA,
        "--referer",
        referer.unwrap_or("https://www.tiktok.com/"),
        "--header",
        "Accept-Language: en-US,en;q=0.9",
        "--header",
        "Cache-Control: no-cache",
        "--header",
        "Pragma: no-cache",
        url,
    ]);
    let output = run_curl_with_auth_stdin(&mut cmd, url, cookie_header)
        .map_err(|e| format!("Không thể chạy {curl}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Lỗi HTTP ({url}): {}", stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn resolve_shortlink_url(url: &str) -> Option<String> {
    if !is_safe_http_url(url) || !is_tiktok_share_url(url) {
        return None;
    }
    let (_curl, mut cmd) = curl_command(false, "6");
    cmd.args([
        "--connect-timeout",
        "8",
        "--max-time",
        "12",
        "--user-agent",
        DEFAULT_UA,
        "--output",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
        "--write-out",
        "%{url_effective}",
        url,
    ]);
    let output = run_curl_with_auth_stdin(&mut cmd, url, None).ok()?;
    if !output.status.success() {
        return None;
    }
    let resolved = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (is_safe_http_url(&resolved) && is_tiktok_share_url(&resolved)).then_some(resolved)
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Inspect a TikTok post over HTTP (shortlink -> HTML -> embed -> oEmbed enrichment).
fn inspect_via_http_cascade(
    url_or_id: &str,
    cookie_header: Option<&str>,
) -> Result<InspectedPost, String> {
    let trimmed = url_or_id.trim();
    if trimmed.is_empty() {
        return Err("Hãy nhập URL video hoặc ảnh TikTok hợp lệ.".to_string());
    }

    let effective_url = if is_tiktok_shortlink(trimmed) {
        resolve_shortlink_url(trimmed).unwrap_or_else(|| trimmed.to_string())
    } else {
        trimmed.to_string()
    };

    let video_id = video_id_from_url(&effective_url).ok_or_else(|| {
        "Enter a valid TikTok post URL (tiktok.com/@user/video/... or /photo/...) or video ID."
            .to_string()
    })?;
    let user_hint = username_from_url(&effective_url);

    let page_url = if is_safe_http_url(&effective_url) && is_tiktok_app_host(&effective_url) {
        effective_url
    } else {
        canonical_post_url(user_hint.as_deref().unwrap_or(""), &video_id, false)
    };

    let mut best: Option<InspectedPost> = None;

    if let Ok(html) = run_curl_text(&page_url, cookie_header, Some("https://www.tiktok.com/")) {
        best = extract_post_from_html_with_user(&html, Some(&video_id), user_hint.as_deref());
    }

    if best.as_ref().map_or(true, |p| p.items.is_empty()) {
        let embed_url = format!("https://www.tiktok.com/embed/v2/{video_id}");
        if let Ok(html) = run_curl_text(&embed_url, cookie_header, Some("https://www.tiktok.com/"))
        {
            if let Some(post) =
                extract_post_from_html_with_user(&html, Some(&video_id), user_hint.as_deref())
            {
                best = Some(match best {
                    Some(prev) => merge_inspected_post(prev, post),
                    None => post,
                });
            }
        }
    }

    if let Some(mut post) = best {
        if post.username.is_empty() || post.caption.is_empty() || post.display_name.is_empty() {
            let oembed_target = if is_safe_http_url(&post.post_url) {
                &post.post_url
            } else {
                &page_url
            };
            let oembed_url = format!(
                "https://www.tiktok.com/oembed?url={}",
                percent_encode_component(oembed_target)
            );
            if let Ok(raw) = run_curl_text(&oembed_url, None, Some("https://www.tiktok.com/")) {
                if let Some(meta_post) = extract_oembed_metadata(&raw, Some(&video_id)) {
                    post = merge_inspected_post(post, meta_post);
                }
            }
        }
        if !post.items.is_empty() {
            return Ok(post);
        }
    }

    Err("TikTok không trả về nội dung có thể phát từ các điểm cuối HTTP.".to_string())
}

async fn probe_post_via_tiktok_window(
    app: &AppHandle,
    probe_state: &DownloaderProbeState,
    main_window_label: &str,
    clean_input: &str,
    video_id: Option<&str>,
    username_hint: Option<&str>,
    force_refresh: bool,
) -> Option<InspectedPost> {
    let tt_win = app.get_webview_window(main_window_label)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let request_id = format!("probe-{nanos}-{seq}");
    let (tx, rx) = oneshot::channel();
    probe_state.register_probe(request_id.clone(), tx);
    let _guard = ProbeCancelGuard::new(probe_state, request_id.clone());

    let url_json = serde_json::to_string(clean_input).ok()?;
    let req_json = serde_json::to_string(&request_id).ok()?;
    let force_refresh_js = if force_refresh { "true" } else { "false" };
    let script = format!(
        "if (window.__tiktoklyteTools && window.__tiktoklyteTools.probePostForDownloader) \
         window.__tiktoklyteTools.probePostForDownloader({req_json}, {url_json}, \
         {force_refresh_js});"
    );
    if tt_win.eval(&script).is_err() {
        return None;
    }
    let waited = tokio::time::timeout(Duration::from_secs(15), rx).await;
    if let Ok(Ok(raw_payload)) = waited {
        return extract_post_from_json_text_with_user(&raw_payload, video_id, username_hint)
            .or_else(|| extract_post_from_html_with_user(&raw_payload, video_id, username_hint));
    }
    None
}

/// Inspect a TikTok post using page seed, Rust HTTP cascade, and live WebView probe fallback.
pub async fn inspect_tiktok_post_http(
    app: &AppHandle,
    probe_state: &DownloaderProbeState,
    main_window_label: &str,
    url: String,
    seed_payload_json: Option<String>,
) -> Result<InspectedPost, String> {
    inspect_tiktok_post_http_mode(
        app,
        probe_state,
        main_window_label,
        url,
        seed_payload_json,
        false,
    )
    .await
}

/// Re-inspect after a CDN 403 without reusing the WebView's cached item payload.
pub async fn refresh_tiktok_post_http(
    app: &AppHandle,
    probe_state: &DownloaderProbeState,
    main_window_label: &str,
    url: String,
) -> Result<InspectedPost, String> {
    inspect_tiktok_post_http_mode(app, probe_state, main_window_label, url, None, true).await
}

fn merge_with_optional_seed(
    post: InspectedPost,
    seed_post: Option<InspectedPost>,
) -> InspectedPost {
    match seed_post {
        Some(seed) => pick_richer_inspected_post(post, seed),
        None => post,
    }
}

async fn inspect_tiktok_post_http_mode(
    app: &AppHandle,
    probe_state: &DownloaderProbeState,
    main_window_label: &str,
    url: String,
    seed_payload_json: Option<String>,
    force_refresh: bool,
) -> Result<InspectedPost, String> {
    let clean_input = url.trim().to_string();
    let video_id = video_id_from_url(&clean_input);
    let user_hint = username_from_url(&clean_input);

    let seed_post = seed_payload_json
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .and_then(|seed| {
            extract_post_from_json_text_with_user(seed, video_id.as_deref(), user_hint.as_deref())
        });

    if let Some(ref post) = seed_post {
        if is_complete_inspected_post(post, video_id.as_deref()) {
            return Ok(post.clone());
        }
    }

    let cookie_header = tiktok_auth_cookies(app, main_window_label);
    let input_for_http = clean_input.clone();
    let mut http_handle = tokio::task::spawn_blocking(move || {
        inspect_via_http_cascade(&input_for_http, cookie_header.as_deref())
    });
    let probe_fut = probe_post_via_tiktok_window(
        app,
        probe_state,
        main_window_label,
        &clean_input,
        video_id.as_deref(),
        user_hint.as_deref(),
        force_refresh,
    );
    tokio::pin!(probe_fut);

    if force_refresh {
        if let Some(probed) = probe_fut.await {
            if is_complete_inspected_post(&probed, video_id.as_deref()) {
                return Ok(probed);
            }
        }
        return http_handle.await.map_err(|e| e.to_string())?;
    }

    tokio::select! {
        probe_res = &mut probe_fut => {
            if let Some(probed) = probe_res {
                if is_complete_inspected_post(&probed, video_id.as_deref()) {
                    return Ok(merge_with_optional_seed(probed, seed_post));
                }
                if let Ok(post) = http_handle.await.map_err(|e| e.to_string())? {
                    let best = merge_with_optional_seed(post, seed_post);
                    return Ok(pick_richer_inspected_post(best, probed));
                }
                return Ok(merge_with_optional_seed(probed, seed_post));
            }
            let http_res = http_handle.await.map_err(|e| e.to_string())?;
            match (http_res, seed_post) {
                (Ok(post), seed) => Ok(merge_with_optional_seed(post, seed)),
                (Err(_), Some(seed)) => Ok(seed),
                (err, None) => err,
            }
        }
        http_joined = &mut http_handle => {
            let http_res = http_joined.map_err(|e| e.to_string())?;
            match http_res {
                Ok(post) => {
                    let mut best = merge_with_optional_seed(post, seed_post);
                    if best.username.is_empty() && best.items.len() <= 1 {
                        if let Some(probed) = probe_fut.await {
                            best = pick_richer_inspected_post(best, probed);
                        }
                    }
                    Ok(best)
                }
                Err(err) => {
                    if let Some(post) = seed_post {
                        return Ok(post);
                    }
                    if let Some(post) = probe_fut.await {
                        return Ok(post);
                    }
                    Err(err)
                }
            }
        }
    }
}
