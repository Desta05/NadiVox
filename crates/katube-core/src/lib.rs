pub mod audio;
pub mod models;
pub mod server;
pub mod store;
pub mod youtube;

use models::{RecordingItem, ServerInfo};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use store::AppStore;

static SERVER_INFO: OnceLock<ServerInfo> = OnceLock::new();
static APP_STORE: OnceLock<Arc<AppStore>> = OnceLock::new();

/// Start the embedded HTTP server once (idempotent for Android Activity recreation).
pub fn start_embedded_server(
    data_dir: PathBuf,
    lan_ip: String,
    port: u16,
) -> Result<ServerInfo, String> {
    if let Some(existing) = SERVER_INFO.get() {
        update_lan_ip(lan_ip);
        let mut live = existing.clone();
        live.remote_url = get_remote_url().unwrap_or(live.remote_url);
        if let Some(store) = APP_STORE.get() {
            live.lan_ip = store.lan_ip();
        }
        return Ok(live);
    }

    let clean_ip = if lan_ip.trim().is_empty() {
        "127.0.0.1".to_string()
    } else {
        lan_ip.trim().to_string()
    };

    let store = Arc::new(AppStore::new_with_ip(data_dir, clean_ip.clone()));
    let info = ServerInfo {
        port,
        pin: store.pin().to_string(),
        local_url: format!("http://127.0.0.1:{}/", port),
        remote_url: store.remote_url(port),
        lan_ip: clean_ip,
    };

    server::start_http_server(Arc::clone(&store), info.clone())?;
    let _ = APP_STORE.set(store);
    let _ = SERVER_INFO.set(info.clone());
    Ok(info)
}

pub fn update_lan_ip(ip: String) {
    if let Some(store) = APP_STORE.get() {
        store.update_lan_ip(ip);
    }
}

pub fn get_remote_url() -> Option<String> {
    let info = SERVER_INFO.get()?;
    let store = APP_STORE.get()?;
    Some(store.remote_url(info.port))
}

pub fn get_server_info() -> Option<ServerInfo> {
    let mut info = SERVER_INFO.get()?.clone();
    if let Some(store) = APP_STORE.get() {
        info.lan_ip = store.lan_ip();
        info.remote_url = store.remote_url(info.port);
    }
    Some(info)
}

pub fn finalize_recording(
    raw_pcm_path: PathBuf,
    song_title: String,
    mode: String,
    preset: String,
) -> Result<RecordingItem, String> {
    let store = APP_STORE
        .get()
        .ok_or_else(|| "Server Katube belum dijalankan".to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let id = format!("rec_{}", now.as_millis());
    let file_name = format!("{}.wav", id);
    let out_wav_path = store.recordings_dir().join(&file_name);

    let clean_preset = match preset.trim().to_ascii_lowercase().as_str() {
        "natural" => "natural",
        "studio" => "studio",
        _ => "karaoke",
    }
    .to_string();
    let clean_mode = if mode.trim().eq_ignore_ascii_case("mix") {
        "mix"
    } else {
        "mic"
    }
    .to_string();

    let processed = audio::process_pcm_to_wav(&raw_pcm_path, &out_wav_path, &clean_preset);
    let _ = fs::remove_file(&raw_pcm_path);
    let processed = processed?;

    let clean_song = song_title.trim();
    let title = if clean_song.is_empty() {
        format!("Rekaman {}", now.as_secs() % 100_000)
    } else {
        clean_song.chars().take(72).collect()
    };

    let item = RecordingItem {
        id,
        title: title.clone(),
        song_title: if clean_song.is_empty() {
            "Karaoke".to_string()
        } else {
            clean_song.to_string()
        },
        mode: clean_mode,
        preset: clean_preset,
        duration_sec: processed.duration_sec,
        size_bytes: processed.size_bytes,
        created_at: now.as_secs(),
        file_name,
    };

    Ok(store.add_recording(item))
}

pub fn get_recording_file_path(id: &str) -> Option<(RecordingItem, PathBuf)> {
    APP_STORE.get()?.recording_file_path(id)
}

#[cfg(test)]
mod tests {
    use super::audio::{process_pcm_to_wav, SAMPLE_RATE};
    use super::models::{
        extract_youtube_id, youtube_thumbnail, RecordingItem, SongItem, SongbookEntry,
    };
    use super::server::{
        parse_byte_range, percent_decode, query_param, render_qr_svg, split_path_query,
    };
    use super::store::AppStore;
    use super::youtube::{decode_html_entities, find_trending_category, trending_categories};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("katube-rust-{}-{}", label, nanos));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn sample_song(id: &str, title: &str) -> SongItem {
        SongItem {
            id: id.to_string(),
            title: title.to_string(),
            channel: "Channel Test".to_string(),
            thumbnail: youtube_thumbnail(id),
            duration: None,
            source: "test".to_string(),
        }
    }

    #[test]
    fn test_extract_youtube_id_variants() {
        assert_eq!(extract_youtube_id("dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(
            extract_youtube_id("https://youtu.be/dQw4w9WgXcQ?t=42").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RD").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_id("https://m.youtube.com/watch?feature=share&v=dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_id("https://music.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_id("https://www.youtube.com/embed/dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_id("https://www.youtube.com/shorts/dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(extract_youtube_id("not a valid youtube id"), None);
        assert_eq!(extract_youtube_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
    }

    #[test]
    fn test_queue_lifecycle() {
        let dir = temp_dir("queue");
        let store = AppStore::new(dir.clone());

        let a = store.add_to_queue(sample_song("aaaaaaaaaaa", "Lagu A"), "Host".into(), false);
        let b = store.add_to_queue(sample_song("bbbbbbbbbbb", "Lagu B"), "Remote".into(), false);
        let c = store.add_to_queue(sample_song("ccccccccccc", "Lagu C"), "Remote".into(), false);

        assert_eq!(store.snapshot().playback.current_uid, Some(a.uid));
        assert!(store.prioritize_in_queue(c.uid));

        let order: Vec<u64> = store.snapshot().queue.into_iter().map(|q| q.uid).collect();
        assert_eq!(order, vec![a.uid, c.uid, b.uid]);

        let next = store.next_track().unwrap();
        assert_eq!(next.uid, c.uid);

        assert!(store.remove_from_queue(b.uid));
        assert_eq!(store.snapshot().queue.len(), 2);

        store.clear_queue();
        assert!(store.snapshot().queue.is_empty());
        assert_eq!(store.snapshot().playback.status, "idle");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_prev_replay_and_repeat_one() {
        let dir = temp_dir("repeat");
        let store = AppStore::new(dir.clone());

        let a = store.add_to_queue(sample_song("aaaaaaaaaaa", "Lagu A"), "Host".into(), false);
        let b = store.add_to_queue(sample_song("bbbbbbbbbbb", "Lagu B"), "Host".into(), false);

        let p0 = store.prev_track().unwrap();
        assert_eq!(p0.uid, a.uid);
        assert_eq!(store.snapshot().playback.pending_cmd.as_deref(), Some("replay"));

        let _ = store.next_track().unwrap();
        assert_eq!(store.snapshot().playback.current_uid, Some(b.uid));
        let back = store.prev_track().unwrap();
        assert_eq!(back.uid, a.uid);

        let pb = store.apply_control("repeat", Some(1.0)).unwrap();
        assert!(pb.repeat_one);
        let after = store.report_player(None, None, None, Some(a.uid), true);
        assert_eq!(after.current_uid, Some(a.uid));
        assert_eq!(after.pending_cmd.as_deref(), Some("replay"));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_songbook_persistence_and_remove() {
        let dir = temp_dir("songbook");
        let initial_len;
        {
            let store = AppStore::new(dir.clone());
            initial_len = store.songbook().len();
            assert!(initial_len > 0);
            store.add_songbook_entry(SongbookEntry {
                id: Some("dQw4w9WgXcQ".into()),
                artist: "Artis Kustom".into(),
                title: "Lagu Kustom".into(),
                category: "Kustom".into(),
                key_hint: Some("Duet".into()),
            });
        }

        let reloaded = AppStore::new(dir.clone());
        assert_eq!(reloaded.songbook()[0].title, "Lagu Kustom");
        assert_eq!(reloaded.songbook().len(), initial_len + 1);

        let after_rm = reloaded.remove_songbook_entry(0);
        assert_eq!(after_rm.len(), initial_len);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_audio_dsp_presets() {
        let dir = temp_dir("dsp");
        let pcm_path = dir.join("test.pcm");
        let total_samples = (SAMPLE_RATE / 2) as usize; // 0.5s sine wave
        let mut raw = Vec::with_capacity(total_samples * 2);
        for i in 0..total_samples {
            let t = i as f32 / SAMPLE_RATE as f32;
            let sample = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.35 * 32767.0) as i16;
            raw.extend_from_slice(&sample.to_le_bytes());
        }
        fs::write(&pcm_path, &raw).unwrap();

        for preset in ["natural", "studio", "karaoke"] {
            let wav_path = dir.join(format!("out_{}.wav", preset));
            let res = process_pcm_to_wav(&pcm_path, &wav_path, preset).unwrap();
            assert!((res.duration_sec - 0.5).abs() < 0.01);
            assert_eq!(res.size_bytes, 44 + (total_samples as u64 * 2));
            let wav_bytes = fs::read(&wav_path).unwrap();
            assert_eq!(&wav_bytes[0..4], b"RIFF");
            assert_eq!(&wav_bytes[8..12], b"WAVE");
            assert!(res.peak_db > -6.0 && res.peak_db <= 0.0);
        }

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_recordings_store_crud() {
        let dir = temp_dir("rec-crud");
        let store = AppStore::new(dir.clone());
        let file_name = "rec_12345.wav".to_string();
        let wav_path = store.recordings_dir().join(&file_name);
        fs::write(&wav_path, b"RIFFtest").unwrap();

        let item = store.add_recording(RecordingItem {
            id: "rec_12345".into(),
            title: "Tes Lagu".into(),
            song_title: "Tes Lagu".into(),
            mode: "mic".into(),
            preset: "karaoke".into(),
            duration_sec: 12.5,
            size_bytes: 8,
            created_at: 100,
            file_name,
        });
        assert_eq!(store.recordings().len(), 1);
        assert!(store.recording_file_path(&item.id).is_some());
        assert!(store.recording_file_path("../evil").is_none());

        let renamed = store.rename_recording(&item.id, "Judul Baru".into()).unwrap();
        assert_eq!(renamed.title, "Judul Baru");
        assert!(store.delete_recording(&item.id));
        assert!(store.recordings().is_empty());
        assert!(!wav_path.exists());

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_byte_range_parser() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=2000-3000", 1000), None);
        assert_eq!(parse_byte_range("items=0-5", 1000), None);
    }

    #[test]
    fn test_trending_categories_lookup() {
        assert!(trending_categories().len() >= 8);
        assert_eq!(find_trending_category("koplo").id, "koplo");
        assert_eq!(find_trending_category("unknown-cat").id, "viral");
    }

    #[test]
    fn test_qr_svg_generation() {
        let svg = render_qr_svg("http://192.168.1.10:8787/remote?pin=1234").unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));
    }

    #[test]
    fn test_query_and_entity_decoding() {
        let (path, query) = split_path_query("/api/search?q=dewa+19%20kangen&karaoke=0");
        assert_eq!(path, "/api/search");
        assert_eq!(query_param(query, "q").as_deref(), Some("dewa 19 kangen"));
        assert_eq!(query_param(query, "karaoke").as_deref(), Some("0"));
        assert_eq!(percent_decode("nada%20cewek+koplo"), "nada cewek koplo");
        assert_eq!(
            decode_html_entities("Sheila &amp; Friends &#39;Live&#39; &quot;OK&quot;"),
            "Sheila & Friends 'Live' \"OK\""
        );
    }

    #[test]
    fn test_custom_search_hook() {
        super::youtube::register_custom_search(Box::new(|q| {
            Ok(vec![sample_song("zzzzzzzzzzz", q)])
        }));
        assert!(super::youtube::has_custom_search());
        let res = super::youtube::search_songs("dewa 19 kangen", "", true).unwrap();
        assert_eq!(res.mode, "newpipe-extractor");
        assert_eq!(res.items.len(), 1);
        assert_eq!(res.items[0].title, "dewa 19 kangen karaoke");
    }
}
