use app_lib::downloader::{
    canonical_post_url, is_safe_http_url, is_tiktok_app_host, is_tiktok_media_url,
    is_tiktok_shortlink, is_valid_download_video_header, sanitize_path_segment, username_from_url,
    video_id_from_url,
};

// ---------------------------------------------------------------------------
// URL safety
// ---------------------------------------------------------------------------

#[test]
fn safe_http_url_accepts_http_and_https() {
    assert!(is_safe_http_url("https://www.tiktok.com/@a/video/1"));
    assert!(is_safe_http_url("http://example.com/x"));
    assert!(is_safe_http_url("  https://tiktok.com  "));
}

#[test]
fn safe_http_url_rejects_injection_and_other_schemes() {
    assert!(!is_safe_http_url("ftp://tiktok.com/x"));
    assert!(!is_safe_http_url("https://tiktok.com/x\nSet-Cookie: a=b"));
    assert!(!is_safe_http_url("https://tiktok.com/x\0y"));
    assert!(!is_safe_http_url("not a url"));
    assert!(!is_safe_http_url("https://"));
    assert!(!is_safe_http_url("https:///example.com/path"));
    assert!(!is_safe_http_url("https://user:password@example.com/path"));
}

#[test]
fn tiktok_app_host_only_first_party() {
    assert!(is_tiktok_app_host("https://www.tiktok.com/@a"));
    assert!(is_tiktok_app_host("https://m.tiktok.com/"));
    assert!(!is_tiktok_app_host("https://evil.com/"));
    assert!(!is_tiktok_app_host("https://tiktok.com.evil.com/"));
    assert!(!is_tiktok_app_host("https://user:pass@tiktok.com/"));
}

// ---------------------------------------------------------------------------
// Media URL allowlist (CDN hosts that may serve video bytes)
// ---------------------------------------------------------------------------

#[test]
fn tiktok_media_url_accepts_cdn_hosts() {
    assert!(is_tiktok_media_url(
        "https://v16m.tiktokcdn.com/video/tos/alisg/x/video.mp4"
    ));
    assert!(is_tiktok_media_url(
        "https://api16-normal-c-useast1a.tiktokv.com/aweme/v1/play/"
    ));
    assert!(is_tiktok_media_url(
        "https://sf16-website-login.neutral.ttwstatic.com/obj/x"
    ));
}

#[test]
fn tiktok_media_url_rejects_foreign_and_lookalike_hosts() {
    assert!(!is_tiktok_media_url("https://evil.com/video.mp4"));
    assert!(!is_tiktok_media_url(
        "https://tiktokcdn.com.evil.com/video.mp4"
    ));
    assert!(!is_tiktok_media_url("https://nottiktokcdn.com/video.mp4"));
    assert!(!is_tiktok_media_url("http://v16m.tiktokcdn.com/video.mp4"));
    assert!(!is_tiktok_media_url(
        "https://user:pw@v16m.tiktokcdn.com/v.mp4"
    ));
}

// ---------------------------------------------------------------------------
// Post URL parsing
// ---------------------------------------------------------------------------

#[test]
fn detects_tiktok_shortlinks() {
    assert!(is_tiktok_shortlink("https://vm.tiktok.com/ZMabc/"));
    assert!(is_tiktok_shortlink("https://www.tiktok.com/t/ZTRabc/"));
    assert!(!is_tiktok_shortlink("https://www.tiktok.com/@a/video/1"));
}

#[test]
fn extracts_video_id_from_post_urls() {
    assert_eq!(
        video_id_from_url("https://www.tiktok.com/@user/video/7234567890123456789"),
        Some("7234567890123456789".to_string())
    );
    assert_eq!(
        video_id_from_url("https://www.tiktok.com/photo/7234567890123456789"),
        Some("7234567890123456789".to_string())
    );
    assert_eq!(
        video_id_from_url("https://www.tiktok.com/x?item_id=7234567890123456789"),
        Some("7234567890123456789".to_string())
    );
    assert_eq!(
        video_id_from_url("7234567890123456789"),
        Some("7234567890123456789".to_string())
    );
}

#[test]
fn rejects_video_id_from_foreign_urls() {
    assert_eq!(video_id_from_url("https://evil.com/video/12345"), None);
    assert_eq!(video_id_from_url("https://example.com/?item_id=123"), None);
    assert_eq!(video_id_from_url(""), None);
}

#[test]
fn extracts_username_from_post_url() {
    assert_eq!(
        username_from_url("https://www.tiktok.com/@someuser/video/123"),
        Some("someuser".to_string())
    );
    assert_eq!(username_from_url("https://evil.com/@user/video/1"), None);
}

#[test]
fn canonical_post_url_builds_expected_shape() {
    let url = canonical_post_url("creator", "7234567890123456789", false);
    assert!(url.contains("/video/7234567890123456789"));
    assert!(url.contains("@creator") || url.contains("creator"));
    let photo = canonical_post_url("creator", "123", true);
    assert!(photo.contains("/photo/123"));
}

// ---------------------------------------------------------------------------
// Path sanitization
// ---------------------------------------------------------------------------

#[test]
fn sanitize_path_segment_strips_unsafe_chars() {
    assert_eq!(sanitize_path_segment("a/b\\c:d*e?.mp4"), "a_b_c_d_e_.mp4");
    assert_eq!(sanitize_path_segment(".."), "");
    assert_eq!(sanitize_path_segment("..."), "");
    assert_eq!(sanitize_path_segment("CON"), "_CON");
}

// ---------------------------------------------------------------------------
// Media header validation
// ---------------------------------------------------------------------------

fn mp4_header() -> Vec<u8> {
    let mut v = vec![0u8; 8];
    v[4..8].copy_from_slice(b"ftyp");
    v
}

#[test]
fn accepts_valid_mp4_and_rejects_html_errors() {
    assert!(is_valid_download_video_header(&mp4_header(), true));
    assert!(!is_valid_download_video_header(
        b"<html>Access Denied</html>",
        true
    ));
    assert!(!is_valid_download_video_header(b"plain text", true));
}

#[test]
fn webm_only_when_allowed() {
    let webm = [0x1a, 0x45, 0xdf, 0xa3, 0x00];
    assert!(is_valid_download_video_header(&webm, true));
    assert!(!is_valid_download_video_header(&webm, false));
}
