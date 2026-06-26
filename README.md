# Edge TTS — 台灣女聲文字轉語音

使用微軟 Edge 線上語音服務（[edge-tts](https://github.com/rany2/edge-tts)）做文字轉語音（TTS），預設台灣女聲 `zh-TW-HsiaoChenNeural`，並提供兩種音量控制機制。

## 需求

- Python 3.10+
- 外網連線（edge-tts 走 WebSocket 連微軟服務）
- ffmpeg（**僅 dB 音量控制需要**）

## 安裝

```powershell
# Python 套件
pip install -r requirements.txt          # edge-tts, pydub

# ffmpeg（僅機制 ② dB 控制需要）
winget install Gyan.FFmpeg               # Windows，裝完需重開終端機讓 PATH 生效
```

## 快速開始

### 互動選單(推薦)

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

- 未指定檔名時自動取 `output/tts_NNN.mp3` 的下一個未用編號
- 切到 dB 模式需 ffmpeg(見下方〈音量控制 ②〉)
- 啟動時會自動切換主控台為 UTF-8,中文一般不會亂碼

### 跑示範 demo

```powershell
python tts_core.py
```

會在 `output/` 產出四個示範檔：

| 檔案 | 機制 | 說明 |
|------|------|------|
| `normal.mp3` | 原生 | `+0%` 原音量 |
| `louder.mp3` | 原生 | `volume="+50%"` 放大 |
| `quiet.mp3` | dB | `gain_db=-6.0`（振幅 ×0.50） |
| `text_input.mp3` | 範例 | `text_input(..., volume_ratio=0.7)` |

## 音量控制

### ① 原生百分比（不需 ffmpeg，推薦）

走 edge-tts 的 SSML `volume` 參數，在合成階段直接調整：

```python
import asyncio
from tts_core import text_to_speech, ratio_to_volume_str

asyncio.run(text_to_speech("你好", "out.mp3", volume="+50%"))   # 放大 50%
asyncio.run(text_to_speech("你好", "out.mp3", volume="-30%"))   # 縮小 30%

# 習慣用振幅比例時，可換算成百分比字串
ratio_to_volume_str(1.5)   # -> '+50%'
ratio_to_volume_str(0.5)   # -> '-50%'
```

### ② 分貝（dB）精準控制（需 ffmpeg）

先以原音量合成，再用 pydub 套增益，可精確到分貝：

```python
import asyncio
from tts_core import text_to_speech_db

asyncio.run(text_to_speech_db("你好", "out.mp3", gain_db=-6.0))  # 約一半音量
```

換算關係：`振幅倍率 = 10 ** (gain_db / 20)`，例如 `+6 dB ≈ ×2`、`-6 dB ≈ ×0.5`。

## API

| 函式 | 說明 |
|------|------|
| `text_to_speech(text, output_path, voice, volume, rate, pitch)` | 原生參數合成（音量百分比、語速、音調） |
| `text_to_speech_db(text, output_path, voice, gain_db, rate, pitch)` | dB 精準音量控制（需 ffmpeg） |
| `text_input(text, volume_ratio)` | 最簡範例：文字 + 振幅比例 → mp3 |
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
| dB 模式報找不到 ffmpeg | 確認 ffmpeg 已安裝並在 PATH（`ffmpeg -version` 可驗證） |
| 合成失敗 / 逾時 | 多半是無外網或語音型號打錯 |
