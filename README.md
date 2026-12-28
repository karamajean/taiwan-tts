# Edge TTS — 台灣女聲文字轉語音

使用微軟 Edge 線上語音服務（[edge-tts](https://github.com/rany2/edge-tts)）做文字轉語音（TTS），預設台灣女聲 `zh-TW-HsiaoChenNeural`，並提供兩種音量控制機制。

一般使用請直接看下面的〈視窗程式〉，不需要 Python。終端機選單與 Python API 的說明在後面。

## 視窗程式（TaiwanTTS.exe）

點兩下 `start_rust.bat` 就會開啟視窗，合成、試聽、存檔都在裡面完成，不需要 Python 或 ffmpeg。

- `dist/TaiwanTTS.exe` 不存在時（例如剛 clone），`start_rust.bat` 會先自動編譯，約需 1～2 分鐘
- 可選 `.mp3` 或 `.wav`，並調整語音、音量（百分比或 dB）、語速與音調
- 檔案存在 exe 旁的 `output/`；檔名留空會自動編號，同名檔案不會被覆蓋
- 右上角可切換深色 / 淺色，下次開啟會沿用

執行需要 Windows、WebView2 Runtime（Windows 11 已內建）與外網連線。文字會送到微軟的線上服務，請勿輸入機密內容。

### 編譯

需要 [Rust](https://rustup.rs)（MSVC 工具鏈，另需 Visual Studio 的 C++ 建置工具）：

```powershell
cd rust
cargo build --release
```

產物在 `rust/target/release/TaiwanTTS.exe`，請複製到 `dist/`。介面在 `index.html`，編譯時會內嵌進 exe；改過之後要重新編譯，因為 `dist/` 已有 exe 時 `start_rust.bat` 不會重編。

### 用瀏覽器開啟

- **Edge**：直接開啟 `index.html`，檔案會存到瀏覽器的下載資料夾
- **其他瀏覽器**：安裝下面的 Python 需求後執行 `python tts_web.py`

## Python 需求

- Python 3.10+
- 外網連線（edge-tts 走 WebSocket 連微軟服務）
- ffmpeg（**輸出 wav 需要**；edge-tts 只回傳 mp3，需經 ffmpeg 轉檔）

## 安裝

```powershell
# Python 套件
pip install -r requirements.txt          # edge-tts, pydub

# ffmpeg（輸出 wav 需要）
winget install Gyan.FFmpeg               # Windows，裝完需重開終端機讓 PATH 生效
```

## 快速開始

### 互動選單

```powershell
python tts_menu.py
```

啟動後以「數字」操作的選單,設定會保留到離開,合成結果只存到 `output/`(不自動播放):

```
========= Edge TTS 台灣語音 =========
  語音 : 曉臻(女)    語速 : +0%    音調 : +0Hz
  音量 : +0%(百分比模式)
-------------------------------------
  1. 輸入文字 → 合成並存檔
  2. 選擇語音
  3. 設定音量
  4. 設定語速
  5. 設定音調
  6. 切換音量機制(百分比 ⇄ dB)
  0. 離開
=====================================
```

- 未指定檔名時自動取 `output/tts_NNN.wav` 的下一個未用編號
- 啟動時會自動切換主控台為 UTF-8,中文一般不會亂碼

### 跑示範 demo

```powershell
python tts_core.py
```

會在 `output/` 產出四個示範檔：

| 檔案 | 機制 | 說明 |
|------|------|------|
| `normal.wav` | 原生 | `+0%` 原音量 |
| `louder.wav` | 原生 | `volume="+50%"` 放大 |
| `quiet.wav` | dB | `gain_db=-6.0`（振幅 ×0.50） |
| `text_input.wav` | 範例 | `text_input(..., volume_ratio=0.7)` |

## 音量控制

### ① 原生百分比（推薦）

走 edge-tts 的 SSML `volume` 參數，在合成階段直接調整：

```python
import asyncio
from tts_core import text_to_speech, ratio_to_volume_str

asyncio.run(text_to_speech("你好", "out.wav", volume="+50%"))   # 放大 50%
asyncio.run(text_to_speech("你好", "out.wav", volume="-30%"))   # 縮小 30%

# 習慣用振幅比例時，可換算成百分比字串
ratio_to_volume_str(1.5)   # -> '+50%'
ratio_to_volume_str(0.5)   # -> '-50%'
```

### ② 分貝（dB）精準控制

先以原音量合成，再用 pydub 套增益，可精確到分貝：

```python
import asyncio
from tts_core import text_to_speech_db

asyncio.run(text_to_speech_db("你好", "out.wav", gain_db=-6.0))  # 約一半音量
```

換算關係：`振幅倍率 = 10 ** (gain_db / 20)`，例如 `+6 dB ≈ ×2`、`-6 dB ≈ ×0.5`。

## API

| 函式 | 說明 |
|------|------|
| `text_to_speech(text, output_path, voice, volume, rate, pitch)` | 原生參數合成（音量百分比、語速、音調） |
| `text_to_speech_db(text, output_path, voice, gain_db, rate, pitch)` | dB 精準音量控制 |
| `text_input(text, volume_ratio)` | 最簡範例：文字 + 振幅比例 → wav |
| `ratio_to_volume_str(ratio)` | 振幅比例轉 edge-tts 百分比字串 |

所有合成函式皆為 `async`，請以 `await` 或 `asyncio.run(...)` 呼叫。

## 語音型號

預設 `zh-TW-HsiaoChenNeural`（曉臻，女）。其他台灣語音：

| 型號 | 說明 |
|------|------|
| `zh-TW-HsiaoChenNeural` | 曉臻（女，預設） |
| `zh-TW-HsiaoYuNeural` | 曉雨（女） |
| `zh-TW-YunJheNeural` | 雲哲（男） |

列出所有可用語音：

```powershell
edge-tts --list-voices
```

## 疑難排解

| 問題 | 處理 |
|------|------|
| 主控台中文亂碼 | 顯示問題而非錯誤；`tts_menu.py` 已自動切 UTF-8,通常不需處理;直接跑 `tts_core.py` 若亂碼,以 `chcp 65001` 或設環境變數 `PYTHONUTF8=1` 後再執行 |
| `NoAudioReceived` | 文字為空或全是符號，服務未回傳音訊 |
| 合成失敗，訊息含 403 | edge-tts 太舊，執行 `python -m pip install -U -r requirements.txt` |
| 雲哲語音沒有回傳音訊 | 服務端不穩定（2026-12-28 實測），稍後再試或換其他語音 |
| 報找不到 ffmpeg | 確認 ffmpeg 已安裝並在 PATH（`ffmpeg -version` 可驗證） |
| 合成失敗 / 逾時 | 多半是無外網或語音型號打錯 |

## 第三方授權

`index.html` 中連線微軟語音服務的程式碼（`edgeTTS` 區塊）移植自 [edge-tts](https://github.com/rany2/edge-tts) 7.4.3，以 LGPLv3 授權，並內嵌於 `TaiwanTTS.exe`。條款全文見 [`licenses/edge-tts/`](licenses/edge-tts/)，散布 exe 時請一併附上。
