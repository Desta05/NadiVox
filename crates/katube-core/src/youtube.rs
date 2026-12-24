use crate::models::{extract_youtube_id, youtube_thumbnail, SongItem};
use serde::Serialize;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

pub type CustomSearchFn = Box<dyn Fn(&str) -> Result<Vec<SongItem>, String> + Send + Sync>;

static CUSTOM_SEARCH: OnceLock<CustomSearchFn> = OnceLock::new();

/// Register a built-in keyless search backend (e.g. NewPipeExtractor via JNI on Android).
pub fn register_custom_search(provider: CustomSearchFn) {
    let _ = CUSTOM_SEARCH.set(provider);
}

pub fn has_custom_search() -> bool {
    CUSTOM_SEARCH.get().is_some()
}

#[derive(Debug, Clone, Serialize)]
pub struct TrendingCategory {
    pub id: &'static str,
    pub label: &'static str,
    #[serde(skip_serializing)]
    pub query: &'static str,
}

const TRENDING_CATEGORIES: &[TrendingCategory] = &[
    TrendingCategory { id: "viral", label: "Viral Indonesia", query: "karaoke viral indonesia terbaru" },
    TrendingCategory { id: "pop", label: "Pop Indonesia", query: "karaoke pop indonesia hits" },
    TrendingCategory { id: "koplo", label: "Dangdut & Koplo", query: "karaoke dangdut koplo viral" },
    TrendingCategory { id: "cewek", label: "Nada Cewek", query: "karaoke indonesia nada cewek" },
    TrendingCategory { id: "cowok", label: "Nada Cowok", query: "karaoke indonesia nada cowok" },
    TrendingCategory { id: "galau", label: "Akustik & Galau", query: "karaoke akustik galau indonesia" },
    TrendingCategory { id: "nostalgia", label: "Nostalgia", query: "karaoke nostalgia indonesia 2000an" },
    TrendingCategory { id: "barat", label: "Barat Hits", query: "karaoke english pop hits lyrics" },
];

pub fn trending_categories() -> &'static [TrendingCategory] {
    TRENDING_CATEGORIES
}

pub fn find_trending_category(id: &str) -> &'static TrendingCategory {
    TRENDING_CATEGORIES
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(id.trim()))
        .unwrap_or(&TRENDING_CATEGORIES[0])
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub items: Vec<SongItem>,
    pub mode: String,
    pub notice: Option<String>,
}

pub fn search_songs(query: &str, api_key: &str, append_karaoke: bool) -> Result<SearchResult, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(SearchResult {
            items: Vec::new(),
            mode: "empty".to_string(),
            notice: Some("Masukkan judul lagu, nama artis, atau tempel URL/ID YouTube.".to_string()),
        });
    }

    // 1. Direct YouTube URL or 11-char video ID (works without any API key)
    if let Some(video_id) = extract_youtube_id(trimmed) {
        let (title, channel) = fetch_oembed_meta(&video_id)
            .unwrap_or_else(|| (format!("YouTube Video ({})", video_id), "YouTube".to_string()));
        let item = SongItem {
            id: video_id.clone(),
            title,
            channel,
            thumbnail: youtube_thumbnail(&video_id),
            duration: None,
            source: "direct-url".to_string(),
        };
        return Ok(SearchResult {
            items: vec![item],
            mode: "direct-url".to_string(),
            notice: None,
        });
    }

    let final_query = if append_karaoke && !has_karaoke_term(trimmed) {
        format!("{} karaoke", trimmed)
    } else {
        trimmed.to_string()
    };

    // 2. If user supplied a YouTube Data API v3 key, use official API first.
    let key = api_key.trim();
    if key.is_empty() {
        // 3. Otherwise use built-in keyless backend (e.g. NewPipeExtractor on Android).
        if let Some(provider) = CUSTOM_SEARCH.get() {
            let items = provider(&final_query)?;
            return Ok(SearchResult {
                items,
                mode: "newpipe-extractor".to_string(),
                notice: None,
            });
        }
        return Ok(SearchResult {
            items: Vec::new(),
            mode: "no-api-key".to_string(),
            notice: Some(
                "API Key YouTube belum diatur. Masukkan API Key YouTube Data API v3 di Pengaturan untuk pencarian kata kunci, atau tempel langsung URL/ID video YouTube."
                    .to_string(),
            ),
        });
    }

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build();

    let response = agent
        .get("https://www.googleapis.com/youtube/v3/search")
        .query("part", "snippet")
        .query("type", "video")
        .query("videoEmbeddable", "true")
        .query("maxResults", "15")
        .query("q", &final_query)
        .query("key", key)
        .call();

    let resp = match response {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let detail = r
                .into_json::<Value>()
                .ok()
                .and_then(|v| {
                    v.get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(|m| m.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| format!("HTTP {}", code));
            return Err(format!("YouTube API error ({}): {}", code, detail));
        }
        Err(err) => {
            return Err(format!("Gagal menghubungi YouTube API: {}", err));
        }
    };

    let json: Value = resp
        .into_json()
        .map_err(|e| format!("Format respons YouTube API tidak valid: {}", e))?;

    let mut items = Vec::new();
    if let Some(arr) = json.get("items").and_then(|v| v.as_array()) {
        for raw in arr {
            let Some(id) = raw
                .get("id")
                .and_then(|v| v.get("videoId"))
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let snippet = raw.get("snippet");
            let title = snippet
                .and_then(|s| s.get("title"))
                .and_then(|v| v.as_str())
                .map(decode_html_entities)
                .unwrap_or_else(|| format!("YouTube ({})", id));
            let channel = snippet
                .and_then(|s| s.get("channelTitle"))
                .and_then(|v| v.as_str())
                .map(decode_html_entities)
                .unwrap_or_else(|| "YouTube".to_string());
            let thumbnail = snippet
                .and_then(|s| s.get("thumbnails"))
                .and_then(|t| t.get("medium").or_else(|| t.get("default")))
                .and_then(|m| m.get("url"))
                .and_then(|u| u.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| youtube_thumbnail(id));

            items.push(SongItem {
                id: id.to_string(),
                title,
                channel,
                thumbnail,
                duration: None,
                source: "youtube-api-v3".to_string(),
            });
        }
    }

    Ok(SearchResult {
        items,
        mode: "youtube-api-v3".to_string(),
        notice: None,
    })
}

fn fetch_oembed_meta(video_id: &str) -> Option<(String, String)> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(4))
        .build();
    let watch_url = format!("https://www.youtube.com/watch?v={}", video_id);
    let resp = agent
        .get("https://www.youtube.com/oembed")
        .query("url", &watch_url)
        .query("format", "json")
        .call()
        .ok()?;
    let json: Value = resp.into_json().ok()?;
    let title = json.get("title").and_then(|v| v.as_str())?.to_string();
    let author = json
        .get("author_name")
        .and_then(|v| v.as_str())
        .unwrap_or("YouTube")
        .to_string();
    Some((title, author))
}

fn has_karaoke_term(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("karaoke") || lower.contains("minus one") || lower.contains("instrumental")
}

pub fn decode_html_entities(input: &str) -> String {
    let mut out = input
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");

    // Handle simple numeric decimal entities like &#34;
    while let Some(start) = out.find("&#") {
        let rest = &out[start + 2..];
        let Some(end_rel) = rest.find(';') else {
            break;
        };
        let digits = &rest[..end_rel];
        if !digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(code) = digits.parse::<u32>() {
                if let Some(ch) = char::from_u32(code) {
                    out.replace_range(start..start + 2 + end_rel + 1, &ch.to_string());
                    continue;
                }
            }
        }
        break;
    }

    out
}
