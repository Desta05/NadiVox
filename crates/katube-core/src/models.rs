use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SongItem {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
    pub duration: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueEntry {
    pub uid: u64,
    pub song: SongItem,
    pub added_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackState {
    pub current_uid: Option<u64>,
    pub status: String,
    pub volume: u8,
    pub speed: f32,
    pub muted: bool,
    #[serde(default)]
    pub repeat_one: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub version: u64,
    #[serde(default)]
    pub pending_cmd_id: u64,
    #[serde(default)]
    pub pending_cmd: Option<String>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            current_uid: None,
            status: "idle".to_string(),
            volume: 85,
            speed: 1.0,
            muted: false,
            repeat_one: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            version: 1,
            pending_cmd_id: 0,
            pending_cmd: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub youtube_api_key: String,
    pub default_append_karaoke: bool,
    #[serde(default = "default_true")]
    pub auto_skip_on_error: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            youtube_api_key: String::new(),
            default_append_karaoke: true,
            auto_skip_on_error: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongbookEntry {
    #[serde(default)]
    pub id: Option<String>,
    pub artist: String,
    pub title: String,
    pub category: String,
    #[serde(default)]
    pub key_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayStat {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub play_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingItem {
    pub id: String,
    pub title: String,
    pub song_title: String,
    pub mode: String,      // "mic" | "mix"
    pub preset: String,    // "karaoke" | "studio" | "natural"
    pub duration_sec: f64,
    pub size_bytes: u64,
    pub created_at: u64,
    pub file_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    pub port: u16,
    pub pin: String,
    pub local_url: String,
    pub remote_url: String,
    pub lan_ip: String,
}

pub fn youtube_thumbnail(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", id)
}

fn is_valid_yt_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn strip_id_candidate(s: &str) -> Option<String> {
    let candidate: String = s
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if is_valid_yt_id(&candidate) {
        Some(candidate)
    } else {
        None
    }
}

/// Extract an 11-character YouTube video ID from a raw ID or common YouTube URL formats.
pub fn extract_youtube_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if is_valid_yt_id(trimmed) {
        return Some(trimmed.to_string());
    }

    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);

    let lower = without_scheme.to_ascii_lowercase();

    if let Some(idx) = lower.find("youtu.be/") {
        let rest = &without_scheme[idx + "youtu.be/".len()..];
        if let Some(id) = strip_id_candidate(rest) {
            return Some(id);
        }
    }

    let is_yt_host = lower.starts_with("youtube.com/")
        || lower.starts_with("www.youtube.com/")
        || lower.starts_with("m.youtube.com/")
        || lower.starts_with("music.youtube.com/")
        || lower.starts_with("www.youtube-nocookie.com/")
        || lower.starts_with("youtube-nocookie.com/");

    if is_yt_host {
        if let Some(q_idx) = without_scheme.find('?') {
            let query = &without_scheme[q_idx + 1..];
            let query = query.split('#').next().unwrap_or(query);
            for part in query.split('&') {
                if let Some(val) = part.strip_prefix("v=") {
                    if let Some(id) = strip_id_candidate(val) {
                        return Some(id);
                    }
                }
            }
        }

        for prefix in ["/embed/", "/shorts/", "/live/", "/v/"] {
            if let Some(idx) = lower.find(prefix) {
                let rest = &without_scheme[idx + prefix.len()..];
                if let Some(id) = strip_id_candidate(rest) {
                    return Some(id);
                }
            }
        }
    }

    None
}
