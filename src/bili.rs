//! Pure-Rust Bilibili audio fetcher.
//!
//! Replaces the earlier Python subprocess helper (`assets/bili_audio.py`) with
//! a self-contained implementation that handles WBI signing, video info queries,
//! and audio stream download via `ureq` + `md-5`.

use anyhow::{bail, Context, Result};
use md5::{Digest, Md5};
use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ureq::{Agent, ResponseExt};

// ---------------------------------------------------------------------------
// Bilibili API user-agent & referer
// ---------------------------------------------------------------------------

const UA: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ",
    "AppleWebKit/537.36 (KHTML, like Gecko) ",
    "Chrome/131.0.0.0 Safari/537.36"
);

fn default_agent() -> Agent {
    let config = Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(30)))
        .max_redirects(10)
        .user_agent(UA)
        .build();
    config.into()
}

/// Helper: read response body as JSON.
fn fetch_json(agent: &Agent, url: &str) -> Result<serde_json::Value> {
    let resp = agent
        .get(url)
        .header("Referer", "https://www.bilibili.com/")
        .call()
        .map_err(|e| anyhow::anyhow!("HTTP request failed: {e}"))?;
    resp.into_body()
        .read_json::<serde_json::Value>()
        .context("Failed to parse JSON response")
}

/// Helper: read response body into a Vec<u8>.
fn fetch_bytes(agent: &Agent, url: &str) -> Result<Vec<u8>> {
    let resp = agent
        .get(url)
        .header("Referer", "https://www.bilibili.com/")
        .call()
        .map_err(|e| anyhow::anyhow!("HTTP request failed: {e}"))?;
    let mut buf = Vec::new();
    resp.into_body()
        .into_reader()
        .read_to_end(&mut buf)
        .context("Failed to read response body")?;
    Ok(buf)
}

/// Helper: fetch video page HTML as String.
fn fetch_html(agent: &Agent, url: &str) -> Result<String> {
    let resp = agent
        .get(url)
        .header("Referer", "https://www.bilibili.com/")
        .header("Accept-Encoding", "gzip")
        .call()
        .map_err(|e| anyhow::anyhow!("Failed to fetch video page: {e}"))?;
    let mut buf = Vec::new();
    resp.into_body()
        .into_reader()
        .read_to_end(&mut buf)
        .context("Failed to read video page")?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

// ---------------------------------------------------------------------------
// WBI signing
// ---------------------------------------------------------------------------

/// Simple WBI key cache — re-fetched after 1 hour.
fn fetch_wbi_key(agent: &Agent) -> Result<String> {
    let body: serde_json::Value = fetch_json(agent, "https://api.bilibili.com/x/web-interface/nav")?;

    let wbi = &body["data"]["wbi_img"];
    let img_url = wbi["img_url"]
        .as_str()
        .context("WBI: no img_url in nav response")?;
    let sub_url = wbi["sub_url"]
        .as_str()
        .context("WBI: no sub_url in nav response")?;

    let img_key = img_url
        .split('/')
        .nth_back(0)
        .and_then(|s| s.strip_suffix(".png"))
        .context("WBI: failed to extract img_key")?;
    let sub_key = sub_url
        .split('/')
        .nth_back(0)
        .and_then(|s| s.strip_suffix(".png"))
        .context("WBI: failed to extract sub_key")?;

    let mut keys = vec![img_key.to_owned(), sub_key.to_owned()];
    keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    Ok(keys.concat())
}

fn sign_wbi(
    agent: &Agent,
    params: &mut Vec<(&str, String)>,
    cache: &mut Option<(String, u64)>,
) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Refresh key if cache is stale or missing.
    if cache.as_ref().map_or(true, |(_, ts)| now - *ts > 3600) {
        let key = fetch_wbi_key(agent)?;
        *cache = Some((key, now));
    }

    let (mix_key, _) = cache.as_ref().context("WBI: empty key cache")?;

    // Sort params lexicographically.
    params.sort_by(|(a, _), (b, _)| a.cmp(b));

    // Build query string (without w_rid/wts).
    let query = params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let wts = now;
    let to_hash = format!("{query}{mix_key}{wts}");
    let w_rid = format!("{:x}", Md5::digest(to_hash.as_bytes()));

    params.push(("w_rid", w_rid));
    params.push(("wts", wts.to_string()));
    Ok(())
}

// ---------------------------------------------------------------------------
// URL parsing
// ---------------------------------------------------------------------------

/// Parsed Bilibili video URL components.
struct BiliUrl {
    bvid: Option<String>,
    avid: Option<String>,
}

/// Extract BVID / AVID from a Bilibili URL. Follows b23.tv short URLs.
fn parse_bilibili_url(agent: &Agent, url: &str) -> Result<BiliUrl> {
    // Handle b23.tv short URLs — follow redirects manually.
    let url = if url.contains("b23.tv") {
        let resp = agent
            .get(url)
            .header("Referer", "https://www.bilibili.com/")
            .call()
            .map_err(|e| anyhow::anyhow!("b23.tv redirect failed: {e}"))?;
        resp.get_uri().to_string()
    } else {
        url.to_owned()
    };

    // Try BVID first.
    if let Some(caps) = regex_lite::Regex::new(r"(?:www\.)?bilibili\.com/video/(BV\w+)")
        .ok()
        .and_then(|re| re.captures(&url))
    {
        return Ok(BiliUrl {
            bvid: Some(caps[1].to_owned()),
            avid: None,
        });
    }

    // Fall back to AVID.
    if let Some(caps) = regex_lite::Regex::new(r"(?:www\.)?bilibili\.com/video/av(\d+)")
        .ok()
        .and_then(|re| re.captures(&url))
    {
        return Ok(BiliUrl {
            bvid: None,
            avid: Some(caps[1].to_owned()),
        });
    }

    bail!(
        "Unrecognised Bilibili URL: {url}. \
         Expected formats: bilibili.com/video/BVxxx, bilibili.com/video/avxxx, b23.tv/xxx"
    );
}

// ---------------------------------------------------------------------------
// Video info (cid, aid, duration)
// ---------------------------------------------------------------------------

/// Information for a specific video page (used to request the audio stream).
struct VideoPage {
    cid: String,
    _aid: String,
}

/// Extract cid and aid from the video page HTML.
fn get_video_page(agent: &Agent, url: &str) -> Result<VideoPage> {
    let html = fetch_html(agent, url)?;

    let cid = extract_json_field(&html, "cid").context("Could not extract cid from video page")?;
    let _aid = extract_json_field(&html, "aid").context("Could not extract aid from video page")?;

    Ok(VideoPage { cid, _aid })
}

/// Extract the first occurrence of `"key": NUMBER` from the HTML string.
fn extract_json_field(html: &str, key: &str) -> Option<String> {
    let pattern = format!(r#""{}":\s*(\d+)"#, regex_lite::escape(key));
    regex_lite::Regex::new(&pattern)
        .ok()?
        .captures(html)?
        .get(1)
        .map(|m| m.as_str().to_owned())
}

/// Fetch video duration via the view API (no WBI needed).
pub fn fetch_duration(url: &str) -> Result<f64> {
    let agent = default_agent();
    let parsed = parse_bilibili_url(&agent, url)?;

    let view_url = if let Some(bvid) = &parsed.bvid {
        format!("https://api.bilibili.com/x/web-interface/view?bvid={bvid}")
    } else if let Some(avid) = &parsed.avid {
        format!("https://api.bilibili.com/x/web-interface/view?aid={avid}")
    } else {
        bail!("No bvid or avid found");
    };

    let body: serde_json::Value = fetch_json(&agent, &view_url)?;

    if body["code"].as_i64() != Some(0) {
        let msg = body["message"].as_str().unwrap_or("unknown error");
        bail!("View API error ({}): {msg}", body["code"]);
    }

    body["data"]["duration"]
        .as_f64()
        .or_else(|| body["data"]["duration"].as_i64().map(|i| i as f64))
        .context("Duration: no duration field in view API response")
}

// ---------------------------------------------------------------------------
// Audio stream download
// ---------------------------------------------------------------------------

/// Raw bytes of the audio stream (usually in m4a / AAC format via DASH).
pub struct AudioData {
    pub data: Vec<u8>,
}

/// Download the best available audio stream for a Bilibili video URL.
/// Returns raw bytes of the audio file (typically AAC in an MP4 container).
pub fn download_audio(url: &str) -> Result<AudioData> {
    let agent = default_agent();
    let parsed = parse_bilibili_url(&agent, url)?;
    let page = get_video_page(&agent, url)?;

    // Build the WBI-signed playurl request.
    let mut params: Vec<(&str, String)> = vec![
        ("bvid", parsed.bvid.clone().unwrap_or_default()),
        ("cid", page.cid),
        ("fnval", "4048".into()),
        ("fnver", "0".into()),
        ("fourk", "1".into()),
        ("platform", "web".into()),
        ("otype", "json".into()),
        ("player", "1".into()),
        ("qn", "64".into()),
    ];

    let mut wbi_cache: Option<(String, u64)> = None;
    sign_wbi(&agent, &mut params, &mut wbi_cache)?;

    // Rebuild query string (including w_rid / wts).
    let query = params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let play_url = format!("https://api.bilibili.com/x/player/wbi/playurl?{query}");

    let play_data: serde_json::Value = fetch_json(&agent, &play_url)?;

    if play_data["code"].as_i64() != Some(0) {
        let msg = play_data["message"].as_str().unwrap_or("unknown error");
        bail!("Playurl API error ({}): {msg}", play_data["code"]);
    }

    // Find the best audio stream from DASH manifest.
    let audios = &play_data["data"]["dash"]["audio"];
    let audios_arr = audios
        .as_array()
        .context("Playurl: no audio array in DASH data")?;

    if audios_arr.is_empty() {
        bail!("No audio stream available for this video");
    }

    // Pick the highest-bandwidth audio stream.
    let best = audios_arr
        .iter()
        .max_by_key(|a| a["bandwidth"].as_i64().unwrap_or(0))
        .context("Playurl: failed to pick best audio stream")?;

    let audio_url = best["baseUrl"]
        .as_str()
        .or_else(|| best["base_url"].as_str())
        .context("Playurl: audio stream has no baseUrl")?;

    // Download audio to memory.
    let data = fetch_bytes(&agent, audio_url)?;

    if data.is_empty() {
        bail!("Downloaded audio stream is empty");
    }

    Ok(AudioData { data })
}
