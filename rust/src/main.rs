//! 台灣語音合成的 Windows 視窗程式。
//!
//! 介面與合成邏輯在 ../index.html,編譯時內嵌進執行檔,由系統內建的 WebView2 顯示。
//! 本檔負責視窗、把語音存到執行檔旁的 output 資料夾,以及開啟資料夾與外部連結。

#![windows_subsystem = "windows"]

use std::{
    borrow::Cow,
    env, fs,
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    ptr,
};

use percent_encoding::percent_decode_str;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Theme, WindowBuilder},
};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, SW_SHOWNORMAL},
};
use wry::{
    http::{header::CONTENT_TYPE, Method, Request, Response},
    NewWindowResponse, WebContext, WebViewBuilder,
};

const TITLE: &str = "台灣語音合成";
const PAGE: &str = include_str!("../../index.html");
// WebView2 會把自訂協定 tts:// 對應成這個網址
const ORIGIN: &str = "http://tts.localhost/";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn show_error(message: &str) {
    let (text, title) = (wide(message), wide(TITLE));
    // SAFETY: 兩個字串都以 0 結尾,且在呼叫期間有效
    unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// 用系統預設程式開啟資料夾或網址。
fn shell_open(target: &str) -> bool {
    let (verb, target) = (wide("open"), wide(target));
    // SAFETY: 字串都以 0 結尾,其餘參數允許為 null
    let code = unsafe {
        ShellExecuteW(ptr::null_mut(), verb.as_ptr(), target.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL)
    };
    code as usize > 32
}

/// 只接受單純檔名,且副檔名必須是 mp3 或 wav。
fn valid_name(name: &str) -> bool {
    let stem = name.strip_suffix(".mp3").or_else(|| name.strip_suffix(".wav"));
    stem.is_some_and(|s| !s.trim().is_empty())
        && !name.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
}

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    // create_new:檔案已存在時回報錯誤,不覆蓋
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Err(err) = file.write_all(data) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

/// 存檔並回傳實際檔名。`name` 只有副檔名(如 ".mp3")時,取下一個未用的 tts_NNN 編號。
fn save(dir: &Path, name: &str, data: &[u8]) -> Result<String, String> {
    let fail = |err: io::Error| format!("無法寫入 {}:{err}", dir.display());
    fs::create_dir_all(dir).map_err(fail)?;

    if name == ".mp3" || name == ".wav" {
        for n in 1u32.. {
            let stem = format!("tts_{n:03}");
            if [".mp3", ".wav"].iter().any(|ext| dir.join(format!("{stem}{ext}")).exists()) {
                continue;
            }
            let auto = stem + name;
            match write_new(&dir.join(&auto), data) {
                Ok(()) => return Ok(auto),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(fail(err)),
            }
        }
    }
    if !valid_name(name) {
        return Err(r#"檔名不可包含 \ / : * ? " < > |"#.into());
    }
    match write_new(&dir.join(name), data) {
        Ok(()) => Ok(name.into()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Err(format!("{name} 已存在,請換一個檔名")),
        Err(err) => Err(fail(err)),
    }
}

fn respond(status: u16, mime: &str, body: impl Into<Cow<'static, [u8]>>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .body(body.into())
        .expect("固定的標頭必定合法")
}

fn handle(dir: &Path, theme: &EventLoopProxy<Theme>, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    const TEXT: &str = "text/plain; charset=utf-8";
    let reply = |result: Result<String, String>| match result {
        Ok(text) => respond(200, TEXT, text.into_bytes()),
        Err(text) => respond(400, TEXT, text.into_bytes()),
    };
    match (request.method(), request.uri().path()) {
        (&Method::GET, "/") => respond(200, "text/html; charset=utf-8", PAGE.as_bytes()),
        (&Method::POST, "/save") => {
            let name = percent_decode_str(request.uri().query().unwrap_or_default()).decode_utf8_lossy();
            reply(save(dir, &name, request.body()))
        }
        (&Method::POST, "/open-folder") => {
            let opened = fs::create_dir_all(dir).is_ok() && shell_open(&dir.to_string_lossy());
            reply(if opened { Ok(String::new()) } else { Err(format!("無法開啟 {}", dir.display())) })
        }
        (&Method::POST, "/theme") => {
            let dark = request.uri().query() == Some("dark");
            // 只有程式正在關閉時才會送不出去,可以忽略
            let _ = theme.send_event(if dark { Theme::Dark } else { Theme::Light });
            reply(Ok(String::new()))
        }
        _ => respond(404, TEXT, "找不到".as_bytes()),
    }
}

/// 外部連結交給預設瀏覽器,不在程式視窗內開啟。
fn open_external(url: &str) {
    if url.starts_with("https://") {
        shell_open(url);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let exe = env::current_exe()?;
    let output = exe.parent().ok_or("找不到程式所在資料夾")?.join("output");
    let data = env::var_os("LOCALAPPDATA").map_or_else(env::temp_dir, PathBuf::from).join("TaiwanTTS");

    let event_loop = EventLoopBuilder::<Theme>::with_user_event().build();
    let theme = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(820.0, 600.0))
        .with_min_inner_size(LogicalSize::new(400.0, 480.0))
        .build(&event_loop)?;

    let mut context = WebContext::new(Some(data));
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_initialization_script("window.ttsApp = true;")
        .with_custom_protocol("tts".into(), move |_, request| handle(&output, &theme, request))
        .with_navigation_handler(|url| {
            let inside = url.starts_with(ORIGIN) || url.starts_with("tts://");
            if !inside {
                open_external(&url);
            }
            inside
        })
        .with_new_window_req_handler(|url, _| {
            open_external(&url);
            NewWindowResponse::Deny
        })
        .with_url("tts://localhost/")
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        // 事件迴圈結束前必須保留 webview 與其資料夾設定
        let _ = (&webview, &context);
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(theme) => window.set_theme(Some(theme)),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    })
}

fn main() {
    if let Err(err) = run() {
        show_error(&format!("程式無法啟動:{err}\n\n請確認已安裝 Microsoft Edge WebView2 Runtime。"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for ok in ["a.mp3", "中文 a.wav", "a.b.mp3"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", ".mp3", " .wav", "a", "a.exe", "../a.mp3", r"a\b.wav", "a:b.mp3", "a\n.mp3"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn saves_without_overwriting() {
        let dir = env::temp_dir().join(format!("taiwan-tts-test-{}", std::process::id()));
        assert_eq!(save(&dir, ".mp3", b"1").unwrap(), "tts_001.mp3");
        assert_eq!(save(&dir, ".wav", b"2").unwrap(), "tts_002.wav");
        assert_eq!(save(&dir, "x.wav", b"3").unwrap(), "x.wav");
        assert!(save(&dir, "x.wav", b"4").is_err());
        assert!(save(&dir, "../x.wav", b"5").is_err());
        assert_eq!(fs::read(dir.join("x.wav")).unwrap(), b"3");
        fs::remove_dir_all(&dir).unwrap();
    }
}
