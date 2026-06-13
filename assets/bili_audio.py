#!/usr/bin/env python3
"""
Bilibili audio downloader -- standalone stdlib-only helper.
Called by stream.rs as a subprocess replacement for yt-dlp on Bilibili URLs.

Usage:
    python3 bili_audio.py <url>                  # download audio → stdout
    python3 bili_audio.py --duration-only <url>   # print duration → stdout
"""

import hashlib
import json
import os
import re
import sys
import time
import urllib.request
import urllib.parse

_WBI_KEY_CACHE: dict = {}
_WBI_CACHE_TIMEOUT = 3600  # 1 hour


# ---------------------------------------------------------------------------
# URL parsing
# ---------------------------------------------------------------------------

def parse_bilibili_url(url: str) -> dict:
    """Extract bvid, avid, and page number from a Bilibili URL.

    Returns a dict with keys: bvid (str|None), avid (str|None), p (int).
    Raises ValueError on unrecognised URL.
    """
    # b23.tv short URLs -- follow redirect to find the real BVID page.
    if "b23.tv" in url:
        req = _make_req(url)
        try:
            resp = urllib.request.urlopen(req, timeout=15)
            url = resp.url  # Followed redirect
        except Exception as exc:
            raise ValueError(f"Failed to resolve b23.tv URL: {exc}") from exc

    m = re.search(r"(?:www\.)?bilibili\.com/video/(BV\w+)", url)
    if m:
        return {"bvid": m.group(1), "avid": None, "p": 1}

    m = re.search(r"[?&]p=(\d+)", url)
    page = int(m.group(1)) if m else 1

    m = re.search(r"(?:www\.)?bilibili\.com/video/av(\d+)", url)
    if m:
        return {"bvid": None, "avid": m.group(1), "p": page}

    raise ValueError(
        f"Unrecognised Bilibili URL: {url}. "
        "Expected formats: bilibili.com/video/BVxxx, bilibili.com/video/avxxx, b23.tv/xxx"
    )


# ---------------------------------------------------------------------------
# HTTP helpers
# ---------------------------------------------------------------------------

_BASE_HEADERS = {
    "User-Agent": (
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
        "AppleWebKit/537.36 (KHTML, like Gecko) "
        "Chrome/131.0.0.0 Safari/537.36"
    ),
    "Referer": "https://www.bilibili.com/",
}


def _make_req(url: str, data: bytes | None = None) -> urllib.request.Request:
    req = urllib.request.Request(url, data=data)
    for k, v in _BASE_HEADERS.items():
        req.add_header(k, v)
    return req


def _fetch_json(url: str) -> dict:
    """GET a JSON endpoint and return the parsed body."""
    req = _make_req(url)
    resp = urllib.request.urlopen(req, timeout=15)
    return json.loads(resp.read().decode("utf-8"))


# ---------------------------------------------------------------------------
# WBI signing
# ---------------------------------------------------------------------------

def _get_wbi_key() -> str:
    """Return the WBI mix key, cached for _WBI_CACHE_TIMEOUT seconds."""
    now = time.time()
    cached = _WBI_KEY_CACHE.get("ts", 0)
    if now - cached < _WBI_CACHE_TIMEOUT:
        return _WBI_KEY_CACHE["key"]

    data = _fetch_json("https://api.bilibili.com/x/web-interface/nav")
    wbi = data.get("data", {}).get("wbi_img", {})
    img_url: str = wbi.get("img_url", "")
    sub_url: str = wbi.get("sub_url", "")

    img_key = re.search(r"/([^/]+)\.png", img_url)
    sub_key = re.search(r"/([^/]+)\.png", sub_url)
    if not img_key or not sub_key:
        raise RuntimeError(f"Failed to extract WBI keys from nav API: {json.dumps(data, ensure_ascii=False)}")

    mix_key = "".join(sorted([img_key.group(1), sub_key.group(1)], key=lambda x: (len(x), x)))
    _WBI_KEY_CACHE["key"] = mix_key
    _WBI_KEY_CACHE["ts"] = now
    return mix_key


def _sign_wbi(params: dict) -> dict:
    """Return a copy of *params* with w_rid and wts added."""
    p = dict(sorted(params.items()))
    query = urllib.parse.urlencode(p)
    mix_key = _get_wbi_key()
    wts = int(time.time())
    w_rid = hashlib.md5(f"{query}{mix_key}{wts}".encode()).hexdigest()
    p["w_rid"] = w_rid
    p["wts"] = str(wts)
    return p


# ---------------------------------------------------------------------------
# Video info & audio stream
# ---------------------------------------------------------------------------

def _get_video_page(url: str) -> tuple[str, str]:
    """Download the video webpage and extract cid + aid."""
    req = _make_req(url)
    resp = urllib.request.urlopen(req, timeout=15)
    raw = resp.read()
    try:
        import gzip
        html = gzip.decompress(raw).decode("utf-8", errors="replace")
    except Exception:
        html = raw.decode("utf-8", errors="replace")

    cid_m = re.search(r'"cid":\s*(\d+)', html)
    aid_m = re.search(r'"aid":\s*(\d+)', html)
    if not cid_m:
        raise RuntimeError("Could not extract cid from video page")
    if not aid_m:
        raise RuntimeError("Could not extract aid from video page")
    return cid_m.group(1), aid_m.group(1)


def fetch_duration(url: str) -> float:
    """Return video duration in seconds using the API (no video stream download)."""
    parsed = parse_bilibili_url(url)

    bvid = parsed["bvid"]
    avid = parsed["avid"]

    # Use view API for duration (no WBI needed for basic info)
    if bvid:
        data = _fetch_json(f"https://api.bilibili.com/x/web-interface/view?bvid={bvid}")
    elif avid:
        data = _fetch_json(f"https://api.bilibili.com/x/web-interface/view?aid={avid}")
    else:
        raise ValueError("No bvid or avid found")

    if data.get("code") != 0:
        msg = data.get("message", "unknown error")
        raise RuntimeError(f"View API error ({data.get('code')}): {msg}")

    duration = data.get("data", {}).get("duration")
    if duration is None:
        raise RuntimeError("No duration in view API response")
    return float(duration)


def download_audio(url: str) -> None:
    """Fetch audio stream from a Bilibili video and write raw bytes to stdout."""
    parsed = parse_bilibili_url(url)
    bvid = parsed["bvid"]
    avid = parsed["avid"]

    # Get cid + aid from video page
    cid, aid = _get_video_page(url)

    # Build WBI-signed playurl request
    params = {
        "bvid": bvid or "",
        "cid": cid,
        "fnval": "4048",
        "fnver": "0",
        "fourk": "1",
        "platform": "web",
        "otype": "json",
        "player": "1",
        "qn": "64",
    }
    if avid:
        params["aid"] = avid

    signed = _sign_wbi(params)
    query = urllib.parse.urlencode(signed)
    play_url = f"https://api.bilibili.com/x/player/wbi/playurl?{query}"

    play_data = _fetch_json(play_url)
    if play_data.get("code") != 0:
        msg = play_data.get("message", "unknown error")
        raise RuntimeError(f"Playurl API error ({play_data.get('code')}): {msg}")

    dash = play_data.get("data", {}).get("dash", {})
    audios = dash.get("audio", [])
    if not audios:
        raise RuntimeError("No audio stream available for this video")

    # Pick the highest-bandwidth audio stream
    audio = max(audios, key=lambda a: a.get("bandwidth", 0))
    audio_url: str = audio.get("baseUrl") or audio.get("base_url", "")
    if not audio_url:
        raise RuntimeError("Audio stream has no URL")

    # Download audio and write to stdout
    req = _make_req(audio_url)
    resp = urllib.request.urlopen(req, timeout=60)
    out = sys.stdout.buffer
    while True:
        chunk = resp.read(65536)
        if not chunk:
            break
        out.write(chunk)


# ---------------------------------------------------------------------------
# CLI entry point
# ---------------------------------------------------------------------------

def main() -> None:
    if len(sys.argv) < 2:
        print("Usage: bili_audio.py [--duration-only] <url>", file=sys.stderr)
        sys.exit(1)

    idx = 1
    duration_only = False
    if sys.argv[idx] == "--duration-only":
        duration_only = True
        idx += 1

    if idx >= len(sys.argv):
        print("Missing URL argument", file=sys.stderr)
        sys.exit(1)

    url = sys.argv[idx]

    try:
        if duration_only:
            dur = fetch_duration(url)
            print(dur)
        else:
            download_audio(url)
    except Exception as exc:
        print(str(exc), file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
