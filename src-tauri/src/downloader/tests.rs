use super::*;

fn extract_post_from_html(
    html: &str,
    hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    extract_post_from_html_with_user(html, hint, None, has_ffmpeg)
}

fn extract_post_from_json_text(
    raw: &str,
    hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    extract_post_from_json_text_with_user(raw, hint, None, has_ffmpeg)
}

#[test]
fn accepts_only_direct_tiktok_m4a_audio_urls() {
    assert!(is_direct_audio_url(
        "https://sf16-ies-music-va.tiktokcdn.com/obj/music/track.m4a?x-expires=123"
    ));
    assert!(!is_direct_audio_url("https://evil.example/track.m4a"));
    assert!(!is_direct_audio_url(
        "http://sf16-ies-music-va.tiktokcdn.com/obj/music/track.m4a"
    ));
    assert!(!is_direct_audio_url(
        "https://sf16-ies-music-va.tiktokcdn.com/obj/music/track.m4a"
    ));
}

#[test]
fn parses_tiktok_video_photo_shortlink_and_rejects_foreign_hosts() {
    assert_eq!(
        video_id_from_url(
            "https://www.tiktok.com/@creator/video/7345678901234567890?is_from_webapp=1"
        ),
        Some("7345678901234567890".to_string())
    );
    assert_eq!(
        video_id_from_url("https://www.tiktok.com/@creator/photo/7345678901234567891"),
        Some("7345678901234567891".to_string())
    );
    assert_eq!(
        video_id_from_url("https://m.tiktok.com/v/7345678901234567892.html"),
        Some("7345678901234567892".to_string())
    );
    assert_eq!(
        video_id_from_url("https://www.tiktok.com/foryou?item_id=7345678901234567893"),
        Some("7345678901234567893".to_string())
    );
    assert_eq!(
        video_id_from_url("7345678901234567894"),
        Some("7345678901234567894".to_string())
    );
    assert_eq!(
        video_id_from_url("https://evil.example/@creator/video/7345678901234567890"),
        None
    );
    assert_eq!(
        username_from_url("https://www.tiktok.com/@tokyo_nights/video/7345678901234567890"),
        Some("tokyo_nights".to_string())
    );
    assert!(is_tiktok_shortlink("https://vm.tiktok.com/ZM8abc123/"));
    assert!(is_tiktok_shortlink("https://vt.tiktok.com/ZS8abc123/"));
    assert!(is_tiktok_shortlink("https://www.tiktok.com/t/ZT8abc123/"));
    assert!(!is_tiktok_shortlink(
        "https://user@vm.tiktok.com/ZM8abc123/"
    ));
    assert!(!is_tiktok_shortlink(
        "https://www.tiktok.com/@user/video/12345"
    ));
}

#[test]
fn enforces_tiktok_host_boundaries_and_userinfo_bypass_protection() {
    assert!(is_tiktok_app_host("https://www.tiktok.com/@user/video/123"));
    // Short-link hosts are accepted for resolving shares, but must not receive session cookies.
    assert!(!is_tiktok_app_host("https://vm.tiktok.com/ZM123/"));
    assert!(is_tiktok_share_url("https://vm.tiktok.com/ZM123/"));
    assert!(!is_tiktok_app_host(
        "https://p16-sign-sg.tiktokcdn.com/a.mp4"
    ));
    assert!(!is_tiktok_app_host("https://eviltiktok.com/"));
    assert!(!is_tiktok_app_host("https://tiktok.com@evil.example/"));

    assert!(is_tiktok_media_url(
        "https://v16-webapp-prime.tiktok.com/video/tos/clip.mp4"
    ));
    assert!(is_tiktok_media_url(
        "https://p16-sign-va.tiktokcdn.com/tos-maliva/img.webp"
    ));
    assert!(is_tiktok_media_url("https://v19.tiktokcdn-us.com/clip.mp4"));
    assert!(!is_tiktok_media_url(
        "http://v16-webapp-prime.tiktok.com/clip.mp4"
    ));
    assert!(!is_tiktok_media_url(
        "https://tiktokcdn.com@evil.example/clip.mp4"
    ));
    assert!(!is_tiktok_media_url("https://evil.example/clip.mp4"));
}

#[test]
fn strips_mse_range_params_and_parses_dash_manifest() {
    let stripped = strip_media_range_params(
        "https://v16-webapp-prime.tiktok.com/v/clip.mp4?x-expires=999&amp;bytestart=0&amp;byteend=512000&range=0-100",
    );
    assert_eq!(
        stripped,
        "https://v16-webapp-prime.tiktok.com/v/clip.mp4?x-expires=999"
    );

    let xml = r#"<MPD><Period>
      <AdaptationSet mimeType="video/mp4">
        <Representation codecs="av01.0.08M.08" bandwidth="3800000" width="1080" height="1920"><BaseURL>https://v16-webapp-prime.tiktok.com/v/av1.mp4</BaseURL></Representation>
        <Representation codecs="avc1.64002a" bandwidth="2200000" width="1080" height="1920"><BaseURL>https://v16-webapp-prime.tiktok.com/v/h264.mp4?bytestart=0&amp;byteend=99</BaseURL></Representation>
      </AdaptationSet>
      <AdaptationSet mimeType="audio/mp4">
        <Representation codecs="opus" bandwidth="192000"><BaseURL>https://v16-webapp-prime.tiktok.com/v/a.opus</BaseURL></Representation>
        <Representation codecs="mp4a.40.2" bandwidth="128000"><BaseURL>https://v16-webapp-prime.tiktok.com/v/a.m4a</BaseURL></Representation>
      </AdaptationSet>
    </Period></MPD>"#;
    let (videos, audios) = parse_dash_manifest(xml);
    assert_eq!(videos.len(), 2);
    assert_eq!(
        videos[0].url,
        "https://v16-webapp-prime.tiktok.com/v/h264.mp4"
    );
    assert_eq!(audios[0].url, "https://v16-webapp-prime.tiktok.com/v/a.m4a");
}

#[test]
fn extracts_universal_rehydration_video_sorting_h264_and_music() {
    let html = r#"<html><body><script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">{
      "__DEFAULT_SCOPE__": {
        "webapp.video-detail": {
          "itemInfo": {
            "itemStruct": {
              "id": "7345000111222333444",
              "desc": "Shinjuku rain #tokyo",
              "createTime": "1731700000",
              "author": { "uniqueId": "tokyo_walker", "nickname": "Tokyo Walker" },
              "music": {
                "title": "Rainy Loop",
                "authorName": "Lofi Artist",
                "playUrl": "https://sf16-ies-music-va.tiktokcdn.com/obj/music/rain.m4a"
              },
              "video": {
                "width": 1080,
                "height": 1920,
                "originCover": "https://p16-sign-sg.tiktokcdn.com/cover.jpg",
                "bitrateInfo": [
                  {
                    "Bitrate": 2400000,
                    "CodecType": "h265_hvc1",
                    "PlayAddr": { "Width": 1080, "Height": 1920, "UrlList": ["https://v16-webapp-prime.tiktok.com/v/hevc1080.mp4"] }
                  },
                  {
                    "Bitrate": 1800000,
                    "CodecType": "h264",
                    "PlayAddr": { "Width": 1080, "Height": 1920, "UrlList": ["https://v16-webapp-prime.tiktok.com/v/h264_1080.mp4", "https://v19-webapp-prime.tiktok.com/v/h264_1080_mirror.mp4"] }
                  },
                  {
                    "Bitrate": 900000,
                    "CodecType": "h264",
                    "PlayAddr": { "Width": 720, "Height": 1280, "UrlList": ["https://v16-webapp-prime.tiktok.com/v/h264_720.mp4"] }
                  }
                ]
              }
            }
          }
        }
      }
    }</script></body></html>"#;

    let post = extract_post_from_html(html, Some("7345000111222333444"), true)
        .expect("parsed rehydration");
    assert_eq!(post.username, "tokyo_walker");
    assert_eq!(post.display_name, "Tokyo Walker");
    assert_eq!(post.caption, "Shinjuku rain #tokyo");
    assert_eq!(post.music_title.as_deref(), Some("Rainy Loop"));
    assert_eq!(post.items.len(), 1);
    assert_eq!(post.items[0].kind, "video");
    assert_eq!(post.items[0].formats[0].codecs, "avc1");
    assert_eq!(
        post.items[0].formats[0].video_url,
        "https://v16-webapp-prime.tiktok.com/v/h264_1080.mp4"
    );
    assert_eq!(
        post.items[0].formats[0].fallback_urls,
        vec!["https://v19-webapp-prime.tiktok.com/v/h264_1080_mirror.mp4"]
    );
    assert!(post.items[0].formats.iter().any(|f| f.ext == "gif"));
}

#[test]
fn extracts_sigi_state_photo_slideshow_with_fallback_urls() {
    let html = r#"<html><body><script id="SIGI_STATE" type="application/json">{
      "ItemModule": {
        "7355000111222333444": {
          "id": "7355000111222333444",
          "desc": "Three photo cards",
          "createTime": 1731800000,
          "author": { "uniqueId": "photo_story", "nickname": "Photo Story" },
          "imagePost": {
            "images": [
              {
                "imageWidth": 1080,
                "imageHeight": 1440,
                "imageURL": { "urlList": ["https://p16-sign-sg.tiktokcdn.com/slide1.webp", "https://p19-sign-sg.tiktokcdn.com/slide1.webp"] }
              },
              {
                "imageWidth": 1080,
                "imageHeight": 1440,
                "imageURL": { "urlList": ["https://p16-sign-sg.tiktokcdn.com/slide2.jpg"] }
              }
            ]
          }
        }
      }
    }</script></body></html>"#;

    let post = extract_post_from_html(html, Some("7355000111222333444"), false)
        .expect("parsed sigi photo");
    assert_eq!(post.items.len(), 2);
    assert_eq!(post.items[0].kind, "image");
    assert_eq!(post.items[0].formats[0].width, 1080);
    assert_eq!(post.items[0].formats[0].height, 1440);
    assert_eq!(post.items[0].formats[0].ext, "webp");
    assert_eq!(
        post.items[0].formats[0].fallback_urls,
        vec!["https://p19-sign-sg.tiktokcdn.com/slide1.webp"]
    );
    assert!(post.post_url.contains("/photo/7355000111222333444"));
}

#[test]
fn oembed_and_merge_inspected_post_combine_sparse_http_and_rich_seed() {
    let sparse_og = extract_post_from_html(
        r#"<html><head><meta property="og:video" content="https://v16-webapp-prime.tiktok.com/v/clip.mp4" /></head></html>"#,
        Some("73990011"),
        true,
    )
    .expect("og fallback");
    let oembed = extract_oembed_metadata(
        r#"{"title":"OEmbed Caption","author_name":"OEmbed Name","author_unique_id":"oembed_user","embed_product_id":"73990011"}"#,
        Some("73990011"),
    )
    .expect("oembed");
    let merged = merge_inspected_post(sparse_og, oembed);
    assert_eq!(merged.username, "oembed_user");
    assert_eq!(merged.display_name, "OEmbed Name");
    assert_eq!(merged.caption, "OEmbed Caption");
    assert_eq!(merged.items.len(), 1);

    let seed_json = serde_json::json!({
        "ttnowSeed": true,
        "videoId": "73990011",
        "username": "seed_user",
        "items": [
            { "kind": "image", "width": 1080, "height": 1440, "urls": ["https://p16-sign-sg.tiktokcdn.com/s1.jpg"] },
            { "kind": "image", "width": 1080, "height": 1440, "urls": ["https://p16-sign-sg.tiktokcdn.com/s2.jpg"] }
        ]
    })
    .to_string();
    let seed_post = extract_post_from_json_text(&seed_json, Some("73990011"), true).expect("seed");
    let picked = pick_richer_inspected_post(merged, seed_post);
    assert_eq!(picked.items.len(), 2);
    assert_eq!(picked.caption, "OEmbed Caption");
}

#[test]
fn media_cookie_is_attached_only_to_session_bound_tiktok_media_urls() {
    let token = Some("tt_chain_token=browser-session-token");

    // A direct CDN media URL is session-bound when the browser token exists.
    assert!(should_attach_media_cookie(
        "https://p16-sign-va.tiktokcdn.com/video.mp4?x-expires=123",
        token
    ));

    // Both web and app API play mirrors explicitly mark session binding in the URL.
    assert!(should_attach_media_cookie(
        "https://www.tiktok.com/aweme/v1/play/?video_id=abc&tk=tt_chain_token",
        token
    ));
    assert!(should_attach_media_cookie(
        "https://api16-normal-c-useast1a.tiktokv.com/aweme/v1/play/?video_id=abc&tk=tt_chain_token",
        token
    ));

    // Unbound mirrors must be requested without cookies, even on TikTok-owned hosts.
    assert!(!should_attach_media_cookie(
        "https://www.tiktok.com/aweme/v1/play/?video_id=abc",
        token
    ));
    assert!(!should_attach_media_cookie(
        "https://api16-normal-c-useast1a.tiktokv.com/aweme/v1/play/?video_id=abc",
        token
    ));

    // Ordinary TikTok application pages never receive the media cookie.
    assert!(!should_attach_media_cookie(
        "https://www.tiktok.com/@creator/video/123",
        token
    ));
    assert!(!should_attach_media_cookie(
        "https://p16-sign-va.tiktokcdn.com/video.mp4?x-expires=123",
        None
    ));
}

#[test]
fn authenticated_tiktok_curl_requests_do_not_follow_redirects() {
    // Custom Cookie headers supplied through curl config are forwarded by curl
    // across redirects. Authenticated TikTok requests must therefore fail closed.
    assert!(should_disable_redirects_for_auth(
        "https://www.tiktok.com/@user/video/123",
        Some("sessionid=secret")
    ));
    assert!(!should_disable_redirects_for_auth(
        "https://www.tiktok.com/@user/video/123",
        None
    ));

    // Short-link hosts resolve shares but are not authenticated app hosts.
    assert!(!should_disable_redirects_for_auth(
        "https://vm.tiktok.com/ZM123/",
        Some("sessionid=secret")
    ));

    // CDN requests never receive the TikTok session cookie and can follow redirects.
    assert!(!should_disable_redirects_for_auth(
        "https://v16-webapp-prime.tiktok.com/video.mp4",
        Some("sessionid=secret")
    ));
    assert!(!should_disable_redirects_for_auth(
        "https://p16-sign-sg.tiktokcdn.com/image.webp",
        Some("sessionid=secret")
    ));
}

#[test]
fn sanitizes_windows_reserved_stems_and_escapes_curl_stdin_headers() {
    assert!(is_windows_reserved_stem("CON"));
    assert!(is_windows_reserved_stem("lpt9.txt"));
    assert!(!is_windows_reserved_stem("content"));
    assert_eq!(
        build_source_filename_stem("CON", "2026-11-27T00:00:00Z", "7345678"),
        "_CON-20261127-7345678"
    );

    let raw = build_curl_stdin_headers(Some("sessionid=\"a\\b\"\r\nurl = https://evil.test"));
    let text = String::from_utf8(raw).expect("utf8");
    assert!(text.contains("header = \"Cookie: sessionid=\\\"a\\\\b\\\"url = https://evil.test\""));
    assert_eq!(text.lines().count(), 1);
}

#[test]
fn validates_magic_bytes_rejects_html_and_detects_mp4_layout() {
    assert!(looks_like_html_error(b"  <!DOCTYPE html><html>403</html>"));
    assert!(!is_valid_download_video_header(
        b"<html>denied</html>",
        true
    ));
    assert!(is_valid_download_video_header(
        b"\x00\x00\x00\x18ftypisom",
        false
    ));
    assert!(!is_valid_download_video_header(
        &[0x1a, 0x45, 0xdf, 0xa3, 0x9f],
        false
    ));
    assert!(is_valid_download_video_header(
        &[0x1a, 0x45, 0xdf, 0xa3, 0x9f],
        true
    ));

    assert_eq!(
        detect_image_format(b"\xFF\xD8\xFF\xE0\x00\x10JFIF").map(|f| f.kind),
        Some(ImageFormatKind::Jpg)
    );
    assert_eq!(
        detect_image_format(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0d").map(|f| f.kind),
        Some(ImageFormatKind::Png)
    );
    assert_eq!(
        detect_image_format(b"RIFF\x24\x00\x00\x00WEBPVP8L")
            .map(|f| (f.kind, f.is_lossless_or_alpha)),
        Some((ImageFormatKind::Webp, true))
    );
    assert_eq!(
        detect_image_format(b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00mif1").map(|f| f.kind),
        Some(ImageFormatKind::Avif)
    );
    assert_eq!(
        detect_image_format(b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1").map(|f| f.kind),
        Some(ImageFormatKind::Heic)
    );
    assert!(detect_image_format(b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom").is_none());
    assert!(detect_image_format(b"<!doctype html>").is_none());

    let fast = unique_temp_media_path("tt-layout-fast", "mp4");
    let mut fast_bytes = Vec::new();
    fast_bytes.extend_from_slice(&20u32.to_be_bytes());
    fast_bytes.extend_from_slice(b"ftypisom\x00\x00\x02\x00isom");
    fast_bytes.extend_from_slice(&8u32.to_be_bytes());
    fast_bytes.extend_from_slice(b"moov");
    fast_bytes.extend_from_slice(&8u32.to_be_bytes());
    fast_bytes.extend_from_slice(b"mdat");
    fs::write(&fast, &fast_bytes).unwrap();
    let layout = inspect_mp4_layout(&fast);
    let _ = fs::remove_file(&fast);
    assert!(layout.is_mp4 && layout.is_faststart && !layout.is_fragmented);
}

#[test]
fn probe_state_and_cancel_guard_and_atomic_replace_work() {
    let state = DownloaderProbeState::default();
    let (tx1, mut rx1) = oneshot::channel();
    state.register_probe("req-1".to_string(), tx1);
    assert!(!state.resolve_probe("wrong", "nope".to_string()));
    assert!(state.resolve_probe("req-1", "{\"ok\":true}".to_string()));
    assert!(!state.resolve_probe("req-1", "dup".to_string()));
    assert_eq!(rx1.try_recv().ok().as_deref(), Some("{\"ok\":true}"));

    let (tx2, _rx2) = oneshot::channel();
    state.register_probe("req-guard".to_string(), tx2);
    {
        let _guard = ProbeCancelGuard::new(&state, "req-guard".to_string());
    }
    assert!(!state.resolve_probe("req-guard", "late".to_string()));

    let target = unique_temp_media_path("tt-atom-target", "mp4");
    let temp = unique_temp_media_path_near(&target, "tt-atom-src", "mp4");
    fs::write(&target, b"old").unwrap();
    fs::write(&temp, b"new").unwrap();
    replace_file_atomically(&temp, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert!(!temp.exists());
    let _ = fs::remove_file(&target);
}

#[test]
fn ffmpeg_normalizes_video_extracts_m4a_exports_gif_and_converts_webp() {
    let Some(ffmpeg) = find_ffmpeg_binary() else {
        return;
    };
    let native = unique_temp_media_path("tt-native", "mp4");
    let native_out = unique_temp_media_path("tt-native-out", "mp4");
    let m4a_out = unique_temp_media_path("tt-audio", "m4a");
    let gif_out = unique_temp_media_path("tt-anim", "gif");

    let mut c1 = Command::new(&ffmpeg);
    apply_no_window(&mut c1);
    let s1 = c1
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=64x64:d=0.3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(&native)
        .status()
        .expect("spawn ffmpeg");
    assert!(s1.success());

    normalize_video_mp4(&ffmpeg, &native, None, &native_out).expect("passthrough");
    assert_eq!(fs::read(&native).unwrap(), fs::read(&native_out).unwrap());

    extract_audio_aac_m4a_ffmpeg(&ffmpeg, &native, &m4a_out).expect("extract m4a");
    let m4a_streams = probe_media_streams(&ffmpeg, &m4a_out);
    assert!(m4a_streams.video_codec.is_empty());
    assert_eq!(m4a_streams.audio_state, Mp4AudioState::Aac);

    convert_mp4_to_gif_ffmpeg(&ffmpeg, &native, &gif_out).expect("export gif");
    assert_eq!(
        detect_image_format(&fs::read(&gif_out).unwrap()).map(|f| f.kind),
        Some(ImageFormatKind::Gif)
    );

    for p in [native, native_out, m4a_out, gif_out] {
        let _ = fs::remove_file(p);
    }
}

#[test]
fn muxes_video_only_mp4_with_music_url_fallback() {
    let formats = vec![MediaFormat {
        id: "v-only".to_string(),
        label: "720p MP4 HEVC".to_string(),
        width: 720,
        height: 1280,
        bandwidth: 11_000,
        codecs: "hvc1".to_string(),
        ext: "mp4".to_string(),
        requires_mux: false,
        video_url: "https://example.invalid/video.mp4".to_string(),
        audio_url: None,
        fallback_urls: Vec::new(),
    }];
    let picked = select_fallback_audio(
        &formats,
        None,
        Some("https://sf16-ies-music.tiktokcdn.com/obj/audio.m4a"),
    );
    assert_eq!(
        picked.as_deref(),
        Some("https://sf16-ies-music.tiktokcdn.com/obj/audio.m4a")
    );

    let Some(ffmpeg) = find_ffmpeg_binary() else {
        return;
    };
    let vid_only = unique_temp_media_path("tt-vidonly", "mp4");
    let aud_only = unique_temp_media_path("tt-audonly", "m4a");
    let muxed_out = unique_temp_media_path("tt-muxed", "mp4");

    let mut cv = Command::new(&ffmpeg);
    apply_no_window(&mut cv);
    assert!(cv
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=0.3",
            "-an",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(&vid_only)
        .status()
        .expect("spawn ffmpeg video")
        .success());

    let mut ca = Command::new(&ffmpeg);
    apply_no_window(&mut ca);
    assert!(ca
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=520:duration=0.3",
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
        ])
        .arg(&aud_only)
        .status()
        .expect("spawn ffmpeg audio")
        .success());

    let pre = probe_media_streams(&ffmpeg, &vid_only);
    assert_eq!(pre.audio_state, Mp4AudioState::Missing);

    let warn = normalize_video_mp4_with_streams(
        &ffmpeg,
        &vid_only,
        Some(&aud_only),
        &muxed_out,
        Some(&pre),
    )
    .expect("mux fallback audio");
    assert!(warn.is_none());

    let out_streams = probe_media_streams(&ffmpeg, &muxed_out);
    assert_eq!(out_streams.video_codec, "h264");
    assert_eq!(out_streams.audio_state, Mp4AudioState::Aac);

    for p in [vid_only, aud_only, muxed_out] {
        let _ = fs::remove_file(p);
    }
}

// ---------------------------------------------------------------------------
// allocate_unique_file_path — unique-name suffix + timestamp fallback
// ---------------------------------------------------------------------------

#[test]
fn temporary_media_paths_share_generator_and_preserve_visibility() {
    let guard = TempDirGuard::new("temp-path-generator");
    let target = guard.0.join("target.mp4");

    let global = unique_temp_media_path("shared", "tmp");
    let near = unique_temp_media_path_near(&target, "shared", "tmp");
    let near_again = unique_temp_media_path_near(&target, "shared", "tmp");

    assert!(global
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("ttnow-shared-"));
    assert!(near
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with(".ttnow-shared-"));
    assert_eq!(near.parent(), Some(guard.0.as_path()));
    assert_ne!(near, near_again);
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            env::temp_dir().join(format!("ttlyte-alloc-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn allocate_unique_file_path_suffixes_and_overwrite_flag() {
    let guard = TempDirGuard::new("suffix");
    let dir = &guard.0;

    // Free name → base path, nothing exists yet.
    let p =
        storage::allocate_unique_file_path(dir, "clip", "mp4", false).expect("allocate free name");
    assert_eq!(p.file_name().unwrap(), "clip.mp4");
    assert!(!p.exists());

    // Occupied base → -2 suffix.
    fs::write(dir.join("clip.mp4"), b"x").unwrap();
    let p =
        storage::allocate_unique_file_path(dir, "clip", "mp4", false).expect("allocate -2 suffix");
    assert_eq!(p.file_name().unwrap(), "clip-2.mp4");
    assert!(!p.exists());

    // allow_overwrite intentionally returns the existing base path.
    let p =
        storage::allocate_unique_file_path(dir, "clip", "mp4", true).expect("allocate overwrite");
    assert_eq!(p.file_name().unwrap(), "clip.mp4");
    assert!(p.exists());
}

#[test]
fn allocate_unique_file_path_timestamp_fallback_after_numeric_exhaustion() {
    let guard = TempDirGuard::new("ts-fallback");
    let dir = &guard.0;
    let ts = 1_700_000_000_000u64;
    fs::write(dir.join("full.mp4"), b"x").unwrap();
    for n in 2..1000u32 {
        fs::write(dir.join(format!("full-{n}.mp4")), b"x").unwrap();
    }
    let p = storage::allocate_unique_file_path_with_ts(dir, "full", "mp4", false, ts)
        .expect("timestamp fallback");
    assert_eq!(
        p.file_name().unwrap().to_string_lossy(),
        format!("full-{ts}.mp4")
    );
    assert!(!p.exists());
}

#[test]
fn allocate_unique_file_path_errors_when_every_candidate_exists() {
    let guard = TempDirGuard::new("exhausted");
    let dir = &guard.0;
    let ts = 1_700_000_000_000u64;
    fs::write(dir.join("full.mp4"), b"x").unwrap();
    for n in 2..1000u32 {
        fs::write(dir.join(format!("full-{n}.mp4")), b"x").unwrap();
    }
    for k in 0..1000u32 {
        let suffix = if k == 0 {
            format!("{ts}")
        } else {
            format!("{ts}-{k}")
        };
        fs::write(dir.join(format!("full-{suffix}.mp4")), b"x").unwrap();
    }
    let res = storage::allocate_unique_file_path_with_ts(dir, "full", "mp4", false, ts);
    assert!(res.is_err());
}

// ---------------------------------------------------------------------------
// pick_richer_inspected_post — video_id identity gate before merging
// ---------------------------------------------------------------------------

fn inspected_post_stub(video_id: &str) -> InspectedPost {
    InspectedPost::with_metadata(
        video_id.to_string(),
        "http_user".to_string(),
        "Http User".to_string(),
        "https://www.tiktok.com/".to_string(),
        String::new(),
        String::new(),
        None,
        None,
        None,
    )
}

fn media_item_stub() -> MediaItem {
    MediaItem {
        index: 0,
        kind: "video".to_string(),
        thumbnail_url: None,
        formats: vec![MediaFormat {
            id: "v0".to_string(),
            label: "720p".to_string(),
            width: 720,
            height: 1280,
            bandwidth: 1_000_000,
            codecs: String::new(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/v/clip.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        }],
    }
}

#[test]
fn pick_richer_inspected_post_rejects_merge_when_exactly_one_id_empty() {
    // HTTP side has an ID, seed does not → cannot prove same post → no merge.
    let http = inspected_post_stub("111");
    let mut seed = inspected_post_stub("");
    seed.username = "seed_user".to_string();
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http.clone(), seed);
    assert_eq!(picked.video_id, "111");
    assert_eq!(picked.username, "http_user");
    assert!(picked.items.is_empty());

    // Symmetric: HTTP side empty, seed has an ID → still no merge.
    let http = inspected_post_stub("");
    let mut seed = inspected_post_stub("222");
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http.clone(), seed);
    assert!(picked.video_id.is_empty());
    assert!(picked.items.is_empty());
}

#[test]
fn pick_richer_inspected_post_rejects_merge_when_ids_differ() {
    let http = inspected_post_stub("111");
    let mut seed = inspected_post_stub("222");
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http.clone(), seed);
    assert_eq!(picked.video_id, "111");
    assert!(picked.items.is_empty());
}

#[test]
fn pick_richer_inspected_post_merges_when_both_ids_empty() {
    // Seed is scraped from the same page being inspected, so two empty IDs
    // still allow the merge (richer seed supplies the media items).
    let http = inspected_post_stub("");
    let mut seed = inspected_post_stub("");
    seed.username = "seed_user".to_string();
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http, seed);
    assert_eq!(picked.items.len(), 1);
    assert_eq!(picked.username, "seed_user");
}
