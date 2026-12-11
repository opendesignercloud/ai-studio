//! In-app video and audio playback.
//!
//! The system web view (WebKit on macOS, WebView2 on Windows) plays the clip, so decoding,
//! audio and the playback controls come from the OS. The web view loads the clip from a tiny
//! HTTP server that listens on 127.0.0.1 only. The server is needed because web views insist
//! on range requests to seek, and they won't read a bare file path.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    io::{Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

const VIDEO_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><style>\
html,body{margin:0;height:100%;background:#000;overflow:hidden}\
video{width:100%;height:100%;object-fit:contain;background:#000;outline:none}\
</style><video src=\"media\" controls autoplay playsinline></video>";

const AUDIO_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><style>\
html,body{margin:0;height:100%;background:#101010;overflow:hidden;display:flex;align-items:center;justify-content:center}\
audio{width:92%;outline:none}\
</style><audio src=\"media\" controls autoplay></audio>";

pub struct Server {
    port: u16,
    token: String,
    current: Arc<Mutex<Option<PathBuf>>>,
}

impl Server {
    pub fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        // The path carries a random token so another page in a browser can't guess the URL.
        let token = format!("{:016x}{:016x}", RandomState::new().build_hasher().finish(), RandomState::new().build_hasher().finish());
        let current = Arc::new(Mutex::new(None));
        let (cur, tok) = (current.clone(), token.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (cur, tok) = (cur.clone(), tok.clone());
                std::thread::spawn(move || {
                    let _ = handle(stream, &cur, &tok);
                });
            }
        });
        Ok(Self { port, token, current })
    }

    /// Points the server at a clip and returns the page URL to load.
    pub fn serve(&self, path: &Path) -> String {
        *self.current.lock().unwrap() = Some(path.to_path_buf());
        format!("http://127.0.0.1:{}/{}/player.html", self.port, self.token)
    }
}

fn handle(mut stream: TcpStream, current: &Mutex<Option<PathBuf>>, token: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") && buf.len() < 16 * 1024 {
        if stream.read(&mut byte)? == 0 {
            break;
        }
        buf.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.lines();
    let target = lines.next().unwrap_or_default().split_whitespace().nth(1).unwrap_or_default().to_owned();
    let range = lines
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("range:").map(|v| v.trim().to_owned()));

    let prefix = format!("/{token}/");
    let Some(route) = target.strip_prefix(&prefix) else {
        return respond(&mut stream, "404 Not Found", "text/plain", &[], b"");
    };
    match route {
        "player.html" => {
            let audio = current.lock().unwrap().as_deref().is_some_and(|p| !is_video_file(p));
            let page = if audio { AUDIO_PAGE } else { VIDEO_PAGE };
            respond(&mut stream, "200 OK", "text/html; charset=utf-8", &[], page.as_bytes())
        }
        "media" => {
            let Some(path) = current.lock().unwrap().clone() else {
                return respond(&mut stream, "404 Not Found", "text/plain", &[], b"");
            };
            let kind = content_type(&path);
            let mut file = std::fs::File::open(path)?;
            let len = file.metadata()?.len();
            let (start, end, partial) = match range.as_deref().and_then(|r| parse_range(r, len)) {
                Some((s, e)) => (s, e, true),
                None => (0, len.saturating_sub(1), false),
            };
            let size = end + 1 - start;
            let mut headers = vec![("Accept-Ranges", "bytes".to_owned()), ("Content-Length", size.to_string())];
            if partial {
                headers.push(("Content-Range", format!("bytes {start}-{end}/{len}")));
            }
            write_head(&mut stream, if partial { "206 Partial Content" } else { "200 OK" }, kind, &headers)?;
            file.seek(SeekFrom::Start(start))?;
            std::io::copy(&mut file.take(size), &mut stream)?; // a closed player just ends this
            Ok(())
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain", &[], b""),
    }
}

fn is_video_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("mp4")
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        Some("ogg") => "audio/ogg",
        _ => "audio/wav",
    }
}

/// `bytes=a-b`, `bytes=a-` and `bytes=-n`, as inclusive offsets.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if len == 0 {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        (a.parse().ok()?, if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) })
    };
    (start <= end && start < len).then_some((start, end))
}

fn write_head(stream: &mut TcpStream, status: &str, kind: &str, headers: &[(&str, String)]) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nConnection: close\r\n");
    for (k, v) in headers {
        head += &format!("{k}: {v}\r\n");
    }
    stream.write_all(head.as_bytes())?;
    stream.write_all(b"\r\n")
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, headers: &[(&str, String)], body: &[u8]) -> std::io::Result<()> {
    let mut all = headers.to_vec();
    all.push(("Content-Length", body.len().to_string()));
    write_head(stream, status, kind, &all)?;
    stream.write_all(body)
}

/// A clip playing inside the window.
pub struct Player {
    pub path: PathBuf,
    #[cfg(any(target_os = "macos", windows))]
    view: wry::WebView,
}

#[cfg(any(target_os = "macos", windows))]
fn bounds(rect: eframe::egui::Rect) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(rect.min.x as f64, rect.min.y as f64).into(),
        size: wry::dpi::LogicalSize::new(rect.width() as f64, rect.height() as f64).into(),
    }
}

impl Player {
    #[cfg(any(target_os = "macos", windows))]
    pub fn open(frame: &eframe::Frame, url: &str, path: &Path, rect: eframe::egui::Rect) -> Result<Self, String> {
        let view = wry::WebViewBuilder::new()
            .with_url(url)
            .with_autoplay(true)
            .with_bounds(bounds(rect))
            .build_as_child(frame)
            .map_err(|e| e.to_string())?;
        Ok(Self { path: path.to_path_buf(), view })
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub fn open(_: &eframe::Frame, _: &str, _: &Path, _: eframe::egui::Rect) -> Result<Self, String> {
        Err("In-app playback is not available on this system yet.".into())
    }

    /// Keeps the video over its place in the window. `visible` is false when scrolled out of view.
    pub fn place(&self, rect: eframe::egui::Rect, visible: bool) {
        #[cfg(any(target_os = "macos", windows))]
        {
            let _ = self.view.set_bounds(bounds(rect));
            let _ = self.view.set_visible(visible);
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = (rect, visible);
    }
}
