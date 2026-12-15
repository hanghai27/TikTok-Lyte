use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaFormat {
    pub id: String,
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    #[serde(default)]
    pub codecs: String,
    pub ext: String,
    #[serde(default)]
    pub requires_mux: bool,
    pub video_url: String,
    #[serde(default)]
    pub audio_url: Option<String>,
    #[serde(default)]
    pub fallback_urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashTrack {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub codecs: String,
    pub is_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    pub index: usize,
    pub kind: String,
    pub thumbnail_url: Option<String>,
    pub formats: Vec<MediaFormat>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectedPost {
    pub video_id: String,
    pub username: String,
    pub display_name: String,
    pub post_url: String,
    pub created_at: String,
    pub caption: String,
    #[serde(default)]
    pub music_title: Option<String>,
    #[serde(default)]
    pub music_author: Option<String>,
    #[serde(default)]
    pub music_url: Option<String>,
    #[serde(default)]
    pub ffmpeg_available: bool,
    pub items: Vec<MediaItem>,
}

impl InspectedPost {
    /// Post with caller-supplied metadata; extractors populate media items afterwards.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_metadata(
        video_id: String,
        username: String,
        display_name: String,
        post_url: String,
        created_at: String,
        caption: String,
        music_title: Option<String>,
        music_author: Option<String>,
        music_url: Option<String>,
    ) -> Self {
        Self {
            video_id,
            username,
            display_name,
            post_url,
            created_at,
            caption,
            music_title,
            music_author,
            music_url,
            ffmpeg_available: super::ffmpeg_available(),
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadOutcome {
    pub saved_paths: Vec<String>,
    pub caption_path: Option<String>,
    pub metadata_path: Option<String>,
    pub subfolder: Option<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloaderContext {
    pub url: String,
    pub payload_json: Option<String>,
    #[serde(default)]
    pub item_index: Option<usize>,
    #[serde(default)]
    pub item_hint: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
}

pub type PendingDownloadOpen = DownloaderContext;

#[derive(Default)]
pub struct DownloaderProbeState {
    pub pending_open: Mutex<Option<DownloaderContext>>,
    pub pending_probes: Mutex<HashMap<String, oneshot::Sender<String>>>,
}

impl DownloaderProbeState {
    pub fn set_pending_open(&self, open: Option<DownloaderContext>) {
        let mut slot = self.pending_open.lock().unwrap_or_else(|e| e.into_inner());
        *slot = open;
    }

    pub fn take_pending_open(&self) -> Option<DownloaderContext> {
        self.pending_open
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    pub fn register_probe(&self, request_id: String, tx: oneshot::Sender<String>) {
        let mut map = self
            .pending_probes
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(request_id, tx);
    }

    pub fn resolve_probe(&self, request_id: &str, payload: String) -> bool {
        let sender = self
            .pending_probes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(request_id);
        match sender {
            Some(tx) => tx.send(payload).is_ok(),
            None => false,
        }
    }

    pub fn cancel_probe(&self, request_id: &str) {
        self.pending_probes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(request_id);
    }
}

/// RAII guard that removes a pending live-probe entry if the caller times out or drops early.
pub struct ProbeCancelGuard<'a> {
    probe_state: &'a DownloaderProbeState,
    request_id: String,
}

impl<'a> ProbeCancelGuard<'a> {
    pub fn new(probe_state: &'a DownloaderProbeState, request_id: String) -> Self {
        Self {
            probe_state,
            request_id,
        }
    }
}

impl Drop for ProbeCancelGuard<'_> {
    fn drop(&mut self) {
        self.probe_state.cancel_probe(&self.request_id);
    }
}
