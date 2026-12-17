use super::*;

#[test]
fn mp4_header_accepts_ftyp_and_fragmented_mp4_boxes() {
    assert!(is_valid_mp4_header(b"\0\0\0\x18stypmsdh"));
    assert!(is_valid_download_video_header(b"\0\0\0\x18stypmsdh"));
    assert!(is_valid_download_video_header(b"\0\0\0\x18ftypisom"));
}

#[test]
fn parses_dash_video_and_audio_tracks_preserving_all_codecs_and_ranks_resolution_then_avc() {
    let manifest = r#"<MPD><Period>
      <AdaptationSet mimeType="video/mp4">
        <Representation id="hevc-2k" codecs="hvc1.1.6.L93.B0" width="1440" height="2560" bandwidth="5000000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/hevc.mp4</BaseURL></Representation>
        <Representation id="av1-1080" codecs="av01.0.08M.08" width="1080" height="1920" bandwidth="2600000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/av1.mp4</BaseURL></Representation>
        <Representation id="avc-main" codecs="avc1.4d401f" width="1080" height="1920" bandwidth="2200000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/avc-main.mp4</BaseURL></Representation>
        <Representation id="avc-high" codecs="avc1.640028" width="1080" height="1920" bandwidth="2500000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/avc-high.mp4</BaseURL></Representation>
      </AdaptationSet>
      <AdaptationSet mimeType="audio/mp4">
        <Representation id="aac" codecs="mp4a.40.2" bandwidth="128000"><BaseURL>https://sf16-ies-music-va.tiktokcdn.com/dash/audio.m4a</BaseURL></Representation>
      </AdaptationSet>
    </Period></MPD>"#;

    let (videos, audios) = parse_dash_manifest(manifest);
    assert_eq!(videos.len(), 4);
    assert_eq!(videos[0].codecs, "hvc1.1.6.L93.B0");
    assert_eq!(videos[1].codecs, "avc1.640028");
    assert_eq!(videos[2].codecs, "avc1.4d401f");
    assert_eq!(videos[3].codecs, "av01.0.08M.08");
    assert!(videos.iter().all(|track| !track.is_audio));
    assert_eq!(audios.len(), 1);
    assert!(audios[0].is_audio);
    assert_eq!(audios[0].codecs, "mp4a.40.2");
}

#[test]
fn video_formats_keep_unique_high_res_hevc_and_prefer_h264_per_resolution() {
    let manifest = r#"<MPD><Period>
      <AdaptationSet mimeType="video/mp4">
        <Representation codecs="hvc1" width="1440" height="2560" bandwidth="5000000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/hevc-2k.mp4</BaseURL></Representation>
        <Representation codecs="vp09.00.41.08" width="1080" height="1920" bandwidth="2800000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/vp9-1080.mp4</BaseURL></Representation>
        <Representation codecs="avc1.640028" width="1080" height="1920" bandwidth="2500000"><BaseURL>https://v16-webapp-prime.tiktok.com/dash/avc-1080.mp4</BaseURL></Representation>
      </AdaptationSet>
      <AdaptationSet mimeType="audio/mp4">
        <Representation codecs="mp4a.40.2" bandwidth="128000"><BaseURL>https://sf16-ies-music-va.tiktokcdn.com/dash/audio.m4a</BaseURL></Representation>
      </AdaptationSet>
    </Period></MPD>"#;
    let node = serde_json::json!({
        "video": {
            "width": 1080,
            "height": 1920,
            "bitrateInfo": [{
                "CodecType": "h264",
                "PlayAddr": "https://v16-webapp-prime.tiktok.com/progressive/clip.mp4"
            }],
            "video_dash_manifest": manifest
        }
    });

    let item = extract_tiktok_video_item(&node).expect("video item");
    assert!(
        !item.formats.iter().any(|f| f.codecs.starts_with("vp09")),
        "1080p VP9 should be dropped because 1080p H.264 exists"
    );
    let hevc_2k = item
        .formats
        .iter()
        .find(|format| format.width == 1440 && format.codecs == "hvc1")
        .expect("2K HEVC format kept when no 2K H.264 exists");
    assert!(hevc_2k.label.contains("1440p (2K)"));
    assert!(hevc_2k.label.contains("HEVC"));
    assert_eq!(
        hevc_2k.audio_url.as_deref(),
        Some("https://sf16-ies-music-va.tiktokcdn.com/dash/audio.m4a")
    );
    let prog_format = item
        .formats
        .iter()
        .find(|format| !format.requires_mux)
        .expect("progressive AVC format");
    assert_eq!(prog_format.codecs, "avc1");
    assert!(prog_format.audio_url.is_none());
    let dash_format = item
        .formats
        .iter()
        .find(|format| format.requires_mux && format.codecs == "avc1.640028")
        .expect("DASH AVC format");
    assert!(dash_format.label.contains("H.264 (AVC)"));
    assert_eq!(
        dash_format.audio_url.as_deref(),
        Some("https://sf16-ies-music-va.tiktokcdn.com/dash/audio.m4a")
    );
}

#[test]
fn sort_video_formats_ranks_resolutions_descending_and_prefers_h264_high_over_main_baseline() {
    let mut formats = vec![
        MediaFormat {
            id: "2k-hevc".to_string(),
            label: "1440p (2K) MP4 HEVC".to_string(),
            width: 1440,
            height: 2560,
            bandwidth: 6_000_000,
            codecs: "hvc1.1.6.L120.90".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/2k-hevc.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
        MediaFormat {
            id: "1080-av1".to_string(),
            label: "1080p MP4 AV1".to_string(),
            width: 1080,
            height: 1920,
            bandwidth: 4_500_000,
            codecs: "av01.0.08M.08".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/1080-av1.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
        MediaFormat {
            id: "1080-avc-baseline".to_string(),
            label: "1080p MP4 H.264".to_string(),
            width: 1080,
            height: 1920,
            bandwidth: 4_200_000,
            codecs: "avc1.42001f".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/1080-base.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
        MediaFormat {
            id: "1080-avc-main".to_string(),
            label: "1080p MP4 H.264".to_string(),
            width: 1080,
            height: 1920,
            bandwidth: 4_000_000,
            codecs: "avc1.4d401f".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/1080-main.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
        MediaFormat {
            id: "1080-avc-high".to_string(),
            label: "1080p MP4 H.264".to_string(),
            width: 1080,
            height: 1920,
            bandwidth: 3_500_000,
            codecs: "avc1.640028".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/1080-high.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
        MediaFormat {
            id: "720-hevc".to_string(),
            label: "720p MP4 HEVC".to_string(),
            width: 720,
            height: 1280,
            bandwidth: 2_000_000,
            codecs: "hvc1".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/720-hevc.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
        MediaFormat {
            id: "720-avc".to_string(),
            label: "720p MP4 H.264".to_string(),
            width: 720,
            height: 1280,
            bandwidth: 1_500_000,
            codecs: "avc1.4d401f".to_string(),
            ext: "mp4".to_string(),
            requires_mux: false,
            video_url: "https://v16-webapp-prime.tiktok.com/720-avc.mp4".to_string(),
            audio_url: None,
            fallback_urls: Vec::new(),
        },
    ];
    sort_and_annotate_video_formats(&mut formats);
    let ids: Vec<&str> = formats.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "2k-hevc",
            "1080-avc-high",
            "1080-avc-main",
            "1080-avc-baseline",
            "720-avc",
        ]
    );
    assert!(formats[0].label.contains("(Original)"));
}

#[test]
fn mp4_validation_does_not_require_ffmpeg_when_unavailable() {
    let path = unique_temp_media_path("mp4-no-ffmpeg", "mp4");
    fs::write(&path, b"\0\0\0\x18ftypisom").expect("write MP4 header");
    validate_or_remove_mp4(&path, None).expect("header-valid MP4 should be saved without FFmpeg");
    assert!(path.is_file());
    let _ = fs::remove_file(path);
}

#[test]
fn validates_standalone_audio_headers_without_accepting_html() {
    assert!(is_valid_m4a_header(b"\0\0\0\x18ftypM4A "));
    assert!(is_valid_audio_header(b"ID3\x04\0\0"));
    assert!(is_valid_audio_header(&[0xff, 0xf1, 0x50, 0x80]));
    assert!(!is_valid_audio_header(b"<!doctype html><html>403</html>"));
    assert!(!is_valid_m4a_header(b"ID3"));
}

#[test]
fn temp_file_guard_cleans_up_unless_disarmed() {
    let guard_dir = TempDirGuard::new("guard-raii");
    let drop_path = guard_dir.0.join("dropped.tmp");
    fs::write(&drop_path, b"temp").expect("write temp file");
    {
        let _guard = TempFileGuard::new(drop_path.clone());
    }
    assert!(!drop_path.exists());

    let kept_path = guard_dir.0.join("kept.tmp");
    fs::write(&kept_path, b"kept").expect("write kept temp file");
    {
        let guard = TempFileGuard::new(kept_path.clone());
        let _ = guard.disarm();
    }
    assert!(kept_path.exists());
}

fn extract_post_from_html(html: &str, hint: Option<&str>) -> Option<InspectedPost> {
    extract_post_from_html_with_user(html, hint, None)
}

fn extract_post_from_json_text(raw: &str, hint: Option<&str>) -> Option<InspectedPost> {
    extract_post_from_json_text_with_user(raw, hint, None)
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
fn extracts_universal_rehydration_hybrid_resolutions_keeping_2k_hevc_and_1080p_h264() {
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
                "playUrl": "https://sf16-ies-music-va.tiktokcdn.com/obj/music/rain-track"
              },
              "video": {
                "width": 1080,
                "height": 1920,
                "originCover": "https://p16-sign-sg.tiktokcdn.com/cover.jpg",
                "bitrateInfo": [
                  {
                    "Bitrate": 4200000,
                    "is_bytevc1": 1,
                    "CodecType": "h265_hvc1",
                    "PlayAddr": { "Width": 1440, "Height": 2560, "UrlList": ["https://v16-webapp-prime.tiktok.com/v/hevc_2k.mp4"] }
                  },
                  {
                    "Bitrate": 2400000,
                    "is_bytevc1": 1,
                    "CodecType": "h265_hvc1",
                    "PlayAddr": { "Width": 1080, "Height": 1920, "UrlList": ["https://v16-webapp-prime.tiktok.com/v/hevc_1080.mp4"] }
                  },
                  {
                    "Bitrate": 1800000,
                    "CodecType": "avc1.640028",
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

    let post =
        extract_post_from_html(html, Some("7345000111222333444")).expect("parsed rehydration");
    assert_eq!(post.username, "tokyo_walker");
    assert_eq!(post.display_name, "Tokyo Walker");
    assert_eq!(post.caption, "Shinjuku rain #tokyo");
    assert_eq!(post.music_title.as_deref(), Some("Rainy Loop"));
    assert_eq!(post.items.len(), 1);
    assert_eq!(post.items[0].kind, "video");
    // 2K HEVC (no 2K H.264) + 1080p H.264 (replaces 1080p HEVC) + 720p H.264
    assert_eq!(post.items[0].formats.len(), 3);
    assert_eq!(post.items[0].formats[0].codecs, "hvc1");
    assert!(post.items[0].formats[0].label.contains("1440p (2K)"));
    assert!(post.items[0].formats[0].label.contains("HEVC"));
    assert_eq!(post.items[0].formats[1].codecs, "avc1.640028");
    assert!(post.items[0].formats[1].label.contains("H.264 (AVC)"));
    assert_eq!(post.items[0].formats[2].codecs, "avc1");
    assert_eq!(
        post.items[0].formats[1].video_url,
        "https://v16-webapp-prime.tiktok.com/v/h264_1080.mp4"
    );
    assert_eq!(
        post.items[0].formats[1].fallback_urls,
        vec!["https://v19-webapp-prime.tiktok.com/v/h264_1080_mirror.mp4"]
    );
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

    let post =
        extract_post_from_html(html, Some("7355000111222333444")).expect("parsed sigi photo");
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
    let seed_post = extract_post_from_json_text(&seed_json, Some("73990011")).expect("seed");
    let picked = pick_richer_inspected_post(merged, seed_post);
    assert_eq!(picked.items.len(), 2);
    assert_eq!(picked.caption, "OEmbed Caption");
}

#[test]
fn media_cookie_is_attached_only_to_session_bound_tiktok_media_urls() {
    let token = Some("tt_chain_token=browser-session-token");

    assert!(should_attach_media_cookie(
        "https://p16-sign-va.tiktokcdn.com/video.mp4?x-expires=123",
        token
    ));
    assert!(should_attach_media_cookie(
        "https://www.tiktok.com/aweme/v1/play/?video_id=abc&tk=tt_chain_token",
        token
    ));
    assert!(should_attach_media_cookie(
        "https://api16-normal-c-useast1a.tiktokv.com/aweme/v1/play/?video_id=abc&tk=tt_chain_token",
        token
    ));
    assert!(!should_attach_media_cookie(
        "https://www.tiktok.com/aweme/v1/play/?video_id=abc",
        token
    ));
    assert!(!should_attach_media_cookie(
        "https://api16-normal-c-useast1a.tiktokv.com/aweme/v1/play/?video_id=abc",
        token
    ));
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
    assert!(should_disable_redirects_for_auth(
        "https://www.tiktok.com/@user/video/123",
        Some("sessionid=secret")
    ));
    assert!(!should_disable_redirects_for_auth(
        "https://www.tiktok.com/@user/video/123",
        None
    ));
    assert!(!should_disable_redirects_for_auth(
        "https://vm.tiktok.com/ZM123/",
        Some("sessionid=secret")
    ));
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
fn validates_mp4_and_image_headers_and_rejects_html() {
    assert!(looks_like_html_error(b"  <!DOCTYPE html><html>403</html>"));
    assert!(!is_valid_download_video_header(b"<html>denied</html>"));
    assert!(is_valid_download_video_header(b"\x00\x00\x00\x18ftypisom"));
    assert!(!is_valid_download_video_header(&[0x1a, 0x45, 0xdf, 0xa3]));
    assert!(is_valid_image_header(b"\xFF\xD8\xFF\xE0\x00\x10JFIF"));
    assert!(is_valid_image_header(b"RIFF\x24\x00\x00\x00WEBPVP8L"));
    assert!(!is_valid_image_header(b"<!doctype html>"));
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

    let p =
        storage::allocate_unique_file_path(dir, "clip", "mp4", false).expect("allocate free name");
    assert_eq!(p.file_name().unwrap(), "clip.mp4");
    assert!(!p.exists());

    fs::write(dir.join("clip.mp4"), b"x").unwrap();
    let p =
        storage::allocate_unique_file_path(dir, "clip", "mp4", false).expect("allocate -2 suffix");
    assert_eq!(p.file_name().unwrap(), "clip-2.mp4");
    assert!(!p.exists());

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
    let http = inspected_post_stub("111");
    let mut seed = inspected_post_stub("");
    seed.username = "seed_user".to_string();
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http, seed);
    assert_eq!(picked.video_id, "111");
    assert_eq!(picked.username, "http_user");
    assert!(picked.items.is_empty());

    let http = inspected_post_stub("");
    let mut seed = inspected_post_stub("222");
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http, seed);
    assert!(picked.video_id.is_empty());
    assert!(picked.items.is_empty());
}

#[test]
fn pick_richer_inspected_post_rejects_merge_when_ids_differ() {
    let http = inspected_post_stub("111");
    let mut seed = inspected_post_stub("222");
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http, seed);
    assert_eq!(picked.video_id, "111");
    assert!(picked.items.is_empty());
}

#[test]
fn pick_richer_inspected_post_merges_when_both_ids_empty() {
    let http = inspected_post_stub("");
    let mut seed = inspected_post_stub("");
    seed.username = "seed_user".to_string();
    seed.items = vec![media_item_stub()];
    let picked = pick_richer_inspected_post(http, seed);
    assert_eq!(picked.items.len(), 1);
    assert_eq!(picked.username, "seed_user");
}

#[test]
fn ffmpeg_search_order_preserves_exe_and_resource_priority() {
    let first = PathBuf::from("/custom/exe/ffmpeg.exe");
    let second = PathBuf::from("/alpha/path/ffmpeg.exe");
    let mut paths = vec![second.clone(), first.clone(), second.clone(), first.clone()];
    // Duplicate removal must keep first-seen priority instead of sorting alphabetically.
    let mut reversed = vec![first.clone(), second.clone(), first.clone()];
    ffmpeg::dedupe_paths_preserving_order(&mut paths);
    ffmpeg::dedupe_paths_preserving_order(&mut reversed);
    assert_eq!(paths, vec![second, first.clone()]);
    assert_eq!(reversed[0], first);

    let candidates = ffmpeg::ffmpeg_search_candidates_with_app(None);
    if let Ok(exe) = env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let expected_bin = if cfg!(windows) {
                exe_dir.join("ffmpeg.exe")
            } else {
                exe_dir.join("ffmpeg")
            };
            assert_eq!(candidates.first(), Some(&expected_bin));
        }
    }
}

#[test]
fn resolve_download_dir_honors_valid_custom_dir_and_rejects_traversal() {
    let default_root = env::temp_dir().join("ttlyte-default-dl");
    assert_eq!(
        storage::resolve_download_dir_with_custom(default_root.clone(), None).unwrap(),
        default_root.join("TikTok-Lyte")
    );
    assert_eq!(
        storage::resolve_download_dir_with_custom(default_root.clone(), Some("   ")).unwrap(),
        default_root.join("TikTok-Lyte")
    );

    let custom_dir = env::temp_dir().join("ttlyte-custom-dl");
    let custom_str = custom_dir.to_string_lossy().into_owned();
    assert_eq!(
        storage::resolve_download_dir_with_custom(default_root.clone(), Some(&custom_str)).unwrap(),
        custom_dir
    );

    assert!(
        storage::resolve_download_dir_with_custom(default_root.clone(), Some("relative/dir"))
            .is_err()
    );
    let traversal = custom_dir.join("..").join("escape");
    assert!(storage::resolve_download_dir_with_custom(
        default_root,
        Some(&traversal.to_string_lossy())
    )
    .is_err());
}

#[test]
fn collect_item_fallback_candidates_filters_dash_without_ffmpeg_and_pairs_audio() {
    let dash_fmt = MediaFormat {
        id: "dash-1080".to_string(),
        label: "1080p DASH".to_string(),
        width: 1080,
        height: 1920,
        bandwidth: 4_000_000,
        codecs: "avc1".to_string(),
        ext: "mp4".to_string(),
        requires_mux: true,
        video_url: "https://v16-webapp-prime.tiktok.com/dash/video.mp4".to_string(),
        audio_url: Some("https://sf16-ies-music-va.tiktokcdn.com/dash/track.m4a".to_string()),
        fallback_urls: vec!["https://v19-webapp-prime.tiktok.com/dash/video-mirror.mp4".to_string()],
    };
    let prog_fmt = MediaFormat {
        id: "prog-720".to_string(),
        label: "720p".to_string(),
        width: 720,
        height: 1280,
        bandwidth: 1_500_000,
        codecs: "avc1".to_string(),
        ext: "mp4".to_string(),
        requires_mux: false,
        video_url: "https://v16-webapp-prime.tiktok.com/prog/video.mp4".to_string(),
        audio_url: None,
        fallback_urls: vec!["https://v19-webapp-prime.tiktok.com/prog/video-mirror.mp4".to_string()],
    };
    let item = MediaItem {
        index: 0,
        kind: "video".to_string(),
        thumbnail_url: None,
        formats: vec![dash_fmt.clone(), prog_fmt.clone()],
    };
    let music = Some("https://sf16-ies-music-va.tiktokcdn.com/obj/music.mp3");

    let no_ffmpeg = storage::collect_item_fallback_candidates(&item, &prog_fmt, false, music);
    assert!(no_ffmpeg.iter().all(|c| !c.requires_mux));
    assert_eq!(no_ffmpeg.len(), 1);
    assert_eq!(
        no_ffmpeg[0].url,
        "https://v19-webapp-prime.tiktok.com/prog/video-mirror.mp4"
    );

    let with_ffmpeg = storage::collect_item_fallback_candidates(&item, &dash_fmt, true, music);
    assert_eq!(with_ffmpeg.len(), 3);
    assert!(with_ffmpeg[0].requires_mux);
    assert_eq!(
        with_ffmpeg[0].audio_url.as_deref(),
        Some("https://sf16-ies-music-va.tiktokcdn.com/dash/track.m4a")
    );
    assert!(!with_ffmpeg[1].requires_mux);
    assert_eq!(with_ffmpeg[1].audio_url.as_deref(), music);
}

#[test]
fn fetch_audio_only_to_path_rejects_invalid_and_non_tiktok_sources() {
    let guard = TempDirGuard::new("audio-reject");
    let target = guard.0.join("out.m4a");
    let bad_videos = vec![
        "https://evil.example/video.mp4".to_string(),
        "https://v16-webapp-prime.tiktok.com/stream/playlist.m3u8".to_string(),
    ];
    let err = storage::fetch_audio_only_to_path(
        &bad_videos,
        &[],
        Some("https://evil.example/music.mp3"),
        "https://www.tiktok.com/",
        DEFAULT_UA,
        None,
        &target,
        None,
    )
    .expect_err("non-TikTok and HLS sources must fail");
    assert!(err.contains("MP4") || err.contains("music.playUrl"));
    assert!(!target.exists());
}

#[test]
fn parses_ffmpeg_probe_stderr_and_ffprobe_csv_outputs() {
    let h264_aac_stderr = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'clip.mp4':
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709), 1080x1920
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 128 kb/s
At least one output file must be specified";
    let parsed = ffmpeg::parse_ffmpeg_probe_output(h264_aac_stderr);
    assert_eq!(parsed.video_codec.as_deref(), Some("h264"));
    assert_eq!(parsed.audio_codec.as_deref(), Some("aac"));
    assert!(parsed.is_h264_video());
    assert!(parsed.is_aac_audio());

    let hevc_stderr = "\
Input #0, mov,mp4, from 'clip_2k.mp4':
  Stream #0:0[0x1](und): Video: hevc (Main) (hvc1 / 0x31637668), yuv420p(tv), 1440x2560
  Stream #0:1[0x2](und): Audio: mp3, 44100 Hz, stereo, fltp, 192 kb/s";
    let hevc = ffmpeg::parse_ffmpeg_probe_output(hevc_stderr);
    assert_eq!(hevc.video_codec.as_deref(), Some("hevc"));
    assert_eq!(hevc.audio_codec.as_deref(), Some("mp3"));
    assert!(!hevc.is_h264_video());
    assert!(!hevc.is_aac_audio());

    let av1_cover_stderr = "\
  Stream #0:0: Video: mjpeg, yuvj420p, 1080x1920 (attached pic)
  Stream #0:1[0x1]: Video: av1 (libdav1d) (av01 / 0x31307661), yuv420p, 1080x1920";
    let av1 = ffmpeg::parse_ffmpeg_probe_output(av1_cover_stderr);
    assert_eq!(av1.video_codec.as_deref(), Some("av1"));
    assert!(!av1.has_audio());

    let csv = ffmpeg::parse_ffprobe_csv_output("hevc,video\naac,audio\n");
    assert_eq!(csv.video_codec.as_deref(), Some("hevc"));
    assert_eq!(csv.audio_codec.as_deref(), Some("aac"));
    assert!(!csv.is_h264_video());
    assert!(csv.is_aac_audio());
}

#[test]
fn builds_finalize_mp4_args_for_copy_and_adaptive_h264_transcode_modes() {
    let to_strs = |args: Vec<std::ffi::OsString>| -> Vec<String> {
        args.into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    let video = Path::new("in.mp4");
    let audio = Path::new("in_audio.m4a");

    let args = ffmpeg::build_finalize_mp4_args_for_mode(
        video,
        None,
        ffmpeg::resolve_finalize_encode_mode(true),
        true,
        true,
    );
    let h264_aac_copy = to_strs(args);
    assert_eq!(
        h264_aac_copy,
        vec![
            "-i",
            "in.mp4",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-c:v",
            "copy",
            "-c:a",
            "copy",
            "-movflags",
            "+faststart",
        ]
    );

    let libx264_aac_args = ffmpeg::build_finalize_mp4_args_for_mode(
        video,
        None,
        ffmpeg::VideoEncodeMode::Libx264,
        true,
        true,
    );
    assert_eq!(
        to_strs(libx264_aac_args),
        vec![
            "-i",
            "in.mp4",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "copy",
            "-movflags",
            "+faststart",
        ]
    );

    let av1_dash_opus_args = ffmpeg::build_finalize_mp4_args_for_mode(
        video,
        Some(audio),
        ffmpeg::VideoEncodeMode::Libx264,
        true,
        false,
    );
    assert_eq!(
        to_strs(av1_dash_opus_args),
        vec![
            "-i",
            "in.mp4",
            "-i",
            "in_audio.m4a",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
        ]
    );

    #[cfg(target_os = "windows")]
    {
        assert_eq!(
            ffmpeg::preferred_transcode_mode_with_latch(false),
            ffmpeg::VideoEncodeMode::MediaFoundation
        );
        assert_eq!(
            ffmpeg::preferred_transcode_mode_with_latch(true),
            ffmpeg::VideoEncodeMode::Libx264
        );
        let mf_args = ffmpeg::build_finalize_mp4_args_for_mode(
            video,
            None,
            ffmpeg::resolve_finalize_encode_mode(false),
            true,
            true,
        );
        assert_eq!(
            to_strs(mf_args),
            vec![
                "-i",
                "in.mp4",
                "-map",
                "0:v:0",
                "-map",
                "0:a:0",
                "-c:v",
                "h264_mf",
                "-rate_control",
                "vbr",
                "-b:v",
                "6000k",
                "-maxrate",
                "9000k",
                "-bufsize",
                "12000k",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "copy",
                "-movflags",
                "+faststart",
            ]
        );
    }

    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            ffmpeg::preferred_transcode_mode_with_latch(false),
            ffmpeg::VideoEncodeMode::VideoToolbox
        );
        assert_eq!(
            ffmpeg::preferred_transcode_mode_with_latch(true),
            ffmpeg::VideoEncodeMode::Libx264
        );
        let vt_args = ffmpeg::build_finalize_mp4_args_for_mode(
            video,
            None,
            ffmpeg::resolve_finalize_encode_mode(false),
            true,
            true,
        );
        assert_eq!(
            to_strs(vt_args),
            vec![
                "-i",
                "in.mp4",
                "-map",
                "0:v:0",
                "-map",
                "0:a:0",
                "-c:v",
                "h264_videotoolbox",
                "-b:v",
                "6000k",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "copy",
                "-movflags",
                "+faststart",
            ]
        );
    }

    #[cfg(target_os = "linux")]
    {
        assert_eq!(
            ffmpeg::preferred_transcode_mode_with_latch(false),
            ffmpeg::VideoEncodeMode::Libx264
        );
        assert_eq!(
            ffmpeg::preferred_transcode_mode_with_latch(true),
            ffmpeg::VideoEncodeMode::Libx264
        );
    }

    let silent_args = ffmpeg::build_finalize_mp4_args_for_mode(
        video,
        None,
        ffmpeg::VideoEncodeMode::Libx264,
        false,
        false,
    );
    let hevc_silent = to_strs(silent_args);
    assert!(hevc_silent.contains(&"-an".to_string()));
    assert!(hevc_silent.contains(&"libx264".to_string()));
    assert!(hevc_silent.contains(&"+faststart".to_string()));
}
