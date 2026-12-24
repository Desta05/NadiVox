use crate::models::{
    AppConfig, PlayStat, PlaybackState, QueueEntry, RecordingItem, SongItem, SongbookEntry,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TRENDING_TTL: Duration = Duration::from_secs(15 * 60);

struct StoreInner {
    lan_ip: String,
    queue: Vec<QueueEntry>,
    next_uid: u64,
    playback: PlaybackState,
    config: AppConfig,
    songbook: Vec<SongbookEntry>,
    stats: Vec<PlayStat>,
    recordings: Vec<RecordingItem>,
}

pub struct AppStore {
    data_dir: PathBuf,
    pin: String,
    inner: Mutex<StoreInner>,
    trending_cache: Mutex<HashMap<String, (Instant, Vec<SongItem>)>>,
}

#[derive(serde::Serialize)]
pub struct StateSnapshot {
    pub queue: Vec<QueueEntry>,
    pub playback: PlaybackState,
    pub has_api_key: bool,
    pub default_append_karaoke: bool,
    pub auto_skip_on_error: bool,
}

impl AppStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self::new_with_ip(data_dir, "127.0.0.1".to_string())
    }

    pub fn new_with_ip(data_dir: PathBuf, lan_ip: String) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let config = load_json::<AppConfig>(&data_dir.join("config.json")).unwrap_or_default();
        let songbook = match load_json::<Vec<SongbookEntry>>(&data_dir.join("songbook.json")) {
            Some(list) if !list.is_empty() => list,
            _ => {
                let seeded = default_songbook();
                save_json(&data_dir.join("songbook.json"), &seeded);
                seeded
            }
        };
        let stats = load_json::<Vec<PlayStat>>(&data_dir.join("stats.json")).unwrap_or_default();
        let recordings =
            load_json::<Vec<RecordingItem>>(&data_dir.join("recordings.json")).unwrap_or_default();
        let _ = fs::create_dir_all(data_dir.join("recordings"));
        let pin = generate_pin();
        let clean_ip = normalize_ip(&lan_ip);

        Self {
            data_dir,
            pin,
            inner: Mutex::new(StoreInner {
                lan_ip: clean_ip,
                queue: Vec::new(),
                next_uid: 1,
                playback: PlaybackState::default(),
                config,
                songbook,
                stats,
                recordings,
            }),
            trending_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    pub fn lan_ip(&self) -> String {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.lan_ip.clone()
    }

    pub fn update_lan_ip(&self, ip: String) {
        let clean = normalize_ip(&ip);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.lan_ip != clean {
            inner.lan_ip = clean;
            inner.playback.version += 1;
        }
    }

    pub fn remote_url(&self, port: u16) -> String {
        let ip = self.lan_ip();
        format!("http://{}:{}/remote?pin={}", ip, port, self.pin)
    }

    pub fn get_cached_trending(&self, cat_id: &str) -> Option<Vec<SongItem>> {
        let cache = self.trending_cache.lock().unwrap_or_else(|e| e.into_inner());
        let (ts, items) = cache.get(cat_id)?;
        if ts.elapsed() < TRENDING_TTL {
            Some(items.clone())
        } else {
            None
        }
    }

    pub fn set_cached_trending(&self, cat_id: &str, items: Vec<SongItem>) {
        if items.is_empty() {
            return;
        }
        let mut cache = self.trending_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(cat_id.to_string(), (Instant::now(), items));
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        StateSnapshot {
            queue: inner.queue.clone(),
            playback: inner.playback.clone(),
            has_api_key: !inner.config.youtube_api_key.trim().is_empty(),
            default_append_karaoke: inner.config.default_append_karaoke,
            auto_skip_on_error: inner.config.auto_skip_on_error,
        }
    }

    pub fn config(&self) -> AppConfig {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.config.clone()
    }

    pub fn update_config(
        &self,
        youtube_api_key: Option<String>,
        default_append_karaoke: Option<bool>,
        auto_skip_on_error: Option<bool>,
    ) -> AppConfig {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = youtube_api_key {
            inner.config.youtube_api_key = key.trim().to_string();
        }
        if let Some(append) = default_append_karaoke {
            inner.config.default_append_karaoke = append;
        }
        if let Some(auto_skip) = auto_skip_on_error {
            inner.config.auto_skip_on_error = auto_skip;
        }
        inner.playback.version += 1;
        let cfg = inner.config.clone();
        save_json(&self.data_dir.join("config.json"), &cfg);
        cfg
    }

    pub fn songbook(&self) -> Vec<SongbookEntry> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.songbook.clone()
    }

    pub fn add_songbook_entry(&self, entry: SongbookEntry) -> Vec<SongbookEntry> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.songbook.insert(0, entry);
        save_json(&self.data_dir.join("songbook.json"), &inner.songbook);
        inner.songbook.clone()
    }

    pub fn remove_songbook_entry(&self, index: usize) -> Vec<SongbookEntry> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if index < inner.songbook.len() {
            inner.songbook.remove(index);
            save_json(&self.data_dir.join("songbook.json"), &inner.songbook);
        }
        inner.songbook.clone()
    }

    pub fn top_stats(&self) -> Vec<PlayStat> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = inner.stats.clone();
        list.sort_by(|a, b| b.play_count.cmp(&a.play_count));
        list.truncate(50);
        list
    }

    pub fn recordings_dir(&self) -> PathBuf {
        let dir = self.data_dir.join("recordings");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn recordings(&self) -> Vec<RecordingItem> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = inner.recordings.clone();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    pub fn recording_file_path(&self, id: &str) -> Option<(RecordingItem, PathBuf)> {
        if !is_safe_recording_id(id) {
            return None;
        }
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let item = inner.recordings.iter().find(|r| r.id == id)?.clone();
        drop(inner);
        let path = self.data_dir.join("recordings").join(&item.file_name);
        if path.is_file() {
            Some((item, path))
        } else {
            None
        }
    }

    pub fn add_recording(&self, item: RecordingItem) -> RecordingItem {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.recordings.insert(0, item.clone());
        save_json(&self.data_dir.join("recordings.json"), &inner.recordings);
        item
    }

    pub fn rename_recording(&self, id: &str, title: String) -> Option<RecordingItem> {
        let clean = title.trim();
        if clean.is_empty() || !is_safe_recording_id(id) {
            return None;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let item = inner.recordings.iter_mut().find(|r| r.id == id)?;
        item.title = clean.chars().take(80).collect();
        let updated = item.clone();
        save_json(&self.data_dir.join("recordings.json"), &inner.recordings);
        Some(updated)
    }

    pub fn delete_recording(&self, id: &str) -> bool {
        if !is_safe_recording_id(id) {
            return false;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = inner.recordings.iter().position(|r| r.id == id) else {
            return false;
        };
        let removed = inner.recordings.remove(pos);
        save_json(&self.data_dir.join("recordings.json"), &inner.recordings);
        drop(inner);
        let _ = fs::remove_file(self.data_dir.join("recordings").join(removed.file_name));
        true
    }

    pub fn add_to_queue(&self, song: SongItem, added_by: String, play_now: bool) -> QueueEntry {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let uid = inner.next_uid;
        inner.next_uid += 1;

        let entry = QueueEntry {
            uid,
            song: song.clone(),
            added_by: if added_by.trim().is_empty() {
                "Host".to_string()
            } else {
                added_by.trim().chars().take(24).collect()
            },
        };

        let should_autoplay = play_now || inner.playback.current_uid.is_none();

        if play_now {
            if let Some(cur_uid) = inner.playback.current_uid {
                if let Some(pos) = inner.queue.iter().position(|q| q.uid == cur_uid) {
                    inner.queue.insert(pos + 1, entry.clone());
                } else {
                    inner.queue.insert(0, entry.clone());
                }
            } else {
                inner.queue.insert(0, entry.clone());
            }
            inner.playback.current_uid = Some(uid);
            inner.playback.status = "playing".to_string();
            inner.playback.position_sec = 0.0;
            inner.playback.duration_sec = 0.0;
            record_play_inner(&mut inner.stats, &song);
            save_json(&self.data_dir.join("stats.json"), &inner.stats);
        } else {
            inner.queue.push(entry.clone());
            if should_autoplay {
                inner.playback.current_uid = Some(uid);
                inner.playback.status = "playing".to_string();
                inner.playback.position_sec = 0.0;
                inner.playback.duration_sec = 0.0;
                record_play_inner(&mut inner.stats, &song);
                save_json(&self.data_dir.join("stats.json"), &inner.stats);
            }
        }

        inner.playback.version += 1;
        entry
    }

    pub fn remove_from_queue(&self, uid: u64) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = inner.queue.iter().position(|q| q.uid == uid) else {
            return false;
        };
        inner.queue.remove(pos);

        if inner.playback.current_uid == Some(uid) {
            if pos < inner.queue.len() {
                let next_song = inner.queue[pos].song.clone();
                inner.playback.current_uid = Some(inner.queue[pos].uid);
                inner.playback.status = "playing".to_string();
                record_play_inner(&mut inner.stats, &next_song);
                save_json(&self.data_dir.join("stats.json"), &inner.stats);
            } else {
                inner.playback.current_uid = None;
                inner.playback.status = "idle".to_string();
            }
            inner.playback.position_sec = 0.0;
            inner.playback.duration_sec = 0.0;
        }
        inner.playback.version += 1;
        true
    }

    pub fn prioritize_in_queue(&self, uid: u64) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.playback.current_uid == Some(uid) {
            return false;
        }
        let Some(from_idx) = inner.queue.iter().position(|q| q.uid == uid) else {
            return false;
        };
        let item = inner.queue.remove(from_idx);
        let insert_idx = inner
            .playback
            .current_uid
            .and_then(|cur| inner.queue.iter().position(|q| q.uid == cur).map(|i| i + 1))
            .unwrap_or(0)
            .min(inner.queue.len());
        inner.queue.insert(insert_idx, item);
        inner.playback.version += 1;
        true
    }

    pub fn play_uid(&self, uid: u64) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(song) = inner.queue.iter().find(|q| q.uid == uid).map(|q| q.song.clone()) else {
            return false;
        };
        inner.playback.current_uid = Some(uid);
        inner.playback.status = "playing".to_string();
        inner.playback.position_sec = 0.0;
        inner.playback.duration_sec = 0.0;
        inner.playback.pending_cmd_id += 1;
        inner.playback.pending_cmd = Some("play".to_string());
        inner.playback.version += 1;
        record_play_inner(&mut inner.stats, &song);
        save_json(&self.data_dir.join("stats.json"), &inner.stats);
        true
    }

    pub fn prev_track(&self) -> Option<QueueEntry> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.queue.is_empty() {
            return None;
        }
        let cur_pos = inner
            .playback
            .current_uid
            .and_then(|cur| inner.queue.iter().position(|q| q.uid == cur));

        let target_pos = match cur_pos {
            Some(0) => {
                // Restart current track if already at the beginning
                let entry = inner.queue[0].clone();
                inner.playback.position_sec = 0.0;
                inner.playback.status = "playing".to_string();
                inner.playback.pending_cmd_id += 1;
                inner.playback.pending_cmd = Some("replay".to_string());
                inner.playback.version += 1;
                return Some(entry);
            }
            Some(i) => i - 1,
            None => 0,
        };

        let entry = inner.queue[target_pos].clone();
        inner.playback.current_uid = Some(entry.uid);
        inner.playback.status = "playing".to_string();
        inner.playback.position_sec = 0.0;
        inner.playback.duration_sec = 0.0;
        inner.playback.pending_cmd_id += 1;
        inner.playback.pending_cmd = Some("play".to_string());
        inner.playback.version += 1;
        record_play_inner(&mut inner.stats, &entry.song);
        save_json(&self.data_dir.join("stats.json"), &inner.stats);
        Some(entry)
    }

    pub fn next_track(&self) -> Option<QueueEntry> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let next_pos = match inner.playback.current_uid {
            Some(cur) => inner
                .queue
                .iter()
                .position(|q| q.uid == cur)
                .map(|i| i + 1)
                .unwrap_or(0),
            None => 0,
        };

        if next_pos < inner.queue.len() {
            let entry = inner.queue[next_pos].clone();
            inner.playback.current_uid = Some(entry.uid);
            inner.playback.status = "playing".to_string();
            inner.playback.position_sec = 0.0;
            inner.playback.duration_sec = 0.0;
            inner.playback.pending_cmd_id += 1;
            inner.playback.pending_cmd = Some("play".to_string());
            inner.playback.version += 1;
            record_play_inner(&mut inner.stats, &entry.song);
            save_json(&self.data_dir.join("stats.json"), &inner.stats);
            Some(entry)
        } else {
            inner.playback.current_uid = None;
            inner.playback.status = "idle".to_string();
            inner.playback.position_sec = 0.0;
            inner.playback.duration_sec = 0.0;
            inner.playback.version += 1;
            None
        }
    }

    pub fn clear_queue(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.queue.clear();
        inner.playback.current_uid = None;
        inner.playback.status = "idle".to_string();
        inner.playback.position_sec = 0.0;
        inner.playback.duration_sec = 0.0;
        inner.playback.pending_cmd_id += 1;
        inner.playback.pending_cmd = Some("stop".to_string());
        inner.playback.version += 1;
    }

    pub fn apply_control(&self, action: &str, value: Option<f64>) -> Result<PlaybackState, String> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match action {
            "play" => {
                if inner.playback.current_uid.is_none() && !inner.queue.is_empty() {
                    let first = inner.queue[0].clone();
                    inner.playback.current_uid = Some(first.uid);
                    record_play_inner(&mut inner.stats, &first.song);
                    save_json(&self.data_dir.join("stats.json"), &inner.stats);
                }
                inner.playback.status = "playing".to_string();
                inner.playback.pending_cmd_id += 1;
                inner.playback.pending_cmd = Some("play".to_string());
            }
            "pause" => {
                inner.playback.status = "paused".to_string();
                inner.playback.pending_cmd_id += 1;
                inner.playback.pending_cmd = Some("pause".to_string());
            }
            "toggle" => {
                let is_playing = inner.playback.status == "playing";
                inner.playback.status = if is_playing {
                    "paused".to_string()
                } else {
                    "playing".to_string()
                };
                inner.playback.pending_cmd_id += 1;
                inner.playback.pending_cmd = Some(if is_playing {
                    "pause".to_string()
                } else {
                    "play".to_string()
                });
            }
            "replay" => {
                inner.playback.position_sec = 0.0;
                inner.playback.status = "playing".to_string();
                inner.playback.pending_cmd_id += 1;
                inner.playback.pending_cmd = Some("replay".to_string());
            }
            "repeat" => {
                inner.playback.repeat_one = match value {
                    Some(v) => v != 0.0,
                    None => !inner.playback.repeat_one,
                };
            }
            "volume" => {
                let v = value
                    .unwrap_or(inner.playback.volume as f64)
                    .round()
                    .clamp(0.0, 100.0) as u8;
                inner.playback.volume = v;
            }
            "speed" => {
                let s = value.unwrap_or(inner.playback.speed as f64).clamp(0.5, 2.0) as f32;
                inner.playback.speed = s;
            }
            "mute" => {
                inner.playback.muted = match value {
                    Some(v) => v != 0.0,
                    None => !inner.playback.muted,
                };
            }
            "seek" => {
                if let Some(sec) = value {
                    let clamped = sec.max(0.0);
                    inner.playback.position_sec = clamped;
                    inner.playback.pending_cmd_id += 1;
                    inner.playback.pending_cmd = Some(format!("seek:{:.1}", clamped));
                }
            }
            "prev" => {
                drop(inner);
                self.prev_track();
                return Ok(self.snapshot().playback);
            }
            "next" => {
                drop(inner);
                self.next_track();
                return Ok(self.snapshot().playback);
            }
            _ => return Err(format!("Aksi kontrol tidak dikenal: {}", action)),
        }
        inner.playback.version += 1;
        Ok(inner.playback.clone())
    }

    pub fn report_player(
        &self,
        status: Option<String>,
        position_sec: Option<f64>,
        duration_sec: Option<f64>,
        current_uid: Option<u64>,
        ended: bool,
    ) -> PlaybackState {
        if ended {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let is_current = current_uid.is_some() && inner.playback.current_uid == current_uid;
            if is_current && inner.playback.repeat_one {
                inner.playback.position_sec = 0.0;
                inner.playback.status = "playing".to_string();
                inner.playback.pending_cmd_id += 1;
                inner.playback.pending_cmd = Some("replay".to_string());
                inner.playback.version += 1;
                return inner.playback.clone();
            }
            drop(inner);
            if is_current {
                self.next_track();
            }
            return self.snapshot().playback;
        }

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = status {
            if inner.playback.current_uid == current_uid {
                inner.playback.status = st;
            }
        }
        if let Some(pos) = position_sec {
            inner.playback.position_sec = pos.max(0.0);
        }
        if let Some(dur) = duration_sec {
            inner.playback.duration_sec = dur.max(0.0);
        }
        inner.playback.clone()
    }
}

fn is_safe_recording_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn normalize_ip(ip: &str) -> String {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        "127.0.0.1".to_string()
    } else {
        trimmed.to_string()
    }
}

fn record_play_inner(stats: &mut Vec<PlayStat>, song: &SongItem) {
    if let Some(existing) = stats.iter_mut().find(|s| s.id == song.id) {
        existing.play_count += 1;
        existing.title = song.title.clone();
        existing.channel = song.channel.clone();
    } else {
        stats.push(PlayStat {
            id: song.id.clone(),
            title: song.title.clone(),
            channel: song.channel.clone(),
            play_count: 1,
        });
    }
}

fn generate_pin() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1234);
    format!("{:04}", (nanos % 9000) + 1000)
}

fn load_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_json<T: serde::Serialize>(path: &Path, data: &T) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, &json).is_ok() {
            let _ = fs::rename(&tmp, path);
        } else {
            let _ = fs::write(path, json);
        }
    }
}

fn default_songbook() -> Vec<SongbookEntry> {
    let seeds = [
        ("Pop Indonesia", "Tulus", "Hati-Hati di Jalan", Some("Nada Cowok")),
        ("Pop Indonesia", "Mahalini", "Sisa Rasa", Some("Nada Cewek")),
        ("Pop Indonesia", "Lyodra", "Sang Dewi", Some("Nada Cewek")),
        ("Pop Indonesia", "Rizky Febian & Mahalini", "Bermuara", Some("Duet")),
        ("Pop Indonesia", "Bernadya", "Untungnya, Hidup Harus Tetap Berjalan", Some("Nada Cewek")),
        ("Pop Indonesia", "Salma Salsabil", "Menghargai Kata Rindu", Some("Nada Cewek")),
        ("Pop Indonesia", "Judika", "Cinta Karena Cinta", Some("Nada Cowok")),
        ("Pop Indonesia", "Sheila On 7", "Dan", Some("Nada Cowok")),
        ("Pop Indonesia", "Dewa 19", "Kangen", Some("Nada Cowok")),
        ("Pop Indonesia", "Noah", "Separuh Aku", Some("Nada Cowok")),
        ("Dangdut / Koplo", "Denny Caknan", "Los Dol", Some("Koplo")),
        ("Dangdut / Koplo", "Denny Caknan & Happy Asmara", "Satru", Some("Duet")),
        ("Dangdut / Koplo", "Guyon Waton", "Korban Janji", Some("Koplo")),
        ("Dangdut / Koplo", "Rhoma Irama", "Begadang", Some("Dangdut")),
        ("Nostalgia", "Chrisye", "Kala Cinta Menggoda", Some("Nostalgia")),
        ("Nostalgia", "Iwan Fals", "Bento", Some("Nostalgia")),
        ("Nostalgia", "Peterpan", "Bintang di Surga", Some("Nostalgia")),
        ("Barat", "Queen", "Bohemian Rhapsody", Some("Rock")),
        ("Barat", "Bruno Mars", "Just The Way You Are", Some("Pop")),
        ("Barat", "Adele", "Someone Like You", Some("Nada Cewek")),
    ];

    seeds
        .into_iter()
        .map(|(cat, artist, title, hint)| SongbookEntry {
            id: None,
            artist: artist.to_string(),
            title: title.to_string(),
            category: cat.to_string(),
            key_hint: hint.map(|s| s.to_string()),
        })
        .collect()
}
