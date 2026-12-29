# TaiwanTTS — 台灣語音合成

使用微軟 Edge 線上語音服務（[edge-tts](https://github.com/rany2/edge-tts)）做文字轉語音（TTS），預設台灣女聲 `zh-TW-HsiaoChenNeural`，並提供兩種音量控制機制。

## 視窗程式（TaiwanTTS.exe）

點兩下 `start_rust.bat` 就會開啟視窗，合成、試聽、存檔都在裡面完成。

![TaiwanTTS 主畫面](docs/screenshot.png)

- `dist/TaiwanTTS.exe` 不存在時（例如剛 clone），`start_rust.bat` 會先自動編譯，約需 3 分鐘
- 可選 `.mp3` 或 `.wav`，並調整語音、音量（百分比或 dB）、語速與音調
- 檔案存在 exe 旁的 `output/`；檔名留空會自動編號，同名檔案不會被覆蓋
- 右上角可切換深色 / 淺色，下次開啟會沿用

程式以 Rust 寫成（介面用 [egui](https://github.com/emilk/egui)）。執行需要 Windows 與外網連線，目前不支援透過 proxy 連線。文字會送到微軟的線上服務，請勿輸入機密內容。

### 編譯

需要 [Rust](https://rustup.rs) 1.94 以上（MSVC 工具鏈，另需 Visual Studio 的 C++ 建置工具）：

```powershell
cd rust
cargo build --release
```

產物在 `rust/target/release/TaiwanTTS.exe`，請複製到 `dist/`。改過程式之後要重新編譯並複製，因為 `dist/` 已有 exe 時 `start_rust.bat` 不會重編。

- `rust/src/main.rs`：介面、試聽與存檔
- `rust/src/tts.rs`：語音服務連線與 wav 轉檔

測試用 `cargo test`；加上 `-- --include-ignored` 會一併做連網合成測試。

## 語音型號

預設 `zh-TW-HsiaoChenNeural`（曉臻，女）。其他台灣語音：

| 型號 | 說明 |
|------|------|
| `zh-TW-HsiaoChenNeural` | 曉臻（女，預設） |
| `zh-TW-HsiaoYuNeural` | 曉雨（女） |
| `zh-TW-YunJheNeural` | 雲哲（男） |

## 疑難排解

| 問題 | 處理 |
|------|------|
| 服務沒有回傳音訊 | 確認文字不是空白或全是符號 |
| 合成失敗 / 逾時 | 多半是無外網；若持續失敗，可能是服務改版，請對照新版 edge-tts 的 `constants.py` 與 `drm.py` 更新 `rust/src/tts.rs`，再重新編譯 |
| 雲哲語音沒有回傳音訊 | 服務端不穩定（2026-12-28 實測），稍後再試或換其他語音 |

> **聲明**：本專案不是微軟的官方工具，也未獲微軟認可。它以模擬 Edge 瀏覽器的方式使用線上語音服務，並非公開的正式 API，隨時可能失效。建議僅作個人用途，使用前請自行確認是否符合微軟的服務條款。

## 授權

Copyright (c) 2026 karamajean。本專案以 LGPLv3 授權，條款見 [`LICENSE`](LICENSE)，其引用的 GPLv3 全文見 [`COPYING`](COPYING)。

## 第三方授權

`rust/src/tts.rs` 中連線微軟語音服務的程式碼移植自 [edge-tts](https://github.com/rany2/edge-tts) 7.4.3，以 LGPLv3 授權，並編譯進 `TaiwanTTS.exe`。條款全文見 [`licenses/edge-tts/`](licenses/edge-tts/)，散布 exe 時請一併附上。
