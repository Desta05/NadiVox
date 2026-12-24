use std::env;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

fn detect_lan_ip() -> String {
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return "127.0.0.1".to_string(),
    };
    if socket.connect("8.8.8.8:80").is_err() {
        return "127.0.0.1".to_string();
    }
    socket
        .local_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

fn main() {
    let port: u16 = env::var("KATUBE_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8787);
    let data_dir = env::var("KATUBE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("./katube-data"));
    let lan_ip = detect_lan_ip();

    match katube_core::start_embedded_server(data_dir, lan_ip, port) {
        Ok(info) => {
            println!("NadiVox berjalan!");
            println!("  Layar Utama : {}", info.local_url);
            println!("  Remote HP   : {}", info.remote_url);
            println!("  PIN Remote  : {}", info.pin);
            println!("Tekan Ctrl+C untuk berhenti.");
            loop {
                thread::sleep(Duration::from_secs(3600));
            }
        }
        Err(err) => {
            eprintln!("Gagal menjalankan server: {}", err);
            std::process::exit(1);
        }
    }
}
