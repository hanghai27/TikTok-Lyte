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

/// Spawn `curl` exactly like `run_curl_with_auth_stdin`, but keep the child
/// handle so the caller can poll the output file for live byte progress.
pub(super) fn should_disable_redirects_for_auth(url: &str, cookie_header: Option<&str>) -> bool {
    is_tiktok_app_host(url) && cookie_header.is_some_and(|cookie| !cookie.trim().is_empty())
}

/// TikTok /aweme/v1/play mirrors can be session-bound or unbound. A URL with
/// tk=tt_chain_token requires the token from the WebView that produced it;
/// without that marker the mirror must not receive the token. This endpoint
/// needs special handling even on www.tiktok.com or api16-*.tiktokv.com hosts.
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
    // Page inspection may use the complete TikTok WebView cookie jar, but a
    // CDN media request receives ONLY tt_chain_token. TikTok can bind signed
    // media URLs to this token; forwarding sessionid/sid_tt to CDN hosts is
    // unnecessary and would expose the broader account session.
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
        // Custom Cookie headers can follow redirects to unrelated hosts.
        // Media downloads use a guarded manual redirect loop below; page
        // inspection fails closed when an authenticated app URL redirects.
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

/// Like `run_curl_with_auth_stdin`, but while the child runs it stats
/// `output_path` every ~250ms and emits byte/speed progress to the downloader
/// window when a `PROGRESS_SINK` is registered.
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
                        // Smooth the jittery per-tick rate (~4 samples window).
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
                    // Avoid leaving curl detached and writing into a temp file
                    // when polling its child process fails.
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
        }
    }
    child.wait_with_output()
}

/// Base `curl` invocation shared by every downloader request: follows
/// redirects over HTTP(S) only (never `file:`/`ftp:`), stays quiet but keeps
/// error text, and hides the console window on Windows. `fail_on_http_error`
/// adds `--fail`; callers append their own timeouts and headers.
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

pub fn curl_download_file(
    url: &str,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<u64, String> {
    // This is the final network boundary: never let an untrusted inspected-post
    // payload turn the downloader into an arbitrary HTTP/local-network fetcher.
    if !is_tiktok_media_url(url) {
        return Err("TikTok không cung cấp URL HTTPS hợp lệ cho nội dung.".to_string());
    }

    let has_session_token = should_attach_media_cookie(url, cookie_header);
    let mut current_url = url.to_string();
    // When the session-bound token is present, do not let curl forward the
    // Cookie header automatically. Follow redirects one hop at a time and
    // re-check the destination before sending the token again.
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
            let report = String::from_utf8_lossy(&output.stdout);
            let http_code = report
                .lines()
                .find_map(|line| line.strip_prefix("__TTNOW_HTTP_CODE__"))
                .and_then(|value| value.trim().parse::<u16>().ok());
            let redirect_url = report
                .lines()
                .find_map(|line| line.strip_prefix("__TTNOW_REDIRECT__"))
                .map(str::trim)
                .filter(|value| !value.is_empty());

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
                if !is_tiktok_media_url(next_url) {
                    return Err(
                        "TikTok media URL chuyển hướng đến máy chủ không thuộc CDN TikTok; đã chặn để bảo vệ cookie phiên."
                            .to_string(),
                    );
                }
                current_url = next_url.to_string();
                continue;
            }
        }

        if !output.status.success() {
            let _ = fs::remove_file(target_path);
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("403") {
                return Err(
                    "TikTok/CDN từ chối URL media (HTTP 403). Ứng dụng đã thử URL mới và chỉ gửi cookie tt_chain_token cho CDN; nếu vẫn bị từ chối, TikTok có thể đang khóa luồng theo phiên đăng nhập hoặc mạng hiện tại. Hãy đăng nhập lại TikTok rồi thử lại."
                        .to_string(),
                );
            }
            return Err(format!(
                "{curl} exited with status {}: {}",
                output.status,
                stderr.trim()
            ));
        }

        let metadata = match fs::metadata(target_path) {
            Ok(metadata) => metadata,
            Err(error) => {
                let _ = fs::remove_file(target_path);
                return Err(error.to_string());
            }
        };
        if metadata.len() == 0 {
            let _ = fs::remove_file(target_path);
            return Err("Tệp nội dung tải xuống bị trống.".to_string());
        }
        let head = match read_file_head(target_path, 64) {
            Ok(head) => head,
            Err(error) => {
                let _ = fs::remove_file(target_path);
                return Err(error.to_string());
            }
        };
        if looks_like_html_error(&head) {
            let _ = fs::remove_file(target_path);
            return Err(
                "TikTok trả về trang lỗi HTML thay vì nội dung đa phương tiện.".to_string(),
            );
        }
        return Ok(metadata.len());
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
    // Short-link redirects must resolve without session cookies. The shortener is
    // an untrusted redirector; authenticate only after we have a canonical app URL.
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

/// Inspect a TikTok post/photo/shortlink over HTTP (shortlink resolve -> HTML rehydration/SIGI/og -> embed -> oEmbed enrichment).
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
    let legacy_flag = false;

    let page_url = if is_safe_http_url(&effective_url) && is_tiktok_app_host(&effective_url) {
        effective_url.clone()
    } else {
        canonical_post_url(user_hint.as_deref().unwrap_or(""), &video_id, false)
    };

    let mut best: Option<InspectedPost> = None;

    if let Ok(html) = run_curl_text(&page_url, cookie_header, Some("https://www.tiktok.com/")) {
        if let Some(post) = extract_post_from_html_with_user(
            &html,
            Some(&video_id),
            user_hint.as_deref(),
            legacy_flag,
        ) {
            best = Some(post);
        }
    }

    if best.as_ref().map_or(true, |p| p.items.is_empty()) {
        let embed_url = format!("https://www.tiktok.com/embed/v2/{video_id}");
        if let Ok(html) = run_curl_text(&embed_url, cookie_header, Some("https://www.tiktok.com/"))
        {
            if let Some(post) = extract_post_from_html_with_user(
                &html,
                Some(&video_id),
                user_hint.as_deref(),
                legacy_flag,
            ) {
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

#[allow(clippy::too_many_arguments)]
async fn probe_post_via_tiktok_window(
    app: &AppHandle,
    probe_state: &DownloaderProbeState,
    main_window_label: &str,
    clean_input: &str,
    video_id: Option<&str>,
    username_hint: Option<&str>,
    legacy_flag: bool,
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
        "if (window.__tiktoklyteTools && window.__tiktoklyteTools.probePostForDownloader) window.__tiktoklyteTools.probePostForDownloader({req_json}, {url_json}, {force_refresh_js});"
    );
    if tt_win.eval(&script).is_err() {
        return None;
    }
    let waited = tokio::time::timeout(std::time::Duration::from_secs(15), rx).await;
    if let Ok(Ok(raw_payload)) = waited {
        return extract_post_from_json_text_with_user(
            &raw_payload,
            video_id,
            username_hint,
            legacy_flag,
        )
        .or_else(|| {
            extract_post_from_html_with_user(&raw_payload, video_id, username_hint, legacy_flag)
        });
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
    let legacy_flag = false;

    let seed_post = seed_payload_json
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .and_then(|seed| {
            extract_post_from_json_text_with_user(
                seed,
                video_id.as_deref(),
                user_hint.as_deref(),
                legacy_flag,
            )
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
        legacy_flag,
        force_refresh,
    );
    tokio::pin!(probe_fut);

    if force_refresh {
        // Prefer a current, credentialed WebView API result over the HTTP
        // cascade. It is the same browser session that signed the media URL.
        if let Some(probed) = probe_fut.await {
            if is_complete_inspected_post(&probed, video_id.as_deref()) {
                return Ok(probed);
            }
        }
        let http_res = http_handle.await.map_err(|e| e.to_string())?;
        return http_res;
    }

    tokio::select! {
        probe_res = &mut probe_fut => {
            if let Some(probed) = probe_res {
                if is_complete_inspected_post(&probed, video_id.as_deref()) {
                    return Ok(match seed_post {
                        Some(seed) => pick_richer_inspected_post(probed, seed),
                        None => probed,
                    });
                }
                let http_res = http_handle.await.map_err(|e| e.to_string())?;
                if let Ok(post) = http_res {
                    let best = match seed_post {
                        Some(seed) => pick_richer_inspected_post(post, seed),
                        None => post,
                    };
                    return Ok(pick_richer_inspected_post(best, probed));
                }
                return Ok(match seed_post {
                    Some(seed) => pick_richer_inspected_post(probed, seed),
                    None => probed,
                });
            }
            let http_res = http_handle.await.map_err(|e| e.to_string())?;
            if let Ok(post) = http_res {
                return Ok(match seed_post {
                    Some(seed) => pick_richer_inspected_post(post, seed),
                    None => post,
                });
            }
            if let Some(post) = seed_post {
                return Ok(post);
            }
            http_res
        }
        http_joined = &mut http_handle => {
            let http_res = http_joined.map_err(|e| e.to_string())?;
            if let Ok(post) = http_res {
                let mut best = match seed_post {
                    Some(seed) => pick_richer_inspected_post(post, seed),
                    None => post,
                };
                if best.username.is_empty() && best.items.len() <= 1 {
                    if let Some(probed) = probe_fut.await {
                        best = pick_richer_inspected_post(best, probed);
                    }
                }
                return Ok(best);
            }
            if let Some(post) = seed_post {
                return Ok(post);
            }
            if let Some(post) = probe_fut.await {
                return Ok(post);
            }
            http_res
        }
    }
}
