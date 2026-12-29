//! 微軟 Edge 線上語音服務的用戶端。
//!
//! 連線格式與驗證碼演算法移植自 edge-tts 7.4.3 (https://github.com/rany2/edge-tts),授權為 LGPLv3。
//! 服務改版而失效時,請對照新版 edge-tts 的 constants.py 與 drm.py 更新。

use std::{
    io::Cursor,
    net::{TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rodio::{Decoder, Source};
use tungstenite::{client::IntoClientRequest, http::HeaderValue, Message};

const TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const VERSION: &str = "2-143.0.3650.75";
const HOST: &str = "speech.platform.bing.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
    Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0";
const ORIGIN: &str = "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold";
/// 服務單次約可處理的位元組數(以跳脫後的文字計算)。
const LIMIT: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(60);
const RATE_HZ: u32 = 24_000;

// ── 驗證碼 ────────────────────────────────────────────────────────────────

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];
const INIT: [u32; 8] =
    [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
const MID: [u32; 8] =
    [0xfd9fbea2, 0x91243ce7, 0xbe499094, 0xcd2e1e0a, 0x6c006f49, 0x04bd35ab, 0xfeb0a7e4, 0x03effbd2];
const SCHED: [u32; 14] = [
    0xeb24bf9e, 0x1558691f, 0xa0c09ee2, 0x0cfa32ba, 0xa622ee8c, 0xd1dd9491, 0xc0dd25a0, 0xf9e70ab6, 0xf0c31573,
    0x7058ce4e, 0x7188e606, 0x00e5ab33, 0xd258b060, 0x72766564,
];
const ADJUST: u32 = 0xc9dc06a7;
const COEF: [(u32, u32); 14] = [
    (0xe82e91b1, 0xb32700d0),
    (0x44de24c6, 0x88dff51d),
    (0x3beb65bc, 0x29514038),
    (0xc89c5933, 0xb328cbdf),
    (0x8d1ec211, 0xd405b4d5),
    (0x314ef5d5, 0x26e55f3c),
    (0xe92491b1, 0x607801c6),
    (0xf0a5b9d5, 0x82b2c1fb),
    (0x06064cf3, 0xfa51a3da),
    (0xda79fa60, 0x207cc464),
    (0xbed20560, 0x3c3c74f3),
    (0x89f9c9f8, 0xd2d14b61),
    (0x35fa38c6, 0xbb04a2c1),
    (0xcb49e3c6, 0xc5626167),
];

fn s0(v: u32) -> u32 {
    v.rotate_right(7) ^ v.rotate_right(18) ^ (v >> 3)
}

fn s1(v: u32) -> u32 {
    v.rotate_right(17) ^ v.rotate_right(19) ^ (v >> 10)
}

fn sum(values: &[u32]) -> u32 {
    values.iter().fold(0, |a, &b| a.wrapping_add(b))
}

fn expand(w: &mut [u32; 64], from: usize) {
    for i in from..64 {
        w[i] = sum(&[s1(w[i - 2]), w[i - 7], s0(w[i - 15]), w[i - 16]]);
    }
}

/// SHA-256 的回合運算;`first` 為 14 時是從第一個區塊的中途接續。
fn rounds(state: [u32; 8], w: &[u32; 64], first: usize) -> [u32; 8] {
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
    for i in first..64 {
        let k = if first == 14 && i == 14 { ADJUST } else { K[i] };
        let big1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let big0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let t1 = sum(&[h, big1, g ^ (e & (f ^ g)), k, w[i]]);
        let t2 = big0.wrapping_add((a & b) | (c & (a | b)));
        (h, g, f, e) = (g, f, e, d.wrapping_add(t1));
        (d, c, b, a) = (c, b, a, t1.wrapping_add(t2));
    }
    [a, b, c, d, e, f, g, h]
}

fn add(x: [u32; 8], y: [u32; 8]) -> [u32; 8] {
    std::array::from_fn(|i| x[i].wrapping_add(y[i]))
}

fn be_word(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |v, &b| (v << 8) | u32::from(b))
}

fn digest(data: &[u8]) -> [u32; 8] {
    let mut w = [0u32; 64];
    w[14] = be_word(&data[..3]);
    w[15] = be_word(&data[3..7]);
    for i in 16..30 {
        let mut v = SCHED[i - 16];
        if i - 2 >= 14 {
            let x = if i == 16 { s1(w[14]) ^ 0x000b92c0 } else { s1(w[i - 2]) };
            v = v.wrapping_add(x);
        }
        if i - 7 >= 14 {
            v = v.wrapping_add(w[i - 7]);
        }
        if i - 15 >= 14 {
            let x = if i == 29 { s0(w[14]) ^ 0x059c0b80 } else { s0(w[i - 15]) };
            v = v.wrapping_add(x);
        }
        w[i] = v;
    }
    w[30] = sum(&[s1(w[28]), w[23], s0(w[15]), w[14], ADJUST]).wrapping_sub(K[14]);
    expand(&mut w, 31);
    let mut state = add(INIT, rounds(MID, &w, 14));

    let total_bits = (57 + data.len() as u64) * 8;
    let mut pad = data[7..].to_vec();
    pad.push(0x80);
    while pad.len() % 64 != 56 {
        pad.push(0);
    }
    pad.extend_from_slice(&total_bits.to_be_bytes());
    for block in pad.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (slot, word) in w.iter_mut().zip(block.chunks_exact(4)) {
            *slot = be_word(word);
        }
        expand(&mut w, 16);
        state = add(state, rounds(state, &w, 0));
    }
    state
}

fn cs64(data: &[u8], dig: &[u32; 8]) -> [u32; 2] {
    let (ka, kb) = (dig[0].swap_bytes() | 1, dig[1].swap_bytes() | 1);
    let factors = [ka.wrapping_mul(0x82893933), kb.wrapping_mul(0x82893933)];
    let mut terms: Vec<u32> = COEF.iter().enumerate().map(|(i, c)| c.0.wrapping_mul(factors[i % 2])).collect();
    let mut offsets: Vec<u32> = COEF.iter().map(|c| c.1).collect();

    let mut pad = vec![0u8];
    pad.extend_from_slice(data);
    pad.resize(pad.len().next_multiple_of(8), 0);
    for (i, bytes) in pad.chunks_exact(4).enumerate() {
        let word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let even = i % 2 == 0;
        let mut t = word.wrapping_mul(if even { ka } else { kb });
        let mut o = word.rotate_left(16).wrapping_mul(if even { 0xef0569fb } else { 0xc31713db });
        if i == 0 {
            t = t.wrapping_add(0xf2f90b1a_u32.wrapping_mul(factors[0]));
            o = o.wrapping_add(0x0b1a0000);
        }
        terms.push(t);
        offsets.push(o);
    }

    let (mut sa, mut sl, mut st, mut acc) = (0u32, 0u32, 0u32, 0u32);
    for (pair, off) in terms.chunks_exact(2).zip(offsets.chunks_exact(2)) {
        let (x, y) = (pair[0], pair[1]);
        let q = off[0].wrapping_add(x).rotate_left(16).wrapping_mul(0x76f50f34);
        sa = sum(&[sa, q.rotate_left(16).wrapping_mul(0xc3efea97), q]);
        let q = off[1].wrapping_add(y).rotate_left(16).wrapping_mul(0x1881ce3c);
        sl = q.rotate_left(16).wrapping_mul(0x35bd1ec9).wrapping_add(q);
        sa = sa.wrapping_add(sl);
        st = st.wrapping_mul(ka).wrapping_add(x);
        for m in [0xcf98b111, 0x87085b9f, 0x12ceb96d, 0x257e1d83] {
            st = st.rotate_left(16).wrapping_mul(m);
        }
        acc = acc.wrapping_add(st);
        let mut t = st.wrapping_mul(kb).wrapping_add(y);
        for m in [0xa27416f5, 0xd38396ff, 0x7c932b89, 0xbfa49f69] {
            t = t.rotate_left(16).wrapping_mul(m);
        }
        st = t;
        acc = acc.wrapping_add(st);
    }
    [(sl ^ st).swap_bytes(), (sa ^ acc).swap_bytes()]
}

/// Sec-MS-GEC 驗證碼,每 5 分鐘換一次。
fn token(unix_seconds: u64) -> String {
    let mut ticks = unix_seconds + 11_644_473_600;
    ticks -= ticks % 300;
    let data = format!("{ticks}0000000{TOKEN}").into_bytes();
    let dig = digest(&data);
    let hex = |words: &[u32]| words.iter().map(|v| format!("{v:08X}")).collect::<String>();
    format!("{}-{}", hex(&cs64(&data, &dig)), hex(&dig))
}

// ── 合成 ──────────────────────────────────────────────────────────────────

pub struct Options {
    pub voice: &'static str,
    /// 百分比,例如 "+50" 或 "-49.88"
    pub volume: String,
    pub rate: i32,
    pub pitch: i32,
}

#[derive(Debug)]
struct Failure {
    message: String,
    retry: bool,
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// 服務訊息標頭用的 UTC 時間字串。
fn timestamp(seconds: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = seconds / 86_400;
    // 由 1970-01-01 起的天數換算年月日 (civil_from_days)
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{} {} {day:02} {year} {:02}:{:02}:{:02} GMT+0000",
        DAYS[(days % 7) as usize],
        MONTHS[(month - 1) as usize],
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn random_id() -> Result<String, Failure> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| Failure { message: format!("無法產生亂數:{e}"), retry: false })?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn escaped_size(c: char) -> usize {
    match c {
        '&' => 5,
        '<' | '>' => 4,
        _ => c.len_utf8(),
    }
}

/// 在 `head` 中找最後一個適合斷開的位置:換行、句末、逗號、空白。
fn break_point(head: &str) -> Option<usize> {
    let after = |found: (usize, char)| found.0 + found.1.len_utf8();
    let last = |set: &str| head.char_indices().rfind(|&(_, c)| set.contains(c)).map(after);
    let sentence = || {
        let end = last("。！？!?…")?;
        let closers: usize = head[end..].chars().take_while(|&c| "」』”’）】》".contains(c)).map(char::len_utf8).sum();
        Some(end + closers)
    };
    last("\n").or_else(sentence).or_else(|| last("，、；：,;")).or_else(|| last(" "))
}

/// 長文依序在換行、句末、逗號、空白處切開。
fn split(text: &str, limit: usize) -> Vec<String> {
    let clean: String = text
        .chars()
        .map(|c| if matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f') { ' ' } else { c })
        .collect();
    let mut rest = clean.trim();
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let mut bytes = 0;
        let cut = rest.char_indices().find(|&(_, c)| {
            bytes += escaped_size(c);
            bytes > limit
        });
        let Some((mut end, _)) = cut else {
            parts.push(rest.to_string());
            break;
        };
        end = break_point(&rest[..end]).unwrap_or(end);
        let part = rest[..end].trim();
        if !part.is_empty() {
            parts.push(part.to_string());
        }
        rest = rest[end..].trim();
    }
    parts
}

fn request(text: &str, options: &Options) -> Result<Vec<u8>, Failure> {
    let unreachable = |detail: String| Failure {
        message: format!("無法連上語音服務。請確認網路與電腦時間正確;仍然失敗時,可能是服務已改版\n({detail})"),
        retry: false,
    };
    let url = format!(
        "wss://{HOST}/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken={TOKEN}\
         &ConnectionId={}&Sec-MS-GEC={}&Sec-MS-GEC-Version={VERSION}",
        random_id()?,
        token(now_seconds())
    );
    let mut handshake = url.into_client_request().map_err(|e| unreachable(e.to_string()))?;
    let cookie = format!("muid={};", random_id()?.to_uppercase());
    let headers = handshake.headers_mut();
    for (name, value) in [
        ("Pragma", "no-cache"),
        ("Cache-Control", "no-cache"),
        ("Origin", ORIGIN),
        ("User-Agent", USER_AGENT),
        ("Accept-Language", "en-US,en;q=0.9"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert("Cookie", HeaderValue::from_str(&cookie).map_err(|e| unreachable(e.to_string()))?);

    let addresses = (HOST, 443).to_socket_addrs().map_err(|e| unreachable(e.to_string()))?;
    let mut failure = String::from("找不到伺服器位址");
    let stream = addresses
        .into_iter()
        .find_map(|a| TcpStream::connect_timeout(&a, Duration::from_secs(10)).map_err(|e| failure = e.to_string()).ok());
    let stream = stream.ok_or_else(|| unreachable(failure))?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(TIMEOUT)))
        .map_err(|e| unreachable(e.to_string()))?;
    let (mut socket, _) = tungstenite::client_tls(handshake, stream).map_err(|e| unreachable(e.to_string()))?;

    let now = timestamp(now_seconds());
    let config = format!(
        "X-Timestamp:{now}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n\
         {{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\
         \"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}\r\n"
    );
    let ssml = format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{now}Z\r\nPath:ssml\r\n\r\n\
         <speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{}'>\
         <prosody pitch='{:+}Hz' rate='{:+}%' volume='{}%'>{}</prosody></voice></speak>",
        random_id()?,
        options.voice,
        options.pitch,
        options.rate,
        options.volume,
        escape(text)
    );

    let mut audio = Vec::new();
    let mut ended = false;
    let sent = socket.send(Message::text(config)).and_then(|()| socket.send(Message::text(ssml)));
    if sent.is_ok() {
        while !ended {
            match socket.read() {
                Ok(Message::Text(text)) => ended = text.contains("Path:turn.end"),
                // 前 2 bytes 是標頭長度,標頭之後才是 mp3 資料
                Ok(Message::Binary(data)) if data.len() >= 2 => {
                    let from = 2 + usize::from(u16::from_be_bytes([data[0], data[1]]));
                    audio.extend_from_slice(data.get(from..).unwrap_or_default());
                }
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }
    // 音訊已收完,關閉連線失敗不影響結果
    let _ = socket.close(None);

    if ended && !audio.is_empty() {
        return Ok(audio);
    }
    let message = if audio.is_empty() {
        "語音服務沒有回傳音訊。請換一個語音,或稍後再試"
    } else {
        "連線中斷,語音不完整,請再試一次"
    };
    Err(Failure { message: message.into(), retry: audio.is_empty() && !ended })
}

/// 合成為 24 kHz 單聲道 mp3。
pub fn synthesize(text: &str, options: &Options) -> Result<Vec<u8>, String> {
    let parts = split(text, LIMIT);
    if parts.is_empty() {
        return Err("請先輸入要唸的文字".into());
    }
    let mut audio = Vec::new();
    for part in parts {
        let mut attempt = 0;
        loop {
            match request(&part, options) {
                Ok(data) => break audio.extend(data),
                Err(failure) if failure.retry && attempt < 2 => {
                    thread::sleep(Duration::from_secs(1 << attempt));
                    attempt += 1;
                }
                Err(failure) => return Err(failure.message),
            }
        }
    }
    Ok(audio)
}

/// 服務只回傳 mp3,選 wav 時在這裡轉成 24 kHz 16-bit 單聲道。
pub fn to_wav(mp3: Vec<u8>) -> Result<Vec<u8>, String> {
    let decoder = Decoder::try_from(Cursor::new(mp3)).map_err(|e| format!("無法解碼音訊:{e}"))?;
    let (rate, channels) = (decoder.sample_rate().get(), decoder.channels().get());
    if rate != RATE_HZ || channels != 1 {
        return Err(format!("非預期的音訊格式:{rate} Hz,{channels} 聲道"));
    }
    let pcm: Vec<i16> = decoder.map(|x| (x * 32768.0).round().clamp(-32768.0, 32767.0) as i16).collect();
    Ok(wav(&pcm))
}

fn wav(pcm: &[i16]) -> Vec<u8> {
    let size = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + pcm.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE_HZ.to_le_bytes());
    out.extend_from_slice(&(RATE_HZ * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_match_edge_tts() {
        // 由原本的 JavaScript 實作產生
        for (seconds, expected) in [
            (0, "52BC7A17B50DFEC9-28C4394775C8751CD2F6859C030C06DB1489ACAB3B3A7651831FC26895177ED6"),
            (299, "52BC7A17B50DFEC9-28C4394775C8751CD2F6859C030C06DB1489ACAB3B3A7651831FC26895177ED6"),
            (300, "F7535A20A262E331-28675BF85C7106BBF20035A78FCB0B6890813EAD5C3B983EF3424931B720BABB"),
            (1_700_000_000, "2CD23A2CA0B2595A-F3C846C370E05F9CC83ACC5F995C5F5D87A4D0F14CE8936A0F902E64099E38A2"),
            (1_798_000_123, "E34A083DE9C21528-206EE26E9122C0E7BCAC71A0308AF76C228639BE8FC3CF947FB2F5A7D6D73292"),
            (4_102_444_800, "DD230DB44FEE2FD7-DA0D4FA797866E36C992FABB81DD2F9DB37EB74D675D63228277003DCD3F9F8C"),
        ] {
            assert_eq!(token(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn splits_long_text() {
        assert!(split(" \n ", 10).is_empty());
        assert_eq!(split("a\x01b", 10), ["a b"]);
        assert_eq!(split("一二。」三四", 14), ["一二。」", "三四"]);
        assert_eq!(split("ab cd ef", 6), ["ab cd", "ef"]);
        assert_eq!(split("abcdef", 4), ["abcd", "ef"]);
        // 以跳脫後的長度計算
        assert_eq!(split("&&", 5), ["&", "&"]);
    }

    #[test]
    fn formats_timestamp() {
        assert_eq!(timestamp(0), "Thu Jan 01 1970 00:00:00 GMT+0000");
        assert_eq!(timestamp(1_700_000_000), "Tue Nov 14 2023 22:13:20 GMT+0000");
        assert_eq!(timestamp(1_709_251_199), "Thu Feb 29 2024 23:59:59 GMT+0000");
    }

    /// 需要外網:cargo test -- --ignored
    #[test]
    #[ignore]
    fn synthesizes_online() {
        let options = Options { voice: "zh-TW-HsiaoChenNeural", volume: "+0".into(), rate: 0, pitch: 0 };
        let mp3 = synthesize("你好,歡迎使用台灣語音。", &options).unwrap();
        let wav = to_wav(mp3.clone()).unwrap();
        println!("mp3 {} bytes, wav {} bytes", mp3.len(), wav.len());
        assert_eq!(&wav[..4], b"RIFF");
    }
}
