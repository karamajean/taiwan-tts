# -*- coding: utf-8 -*-
"""
tts_web.py
===========
網頁 GUI 的本機伺服器:提供 index.html,並把頁面送來的設定交給既有函式合成。

直接執行(會自動開啟瀏覽器,按 Ctrl+C 結束):
    python tts_web.py

只使用標準函式庫,依賴與 tts_menu.py 相同。只接受本機連線。
"""

import asyncio
import json
import math
import re
import sys
import threading
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote

# 重用既有的合成與命名邏輯
from tts_core import OUTPUT_DIR
from tts_menu import VOICES, next_default_path, synthesize

HOST = "127.0.0.1"
PORT = 8765
INDEX = Path(__file__).parent / "index.html"
MAX_BODY = 1_000_000

# 一次只合成一個,避免自動編號撞名
_synth_lock = threading.Lock()


def valid_name(name: str) -> bool:
    """只接受單純檔名,不允許路徑或 Windows 禁用字元。"""
    return bool(name) and not re.search(r'[\\/:*?"<>|\x00-\x1f]', name)


def parse_request(data: dict) -> tuple[dict, str, str]:
    """驗證頁面送來的資料,回傳 (settings, text, name);不合法時 raise ValueError。"""
    text = str(data.get("text", "")).strip()
    if not text:
        raise ValueError("請先輸入要唸的文字")

    voice = data.get("voice")
    if voice not in [model for model, _ in VOICES]:
        raise ValueError("沒有這個語音")

    try:
        volume, rate, pitch = (int(data.get(k, 0)) for k in ("volume", "rate", "pitch"))
        gain_db = float(data.get("gain_db", 0))
    except (TypeError, ValueError, OverflowError):
        raise ValueError("音量、語速、音調必須是數字") from None
    if not math.isfinite(gain_db):
        raise ValueError("音量、語速、音調必須是數字")

    ext = data.get("format", "wav")
    if ext not in ("mp3", "wav"):
        raise ValueError("檔案格式必須是 mp3 或 wav")

    name = str(data.get("name", "")).strip()
    if name:
        name = re.sub(r"\.(mp3|wav)$", "", name, flags=re.IGNORECASE) + f".{ext}"
        if not valid_name(name):
            raise ValueError('檔名不可包含 \\ / : * ? " < > |')

    settings = {
        "voice": voice,
        "format": ext,
        "volume_mode": "db" if data.get("volume_mode") == "db" else "percent",
        "volume": f"{volume:+d}%",
        "gain_db": gain_db,
        "rate": f"{rate:+d}%",
        "pitch": f"{pitch:+d}Hz",
    }
    return settings, text, name


def next_path(ext: str) -> Path:
    """取下一個未用編號;mp3 與 wav 共用編號。"""
    path, n = next_default_path(), 1
    while path.exists() or path.with_suffix(".mp3").exists():
        path, n = OUTPUT_DIR / f"tts_{n:03d}.wav", n + 1
    return path.with_suffix(f".{ext}")


def friendly_error(exc: Exception) -> str:
    """把常見的服務錯誤轉成可以照著處理的訊息。"""
    msg = str(exc)
    if "403" in msg and "Invalid response status" in msg:
        return "語音服務拒絕連線(403)。請執行 pip install -U edge-tts,再重新啟動 tts_web.py"
    if "before sending any audio" in msg or "No audio was received" in msg:
        return "語音服務沒有回傳音訊。請換一個語音,或稍後再試"
    return msg or type(exc).__name__


class Handler(BaseHTTPRequestHandler):
    def _send(self, code: int, body: bytes, ctype: str) -> None:
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        self.wfile.write(body)

    def _json(self, code: int, data: dict) -> None:
        self._send(code, json.dumps(data, ensure_ascii=False).encode("utf-8"),
                   "application/json; charset=utf-8")

    def _host_ok(self) -> bool:
        """擋掉用其他網域名稱指向本機的請求。"""
        port = self.server.server_address[1]
        if self.headers.get("Host") in (f"127.0.0.1:{port}", f"localhost:{port}"):
            return True
        self._json(403, {"error": "只接受本機連線"})
        return False

    def do_GET(self) -> None:
        if not self._host_ok():
            return
        path = unquote(self.path.split("?", 1)[0])
        if path in ("/", "/index.html"):
            self._send(200, INDEX.read_bytes(), "text/html; charset=utf-8")
            return
        if path.startswith("/output/"):
            name = path[len("/output/"):]
            file = OUTPUT_DIR / name
            if valid_name(name) and name.lower().endswith((".mp3", ".wav")) and file.is_file():
                self._send(200, file.read_bytes(), "audio/wav" if name.lower().endswith(".wav") else "audio/mpeg")
                return
        self._json(404, {"error": "找不到"})

    def do_POST(self) -> None:
        if not self._host_ok():
            return
        # 限定 JSON,其他網站的頁面就無法跨站送出請求
        if self.headers.get_content_type() != "application/json":
            self._json(415, {"error": "只接受 JSON"})
            return
        if self.path != "/api/tts":
            self._json(404, {"error": "找不到"})
            return
        try:
            length = int(self.headers.get("Content-Length", 0))
            if not 0 < length <= MAX_BODY:
                raise ValueError("文字太長或內容為空")
            data = json.loads(self.rfile.read(length))
            if not isinstance(data, dict):
                raise ValueError("資料格式錯誤")
            settings, text, name = parse_request(data)
        except ValueError as exc:
            self._json(400, {"error": str(exc)})
            return

        with _synth_lock:
            out = OUTPUT_DIR / name if name else next_path(settings["format"])
            if out.exists():
                self._json(409, {"error": f"{out.name} 已存在,請換一個檔名"})
                return
            try:
                asyncio.run(synthesize(settings, text, out))
            except Exception as exc:  # noqa: BLE001 - 把錯誤回報到頁面
                print(f"合成失敗:{exc}")
                self._json(502, {"error": friendly_error(exc)})
                return
        print(f"完成 → {out}")
        self._json(200, {"name": out.name})

    def log_message(self, *args) -> None:
        """不逐筆列出 HTTP 請求,主控台只留合成結果。"""


class Server(ThreadingHTTPServer):
    daemon_threads = True
    # Windows 上設為 True 會讓兩個程式同時佔用同一個 port
    allow_reuse_address = sys.platform != "win32"


def main() -> None:
    try:
        sys.stdout.reconfigure(encoding="utf-8")
    except Exception:  # noqa: BLE001 - 切換失敗只影響中文顯示
        pass

    url = f"http://{HOST}:{PORT}/"
    try:
        server = Server((HOST, PORT), Handler)
    except OSError as exc:
        print(f"無法使用 port {PORT}:{exc}")
        print(f"如果 tts_web.py 已經在執行,直接開啟 {url} 即可。")
        sys.exit(1)

    print(f"語音合成頁面:{url}")
    print("使用期間請保持這個視窗開啟,按 Ctrl+C 結束。")
    webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\n再見!")
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
