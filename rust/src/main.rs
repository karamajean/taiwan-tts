//! 台灣語音合成的 Windows 視窗程式。
//!
//! 本檔負責介面、試聽、把語音存到執行檔旁的 output 資料夾;語音合成在 tts.rs。

#![windows_subsystem = "windows"]

mod tts;

use std::{
    env, fs,
    fs::OpenOptions,
    io::{self, Cursor, Write},
    path::{Path, PathBuf},
    ptr,
    sync::{mpsc, Arc},
    thread,
};

use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, RichText, Theme, ThemePreference, ViewportCommand,
};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, SW_SHOWNORMAL},
};

const TITLE: &str = "台灣語音合成";
const RED: Color32 = Color32::from_rgb(0xc4, 0x12, 0x2d);
const VOICES: [(&str, &str); 3] = [
    ("zh-TW-HsiaoChenNeural", "曉臻（女）"),
    ("zh-TW-HsiaoYuNeural", "曉雨（女）"),
    ("zh-TW-YunJheNeural", "雲哲（男）"),
];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn show_error(message: &str) {
    let (text, title) = (wide(message), wide(TITLE));
    // SAFETY: 兩個字串都以 0 結尾,且在呼叫期間有效
    unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// 用系統預設程式開啟資料夾。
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

/// 一次合成需要的全部輸入。
struct Job {
    text: String,
    name: String,
    wav: bool,
    options: tts::Options,
}

struct Clip {
    name: String,
    data: Arc<[u8]>,
    seconds: f32,
}

/// 去掉使用者自己打的副檔名,不分大小寫。
fn strip_audio_ext(name: &str) -> &str {
    let cut = name.len().saturating_sub(4);
    match name.get(cut..) {
        Some(ext) if ext.eq_ignore_ascii_case(".mp3") || ext.eq_ignore_ascii_case(".wav") => &name[..cut],
        _ => name,
    }
}

fn run_job(dir: &Path, job: Job) -> Result<Clip, String> {
    let stem = job.name.trim();
    let stem = strip_audio_ext(stem);
    let ext = if job.wav { ".wav" } else { ".mp3" };
    let name = format!("{stem}{ext}");
    // 先檢查檔名,避免合成完才發現不能存
    if !stem.is_empty() && !valid_name(&name) {
        return Err(r#"檔名不可包含 \ / : * ? " < > |"#.into());
    }
    let mut data = tts::synthesize(&job.text, &job.options)?;
    // 48 kbps 固定位元率的 mp3 每秒 6000 bytes;wav 每秒 48000 bytes
    let mut seconds = data.len() as f32 / 6000.0;
    if job.wav {
        data = tts::to_wav(data)?;
        seconds = data.len().saturating_sub(44) as f32 / 48_000.0;
    }
    let name = save(dir, &name, &data)?;
    Ok(Clip { name, data: data.into(), seconds })
}

struct App {
    output: PathBuf,
    settings: PathBuf,
    text: String,
    name: String,
    voice: usize,
    wav: bool,
    decibel: bool,
    volume: i32,
    gain_db: f32,
    rate: i32,
    pitch: i32,
    message: String,
    failed: bool,
    clips: Vec<Clip>,
    pending: Option<mpsc::Receiver<Result<Clip, String>>>,
    audio: Option<(MixerDeviceSink, Player)>,
    playing: Option<usize>,
}

impl App {
    fn new(output: PathBuf, settings: PathBuf) -> Self {
        Self {
            output,
            settings,
            text: "你好,歡迎使用台灣語音。".into(),
            name: String::new(),
            voice: 0,
            wav: false,
            decibel: false,
            volume: 0,
            gain_db: 0.0,
            rate: 0,
            pitch: 0,
            message: String::new(),
            failed: false,
            clips: Vec::new(),
            pending: None,
            audio: None,
            playing: None,
        }
    }

    fn say(&mut self, message: impl Into<String>, failed: bool) {
        self.message = message.into();
        self.failed = failed;
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.text.trim().is_empty() {
            return self.say("請先輸入要唸的文字", true);
        }
        // dB 換算成服務端的百分比音量,mp3 與 wav 就能共用
        let volume = if self.decibel {
            format!("{:+.2}", (10f32.powf(self.gain_db / 20.0) - 1.0) * 100.0)
        } else {
            format!("{:+}", self.volume)
        };
        let options = tts::Options { voice: VOICES[self.voice].0, volume, rate: self.rate, pitch: self.pitch };
        let job = Job { text: self.text.clone(), name: self.name.clone(), wav: self.wav, options };
        let (send, receive) = mpsc::channel();
        let (dir, ctx) = (self.output.clone(), ctx.clone());
        thread::spawn(move || {
            // 只有程式正在關閉時才會送不出去,可以忽略
            let _ = send.send(run_job(&dir, job));
            ctx.request_repaint();
        });
        self.pending = Some(receive);
        let long = self.text.chars().count() > 300;
        self.say(if long { "合成中…文字較長,可能需要一分鐘以上" } else { "合成中…" }, false);
    }

    fn poll(&mut self) {
        let Some(receive) = &self.pending else { return };
        let result = match receive.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("合成程序意外中止".into()),
            Ok(result) => result,
        };
        self.pending = None;
        match result {
            Ok(clip) => {
                self.say(format!("完成,已存到 output\\{}", clip.name), false);
                self.name.clear();
                self.clips.insert(0, clip);
                self.playing = self.playing.map(|i| i + 1);
            }
            Err(message) => self.say(message, true),
        }
    }

    fn play(&mut self, index: usize) -> Result<(), String> {
        let fail = |e: &dyn std::fmt::Display| format!("無法播放:{e}");
        // 每次重新開啟裝置,耳機插拔後仍能播放
        self.audio = None;
        let mut sink = DeviceSinkBuilder::open_default_sink().map_err(|e| fail(&e))?;
        sink.log_on_drop(false);
        let player = Player::connect_new(sink.mixer());
        let source = Decoder::try_from(Cursor::new(self.clips[index].data.clone())).map_err(|e| fail(&e))?;
        player.append(source);
        self.audio = Some((sink, player));
        self.playing = Some(index);
        Ok(())
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(TITLE).size(26.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dark = ui.visuals().dark_mode;
                if ui.button(if dark { "切換淺色" } else { "切換深色" }).clicked() {
                    let (theme, name) = if dark { (Theme::Light, "light") } else { (Theme::Dark, "dark") };
                    set_theme(ui.ctx(), theme.into());
                    // 記不住配色不影響使用
                    let _ = fs::create_dir_all(&self.settings)
                        .and_then(|()| fs::write(self.settings.join("theme"), name));
                }
            });
        });
    }

    fn write_column(&mut self, ui: &mut egui::Ui) {
        label(ui, "要唸的文字");
        egui::ScrollArea::vertical().id_salt("text").max_height(200.0).min_scrolled_height(200.0).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut self.text).desired_rows(8).desired_width(f32::INFINITY));
        });
        label(ui, "檔名（可留空,自動編號）");
        ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("tts_001").desired_width(f32::INFINITY));
        ui.add_space(6.0);
        let go = egui::Button::new(RichText::new("合成並存檔").size(16.0).strong().color(Color32::WHITE))
            .fill(RED);
        let size = [ui.available_width(), 44.0];
        let enabled = self.pending.is_none();
        if ui.add_enabled_ui(enabled, |ui| ui.add_sized(size, go)).inner.clicked() {
            self.start(ui.ctx());
        }
        if !self.message.is_empty() {
            let text = RichText::new(&self.message);
            ui.label(if self.failed { text.color(ui.visuals().error_fg_color).strong() } else { text });
        }
    }

    fn settings_column(&mut self, ui: &mut egui::Ui) {
        label(ui, "語音");
        segments(ui, &mut self.voice, &[(0, VOICES[0].1), (1, VOICES[1].1), (2, VOICES[2].1)]);
        label(ui, "檔案格式");
        segments(ui, &mut self.wav, &[(false, ".mp3"), (true, ".wav")]);
        label(ui, "音量單位");
        segments(ui, &mut self.decibel, &[(false, "百分比"), (true, "dB")]);
        ui.add_space(6.0);
        if self.decibel {
            let slider = egui::Slider::new(&mut self.gain_db, -20.0..=3.0)
                .step_by(0.5)
                .custom_formatter(|v, _| format!("{v:+.1} dB"));
            row(ui, "音量", slider);
        } else {
            row(ui, "音量", egui::Slider::new(&mut self.volume, -90..=50).custom_formatter(|v, _| format!("{v:+}%")));
        }
        row(ui, "語速", egui::Slider::new(&mut self.rate, -50..=100).custom_formatter(|v, _| format!("{v:+}%")));
        row(ui, "音調", egui::Slider::new(&mut self.pitch, -50..=50).custom_formatter(|v, _| format!("{v:+}Hz")));
        if self.voice == 2 {
            let hint = "雲哲目前不穩定,服務可能不回傳音訊。失敗時請稍後再試,或換一個語音。";
            ui.label(RichText::new(hint).color(ui.visuals().error_fg_color));
        }
        if ui.button("全部歸零").clicked() {
            (self.volume, self.gain_db, self.rate, self.pitch) = (0, 0.0, 0, 0);
        }
    }

    fn results(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            label(ui, "合成結果");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("開啟資料夾").clicked() {
                    let opened = fs::create_dir_all(&self.output).is_ok() && shell_open(&self.output.to_string_lossy());
                    if !opened {
                        self.say(format!("無法開啟 {}", self.output.display()), true);
                    }
                }
            });
        });
        let playing = self.audio.as_ref().filter(|(_, p)| !p.empty()).and(self.playing);
        let mut clicked = None;
        for (i, clip) in self.clips.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.button(if playing == Some(i) { "停止" } else { "試聽" }).clicked() {
                    clicked = Some(i);
                }
                ui.label(format!("{:.1} 秒", clip.seconds));
                ui.label(&clip.name);
            });
        }
        match clicked {
            Some(i) if playing == Some(i) => self.audio = None,
            Some(i) => {
                if let Err(message) = self.play(i) {
                    self.say(message, true);
                }
            }
            None => {}
        }
        // 播放中要持續重畫,播完按鈕才會變回「試聽」
        if playing.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        let page = egui::Frame::central_panel(ui.style()).inner_margin(20.0);
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.header(ui);
                ui.add_space(8.0);
                if ui.available_width() >= 640.0 {
                    let gap = 28.0;
                    let left = (ui.available_width() - gap) * 0.55;
                    let right = ui.available_width() - gap - left;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.allocate_ui_with_layout(egui::vec2(left, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(left);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            self.write_column(ui);
                        });
                        ui.allocate_ui_with_layout(egui::vec2(right, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(right);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            self.settings_column(ui);
                        });
                    });
                } else {
                    self.write_column(ui);
                    self.settings_column(ui);
                }
                if !self.clips.is_empty() {
                    self.results(ui);
                }
            });
        });
    }
}

fn label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).strong());
}

/// 等寬的分段選擇按鈕。
fn segments<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, choices: &[(T, &str)]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let count = choices.len() as f32;
        let width = (ui.available_width() - 2.0 * (count - 1.0)) / count;
        for &(choice, text) in choices {
            let button = egui::Button::selectable(*value == choice, text).frame_when_inactive(true);
            if ui.add_sized([width, 36.0], button).clicked() {
                *value = choice;
            }
        }
    });
}

fn row(ui: &mut egui::Ui, name: &str, slider: egui::Slider<'_>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).strong());
        ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(60.0);
        ui.add(slider);
    });
}

fn set_theme(ctx: &egui::Context, preference: ThemePreference) {
    ctx.set_theme(preference);
    // 讓視窗標題列跟著變色
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(match preference {
        ThemePreference::Dark => egui::SystemTheme::Dark,
        ThemePreference::Light => egui::SystemTheme::Light,
        ThemePreference::System => egui::SystemTheme::SystemDefault,
    }));
}

/// egui 內建字型沒有中文,改用系統的微軟正黑體。
fn setup_style(ctx: &egui::Context) -> Result<(), String> {
    let windows = env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let path = windows.join("Fonts").join("msjh.ttc");
    let data = fs::read(&path).map_err(|e| format!("無法讀取字型 {}:{e}", path.display()))?;
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("msjh".into(), Arc::new(FontData::from_owned(data)));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().insert(0, "msjh".into());
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        for font in style.text_styles.values_mut() {
            font.size = font.size.max(15.0);
        }
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 32.0;
        style.visuals.selection.bg_fill = RED;
        style.visuals.selection.stroke.color = Color32::WHITE;
    });
    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let exe = env::current_exe()?;
    let output = exe.parent().ok_or("找不到程式所在資料夾")?.join("output");
    let settings = env::var_os("LOCALAPPDATA").map_or_else(env::temp_dir, PathBuf::from).join("TaiwanTTS");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([820.0, 600.0])
            .with_min_inner_size([400.0, 480.0])
            .with_icon(egui::IconData::default()),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx)?;
            match fs::read_to_string(settings.join("theme")).as_deref() {
                Ok("dark") => set_theme(&cc.egui_ctx, ThemePreference::Dark),
                Ok("light") => set_theme(&cc.egui_ctx, ThemePreference::Light),
                // 沒選過就跟隨系統
                _ => {}
            }
            Ok(Box::new(App::new(output, settings)))
        }),
    )?;
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        show_error(&format!("程式無法啟動:{err}"));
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
    fn strips_extension() {
        for (input, stem) in [("a.MP3", "a"), ("a.wav", "a"), ("a", "a"), ("中文", "中文"), ("a.txt", "a.txt")] {
            assert_eq!(strip_audio_ext(input), stem);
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
