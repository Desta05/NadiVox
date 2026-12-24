use crate::models::{ServerInfo, SongItem, SongbookEntry};
use crate::store::AppStore;
use crate::youtube;
use qrcode::render::svg;
use qrcode::QrCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::thread;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

const PLAYER_HTML: &str = include_str!("../assets/player.html");
const REMOTE_HTML: &str = include_str!("../assets/remote.html");
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");

pub fn start_http_server(store: Arc<AppStore>, info: ServerInfo) -> Result<(), String> {
    let bind_addr = format!("0.0.0.0:{}", info.port);
    let server = Server::http(&bind_addr)
        .map_err(|e| format!("Gagal bind server HTTP di {}: {}", bind_addr, e))?;

    thread::Builder::new()
        .name("katube-http-accept".to_string())
        .spawn(move || {
            for request in server.incoming_requests() {
                let store = Arc::clone(&store);
                let port = info.port;
                thread::spawn(move || handle_request(request, &store, port));
            }
        })
        .map_err(|e| format!("Gagal menjalankan thread server: {}", e))?;

    Ok(())
}

pub fn render_qr_svg(content: &str) -> Result<String, String> {
    let code = QrCode::new(content.as_bytes()).map_err(|e| format!("QR error: {}", e))?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

fn handle_request(mut req: Request, store: &AppStore, port: u16) {
    let is_loopback = req
        .remote_addr()
        .map(|a| a.ip().is_loopback())
        .unwrap_or(false);

    let full_url = req.url().to_string();
    let (path, query) = split_path_query(&full_url);
    let method = req.method().clone();
    let live_remote_url = store.remote_url(port);
    let live_lan_ip = store.lan_ip();

    match (method, path) {
        (Method::Get, "/") | (Method::Get, "/index.html") => {
            respond_html(req, PLAYER_HTML);
        }
        (Method::Get, "/remote") | (Method::Get, "/remote.html") => {
            respond_html(req, REMOTE_HTML);
        }
        (Method::Get, "/api/icon.png") => {
            let ct = Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap();
            let cache = Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..]).unwrap();
            let _ = req.respond(
                Response::from_data(APP_ICON_PNG.to_vec())
                    .with_header(ct)
                    .with_header(cache),
            );
        }
        (Method::Get, "/api/qr.svg") => match render_qr_svg(&live_remote_url) {
            Ok(svg_body) => {
                let header = Header::from_bytes(&b"Content-Type"[..], &b"image/svg+xml; charset=utf-8"[..]).unwrap();
                let cache = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
                let _ = req.respond(
                    Response::from_string(svg_body)
                        .with_header(header)
                        .with_header(cache),
                );
            }
            Err(e) => respond_json(req, 500, json!({ "ok": false, "error": e })),
        },
        (Method::Get, "/api/info") => {
            let snap = store.snapshot();
            let data = if is_loopback {
                json!({
                    "port": port,
                    "pin": store.pin(),
                    "local_url": format!("http://127.0.0.1:{}/", port),
                    "remote_url": live_remote_url,
                    "lan_ip": live_lan_ip,
                    "has_api_key": snap.has_api_key,
                    "has_builtin_search": youtube::has_custom_search(),
                    "default_append_karaoke": snap.default_append_karaoke,
                    "auto_skip_on_error": snap.auto_skip_on_error,
                })
            } else {
                json!({
                    "port": port,
                    "remote_url": live_remote_url,
                    "has_api_key": snap.has_api_key,
                    "has_builtin_search": youtube::has_custom_search(),
                    "default_append_karaoke": snap.default_append_karaoke,
                    "auto_skip_on_error": snap.auto_skip_on_error,
                })
            };
            respond_json(req, 200, json!({ "ok": true, "data": data }));
        }
        (Method::Get, "/api/state") => {
            let snap = store.snapshot();
            let mut data = serde_json::to_value(&snap).unwrap_or_else(|_| json!({}));
            if let Some(obj) = data.as_object_mut() {
                obj.insert("remote_url".to_string(), json!(live_remote_url));
                obj.insert("lan_ip".to_string(), json!(live_lan_ip));
                obj.insert("pin_required".to_string(), json!(!is_loopback));
                obj.insert("has_builtin_search".to_string(), json!(youtube::has_custom_search()));
                if is_loopback {
                    obj.insert("pin".to_string(), json!(store.pin()));
                }
            }
            respond_json(req, 200, json!({ "ok": true, "data": data }));
        }
        (Method::Get, "/api/trending") => {
            let cat_id = query_param(query, "cat").unwrap_or_else(|| "viral".to_string());
            let force_refresh = matches!(
                query_param(query, "refresh").as_deref(),
                Some("1") | Some("true")
            );
            let cat = youtube::find_trending_category(&cat_id);
            let categories = youtube::trending_categories();

            if !force_refresh {
                if let Some(items) = store.get_cached_trending(cat.id) {
                    respond_json(
                        req,
                        200,
                        json!({
                            "ok": true,
                            "data": {
                                "category": cat,
                                "categories": categories,
                                "items": items,
                                "cached": true,
                                "mode": "cache",
                                "notice": Value::Null
                            }
                        }),
                    );
                    return;
                }
            }

            let cfg = store.config();
            match youtube::search_songs(cat.query, &cfg.youtube_api_key, false) {
                Ok(res) => {
                    store.set_cached_trending(cat.id, res.items.clone());
                    respond_json(
                        req,
                        200,
                        json!({
                            "ok": true,
                            "data": {
                                "category": cat,
                                "categories": categories,
                                "items": res.items,
                                "cached": false,
                                "mode": res.mode,
                                "notice": res.notice
                            }
                        }),
                    );
                }
                Err(e) => respond_json(req, 502, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Get, "/api/search") => {
            let q = query_param(query, "q").unwrap_or_default();
            let cfg = store.config();
            let append_karaoke = match query_param(query, "karaoke").as_deref() {
                Some("0") | Some("false") => false,
                Some("1") | Some("true") => true,
                _ => cfg.default_append_karaoke,
            };
            match youtube::search_songs(&q, &cfg.youtube_api_key, append_karaoke) {
                Ok(res) => respond_json(req, 200, json!({ "ok": true, "data": res })),
                Err(e) => respond_json(req, 502, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Get, "/api/songbook") => {
            respond_json(req, 200, json!({ "ok": true, "data": store.songbook() }));
        }
        (Method::Post, "/api/songbook") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            match read_json::<SongbookEntry>(&mut req) {
                Ok(entry) => {
                    if entry.title.trim().is_empty() || entry.artist.trim().is_empty() {
                        respond_json(req, 400, json!({ "ok": false, "error": "Artis dan judul wajib diisi" }));
                        return;
                    }
                    let clean = SongbookEntry {
                        id: entry.id.and_then(|s| crate::models::extract_youtube_id(&s)),
                        artist: entry.artist.trim().to_string(),
                        title: entry.title.trim().to_string(),
                        category: if entry.category.trim().is_empty() {
                            "Kustom".to_string()
                        } else {
                            entry.category.trim().to_string()
                        },
                        key_hint: entry.key_hint.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                    };
                    let list = store.add_songbook_entry(clean);
                    respond_json(req, 200, json!({ "ok": true, "data": list }));
                }
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Post, "/api/songbook/remove") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            #[derive(Deserialize)]
            struct RemoveSbReq {
                index: usize,
            }
            match read_json::<RemoveSbReq>(&mut req) {
                Ok(body) => {
                    let list = store.remove_songbook_entry(body.index);
                    respond_json(req, 200, json!({ "ok": true, "data": list }));
                }
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Get, "/api/stats") => {
            respond_json(req, 200, json!({ "ok": true, "data": store.top_stats() }));
        }
        (Method::Get, "/api/recordings") => {
            respond_json(req, 200, json!({ "ok": true, "data": store.recordings() }));
        }
        (Method::Get, "/api/recordings/stream") => {
            let id = query_param(query, "id").unwrap_or_default();
            match store.recording_file_path(&id) {
                Some((item, file_path)) => respond_wav(req, &item, &file_path, false),
                None => respond_json(req, 404, json!({ "ok": false, "error": "Rekaman tidak ditemukan" })),
            }
        }
        (Method::Get, "/api/recordings/download") => {
            let id = query_param(query, "id").unwrap_or_default();
            match store.recording_file_path(&id) {
                Some((item, file_path)) => respond_wav(req, &item, &file_path, true),
                None => respond_json(req, 404, json!({ "ok": false, "error": "Rekaman tidak ditemukan" })),
            }
        }
        (Method::Post, "/api/recordings/rename") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            #[derive(Deserialize)]
            struct RenameReq {
                id: String,
                title: String,
            }
            match read_json::<RenameReq>(&mut req) {
                Ok(body) => match store.rename_recording(&body.id, body.title) {
                    Some(item) => respond_json(req, 200, json!({ "ok": true, "data": item })),
                    None => respond_json(req, 400, json!({ "ok": false, "error": "ID atau judul tidak valid" })),
                },
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Post, "/api/recordings/delete") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            #[derive(Deserialize)]
            struct DeleteRecReq {
                id: String,
            }
            match read_json::<DeleteRecReq>(&mut req) {
                Ok(body) => {
                    let deleted = store.delete_recording(&body.id);
                    respond_json(req, 200, json!({ "ok": true, "deleted": deleted }));
                }
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Post, "/api/config") => {
            if !is_loopback {
                respond_json(req, 403, json!({ "ok": false, "error": "Pengaturan hanya bisa diubah dari layar utama" }));
                return;
            }
            #[derive(Deserialize)]
            struct ConfigPatch {
                youtube_api_key: Option<String>,
                default_append_karaoke: Option<bool>,
                auto_skip_on_error: Option<bool>,
            }
            match read_json::<ConfigPatch>(&mut req) {
                Ok(patch) => {
                    let cfg = store.update_config(
                        patch.youtube_api_key,
                        patch.default_append_karaoke,
                        patch.auto_skip_on_error,
                    );
                    respond_json(
                        req,
                        200,
                        json!({
                            "ok": true,
                            "data": {
                                "has_api_key": !cfg.youtube_api_key.is_empty(),
                                "default_append_karaoke": cfg.default_append_karaoke,
                                "auto_skip_on_error": cfg.auto_skip_on_error
                            }
                        }),
                    );
                }
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Post, "/api/queue/add") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            #[derive(Deserialize)]
            struct AddReq {
                song: SongItem,
                #[serde(default)]
                added_by: String,
                #[serde(default)]
                play_now: bool,
            }
            match read_json::<AddReq>(&mut req) {
                Ok(body) => {
                    if crate::models::extract_youtube_id(&body.song.id).is_none() {
                        respond_json(req, 400, json!({ "ok": false, "error": "ID video YouTube tidak valid" }));
                        return;
                    }
                    let mut song = body.song;
                    if song.thumbnail.trim().is_empty() {
                        song.thumbnail = crate::models::youtube_thumbnail(&song.id);
                    }
                    let added_by = if body.added_by.trim().is_empty() {
                        if is_loopback { "Host" } else { "Remote" }.to_string()
                    } else {
                        body.added_by
                    };
                    let entry = store.add_to_queue(song, added_by, body.play_now);
                    respond_json(req, 200, json!({ "ok": true, "data": entry }));
                }
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Post, "/api/queue/remove") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            handle_uid_action(req, |uid| store.remove_from_queue(uid));
        }
        (Method::Post, "/api/queue/prioritize") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            handle_uid_action(req, |uid| store.prioritize_in_queue(uid));
        }
        (Method::Post, "/api/queue/play") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            handle_uid_action(req, |uid| store.play_uid(uid));
        }
        (Method::Post, "/api/queue/prev") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            let prev = store.prev_track();
            respond_json(req, 200, json!({ "ok": true, "data": prev }));
        }
        (Method::Post, "/api/queue/next") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            let next = store.next_track();
            respond_json(req, 200, json!({ "ok": true, "data": next }));
        }
        (Method::Post, "/api/queue/clear") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            store.clear_queue();
            respond_json(req, 200, json!({ "ok": true }));
        }
        (Method::Post, "/api/control") => {
            if !is_authorized(&req, store, is_loopback) {
                respond_json(req, 403, json!({ "ok": false, "error": "PIN salah atau tidak tersedia" }));
                return;
            }
            #[derive(Deserialize)]
            struct CtrlReq {
                action: String,
                value: Option<f64>,
            }
            match read_json::<CtrlReq>(&mut req) {
                Ok(body) => match store.apply_control(&body.action, body.value) {
                    Ok(state) => respond_json(req, 200, json!({ "ok": true, "data": state })),
                    Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
                },
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        (Method::Post, "/api/player/report") => {
            if !is_loopback {
                respond_json(req, 403, json!({ "ok": false, "error": "Hanya layar utama" }));
                return;
            }
            #[derive(Deserialize)]
            struct ReportReq {
                status: Option<String>,
                position_sec: Option<f64>,
                duration_sec: Option<f64>,
                current_uid: Option<u64>,
                #[serde(default)]
                ended: bool,
            }
            match read_json::<ReportReq>(&mut req) {
                Ok(body) => {
                    let st = store.report_player(
                        body.status,
                        body.position_sec,
                        body.duration_sec,
                        body.current_uid,
                        body.ended,
                    );
                    respond_json(req, 200, json!({ "ok": true, "data": st }));
                }
                Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
            }
        }
        _ => {
            respond_json(req, 404, json!({ "ok": false, "error": "Not found" }));
        }
    }
}

fn handle_uid_action(mut req: Request, f: impl FnOnce(u64) -> bool) {
    #[derive(Deserialize)]
    struct UidReq {
        uid: u64,
    }
    match read_json::<UidReq>(&mut req) {
        Ok(body) => {
            let changed = f(body.uid);
            respond_json(req, 200, json!({ "ok": true, "changed": changed }));
        }
        Err(e) => respond_json(req, 400, json!({ "ok": false, "error": e })),
    }
}

fn is_authorized(req: &Request, store: &AppStore, is_loopback: bool) -> bool {
    if is_loopback {
        return true;
    }
    for header in req.headers() {
        if header.field.equiv("X-Katube-Pin") {
            return header.value.as_str().trim() == store.pin();
        }
    }
    false
}

fn read_json<T: serde::de::DeserializeOwned>(req: &mut Request) -> Result<T, String> {
    let mut buf = String::new();
    req.as_reader()
        .take(256 * 1024)
        .read_to_string(&mut buf)
        .map_err(|e| format!("Gagal membaca body request: {}", e))?;
    serde_json::from_str(&buf).map_err(|e| format!("JSON tidak valid: {}", e))
}

fn respond_html(req: Request, body: &str) {
    let ct = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
    let _ = req.respond(Response::from_string(body).with_header(ct));
}

fn respond_wav(
    req: Request,
    item: &crate::models::RecordingItem,
    path: &std::path::Path,
    as_attachment: bool,
) {
    let Ok(mut file) = File::open(path) else {
        respond_json(req, 404, json!({ "ok": false, "error": "File tidak bisa dibuka" }));
        return;
    };
    let Ok(meta) = file.metadata() else {
        respond_json(req, 500, json!({ "ok": false, "error": "Metadata gagal dibaca" }));
        return;
    };
    let total_len = meta.len();

    let range_header = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str().to_string());

    let mut headers = vec![
        Header::from_bytes(&b"Content-Type"[..], &b"audio/wav"[..]).unwrap(),
        Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..]).unwrap(),
        Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap(),
    ];

    if as_attachment {
        let safe_name = sanitize_filename(&item.title);
        let disp = format!("attachment; filename=\"{}.wav\"", safe_name);
        headers.push(Header::from_bytes(&b"Content-Disposition"[..], disp.as_bytes()).unwrap());
    }

    if let Some(rh) = range_header {
        if let Some((start, end)) = parse_byte_range(&rh, total_len) {
            let chunk_len = end - start + 1;
            if file.seek(SeekFrom::Start(start)).is_ok() {
                let mut data = Vec::with_capacity(chunk_len as usize);
                if (&mut file).take(chunk_len).read_to_end(&mut data).is_ok() {
                    let cr = format!("bytes {}-{}/{}", start, end, total_len);
                    headers.push(Header::from_bytes(&b"Content-Range"[..], cr.as_bytes()).unwrap());
                    let mut resp = Response::from_data(data).with_status_code(StatusCode(206));
                    for h in headers {
                        resp = resp.with_header(h);
                    }
                    let _ = req.respond(resp);
                    return;
                }
                let _ = file.seek(SeekFrom::Start(0));
            }
        }
    }

    let mut resp = Response::from_file(file).with_status_code(StatusCode(200));
    for h in headers {
        resp = resp.with_header(h);
    }
    let _ = req.respond(resp);
}

pub fn parse_byte_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;

    if start_s.is_empty() {
        let suffix = end_s.parse::<u64>().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }

    let start = start_s.parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "nadivox_rekaman".to_string()
    } else {
        trimmed.chars().take(60).collect()
    }
}

fn respond_json(req: Request, status: u16, value: Value) {
    let body = serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string());
    let ct = Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
    let cache = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
    let _ = req.respond(
        Response::from_string(body)
            .with_status_code(StatusCode(status))
            .with_header(ct)
            .with_header(cache),
    );
}

pub fn split_path_query(url: &str) -> (&str, &str) {
    match url.find('?') {
        Some(i) => (&url[..i], &url[i + 1..]),
        None => (url, ""),
    }
}

pub fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(10 + (b - b'a')),
        b'A'..=b'F' => Some(10 + (b - b'A')),
        _ => None,
    }
}
