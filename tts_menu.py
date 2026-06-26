# -*- coding: utf-8 -*-
"""
tts_menu.py
============
互動選單式的 Edge TTS 台灣語音工具。

跑起來會顯示一個選單,用「數字」選操作或改設定;設定會一直保留到你離開。
合成完成後只存檔到 output/(不自動播放)。

直接執行:
    python tts_menu.py

依賴與 tts_core.py 相同:
    edge-tts          (必要)
    pydub + ffmpeg    (僅「dB 精準音量」模式需要)
"""

import asyncio
import sys
from pathlib import Path

# 重用 tts_core 既有的合成函式,本檔不重寫合成邏輯
from tts_core import (
    text_to_speech,
    text_to_speech_db,
    VOICE,
    OUTPUT_DIR,
)


# ──────────────────────────────────────────────────────────────────────────
# 可選語音(型號, 顯示名)
# ──────────────────────────────────────────────────────────────────────────

VOICES = [
    ("zh-TW-HsiaoChenNeural", "曉臻(女)"),
    ("zh-TW-HsiaoYuNeural", "曉雨(女)"),
    ("zh-TW-YunJheNeural", "雲哲(男)"),
]


def voice_label(model: str) -> str:
    """把語音型號轉成好讀的顯示名,找不到就原樣回傳。"""
    for m, name in VOICES:
        if m == model:
            return name
    return model


# ──────────────────────────────────────────────────────────────────────────
# 設定狀態(一次 session 的當前設定)
# ──────────────────────────────────────────────────────────────────────────

def default_settings() -> dict:
    return {
        "voice": VOICE,
        "volume_mode": "percent",  # percent | db
        "volume": "+0%",           # 百分比模式用
        "gain_db": 0.0,            # dB 模式用
        "rate": "+0%",
        "pitch": "+0Hz",
    }


# ──────────────────────────────────────────────────────────────────────────
# 輸入正規化:讓使用者可以只打數字(空輸入 = 沿用原值,無效 = raise ValueError)
# ──────────────────────────────────────────────────────────────────────────

def norm_percent(s: str, current: str) -> str:
    """'50' / '+50' / '50%' -> '+50%';空字串沿用 current。"""
    s = s.strip()
    if s == "":
        return current
    s = s.replace("%", "").replace(" ", "")
    v = int(round(float(s)))  # 非數字會 raise ValueError
    return f"{v:+d}%"


def norm_hz(s: str, current: str) -> str:
    """'5' / '+5' / '5Hz' -> '+5Hz';空字串沿用 current。"""
    s = s.strip()
    if s == "":
        return current
    s = s.lower().replace("hz", "").replace(" ", "")
    v = int(round(float(s)))
    return f"{v:+d}Hz"


def norm_db(s: str, current: float) -> float:
    """'-6' -> -6.0;空字串沿用 current。"""
    s = s.strip()
    if s == "":
        return current
    return float(s)


# ──────────────────────────────────────────────────────────────────────────
# 輸出檔名:預設取 output/tts_NNN.mp3 的下一個未用編號
# ──────────────────────────────────────────────────────────────────────────

def next_default_path() -> Path:
    OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
    i = 1
    while True:
        p = OUTPUT_DIR / f"tts_{i:03d}.mp3"
        if not p.exists():
            return p
        i += 1


# ──────────────────────────────────────────────────────────────────────────
# 合成:依目前模式選用對應的合成函式
# ──────────────────────────────────────────────────────────────────────────

async def synthesize(settings: dict, text: str, out: Path) -> Path:
    if settings["volume_mode"] == "db":
        return await text_to_speech_db(
            text, out,
            voice=settings["voice"],
            gain_db=settings["gain_db"],
            rate=settings["rate"],
            pitch=settings["pitch"],
        )
    return await text_to_speech(
        text, out,
        voice=settings["voice"],
        volume=settings["volume"],
        rate=settings["rate"],
        pitch=settings["pitch"],
    )


# ──────────────────────────────────────────────────────────────────────────
# 選單顯示與各項操作
# ──────────────────────────────────────────────────────────────────────────

def show_menu(settings: dict) -> None:
    if settings["volume_mode"] == "db":
        vol = f"{settings['gain_db']:+.1f} dB(精準模式,需 ffmpeg)"
    else:
        vol = f"{settings['volume']}(百分比模式)"

    print()
    print("========= Edge TTS 台灣語音 =========")
    print(f"  語音 : {voice_label(settings['voice'])}"
          f"    語速 : {settings['rate']}"
          f"    音調 : {settings['pitch']}")
    print(f"  音量 : {vol}")
    print("-------------------------------------")
    print("  1. 輸入文字 → 合成並存檔")
    print("  2. 選擇語音")
    print("  3. 設定音量")
    print("  4. 設定語速")
    print("  5. 設定音調")
    print("  6. 切換音量機制(百分比 ⇄ dB)")
    print("  0. 離開")
    print("=====================================")


def choose_voice(settings: dict) -> None:
    print("\n選擇語音:")
    for idx, (model, name) in enumerate(VOICES, 1):
        mark = "  ← 目前" if model == settings["voice"] else ""
        print(f"  {idx}. {name:<8} {model}{mark}")
    raw = input("輸入編號(Enter 不變): ").strip()
    if raw == "":
        return
    if raw.isdigit() and 1 <= int(raw) <= len(VOICES):
        settings["voice"] = VOICES[int(raw) - 1][0]
        print(f"已設定語音為 {voice_label(settings['voice'])}")
    else:
        print("編號無效,維持原值。")


def set_volume(settings: dict) -> None:
    if settings["volume_mode"] == "db":
        print("\n目前為 dB 精準模式。範例:-6(約一半)、+6(約兩倍)")
        raw = input(f"輸入增益 dB(目前 {settings['gain_db']:+.1f},Enter 不變): ")
        try:
            settings["gain_db"] = norm_db(raw, settings["gain_db"])
            print(f"已設定為 {settings['gain_db']:+.1f} dB")
        except ValueError:
            print("輸入無效,維持原值。")
    else:
        print("\n目前為百分比模式。範例:+50(放大五成)、-30(縮小三成)")
        raw = input(f"輸入音量百分比(目前 {settings['volume']},Enter 不變): ")
        try:
            settings["volume"] = norm_percent(raw, settings["volume"])
            print(f"已設定音量為 {settings['volume']}")
        except ValueError:
            print("輸入無效,維持原值。")


def set_rate(settings: dict) -> None:
    print("\n語速範例:+10(快一成)、-10(慢一成)")
    raw = input(f"輸入語速百分比(目前 {settings['rate']},Enter 不變): ")
    try:
        settings["rate"] = norm_percent(raw, settings["rate"])
        print(f"已設定語速為 {settings['rate']}")
    except ValueError:
        print("輸入無效,維持原值。")


def set_pitch(settings: dict) -> None:
    print("\n音調範例:+5(高 5Hz)、-5(低 5Hz)")
    raw = input(f"輸入音調 Hz(目前 {settings['pitch']},Enter 不變): ")
    try:
        settings["pitch"] = norm_hz(raw, settings["pitch"])
        print(f"已設定音調為 {settings['pitch']}")
    except ValueError:
        print("輸入無效,維持原值。")


def toggle_mode(settings: dict) -> None:
    if settings["volume_mode"] == "percent":
        settings["volume_mode"] = "db"
        print("\n已切換為 dB 精準模式(需 ffmpeg)。音量改用『增益 dB』設定。")
    else:
        settings["volume_mode"] = "percent"
        print("\n已切換為百分比模式(不需 ffmpeg)。音量改用『百分比』設定。")


def do_synth(settings: dict) -> None:
    text = input("\n要唸的文字: ").strip()
    if text == "":
        print("文字為空,已取消。")
        return

    default = next_default_path()
    name = input(f"輸出檔名(Enter = {default.name}): ").strip()
    if name == "":
        out = default
    else:
        if not name.lower().endswith(".mp3"):
            name += ".mp3"
        out = OUTPUT_DIR / name

    print(f"合成中...(語音 {voice_label(settings['voice'])})")
    try:
        path = asyncio.run(synthesize(settings, text, out))
        print(f"完成 → {path}")
    except Exception as exc:  # noqa: BLE001 - 互動工具:把錯誤訊息直接回報給使用者
        print(f"合成失敗:{exc}")


# ──────────────────────────────────────────────────────────────────────────
# 主迴圈
# ──────────────────────────────────────────────────────────────────────────

def main() -> None:
    # Windows 主控台預設可能不是 UTF-8,先嘗試切成 UTF-8 避免中文亂碼
    try:
        sys.stdout.reconfigure(encoding="utf-8")
        sys.stdin.reconfigure(encoding="utf-8")
    except Exception:  # noqa: BLE001 - 切換失敗不影響功能,只是中文可能顯示異常
        pass

    settings = default_settings()
    actions = {
        "1": do_synth,
        "2": choose_voice,
        "3": set_volume,
        "4": set_rate,
        "5": set_pitch,
        "6": toggle_mode,
    }

    while True:
        show_menu(settings)
        try:
            choice = input("請選擇: ").strip()
        except (EOFError, KeyboardInterrupt):
            print("\n再見!")
            break

        if choice == "0":
            print("再見!")
            break

        action = actions.get(choice)
        if action is None:
            print("沒有這個選項,請重新輸入。")
            continue
        action(settings)


if __name__ == "__main__":
    main()
