use anyhow::Result;
use reqwest::{Url, blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    ffi::OsStr,
    fs,
    io::{Read, Write},
    path::Path,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tauri::{Manager, command};

const MODS_LIST_API: &str = "https://api.vicemods6.com/v1/mods";
const MOD_API_BASE: &str = "https://api.vicemods6.com/v1/mods/";
const MEDIA_HOST: &str = "api.vicemods6.com";
const MOD_PAGE_BASE: &str = "https://vicemods6.com/mods/";
const VICEMODS_MAX_PAGES: usize = 8;
const VICEMODS_PAGE_SIZE: &str = "48";
const CHIEV_MODS_API: &str = "https://chiev.chiefos.fun/api/v1/mods";
const CHIEV_MOD_PAGE_BASE: &str = "https://chiev.chiefos.fun/mods/";
const CHIEV_PAGE_PREFIX: &str = "chiev/";
const CHIEV_MAX_PAGES: u32 = 8;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_API_RESPONSE: u64 = 4 * 1024 * 1024;
const MAX_DESCRIPTION_HTML_CHARS: usize = 120_000;
const MAX_MOD_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_MEMORY_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_MEMORY_IMAGE_ENTRIES: usize = 64;
const IMAGE_QUERY_W: u32 = 4096;
const IMAGE_QUERY_H: u32 = 4096;
const ALLOWED_TAGS: &[&str] = &[
    "p", "br", "strong", "b", "em", "i", "u", "s", "del", "code", "pre", "h2", "h3", "h4", "h5",
    "ul", "ol", "li", "blockquote", "hr", "a",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModEntry {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub version: String,
    pub kind: String,
    pub size_bytes: u64,
    pub downloads: u64,
    pub page_path: Option<String>,
    pub thumbnail_url: Option<String>,
    pub categories: Vec<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModDetail {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub version: String,
    pub kind: String,
    pub size_bytes: u64,
    pub downloads: u64,
    pub page_path: Option<String>,
    pub source: String,
    pub description_html: String,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub license: Option<String>,
    pub updated_at: Option<String>,
    pub versions_count: u64,
    pub thumbnail_url: Option<String>,
    pub media: Vec<ModMedia>,
    pub dependencies: Vec<ModDependency>,
    pub builds: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModMedia {
    pub url: String,
    pub thumb_url: Option<String>,
    pub caption: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModDependency {
    pub name: String,
    pub relation: String,
}

#[derive(Debug, Deserialize)]
struct RawPage {
    owner: String,
    slug: String,
}

#[derive(Debug, Deserialize)]
struct RawMod {
    id: String,
    name: String,
    summary: Option<String>,
    kind: Option<String>,
    author: Option<RawAuthor>,
    #[serde(rename = "latestVersion")]
    latest_version: Option<RawVersion>,
    stats: Option<RawStats>,
    page: Option<RawPage>,
    #[serde(rename = "ref")]
    reference: Option<RawPage>,
    thumbnail: Option<RawImage>,
    categories: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct RawAuthor {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    handle: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawVersion {
    version: Option<String>,
    #[serde(rename = "sizeBytes")]
    size_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawStats {
    downloads: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawImage {
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawModsPage {
    items: Option<Vec<RawMod>>,
    #[serde(rename = "nextCursor")]
    next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChievListResponse {
    mods: Option<Vec<ChievMod>>,
    pages: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct ChievDetailResponse {
    #[serde(rename = "mod")]
    mod_item: ChievMod,
}

#[derive(Debug, Deserialize)]
struct ChievMod {
    slug: Option<String>,
    name: String,
    summary: Option<String>,
    author: Option<String>,
    category: Option<String>,
    #[serde(rename = "category_name")]
    category_name: Option<String>,
    version: Option<String>,
    downloads: Option<u64>,
    tags: Option<Vec<String>>,
    images: Option<Vec<String>>,
    preview: Option<String>,
    licence: Option<String>,
    #[serde(rename = "licence_key")]
    licence_key: Option<String>,
    #[serde(rename = "updated_at")]
    updated_at: Option<String>,
    #[serde(rename = "published_at")]
    published_at: Option<String>,
    #[serde(rename = "description_md")]
    description_md: Option<String>,
    #[serde(rename = "latest_release")]
    latest_release: Option<ChievRelease>,
    versions: Option<Vec<ChievVersion>>,
}

#[derive(Debug, Deserialize)]
struct ChievRelease {
    tag: Option<String>,
    #[serde(rename = "published_at")]
    published_at: Option<String>,
    assets: Option<Vec<ChievAsset>>,
}

#[derive(Debug, Deserialize)]
struct ChievAsset {
    name: Option<String>,
    size: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ChievVersion {
    version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawDetail {
    id: Option<String>,
    name: String,
    summary: Option<String>,
    kind: Option<String>,
    author: Option<RawAuthor>,
    #[serde(rename = "latestVersion")]
    latest_version: Option<RawVersion>,
    stats: Option<RawStats>,
    page: Option<RawPage>,
    #[serde(rename = "ref")]
    reference: Option<RawPage>,
    thumbnail: Option<RawImage>,
    #[serde(rename = "descriptionHtml")]
    description_html: Option<String>,
    categories: Option<Vec<String>>,
    tags: Option<Vec<String>>,
    license: Option<String>,
    #[serde(rename = "updatedAt")]
    updated_at: Option<String>,
    #[serde(rename = "versionsCount")]
    versions_count: Option<u64>,
    media: Option<Vec<RawMedia>>,
    dependencies: Option<Vec<RawDependency>>,
    builds: Option<Vec<RawBuild>>,
}

#[derive(Debug, Deserialize)]
struct RawMedia {
    kind: Option<String>,
    url: Option<String>,
    #[serde(rename = "thumbUrl")]
    thumb_url: Option<String>,
    caption: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct RawDependency {
    name: Option<String>,
    relation: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawBuild {
    version: Option<String>,
}

fn safe_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn safe_page_path(page: &RawPage) -> Option<String> {
    (safe_segment(&page.owner) && safe_segment(&page.slug))
        .then(|| format!("{}/{}", page.owner, page.slug))
}

fn valid_page(page: &str) -> Option<(&str, &str)> {
    let (owner, slug) = page.split_once('/')?;
    (safe_segment(owner) && safe_segment(slug)).then_some((owner, slug))
}

fn chiev_slug(page: &str) -> Option<&str> {
    let slug = page.strip_prefix(CHIEV_PAGE_PREFIX)?;
    safe_segment(slug).then_some(slug)
}

fn chiev_page_path(slug: &str) -> Option<String> {
    safe_segment(slug).then(|| format!("{CHIEV_PAGE_PREFIX}{slug}"))
}

fn mod_page_url(page: &str) -> Option<String> {
    if let Some(slug) = page.strip_prefix(CHIEV_PAGE_PREFIX) {
        return safe_segment(slug).then(|| format!("{CHIEV_MOD_PAGE_BASE}{slug}"));
    }
    let (owner, slug) = valid_page(page)?;
    Some(format!("{MOD_PAGE_BASE}{owner}/{slug}"))
}

fn mod_api_url(page: &str) -> Option<String> {
    let (owner, slug) = valid_page(page)?;
    Some(format!("{MOD_API_BASE}{owner}/{slug}"))
}

fn query_number(value: &str, max: u32) -> bool {
    !value.is_empty()
        && value.len() <= 6
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n))
}

fn safe_media_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some(MEDIA_HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path();
    if !path.starts_with("/media/") || path.len() > 512 {
        return None;
    }
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    if segments.len() < 3
        || segments.iter().any(|segment| {
            segment.is_empty()
                || *segment == "."
                || *segment == ".."
                || !segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
    {
        return None;
    }
    let extension = segments.last()?.rsplit_once('.')?.1.to_ascii_lowercase();
    if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif") {
        return None;
    }
    if let Some(query) = url.query() {
        if query.is_empty() {
            return None;
        }
        for (key, value) in url.query_pairs() {
            let valid = match key.as_ref() {
                "w" => query_number(&value, IMAGE_QUERY_W),
                "h" => query_number(&value, IMAGE_QUERY_H),
                "q" => query_number(&value, 100),
                "fit" => matches!(value.as_ref(), "cover" | "contain" | "inside" | "outside"),
                "format" => matches!(value.as_ref(), "webp" | "png" | "jpg" | "jpeg" | "avif"),
                _ => false,
            };
            if !valid {
                return None;
            }
        }
    }
    Some(url.to_string())
}

fn safe_raster_extension(path: &str) -> bool {
    let Some((_, extension)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif"
    )
}

fn safe_image_path_segments(path: &str, max_segments: usize) -> bool {
    if !path.starts_with('/') || path.len() > 1024 {
        return false;
    }
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    !segments.is_empty()
        && segments.len() <= max_segments
        && segments.iter().all(|segment| {
            !segment.is_empty()
                && *segment != "."
                && *segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@'))
        })
}

fn safe_chiev_image_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.contains('\\')
        || trimmed.contains("/../")
        || trimmed.contains("/./")
        || trimmed.ends_with("/..")
        || trimmed.ends_with("/.")
    {
        return None;
    }
    let url = Url::parse(trimmed).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return None;
    }
    let path = url.path();
    let valid = match url.host_str()? {
        "raw.githubusercontent.com" | "gitlab.com" => {
            safe_image_path_segments(path, 16) && safe_raster_extension(path)
        }
        "i.imgur.com" => {
            path.split('/').skip(1).count() == 1
                && safe_image_path_segments(path, 1)
                && safe_raster_extension(path)
        }
        "github.com" => path
            .strip_prefix("/user-attachments/assets/")
            .is_some_and(|asset| {
                !asset.is_empty()
                    && asset.len() <= 128
                    && asset
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            }),
        _ => false,
    };
    valid.then(|| url.to_string())
}

fn safe_mod_image_url(raw: &str) -> Option<String> {
    safe_media_url(raw).or_else(|| safe_chiev_image_url(raw))
}

fn thumbnail_url_from(raw: Option<&str>, fallback: Option<&str>) -> Option<String> {
    let url = raw
        .and_then(safe_mod_image_url)
        .or_else(|| fallback.and_then(safe_mod_image_url))?;
    let mut parsed = Url::parse(&url).ok()?;
    if parsed.host_str() == Some(MEDIA_HOST) && parsed.query().is_none() {
        parsed.set_query(Some("w=640"));
    }
    safe_mod_image_url(parsed.as_str())
}

fn normalize_categories(values: Option<Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for value in values.unwrap_or_default() {
        let category = limited_text(Some(value), 48).to_ascii_lowercase();
        if safe_segment(&category) && !out.contains(&category) {
            out.push(category);
            if out.len() >= 16 {
                break;
            }
        }
    }
    out
}

fn mod_dedupe_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn limited_text(value: Option<String>, max: usize) -> String {
    value
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn limited_list(values: Option<Vec<String>>, max_items: usize, max_chars: usize) -> Vec<String> {
    values
        .unwrap_or_default()
        .into_iter()
        .map(|value| limited_text(Some(value), max_chars))
        .filter(|value| !value.is_empty())
        .take(max_items)
        .collect()
}

fn esc_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" | "#39" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))?;
            u32::from_str_radix(number, 16).ok().and_then(char::from_u32)
        }
    }
}

fn escape_text(value: &str) -> String {
    esc_html(&decode_basic_entities(value))
}

fn decode_basic_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let candidate = &rest[start + 1..];
        if let Some(end) = candidate.find(';').filter(|end| *end <= 12) {
            let entity = &candidate[..end];
            let decoded = if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X"))
            {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = entity.strip_prefix('#') {
                dec.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                decode_entity(entity)
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &candidate[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = candidate;
    }
    out.push_str(rest);
    out
}

fn safe_link(raw: &str) -> Option<String> {
    let decoded = decode_basic_entities(raw).trim().to_owned();
    if decoded.is_empty()
        || decoded.len() > 2048
        || decoded
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let url = Url::parse(&decoded).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url.to_string())
}

fn find_tag_end(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut quote = None;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if let Some(active) = quote {
            if *byte == active {
                quote = None;
            }
        } else if *byte == b'\'' || *byte == b'"' {
            quote = Some(*byte);
        } else if *byte == b'>' {
            return Some(index);
        }
    }
    None
}

fn parse_attrs(rest: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = rest[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = rest[start..i].to_owned();
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = rest[start..i].to_owned();
            }
        }
        attrs.insert(name, value);
    }
    attrs
}

/// Keep only a small, text-oriented set of tags and safe http(s) links.
/// Unknown tags and all attributes except safe anchor links are removed.
fn sanitize_description_html(input: &str) -> String {
    let limited: String = input.chars().take(MAX_DESCRIPTION_HTML_CHARS).collect();
    let mut out = String::with_capacity(limited.len());
    let mut stack: Vec<&'static str> = Vec::new();
    let mut cursor = 0;
    while cursor < limited.len() {
        let Some(relative) = limited[cursor..].find('<') else {
            out.push_str(&escape_text(&limited[cursor..]));
            break;
        };
        let start = cursor + relative;
        out.push_str(&escape_text(&limited[cursor..start]));
        let next = limited.as_bytes().get(start + 1).copied();
        if !matches!(next, Some(b'/' | b'!' | b'?' | b'a'..=b'z' | b'A'..=b'Z')) {
            out.push_str("&lt;");
            cursor = start + 1;
            continue;
        }
        if limited[start..].starts_with("<!--") {
            cursor = limited[start + 4..]
                .find("-->")
                .map_or(limited.len(), |end| start + 4 + end + 3);
            continue;
        }
        let Some(end) = find_tag_end(&limited, start + 1) else {
            out.push_str(&escape_text(&limited[start..]));
            break;
        };
        let content = limited[start + 1..end].trim();
        cursor = end + 1;
        if content.is_empty() || content.starts_with('!') || content.starts_with('?') {
            continue;
        }
        if let Some(closing) = content.strip_prefix('/') {
            let name = closing
                .trim_start()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let Some(tag) = ALLOWED_TAGS.iter().copied().find(|tag| *tag == name) else {
                continue;
            };
            if tag == "br" || tag == "hr" {
                continue;
            }
            if let Some(position) = stack.iter().rposition(|open| *open == tag) {
                while stack.len() > position {
                    if let Some(open) = stack.pop() {
                        out.push_str("</");
                        out.push_str(open);
                        out.push('>');
                    }
                }
            }
            continue;
        }
        let name_end = content
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(content.len());
        let name = content[..name_end].to_ascii_lowercase();
        let Some(tag) = ALLOWED_TAGS.iter().copied().find(|tag| *tag == name) else {
            continue;
        };
        let rest = content[name_end..].trim();
        if tag == "br" {
            out.push_str("<br>");
            continue;
        }
        if tag == "hr" {
            out.push_str("<hr>");
            continue;
        }
        if tag == "a" {
            let attrs = parse_attrs(rest.trim_end_matches('/').trim_end());
            let Some(href) = attrs.get("href").and_then(|raw| safe_link(raw)) else {
                continue;
            };
            out.push_str("<a href=\"");
            out.push_str(&esc_html(&href));
            out.push_str("\" target=\"_blank\" rel=\"noopener noreferrer nofollow\"");
            if let Some(title) = attrs.get("title") {
                let title = limited_text(Some(decode_basic_entities(title)), 200);
                if !title.is_empty() {
                    out.push_str(" title=\"");
                    out.push_str(&esc_html(&title));
                    out.push('"');
                }
            }
            out.push('>');
            stack.push("a");
            continue;
        }
        out.push('<');
        out.push_str(tag);
        out.push('>');
        stack.push(tag);
    }
    while let Some(tag) = stack.pop() {
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
    out
}

fn allowed_image_type(content_type: &str) -> Option<&'static str> {
    match content_type {
        "image/png" => Some("image/png"),
        "image/jpeg" => Some("image/jpeg"),
        "image/webp" => Some("image/webp"),
        "image/gif" => Some("image/gif"),
        "image/avif" => Some("image/avif"),
        _ => None,
    }
}

fn image_magic_matches(content_type: &str, bytes: &[u8]) -> bool {
    match content_type {
        "image/png" => bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => {
            bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
        }
        "image/avif" => {
            bytes.len() >= 12
                && &bytes[4..8] == b"ftyp"
                && (&bytes[8..12] == b"avif" || &bytes[8..12] == b"avis")
        }
        _ => false,
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn valid_cached_image(data: &str) -> bool {
    let max_length = (MAX_MOD_IMAGE_BYTES as usize / 3 + 1) * 4 + 128;
    if data.is_empty() || data.len() > max_length {
        return false;
    }
    let Some(rest) = data.strip_prefix("data:") else {
        return false;
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return false;
    };
    let Some(mime) = meta.strip_suffix(";base64") else {
        return false;
    };
    allowed_image_type(mime).is_some()
        && !payload.is_empty()
        && payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

struct ImageMemory {
    order: VecDeque<String>,
    values: HashMap<String, String>,
    bytes: usize,
}

impl ImageMemory {
    fn new() -> Self {
        Self {
            order: VecDeque::new(),
            values: HashMap::new(),
            bytes: 0,
        }
    }

    fn get(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    fn insert(&mut self, key: String, value: String) {
        if let Some(previous) = self.values.remove(&key) {
            self.bytes = self.bytes.saturating_sub(previous.len());
            if let Some(index) = self.order.iter().position(|item| item == &key) {
                self.order.remove(index);
            }
        }
        while !self.order.is_empty()
            && (self.order.len() >= MAX_MEMORY_IMAGE_ENTRIES
                || self.bytes + value.len() > MAX_MEMORY_IMAGE_BYTES)
        {
            if let Some(oldest) = self.order.pop_front() {
                if let Some(removed) = self.values.remove(&oldest) {
                    self.bytes = self.bytes.saturating_sub(removed.len());
                }
            }
        }
        self.bytes += value.len();
        self.order.push_back(key.clone());
        self.values.insert(key, value);
    }
}

static IMAGE_MEMORY: OnceLock<Mutex<ImageMemory>> = OnceLock::new();

fn memory_cache() -> &'static Mutex<ImageMemory> {
    IMAGE_MEMORY.get_or_init(|| Mutex::new(ImageMemory::new()))
}

fn memory_get(key: &str) -> Option<String> {
    memory_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
}

fn memory_put(key: String, value: String) {
    memory_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, value);
}

fn api_client() -> std::result::Result<Client, String> {
    static CLIENT: OnceLock<std::result::Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent("PULSE Launcher/1.0.0")
                .timeout(REQUEST_TIMEOUT)
                .redirect(Policy::none())
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
}

fn github_asset_redirect_host(host: &str) -> bool {
    host == "objects.githubusercontent.com"
        || (host.starts_with("github-production-user-asset-")
            && host.ends_with(".s3.amazonaws.com")
            && host.len() <= 120)
}

fn image_client() -> std::result::Result<Client, String> {
    static CLIENT: OnceLock<std::result::Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent("PULSE Launcher/1.0.0")
                .timeout(REQUEST_TIMEOUT)
                .redirect(Policy::custom(|attempt| {
                    if attempt.previous().len() >= 3 {
                        return attempt.stop();
                    }
                    let Some(next) = attempt.url().host_str() else {
                        return attempt.stop();
                    };
                    let Some(previous) = attempt.previous().last() else {
                        return attempt.stop();
                    };
                    let from_github_attachment = previous.host_str() == Some("github.com")
                        && previous.path().starts_with("/user-attachments/assets/");
                    let secure = attempt.url().scheme() == "https"
                        && attempt.url().port().is_none()
                        && attempt.url().username().is_empty()
                        && attempt.url().password().is_none();
                    if secure && from_github_attachment && github_asset_redirect_host(next) {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }))
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
}

fn read_limited(mut response: reqwest::blocking::Response, limit: u64) -> std::result::Result<Vec<u8>, String> {
    if let Some(length) = response.content_length() {
        if length > limit {
            return Err("Response exceeds the size limit.".to_owned());
        }
    }
    let mut bytes = Vec::new();
    response
        .by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read response: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err("Response exceeds the size limit.".to_owned());
    }
    Ok(bytes)
}

#[command]
pub async fn fetch_mods() -> Result<Vec<ModEntry>, String> {
    match tauri::async_runtime::spawn_blocking(fetch_mods_blocking).await {
        Ok(inner) => inner,
        Err(_) => Err("Could not fetch mods.".to_owned()),
    }
}

fn fetch_mods_blocking() -> std::result::Result<Vec<ModEntry>, String> {
    let (vicemods, chiev) = std::thread::scope(|scope| {
        let vicemods = scope.spawn(fetch_vicemods_mods);
        let chiev = scope.spawn(fetch_chiev_mods);
        (vicemods.join(), chiev.join())
    });
    let vicemods = vicemods
        .map_err(|_| "Could not fetch mods from vicemods6.com.".to_owned())
        .and_then(|inner| inner);
    let chiev = chiev
        .map_err(|_| "Could not fetch mods from Chiev VI.".to_owned())
        .and_then(|inner| inner);
    let mut combined = match (vicemods, chiev) {
        (Ok(mut left), Ok(right)) => {
            left.extend(right);
            left
        }
        (Ok(left), Err(_)) => left,
        (Err(_), Ok(right)) => right,
        (Err(left), Err(right)) => return Err(format!("{left} {right}")),
    };

    let mut indices: HashMap<String, usize> = HashMap::new();
    let mut unique: Vec<ModEntry> = Vec::new();
    for entry in combined.drain(..) {
        let key = mod_dedupe_key(&entry.name);
        if key.is_empty() {
            unique.push(entry);
            continue;
        }
        if let Some(&index) = indices.get(&key) {
            let existing = &mut unique[index];
            let prefer = (existing.thumbnail_url.is_none() && entry.thumbnail_url.is_some())
                || (existing.thumbnail_url.is_some() == entry.thumbnail_url.is_some()
                    && entry.downloads > existing.downloads);
            if prefer {
                *existing = entry;
            }
        } else {
            indices.insert(key, unique.len());
            unique.push(entry);
        }
    }
    unique.sort_by(|a, b| {
        b.downloads
            .cmp(&a.downloads)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(unique)
}

fn fetch_vicemods_mods() -> std::result::Result<Vec<ModEntry>, String> {
    let client = api_client()?;
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for page_index in 0..VICEMODS_MAX_PAGES {
        let mut url = Url::parse(MODS_LIST_API).map_err(|e| e.to_string())?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("limit", VICEMODS_PAGE_SIZE);
            if let Some(cursor) = &cursor {
                query.append_pair("cursor", cursor);
            }
        }
        let resp = client
            .get(url)
            .header("X-VM-Client", "app")
            .send()
            .map_err(|e| format!("Could not reach vicemods6.com: {e}"))?;
        if !resp.status().is_success() {
            if page_index == 0 {
                return Err(format!("vicemods6.com returned {}", resp.status()));
            }
            break;
        }
        let bytes = match read_limited(resp, MAX_API_RESPONSE) {
            Ok(bytes) => bytes,
            Err(error) if page_index > 0 => {
                let _ = error;
                break;
            }
            Err(error) => return Err(error),
        };
        let body: RawModsPage = match serde_json::from_slice(&bytes) {
            Ok(body) => body,
            Err(error) if page_index > 0 => {
                let _ = error;
                break;
            }
            Err(error) => return Err(format!("Unexpected response from vicemods6.com: {error}")),
        };
        let items = body.items.unwrap_or_default();
        if items.is_empty() {
            break;
        }
        for m in items {
            let author = m
                .author
                .and_then(|a| a.display_name.or(a.handle))
                .unwrap_or_default();
            let (version, size_bytes) = m
                .latest_version
                .map(|v| (v.version.unwrap_or_default(), v.size_bytes.unwrap_or(0)))
                .unwrap_or_default();
            let page_path = m
                .page
                .as_ref()
                .and_then(safe_page_path)
                .or_else(|| m.reference.as_ref().and_then(safe_page_path));
            let thumbnail_url = thumbnail_url_from(
                m.thumbnail.as_ref().and_then(|image| image.url.as_deref()),
                None,
            );
            out.push(ModEntry {
                id: m.id,
                name: limited_text(Some(m.name), 200),
                summary: limited_text(m.summary, 1200),
                author: limited_text(Some(author), 160),
                version: limited_text(Some(version), 80),
                kind: limited_text(m.kind, 64),
                size_bytes,
                downloads: m.stats.and_then(|s| s.downloads).unwrap_or(0),
                page_path,
                thumbnail_url,
                categories: normalize_categories(m.categories),
                source: "vicemods".to_owned(),
            });
        }
        let next = body.next_cursor.filter(|value| {
            !value.is_empty()
                && value.len() <= 256
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
        });
        match next {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => cursor = Some(next),
            _ => break,
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| seen.insert(m.id.clone()));
    Ok(out)
}

fn chiev_entry(raw: &ChievMod) -> Option<ModEntry> {
    let slug = raw.slug.as_deref()?;
    let page_path = chiev_page_path(slug)?;
    let name = limited_text(Some(raw.name.clone()), 200);
    if name.is_empty() {
        return None;
    }
    let category = raw
        .category
        .as_deref()
        .map(|value| limited_text(Some(value.to_owned()), 48).to_ascii_lowercase())
        .filter(|value| safe_segment(value));
    let kind = limited_text(raw.category_name.clone(), 64);
    let version = raw
        .version
        .as_deref()
        .map(|value| limited_text(Some(value.to_owned()), 80))
        .filter(|value| !value.is_empty())
        .or_else(|| {
            raw.latest_release
                .as_ref()
                .and_then(|release| release.tag.clone())
                .map(|tag| limited_text(Some(tag), 80))
        })
        .unwrap_or_default();
    let size_bytes = raw
        .latest_release
        .as_ref()
        .and_then(|release| release.assets.as_ref())
        .and_then(|assets| {
            assets
                .iter()
                .filter(|asset| {
                    asset.name.as_deref().is_none_or(|name| {
                        !name.to_ascii_lowercase().ends_with(".sha256")
                            && !name.to_ascii_lowercase().ends_with("sums.txt")
                    })
                })
                .filter_map(|asset| asset.size)
                .max()
        })
        .unwrap_or(0);
    let thumbnail_url = thumbnail_url_from(
        raw.preview.as_deref(),
        raw.images
            .as_ref()
            .and_then(|images| images.iter().map(String::as_str).find(|url| safe_mod_image_url(url).is_some())),
    );
    Some(ModEntry {
        id: slug.to_owned(),
        name,
        summary: limited_text(raw.summary.clone(), 1200),
        author: limited_text(raw.author.clone(), 160),
        version,
        kind,
        size_bytes,
        downloads: raw.downloads.unwrap_or(0),
        page_path: Some(page_path),
        thumbnail_url,
        categories: category.into_iter().collect(),
        source: "chiev".to_owned(),
    })
}

fn fetch_chiev_mods() -> std::result::Result<Vec<ModEntry>, String> {
    let client = api_client()?;
    let mut out = Vec::new();
    let mut pages = 1u32;
    for page in 1..=CHIEV_MAX_PAGES {
        if page > pages {
            break;
        }
        let mut url = Url::parse(CHIEV_MODS_API).map_err(|e| e.to_string())?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("game", "gta6");
            query.append_pair("page", &page.to_string());
        }
        let resp = client
            .get(url)
            .send()
            .map_err(|e| format!("Could not reach Chiev VI: {e}"))?;
        if !resp.status().is_success() {
            if page == 1 {
                return Err(format!("Chiev VI returned {}", resp.status()));
            }
            break;
        }
        let bytes = match read_limited(resp, MAX_API_RESPONSE) {
            Ok(bytes) => bytes,
            Err(error) if page > 1 => {
                let _ = error;
                break;
            }
            Err(error) => return Err(error),
        };
        let body: ChievListResponse = match serde_json::from_slice(&bytes) {
            Ok(body) => body,
            Err(error) if page > 1 => {
                let _ = error;
                break;
            }
            Err(error) => return Err(format!("Unexpected response from Chiev VI: {error}")),
        };
        if page == 1 {
            pages = body.pages.unwrap_or(1).clamp(1, CHIEV_MAX_PAGES);
        }
        let mods = body.mods.unwrap_or_default();
        if mods.is_empty() {
            break;
        }
        for raw in mods {
            let category = raw.category.as_deref().unwrap_or_default();
            if category.eq_ignore_ascii_case("hosts") {
                continue;
            }
            if let Some(entry) = chiev_entry(&raw) {
                out.push(entry);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| seen.insert(m.id.clone()));
    Ok(out)
}

fn parse_detail(raw: RawDetail, requested_page: &str) -> ModDetail {
    let author = limited_text(
        raw.author.and_then(|a| a.display_name.or(a.handle)),
        160,
    );
    let (version, size_bytes) = raw
        .latest_version
        .map(|v| (limited_text(v.version, 80), v.size_bytes.unwrap_or(0)))
        .unwrap_or_default();
    let page_path = raw
        .page
        .as_ref()
        .and_then(safe_page_path)
        .or_else(|| raw.reference.as_ref().and_then(safe_page_path))
        .or_else(|| valid_page(requested_page).map(|_| requested_page.to_owned()));
    let description_html = sanitize_description_html(
        raw.description_html
            .as_deref()
            .unwrap_or_default(),
    );
    let media = raw
        .media
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.kind.as_deref().is_none_or(|kind| kind.eq_ignore_ascii_case("image")))
        .filter_map(|item| {
            let url = safe_mod_image_url(item.url.as_deref()?)?;
            let thumb_url = thumbnail_url_from(item.thumb_url.as_deref(), Some(&url));
            Some(ModMedia {
                url,
                thumb_url,
                caption: limited_text(item.caption, 400),
                width: item.width,
                height: item.height,
            })
        })
        .take(24)
        .collect::<Vec<_>>();
    let thumbnail_url = thumbnail_url_from(
        raw.thumbnail.as_ref().and_then(|image| image.url.as_deref()),
        media.first().map(|item| item.url.as_str()),
    );
    let dependencies = raw
        .dependencies
        .unwrap_or_default()
        .into_iter()
        .filter_map(|dependency| {
            let name = limited_text(dependency.name, 180);
            if name.is_empty() {
                return None;
            }
            let relation = limited_text(dependency.relation, 32);
            Some(ModDependency {
                name,
                relation: if relation.is_empty() {
                    "required".to_owned()
                } else {
                    relation
                },
            })
        })
        .take(16)
        .collect::<Vec<_>>();
    let builds = raw
        .builds
        .unwrap_or_default()
        .into_iter()
        .filter_map(|build| {
            let version = limited_text(build.version, 40);
            (!version.is_empty()).then_some(version)
        })
        .take(12)
        .collect::<Vec<_>>();
    ModDetail {
        id: limited_text(raw.id, 128),
        name: limited_text(Some(raw.name), 200),
        summary: limited_text(raw.summary, 1200),
        author,
        version,
        kind: limited_text(raw.kind, 64),
        size_bytes,
        downloads: raw.stats.and_then(|s| s.downloads).unwrap_or(0),
        page_path,
        source: "vicemods".to_owned(),
        description_html,
        categories: normalize_categories(raw.categories),
        tags: limited_list(raw.tags, 24, 48),
        license: Some(limited_text(raw.license, 64)).filter(|value| !value.is_empty()),
        updated_at: Some(limited_text(raw.updated_at, 48)).filter(|value| !value.is_empty()),
        versions_count: raw.versions_count.unwrap_or(0),
        thumbnail_url,
        media,
        dependencies,
        builds,
    }
}

fn flush_md_paragraph(out: &mut String, lines: &mut Vec<String>) {
    if lines.is_empty() {
        return;
    }
    out.push_str("<p>");
    out.push_str(&lines.join("<br>"));
    out.push_str("</p>");
    lines.clear();
}

fn close_md_list(out: &mut String, list: &mut Option<&'static str>) {
    if let Some(tag) = list.take() {
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
}

fn markdown_plain_html(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(position) = rest.find('*') {
        out.push_str(&esc_html(&rest[..position]));
        let after = &rest[position + 1..];
        if rest[position..].starts_with("**") {
            let after = &rest[position + 2..];
            if let Some(end) = after.find("**") {
                out.push_str("<strong>");
                out.push_str(&markdown_plain_html(&after[..end]));
                out.push_str("</strong>");
                rest = &after[end + 2..];
                continue;
            }
        } else if let Some(end) = after.find('*') {
            if end > 0 {
                out.push_str("<em>");
                out.push_str(&esc_html(&after[..end]));
                out.push_str("</em>");
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('*');
        rest = &rest[position + 1..];
    }
    out.push_str(&esc_html(rest));
    out
}

fn markdown_inline_html(raw: &str) -> String {
    let mut out = String::new();
    let mut plain = String::new();
    let mut index = 0;
    while index < raw.len() {
        let rest = &raw[index..];
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                out.push_str(&markdown_plain_html(&plain));
                plain.clear();
                out.push_str("<code>");
                out.push_str(&esc_html(&after[..end]));
                out.push_str("</code>");
                index += 1 + end + 1;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if let Some(mid) = after.find("](") {
                let url_rest = &after[mid + 2..];
                if let Some(end) = url_rest.find(')') {
                    let label = &after[..mid];
                    let target = &url_rest[..end];
                    if let Some(href) = safe_link(target) {
                        out.push_str(&markdown_plain_html(&plain));
                        plain.clear();
                        out.push_str("<a href=\"");
                        out.push_str(&esc_html(&href));
                        out.push_str("\" target=\"_blank\" rel=\"noopener noreferrer nofollow\">");
                        out.push_str(&markdown_inline_html(label));
                        out.push_str("</a>");
                    } else {
                        // Keep the author's label but drop an unsafe target.
                        out.push_str(&markdown_plain_html(&plain));
                        plain.clear();
                        out.push_str(&markdown_inline_html(label));
                    }
                    index += 1 + mid + 2 + end + 1;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap_or_default();
        plain.push(ch);
        index += ch.len_utf8();
    }
    out.push_str(&markdown_plain_html(&plain));
    out
}

fn markdown_to_safe_html(input: &str) -> String {
    let limited: String = input.chars().take(60_000).collect();
    let mut out = String::new();
    let mut paragraph: Vec<String> = Vec::new();
    let mut list: Option<&'static str> = None;
    let mut in_code = false;
    let mut code = String::new();

    for line in limited.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                out.push_str("<pre><code>");
                out.push_str(&esc_html(code.trim_end_matches('\n')));
                out.push_str("</code></pre>");
                code.clear();
                in_code = false;
            } else {
                flush_md_paragraph(&mut out, &mut paragraph);
                close_md_list(&mut out, &mut list);
                in_code = true;
            }
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            flush_md_paragraph(&mut out, &mut paragraph);
            close_md_list(&mut out, &mut list);
            continue;
        }
        let hashes = trimmed.bytes().take_while(|byte| *byte == b'#').count();
        if (1..=4).contains(&hashes) {
            if let Some(text) = trimmed[hashes..].strip_prefix(' ') {
                flush_md_paragraph(&mut out, &mut paragraph);
                close_md_list(&mut out, &mut list);
                let tag = match hashes {
                    1 | 2 => "h2",
                    3 => "h3",
                    _ => "h4",
                };
                out.push('<');
                out.push_str(tag);
                out.push('>');
                out.push_str(&markdown_inline_html(text.trim()));
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
                continue;
            }
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            flush_md_paragraph(&mut out, &mut paragraph);
            if list != Some("ul") {
                close_md_list(&mut out, &mut list);
                out.push_str("<ul>");
                list = Some("ul");
            }
            out.push_str("<li>");
            out.push_str(&markdown_inline_html(item));
            out.push_str("</li>");
            continue;
        }
        if let Some((prefix, item)) = trimmed.split_once(". ") {
            if !prefix.is_empty() && prefix.bytes().all(|byte| byte.is_ascii_digit()) {
                flush_md_paragraph(&mut out, &mut paragraph);
                if list != Some("ol") {
                    close_md_list(&mut out, &mut list);
                    out.push_str("<ol>");
                    list = Some("ol");
                }
                out.push_str("<li>");
                out.push_str(&markdown_inline_html(item));
                out.push_str("</li>");
                continue;
            }
        }
        if let Some(quote) = trimmed.strip_prefix("> ") {
            flush_md_paragraph(&mut out, &mut paragraph);
            close_md_list(&mut out, &mut list);
            out.push_str("<blockquote><p>");
            out.push_str(&markdown_inline_html(quote));
            out.push_str("</p></blockquote>");
            continue;
        }
        close_md_list(&mut out, &mut list);
        paragraph.push(markdown_inline_html(trimmed));
    }
    if in_code {
        out.push_str("<pre><code>");
        out.push_str(&esc_html(code.trim_end_matches('\n')));
        out.push_str("</code></pre>");
    }
    flush_md_paragraph(&mut out, &mut paragraph);
    close_md_list(&mut out, &mut list);
    sanitize_description_html(&out)
}

fn parse_chiev_detail(raw: ChievMod, slug: &str) -> ModDetail {
    let name = limited_text(Some(raw.name), 200);
    let author = limited_text(raw.author, 160);
    let version = raw
        .version
        .as_deref()
        .map(|value| limited_text(Some(value.to_owned()), 80))
        .filter(|value| !value.is_empty())
        .or_else(|| {
            raw.latest_release
                .as_ref()
                .and_then(|release| release.tag.clone())
                .map(|tag| limited_text(Some(tag), 80))
        })
        .unwrap_or_default();
    let category = raw
        .category
        .as_deref()
        .map(|value| limited_text(Some(value.to_owned()), 48).to_ascii_lowercase())
        .filter(|value| safe_segment(value));
    let kind = limited_text(raw.category_name.clone(), 64);
    let size_bytes = raw
        .latest_release
        .as_ref()
        .and_then(|release| release.assets.as_ref())
        .and_then(|assets| {
            assets
                .iter()
                .filter_map(|asset| asset.size)
                .max()
        })
        .unwrap_or(0);
    let mut images: Vec<String> = Vec::new();
    for value in raw
        .preview
        .into_iter()
        .chain(raw.images.unwrap_or_default())
    {
        if let Some(url) = safe_mod_image_url(&value) {
            if !images.contains(&url) {
                images.push(url);
            }
        }
        if images.len() >= 24 {
            break;
        }
    }
    let media = images
        .iter()
        .map(|url| ModMedia {
            url: url.clone(),
            thumb_url: thumbnail_url_from(None, Some(url)),
            caption: String::new(),
            width: None,
            height: None,
        })
        .collect::<Vec<_>>();
    let thumbnail_url = media.first().and_then(|item| item.thumb_url.clone());
    let description_html = raw
        .description_md
        .as_deref()
        .map(markdown_to_safe_html)
        .unwrap_or_default();
    let versions = raw.versions.unwrap_or_default();
    let builds = versions
        .iter()
        .filter_map(|item| {
            let value = limited_text(item.version.clone(), 40);
            (!value.is_empty()).then_some(value)
        })
        .take(12)
        .collect::<Vec<_>>();
    let versions_count = if !versions.is_empty() {
        versions.len() as u64
    } else if raw.latest_release.is_some() {
        1
    } else {
        0
    };
    let updated_at = raw
        .updated_at
        .or(raw.published_at)
        .or_else(|| {
            raw.latest_release
                .as_ref()
                .and_then(|release| release.published_at.clone())
        })
        .map(|value| limited_text(Some(value), 48))
        .filter(|value| !value.is_empty());
    let license = raw
        .licence_key
        .or(raw.licence)
        .map(|value| limited_text(Some(value), 64))
        .filter(|value| !value.is_empty());
    ModDetail {
        id: slug.to_owned(),
        name,
        summary: limited_text(raw.summary, 1200),
        author,
        version,
        kind,
        size_bytes,
        downloads: raw.downloads.unwrap_or(0),
        page_path: chiev_page_path(slug),
        source: "chiev".to_owned(),
        description_html,
        categories: category.into_iter().collect(),
        tags: limited_list(raw.tags, 24, 48),
        license,
        updated_at,
        versions_count,
        thumbnail_url,
        media,
        dependencies: Vec::new(),
        builds,
    }
}

#[command]
pub async fn fetch_mod_detail(page: String) -> Result<ModDetail, String> {
    tauri::async_runtime::spawn_blocking(move || fetch_mod_detail_blocking(&page))
        .await
        .map_err(|_| "Could not load mod details.".to_owned())?
}

fn fetch_mod_detail_blocking(page: &str) -> std::result::Result<ModDetail, String> {
    if page.starts_with(CHIEV_PAGE_PREFIX) {
        return fetch_chiev_detail_blocking(page);
    }
    let url = mod_api_url(page).ok_or_else(|| "Unknown mod page.".to_owned())?;
    let client = api_client()?;
    let resp = client
        .get(&url)
        .header("X-VM-Client", "app")
        .send()
        .map_err(|e| format!("Could not reach vicemods6.com: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("vicemods6.com returned {}", resp.status()));
    }
    let bytes = read_limited(resp, MAX_API_RESPONSE)?;
    let raw: RawDetail = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Unexpected response from vicemods6.com: {e}"))?;
    Ok(parse_detail(raw, page))
}

fn fetch_chiev_detail_blocking(page: &str) -> std::result::Result<ModDetail, String> {
    let slug = chiev_slug(page).ok_or_else(|| "Unknown mod page.".to_owned())?;
    let url = format!("{CHIEV_MODS_API}/{slug}");
    let client = api_client()?;
    let resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("Could not reach Chiev VI: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Chiev VI returned {}", resp.status()));
    }
    let bytes = read_limited(resp, MAX_API_RESPONSE)?;
    let body: ChievDetailResponse = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Unexpected response from Chiev VI: {e}"))?;
    Ok(parse_chiev_detail(body.mod_item, slug))
}

fn cache_key(url: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(url.as_bytes()))
}

fn read_disk_cache(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > (MAX_MOD_IMAGE_BYTES / 3 + 1) * 4 + 256 {
        return None;
    }
    let data = fs::read_to_string(path).ok()?;
    valid_cached_image(&data).then_some(data)
}

fn write_disk_cache(dir: &Path, path: &Path, data: &str) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(mut temp) = tempfile::Builder::new()
        .prefix(".mod-image-")
        .suffix(".tmp")
        .tempfile_in(dir)
    else {
        return;
    };
    if temp.write_all(data.as_bytes()).is_err() || temp.as_file_mut().flush().is_err() {
        return;
    }
    let Ok((file, temp_path)) = temp.keep() else {
        return;
    };
    drop(file);
    let _ = fs::rename(&temp_path, path);
    if temp_path.exists() {
        let _ = fs::remove_file(temp_path);
    }
}

fn fetch_mod_image_cached(
    raw_url: &str,
    cache_dir: &Path,
) -> std::result::Result<String, String> {
    let url = safe_mod_image_url(raw_url).ok_or_else(|| "Unsupported image URL.".to_owned())?;
    let key = cache_key(&url);
    if let Some(data) = memory_get(&key) {
        return Ok(data);
    }
    let disk_path = cache_dir.join(format!("{key}.dataurl"));
    if let Some(data) = read_disk_cache(&disk_path) {
        memory_put(key, data.clone());
        return Ok(data);
    }
    let client = image_client()?;
    let mut request = client.get(&url);
    if Url::parse(&url).ok().and_then(|parsed| parsed.host_str().map(str::to_owned)).as_deref()
        == Some(MEDIA_HOST)
    {
        request = request.header("X-VM-Client", "app");
    }
    let response = request
        .send()
        .map_err(|e| format!("Could not load image: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Image server returned {}", response.status()));
    }
    if let Some(length) = response.content_length() {
        if length > MAX_MOD_IMAGE_BYTES {
            return Err("Image is too large.".to_owned());
        }
    }
    let raw_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let content_type =
        allowed_image_type(&raw_type).ok_or_else(|| "Unsupported image type.".to_owned())?;
    let bytes = read_limited(response, MAX_MOD_IMAGE_BYTES)?;
    if bytes.is_empty() || !image_magic_matches(content_type, &bytes) {
        return Err("Invalid image data.".to_owned());
    }
    let data = format!("data:{content_type};base64,{}", base64_encode(&bytes));
    memory_put(key, data.clone());
    write_disk_cache(cache_dir, &disk_path, &data);
    Ok(data)
}

#[command]
pub async fn fetch_mod_image(app: tauri::AppHandle, url: String) -> Result<String, String> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("mod-images");
    tauri::async_runtime::spawn_blocking(move || fetch_mod_image_cached(&url, &cache_dir))
        .await
        .map_err(|_| "Could not load image.".to_owned())?
}

#[command]
pub fn open_mod_page(page: String) -> Result<(), String> {
    let url = mod_page_url(&page).ok_or_else(|| "Unknown mod page.".to_owned())?;
    crate::platform::open(OsStr::new(&url)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encoding_matches_standard_padding() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(&[0xff, 0x00]), "/wA=");
    }

    #[test]
    fn cached_images_must_be_safe_data_urls() {
        assert!(valid_cached_image("data:image/png;base64,iVBORw0KGgo="));
        for bad in [
            "",
            "data:text/html;base64,PGgxPg==",
            "data:image/svg+xml;base64,PHN2Zz4=",
            "data:image/png;base64,",
            "javascript:alert(1)",
            "data:image/png,rawbytes",
        ] {
            assert!(!valid_cached_image(bad), "{bad}");
        }
    }

    #[test]
    fn mod_page_urls_only_accept_safe_owner_and_slug() {
        assert_eq!(
            mod_page_url("opensource/vise-menu").as_deref(),
            Some("https://vicemods6.com/mods/opensource/vise-menu")
        );
        assert_eq!(
            mod_page_url("owner/slug.v2").as_deref(),
            Some("https://vicemods6.com/mods/owner/slug.v2")
        );
        for bad in [
            "",
            "owner",
            "owner/",
            "/slug",
            "../slug",
            "owner/../slug",
            "owner/slug/extra",
            "owner/slug?x=1",
            "owner/slug#frag",
            "https://evil.test/slug",
            "owner\\slug",
            "owner/slug with space",
        ] {
            assert_eq!(mod_page_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn page_paths_are_limited_to_safe_segments() {
        let page = |owner: &str, slug: &str| RawPage {
            owner: owner.into(),
            slug: slug.into(),
        };
        assert_eq!(
            safe_page_path(&page("owner", "slug")).as_deref(),
            Some("owner/slug")
        );
        assert_eq!(safe_page_path(&page("..", "slug")), None);
        assert_eq!(safe_page_path(&page("owner", "bad slug")), None);
    }

    #[test]
    fn media_urls_are_limited_to_the_api_media_path() {
        assert_eq!(
            safe_media_url(
                "https://api.vicemods6.com/media/media/01M94BH22AJE1SKXHVDNT4ACKX/01M94DQD8PC1D472ZGJWGQN1ZP.png?w=640"
            )
            .as_deref(),
            Some("https://api.vicemods6.com/media/media/01M94BH22AJE1SKXHVDNT4ACKX/01M94DQD8PC1D472ZGJWGQN1ZP.png?w=640")
        );
        assert_eq!(
            thumbnail_url_from(
                None,
                Some("https://api.vicemods6.com/media/media/a/b.png")
            )
            .as_deref(),
            Some("https://api.vicemods6.com/media/media/a/b.png?w=640")
        );
        for bad in [
            "",
            "http://api.vicemods6.com/media/media/a/b.png",
            "https://evil.test/media/media/a/b.png",
            "https://api.vicemods6.com:444/media/media/a/b.png",
            "https://user:pass@api.vicemods6.com/media/media/a/b.png",
            "https://api.vicemods6.com/media/../secret.png",
            "https://api.vicemods6.com/media/%2e%2e/secret.png",
            "https://api.vicemods6.com/media/media/a/b.svg",
            "https://api.vicemods6.com/media/media/a/b.png?w=99999",
            "https://api.vicemods6.com/media/media/a/b.png?download=1",
            "https://api.vicemods6.com/other/a/b.png",
            "https://api.vicemods6.com/media/a/b.png#frag",
        ] {
            assert_eq!(safe_media_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn description_html_is_sanitized_to_safe_tags_and_links() {
        let clean = sanitize_description_html(
            "<h3>Title</h3><p onclick=\"bad()\">Hello <strong>world</strong><br><a href=\"https://example.com/a?x=1&amp;y=2\" target=\"_self\" title=\"Docs\">link</a></p>",
        );
        assert_eq!(
            clean,
            "<h3>Title</h3><p>Hello <strong>world</strong><br><a href=\"https://example.com/a?x=1&amp;y=2\" target=\"_blank\" rel=\"noopener noreferrer nofollow\" title=\"Docs\">link</a></p>"
        );
        for bad in [
            "<script>alert(1)</script>",
            "<img src=x onerror=alert(1)>",
            "<a href=\"javascript:alert(1)\">click</a>",
            "<a href=\"java&#x73;cript:alert(1)\">click</a>",
            "<a href=\"data:text/html,boom\">click</a>",
            "<p style=\"background:url(javascript:alert(1))\">x</p>",
            "<iframe src=\"https://evil.test\"></iframe>",
            "<svg onload=alert(1)>",
        ] {
            let cleaned = sanitize_description_html(bad);
            assert!(!cleaned.contains("<script"), "{bad} -> {cleaned}");
            assert!(!cleaned.contains("<img"), "{bad} -> {cleaned}");
            assert!(!cleaned.contains("<iframe"), "{bad} -> {cleaned}");
            assert!(!cleaned.contains("<svg"), "{bad} -> {cleaned}");
            assert!(!cleaned.to_ascii_lowercase().contains("javascript:"), "{bad} -> {cleaned}");
            assert!(!cleaned.contains("onerror"), "{bad} -> {cleaned}");
            assert!(!cleaned.contains("onload"), "{bad} -> {cleaned}");
            assert!(!cleaned.contains("style="), "{bad} -> {cleaned}");
        }
        assert_eq!(
            sanitize_description_html("<p>a < b and 1 < 2</p>"),
            "<p>a &lt; b and 1 &lt; 2</p>"
        );
        assert!(sanitize_description_html("<p><strong>unclosed").ends_with("</strong></p>"));
        assert_eq!(
            sanitize_description_html("<p>Tom &amp; Jerry&#39;s &lt;tag&gt;</p>"),
            "<p>Tom &amp; Jerry&#39;s &lt;tag&gt;</p>"
        );
    }

    #[test]
    fn detail_parsing_keeps_safe_fields_media_and_dependencies() {
        let raw: RawDetail = serde_json::from_value(serde_json::json!({
            "id": "mod-1",
            "name": "Example <mod>",
            "summary": "Summary",
            "kind": "plugin",
            "author": { "displayName": "Maker" },
            "latestVersion": { "version": "1.2.3", "sizeBytes": 4096 },
            "stats": { "downloads": 10 },
            "page": { "owner": "owner", "slug": "slug" },
            "thumbnail": { "url": "https://api.vicemods6.com/media/media/a/b.png" },
            "descriptionHtml": "<p>Hello <script>bad()</script></p>",
            "categories": ["tools", ""],
            "tags": ["menu", "menu2"],
            "license": "MIT",
            "updatedAt": "2026-12-19T23:30:45.124Z",
            "versionsCount": 3,
            "media": [
                { "kind": "image", "url": "https://api.vicemods6.com/media/media/a/b.png", "thumbUrl": "https://api.vicemods6.com/media/media/a/b.png?w=640", "caption": "One", "width": 1920, "height": 1080 },
                { "kind": "image", "url": "javascript:alert(1)", "caption": "Bad" },
                { "kind": "video", "url": "https://api.vicemods6.com/media/media/a/v.mp4" }
            ],
            "dependencies": [{ "name": "Loader", "relation": "required" }],
            "builds": [{ "version": "1.0.2.1" }]
        }))
        .unwrap();
        let detail = parse_detail(raw, "owner/slug");
        assert_eq!(detail.id, "mod-1");
        assert_eq!(detail.name, "Example <mod>");
        assert_eq!(detail.author, "Maker");
        assert_eq!(detail.version, "1.2.3");
        assert_eq!(detail.size_bytes, 4096);
        assert_eq!(detail.downloads, 10);
        assert_eq!(detail.page_path.as_deref(), Some("owner/slug"));
        assert_eq!(
            detail.thumbnail_url.as_deref(),
            Some("https://api.vicemods6.com/media/media/a/b.png?w=640")
        );
        assert_eq!(detail.categories, vec!["tools"]);
        assert_eq!(detail.versions_count, 3);
        assert_eq!(detail.media.len(), 1);
        assert_eq!(
            detail.media[0].thumb_url.as_deref(),
            Some("https://api.vicemods6.com/media/media/a/b.png?w=640")
        );
        assert_eq!(detail.dependencies[0].name, "Loader");
        assert_eq!(detail.builds, vec!["1.0.2.1"]);
        assert_eq!(detail.description_html, "<p>Hello bad()</p>");
        let json = serde_json::to_value(&detail).unwrap();
        assert!(json["descriptionHtml"].is_string());
        assert!(json["versionsCount"].is_number());
        assert!(json["thumbnailUrl"].is_string());
    }

    #[test]
    fn chiev_page_urls_and_image_hosts_are_allowlisted() {
        assert_eq!(
            mod_page_url("chiev/street-tools").as_deref(),
            Some("https://chiev.chiefos.fun/mods/street-tools")
        );
        for bad in [
            "chiev/",
            "chiev/../street-tools",
            "chiev/street-tools/extra",
            "chiev/street tools",
            "chiev/https://evil.test",
        ] {
            assert_eq!(mod_page_url(bad), None, "{bad}");
        }
        for good in [
            "https://raw.githubusercontent.com/Owner/Repo/main/images/banner.png",
            "https://github.com/user-attachments/assets/eb4a60bf-39e7-4843-a749-6da4acd803c0",
            "https://i.imgur.com/f8St6UY.jpeg",
            "https://gitlab.com/Owner/Repo/-/raw/main/images/banner.png",
        ] {
            assert_eq!(safe_mod_image_url(good).as_deref(), Some(good));
        }
        for bad in [
            "http://i.imgur.com/f8St6UY.jpeg",
            "https://raw.githubusercontent.com/Owner/Repo/main/images/banner.svg",
            "https://raw.githubusercontent.com/Owner/Repo/main/images/banner.png?x=1",
            "https://raw.githubusercontent.com/../secret.png",
            "https://github.com/user-attachments/assets/../secret",
            "https://github.com/Owner/Repo/blob/main/a.png",
            "https://evil.test/a.png",
            "https://i.imgur.com/dir/a.png",
        ] {
            assert_eq!(safe_mod_image_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn chiev_entries_and_details_map_into_safe_mod_models() {
        let raw: ChievMod = serde_json::from_value(serde_json::json!({
            "slug": "street-tools",
            "name": "Street <Tools>",
            "summary": "Handy utilities",
            "author": "Maker",
            "category": "tools",
            "category_name": "Tools",
            "version": "1.2.0",
            "downloads": 42,
            "tags": ["utility"],
            "images": ["https://i.imgur.com/f8St6UY.jpeg", "https://raw.githubusercontent.com/a/b/c.svg"],
            "preview": "https://raw.githubusercontent.com/Owner/Repo/main/images/banner.png",
            "licence": "MIT",
            "licence_key": "mit",
            "updated_at": "2026-12-01T00:00:00Z",
            "description_md": "# Heading\n\nHello **world** [docs](https://example.com) <script>alert(1)</script>\n\n- one\n- two",
            "latest_release": { "tag": "v1.2.0", "assets": [{ "name": "mod.zip", "size": 2048 }] },
            "versions": [{ "version": "1.2.0" }, { "version": "1.1.0" }]
        }))
        .unwrap();
        let entry = chiev_entry(&raw).expect("entry");
        assert_eq!(entry.source, "chiev");
        assert_eq!(entry.page_path.as_deref(), Some("chiev/street-tools"));
        assert_eq!(entry.categories, vec!["tools"]);
        assert_eq!(entry.kind, "Tools");
        assert_eq!(entry.size_bytes, 2048);
        assert_eq!(entry.downloads, 42);
        assert_eq!(
            entry.thumbnail_url.as_deref(),
            Some("https://raw.githubusercontent.com/Owner/Repo/main/images/banner.png")
        );
        let detail = parse_chiev_detail(raw, "street-tools");
        assert_eq!(detail.source, "chiev");
        assert_eq!(detail.page_path.as_deref(), Some("chiev/street-tools"));
        assert_eq!(detail.versions_count, 2);
        assert_eq!(detail.media.len(), 2);
        assert_eq!(detail.categories, vec!["tools"]);
        assert!(detail.description_html.contains("<h2>Heading</h2>"));
        assert!(detail.description_html.contains("<strong>world</strong>"));
        assert!(detail
            .description_html
            .contains("<a href=\"https://example.com/\" target=\"_blank\" rel=\"noopener noreferrer nofollow\">docs</a>"));
        assert!(!detail.description_html.contains("<script"));
        assert!(detail.description_html.contains("<ul><li>one</li><li>two</li></ul>"));
        let no_images = chiev_entry(
            &serde_json::from_value(serde_json::json!({
                "slug": "empty", "name": "Empty", "category": "menus", "category_name": "Mod menus",
                "images": [], "preview": null
            }))
            .unwrap(),
        )
        .expect("entry");
        assert!(no_images.thumbnail_url.is_none());
        assert!(no_images.size_bytes == 0);
    }

    #[test]
    fn markdown_links_never_allow_unsafe_schemes() {
        let html = markdown_to_safe_html("[bad](javascript:alert(1)) [good](https://example.com)");
        assert!(!html.to_ascii_lowercase().contains("javascript:"));
        assert!(html.contains("href=\"https://example.com/\""));
    }
}
