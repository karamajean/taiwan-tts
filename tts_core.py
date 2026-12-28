# -*- coding: utf-8 -*-
"""
tts_core.py
==================
台灣女聲文字轉語音(TTS)核心模組,使用微軟 Edge 線上語音服務(edge-tts)。

直接執行本檔(python tts_core.py)會跑固定範例 demo;
互動選單請改用 tts_menu.py。

提供兩種音量控制機制:
  1. 原生百分比控制:走 edge-tts 的 SSML `volume` 參數,在合成階段調整,
     速度快,缺點是只能用相對百分比。
  2. 分貝(dB)精準控制:先合成,再用 pydub 套用增益,可用 dB / 振幅比例
     精確調整。

需安裝:
  pip install -r requirements.txt          # edge-tts, pydub
系統依賴:
  輸出為 wav,需 ffmpeg 在 PATH 中(Windows 可用 winget install Gyan.FFmpeg)
"""

import asyncio
import math
from pathlib import Path

import edge_tts

# ──────────────────────────────────────────────────────────────────────────
# 常數設定
# ──────────────────────────────────────────────────────────────────────────

# 台灣女生口音(曉臻)。其他可選台灣語音:
#   zh-TW-HsiaoYuNeural   (曉雨,女)
#   zh-TW-YunJheNeural    (雲哲,男)
VOICE = "zh-TW-HsiaoChenNeural"

# 預設輸出資料夾
OUTPUT_DIR = Path(__file__).parent / "output"


# ──────────────────────────────────────────────────────────────────────────
# 工具函式:把「振幅比例」轉成 edge-tts 需要的百分比字串
# ──────────────────────────────────────────────────────────────────────────

def ratio_to_volume_str(ratio: float) -> str:
    """
    將振幅比例(1.0 = 原音量)轉成 edge-tts 的 volume 參數字串。

    edge-tts 的 volume 是「相對增減百分比」,格式必須是 '+50%' / '-30%'。
      ratio = 1.0  ->  '+0%'   (原音量)
      ratio = 1.5  ->  '+50%'  (放大 50%)
      ratio = 0.5  ->  '-50%'  (縮小 50%)

    :param ratio: 振幅比例,需 > 0。
    :return: 形如 '+50%' / '-50%' 的字串。
    """
    if ratio <= 0:
        raise ValueError(f"音量比例必須 > 0,收到 {ratio}")

    percent = round((ratio - 1.0) * 100)
    # edge-tts 要求一定要帶正負號
    return f"{percent:+d}%"


# ──────────────────────────────────────────────────────────────────────────
# 機制一:原生百分比音量控制
# ──────────────────────────────────────────────────────────────────────────

async def text_to_speech(
    text: str,
    output_path: str | Path,
    voice: str = VOICE,
    volume: str = "+0%",
    rate: str = "+0%",
    pitch: str = "+0Hz",
) -> Path:
    """
    用 edge-tts 原生參數合成語音並存檔。

    副檔名為 .wav 時會先合成 mp3 再轉成 wav(需 pydub + ffmpeg);
    其他副檔名直接寫出 edge-tts 回傳的 mp3。

    :param text:        要轉換的文字。
    :param output_path: 輸出檔路徑(.wav / .mp3)。
    :param voice:       語音型號,預設台灣女聲 HsiaoChen。
    :param volume:      音量,相對百分比字串,如 '+50%' / '-30%'。
    :param rate:        語速,如 '+10%' / '-10%'。
    :param pitch:       音調,如 '+5Hz' / '-5Hz'。
    :return: 實際寫出的檔案路徑。
    :raises ValueError:        參數不合法(文字為空等)。
    :raises edge_tts.exceptions.NoAudioReceived: 服務未回傳音訊。
    :raises Exception:         其他網路 / 服務錯誤(外網連線必要)。
    """
    if not text or not text.strip():
        raise ValueError("text 不可為空字串")

    output_path = Path(output_path)
    output_path.parent.mkdir(parents=True, exist_ok=True)

    # edge-tts 服務只回傳 mp3;要輸出 wav 時先合成到暫存 mp3 再轉檔
    if output_path.suffix.lower() == ".wav":
        tmp_path = output_path.with_name(output_path.stem + "_raw.mp3")
        try:
            await text_to_speech(text, tmp_path, voice=voice, volume=volume, rate=rate, pitch=pitch)
            _convert_audio(tmp_path, output_path)
        finally:
            if tmp_path.exists():
                tmp_path.unlink()
        return output_path

    try:
        # Communicate 會用 WebSocket 串流向 Edge 服務取得音訊
        communicate = edge_tts.Communicate(
            text=text,
            voice=voice,
            volume=volume,
            rate=rate,
            pitch=pitch,
        )
        # save() 內部會逐段接收並寫檔,屬於 async I/O
        await communicate.save(str(output_path))
    except edge_tts.exceptions.NoAudioReceived:
        # 通常是文字內容被服務判定為空 / 純符號
        raise
    except Exception as exc:  # noqa: BLE001 - 統一在呼叫端決定如何處理
        # 多半是網路問題(無外網)、語音型號打錯
        raise RuntimeError(f"TTS 合成失敗:{exc}") from exc

    if not output_path.exists() or output_path.stat().st_size == 0:
        raise RuntimeError("TTS 合成完成但輸出檔為空,請檢查網路與語音型號")

    return output_path


def _convert_audio(src: Path, dst: Path, gain_db: float = 0.0) -> None:
    """
    用 pydub 讀入 mp3、套用增益後,依 dst 副檔名(wav / mp3)輸出。

    :raises RuntimeError: 缺少 pydub 或 ffmpeg 時。
    """
    try:
        from pydub import AudioSegment
    except ImportError as exc:
        raise RuntimeError("輸出 wav / dB 控制需要 pydub,請先 pip install pydub") from exc

    try:
        audio = AudioSegment.from_file(src, format="mp3")
        if gain_db:
            audio = audio + gain_db  # pydub 的 +/- 運算子單位就是 dB
        audio.export(dst, format=dst.suffix.lstrip(".").lower() or "wav")
    except FileNotFoundError as exc:
        # pydub 找不到 ffmpeg 時會丟這個
        raise RuntimeError(
            "找不到 ffmpeg,輸出 wav / dB 音量控制需要 ffmpeg 並加入 PATH"
        ) from exc


# ──────────────────────────────────────────────────────────────────────────
# 機制二:分貝(dB)精準音量控制(需 ffmpeg + pydub)
# ──────────────────────────────────────────────────────────────────────────

async def text_to_speech_db(
    text: str,
    output_path: str | Path,
    voice: str = VOICE,
    gain_db: float = 0.0,
    rate: str = "+0%",
    pitch: str = "+0Hz",
) -> Path:
    """
    先用原音量合成,再以 pydub 套用 dB 增益做精準音量控制。

    dB 與振幅倍率關係:倍率 = 10 ** (gain_db / 20)
      +6 dB  ≈ 振幅 ×2   (約兩倍大聲)
      -6 dB  ≈ 振幅 ×0.5 (約一半大聲)

    :param text:        要轉換的文字。
    :param output_path: 輸出檔路徑(.wav / .mp3,依副檔名決定格式)。
    :param voice:       語音型號。
    :param gain_db:     增益分貝,正數放大、負數縮小,0 為不變。
    :param rate:        語速,如 '+10%' / '-10%'(合成階段套用)。
    :param pitch:       音調,如 '+5Hz' / '-5Hz'(合成階段套用)。
    :return: 實際寫出的檔案路徑。
    :raises RuntimeError: 缺少 ffmpeg 或 pydub 時。
    """
    output_path = Path(output_path)
    output_path.parent.mkdir(parents=True, exist_ok=True)

    # 1) 先以原音量合成到暫存 mp3(語速 / 音調在此階段一併套用)
    tmp_path = output_path.with_name(output_path.stem + "_raw.mp3")
    try:
        await text_to_speech(text, tmp_path, voice=voice, volume="+0%", rate=rate, pitch=pitch)
        # 2) 載入後套用 dB 增益,並依輸出副檔名轉檔
        _convert_audio(tmp_path, output_path, gain_db=gain_db)
    finally:
        # 清掉暫存檔
        if tmp_path.exists():
            tmp_path.unlink()

    factor = 10 ** (gain_db / 20)
    print(f"  套用增益 {gain_db:+.1f} dB(振幅 ×{factor:.2f})")
    return output_path


# ──────────────────────────────────────────────────────────────────────────
# 範例呼叫
# ──────────────────────────────────────────────────────────────────────────

async def text_input(text: str, volume_ratio: float = 1.0) -> Path:
    """
    最簡範例:輸入文字 + 振幅比例,輸出一個 wav。

    :param text:         要唸的文字。
    :param volume_ratio: 振幅比例(1.0 原音量、1.5 放大、0.5 縮小)。
    :return: 輸出檔路徑。
    """
    volume_str = ratio_to_volume_str(volume_ratio)
    out = OUTPUT_DIR / "text_input.wav"
    print(f"合成中:voice={VOICE} volume={volume_str}")
    path = await text_to_speech(text, out, volume=volume_str)
    print(f"完成 -> {path}")
    return path


async def main() -> None:
    """三種音量控制的示範。"""
    sample = "你好,這是台灣女生的語音測試,現在正在示範音量控制。"

    # (1) 原音量
    await text_to_speech(sample, OUTPUT_DIR / "normal.wav", volume="+0%")
    print("normal.wav  原音量")

    # (2) 原生百分比放大 50%
    await text_to_speech(sample, OUTPUT_DIR / "louder.wav", volume="+50%")
    print("louder.wav  +50% 百分比放大")

    # (3) dB 精準控制:-6 dB(約一半音量)
    await text_to_speech_db(sample, OUTPUT_DIR / "quiet.wav", gain_db=-6.0)
    print("quiet.wav   -6 dB 精準縮小")

    # (4) text_input 範例:用振幅比例 0.7
    await text_input("這是 text_input 範例,音量設為原本的七成。", volume_ratio=0.7)


if __name__ == "__main__":
    # Windows 上 asyncio 預設事件迴圈即可;直接跑主程式
    asyncio.run(main())
