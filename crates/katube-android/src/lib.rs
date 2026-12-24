use jni::objects::{GlobalRef, JClass, JString, JValue};
use jni::sys::jint;
use jni::JNIEnv;
use katube_core::models::SongItem;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize)]
struct NewPipeResponse {
    ok: bool,
    #[serde(default)]
    items: Vec<SongItem>,
    #[serde(default)]
    error: Option<String>,
}

fn register_newpipe_provider(env: &mut JNIEnv) -> Result<(), String> {
    let jvm = env
        .get_java_vm()
        .map_err(|e| format!("Gagal mengambil JavaVM: {}", e))?;
    let cls = env
        .find_class("fun/katube/rust/NewPipeSearch")
        .map_err(|e| format!("Gagal menemukan NewPipeSearch: {}", e))?;
    let global_cls: GlobalRef = env
        .new_global_ref(cls)
        .map_err(|e| format!("Gagal membuat GlobalRef: {}", e))?;

    katube_core::youtube::register_custom_search(Box::new(move |query: &str| {
        let mut env = jvm
            .attach_current_thread()
            .map_err(|e| format!("JNI attach gagal: {}", e))?;

        let j_query = env
            .new_string(query)
            .map_err(|e| format!("Gagal membuat JString query: {}", e))?;

        let cls_ref: &JClass = global_cls.as_obj().into();
        let call_res = env.call_static_method(
            cls_ref,
            "searchJson",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&j_query)],
        );

        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
            return Err("Exception Java saat menjalankan pencarian NewPipeExtractor".to_string());
        }

        let val = call_res.map_err(|e| format!("Gagal memanggil NewPipeSearch.searchJson: {}", e))?;
        let obj = val
            .l()
            .map_err(|e| format!("Nilai balik NewPipeSearch tidak valid: {}", e))?;
        let j_str = JString::from(obj);
        let json_text: String = env
            .get_string(&j_str)
            .map_err(|e| format!("Gagal membaca JSON hasil pencarian: {}", e))?
            .into();

        let parsed: NewPipeResponse = serde_json::from_str(&json_text)
            .map_err(|e| format!("Format JSON NewPipeSearch tidak valid: {}", e))?;

        if parsed.ok {
            Ok(parsed.items)
        } else {
            Err(parsed
                .error
                .unwrap_or_else(|| "Pencarian NewPipeExtractor gagal".to_string()))
        }
    }));

    Ok(())
}

#[no_mangle]
pub extern "system" fn Java_fun_katube_rust_NativeBridge_startServer<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    files_dir: JString<'local>,
    lan_ip: JString<'local>,
    port: jint,
) -> JString<'local> {
    if !katube_core::youtube::has_custom_search() {
        let _ = register_newpipe_provider(&mut env);
    }

    let dir_str: String = match env.get_string(&files_dir) {
        Ok(s) => s.into(),
        Err(e) => {
            return env
                .new_string(format!(r#"{{"error":"files_dir: {}"}}"#, e))
                .unwrap()
        }
    };
    let ip_str: String = match env.get_string(&lan_ip) {
        Ok(s) => s.into(),
        Err(_) => "127.0.0.1".to_string(),
    };
    let bind_port = if port > 0 && port <= u16::MAX as jint {
        port as u16
    } else {
        8787
    };

    let result = katube_core::start_embedded_server(PathBuf::from(dir_str), ip_str, bind_port);
    let payload = match result {
        Ok(info) => format!(
            r#"{{"port":{},"pin":"{}","local_url":"{}","remote_url":"{}","lan_ip":"{}"}}"#,
            info.port, info.pin, info.local_url, info.remote_url, info.lan_ip
        ),
        Err(err) => {
            let safe = err.replace('\\', "\\\\").replace('"', "\\\"");
            format!(r#"{{"error":"{}"}}"#, safe)
        }
    };

    env.new_string(payload).expect("JNI string allocation failed")
}

#[no_mangle]
pub extern "system" fn Java_fun_katube_rust_NativeBridge_updateLanIp<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lan_ip: JString<'local>,
) {
    if let Ok(ip) = env.get_string(&lan_ip) {
        katube_core::update_lan_ip(ip.into());
    }
}

#[no_mangle]
pub extern "system" fn Java_fun_katube_rust_NativeBridge_getRemoteUrl<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    let url = katube_core::get_remote_url().unwrap_or_default();
    env.new_string(url).expect("JNI string allocation failed")
}

#[no_mangle]
pub extern "system" fn Java_fun_katube_rust_NativeBridge_finalizeRecording<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    raw_pcm_path: JString<'local>,
    song_title: JString<'local>,
    mode: JString<'local>,
    preset: JString<'local>,
) -> JString<'local> {
    let pcm: String = env.get_string(&raw_pcm_path).map(|s| s.into()).unwrap_or_default();
    let title: String = env.get_string(&song_title).map(|s| s.into()).unwrap_or_default();
    let mode_s: String = env.get_string(&mode).map(|s| s.into()).unwrap_or_else(|_| "mic".to_string());
    let preset_s: String = env.get_string(&preset).map(|s| s.into()).unwrap_or_else(|_| "karaoke".to_string());

    let out = match katube_core::finalize_recording(PathBuf::from(pcm), title, mode_s, preset_s) {
        Ok(item) => serde_json::json!({ "ok": true, "data": item }).to_string(),
        Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
    };
    env.new_string(out).expect("JNI string allocation failed")
}

#[no_mangle]
pub extern "system" fn Java_fun_katube_rust_NativeBridge_getRecordingPath<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    id: JString<'local>,
) -> JString<'local> {
    let id_s: String = env.get_string(&id).map(|s| s.into()).unwrap_or_default();
    let out = match katube_core::get_recording_file_path(&id_s) {
        Some((item, path)) => serde_json::json!({
            "path": path.to_string_lossy(),
            "title": item.title
        })
        .to_string(),
        None => String::new(),
    };
    env.new_string(out).expect("JNI string allocation failed")
}
