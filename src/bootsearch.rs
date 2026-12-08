use std::collections::HashSet;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchMode {
    Precise,
    General,
}

impl SearchMode {
    pub fn parse(input: &str) -> Option<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "precise" | "exact" | "точный" | "точно" => Some(Self::Precise),
            "general" | "broad" | "all" | "общий" | "обще" => Some(Self::General),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Precise => "точный",
            Self::General => "общий",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BootResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub direct: bool,
    pub download: bool,
}

const MAX_RESULTS: usize = 10;
const MAX_MODEL: usize = 120;
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) CoreApp/0.1";

pub fn search(model: &str, mode: SearchMode) -> Result<Vec<BootResult>, String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("пустая модель телефона".to_string());
    }
    if model.chars().count() > MAX_MODEL {
        return Err(format!(
            "модель слишком длинная (максимум {MAX_MODEL} символов)"
        ));
    }

    let clean = model.replace('"', " ").trim().to_string();
    let mut results = match mode {
        SearchMode::Precise => {
            let mut found = run_query(&format!("\"{clean}\" boot.img filetype:img"))?;
            if found.len() < 3 {
                let more = run_query(&format!("\"{clean}\" \"boot.img\""))?;
                merge(&mut found, more);
            }
            found
        }
        SearchMode::General => {
            let mut found = run_query(&format!("\"{clean}\" boot.img firmware download"))?;
            if found.len() < 8 {
                let more = run_query(&format!("{clean} boot.img download"))?;
                merge(&mut found, more);
            }
            found
        }
    };

    if results.is_empty() {
        return Err("ничего не найдено или поисковик вернул пустую страницу".to_string());
    }

    retain_model_only(&mut results, &clean);

    if !results.iter().any(|result| result.download) {
        if let Ok(more) = run_query(&format!("\"{clean}\" firmware download")) {
            merge(&mut results, more);
            retain_model_only(&mut results, &clean);
        }
    }

    if !results.iter().any(|result| result.download) {
        enrich_downloads(&mut results);
        retain_model_only(&mut results, &clean);
    }

    rank(&mut results, &clean, mode);
    results.truncate(MAX_RESULTS);
    Ok(results)
}

fn run_query(query: &str) -> Result<Vec<BootResult>, String> {
    let encoded = encode(query);
    match run_ddg_query(&encoded) {
        Ok(results) if !results.is_empty() => Ok(results),
        Ok(_) => run_bing_query(query),
        Err(ddg_error) => match run_bing_query(query) {
            Ok(results) => Ok(results),
            Err(bing_error) => Err(format!("DuckDuckGo: {ddg_error}; Bing: {bing_error}")),
        },
    }
}

fn run_ddg_query(encoded: &str) -> Result<Vec<BootResult>, String> {
    let url = format!("https://lite.duckduckgo.com/lite/?q={encoded}");
    let html = curl_page(&url, 20)?;
    Ok(parse(&html))
}

fn run_bing_query(query: &str) -> Result<Vec<BootResult>, String> {
    let encoded = encode(query);
    let url = format!("https://www.bing.com/search?q={encoded}&setlang=en&cc=US");
    let html = curl_page(&url, 20)?;
    Ok(parse_bing(&html))
}

fn curl_page(url: &str, max_time: u32) -> Result<String, String> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--compressed",
            "--max-time",
            &max_time.to_string(),
            "-A",
            USER_AGENT,
            url,
        ])
        .output()
        .map_err(|e| format!("не удалось запустить curl: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let err = err.trim();
        if err.is_empty() {
            return Err(format!("поиск вернул код {}", output.status));
        }
        return Err(format!("поиск недоступен: {err}"));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_bing(html: &str) -> Vec<BootResult> {
    let mut out: Vec<BootResult> = Vec::new();
    let mut pos = 0;

    while let Some(rel) = html[pos..].find("class=\"b_algo\"") {
        let marker = pos + rel;
        let start = html[..marker].rfind("<li").unwrap_or(marker);
        let next = html[marker + 1..]
            .find("class=\"b_algo\"")
            .map(|offset| marker + 1 + offset)
            .unwrap_or(html.len());
        let block = &html[start..next];

        if let Some(result) = parse_bing_block(block) {
            if !out.iter().any(|item| item.url == result.url) {
                out.push(result);
                if out.len() >= MAX_RESULTS {
                    break;
                }
            }
        }
        pos = next;
    }

    out
}

fn parse_bing_block(block: &str) -> Option<BootResult> {
    let h2_rel = block.find("<h2")?;
    let h2 = &block[h2_rel..];
    let a_rel = h2.find("<a")?;
    let after_a = &h2[a_rel..];
    let href_rel = after_a.find("href=")?;
    let after_href = &after_a[href_rel + 5..];
    let trimmed = after_href.trim_start();
    let quote = trimmed.chars().next()?;
    let (raw_href, href_close) = if quote == '"' || quote == '\'' {
        let start = 1;
        let end = trimmed[start..].find(quote)? + start;
        (&trimmed[start..end], end + 1)
    } else {
        let end = trimmed
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(trimmed.len());
        (&trimmed[..end], end)
    };
    let url = direct_download_url(&decode_bing_url(&decode_entities(raw_href)));
    if url.is_empty() {
        return None;
    }

    let tag_open = trimmed[href_close..].find('>')? + href_close + 1;
    let close = trimmed[tag_open..].find("</a>")? + tag_open;
    let title = decode_entities(&strip_tags(&trimmed[tag_open..close]))
        .trim()
        .to_string();
    let title = if title.is_empty() { url.clone() } else { title };
    let snippet = extract_bing_snippet(h2);
    let direct = is_direct(&url);
    let download = direct || download_kind(&url).is_some();

    Some(BootResult {
        title,
        url,
        snippet,
        direct,
        download,
    })
}

fn decode_bing_url(href: &str) -> String {
    let Some(value) = url_param(href, "u") else {
        return href.to_string();
    };
    let Some(encoded) = value.strip_prefix("a1") else {
        return href.to_string();
    };
    let Some(bytes) = base64url_decode(encoded) else {
        return href.to_string();
    };
    let url = String::from_utf8_lossy(&bytes).into_owned();
    if url.starts_with("http://") || url.starts_with("https://") {
        url
    } else {
        href.to_string()
    }
}

fn url_param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == name {
            return Some(percent_decode(value));
        }
    }
    None
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;

    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'_' => 62,
            b'=' => continue,
            _ => return None,
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

fn extract_bing_snippet(html: &str) -> String {
    let Some(p_rel) = html.find("<p") else {
        return String::new();
    };
    let after_p = &html[p_rel..];
    let Some(open_rel) = after_p.find('>') else {
        return String::new();
    };
    let text_start = open_rel + 1;
    let end = after_p[text_start..]
        .find("</p>")
        .map(|offset| text_start + offset)
        .unwrap_or(after_p.len());
    let text = decode_entities(&strip_tags(&after_p[text_start..end]))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate(&text, 220)
}

fn merge(into: &mut Vec<BootResult>, more: Vec<BootResult>) {
    let mut seen: HashSet<String> = into.iter().map(|r| r.url.clone()).collect();
    for result in more {
        if seen.insert(result.url.clone()) {
            into.push(result);
        }
    }
}

fn retain_model_only(results: &mut Vec<BootResult>, model: &str) {
    let strict: Vec<BootResult> = results
        .iter()
        .filter(|result| !device_variant_mismatch(&result.title, model))
        .cloned()
        .collect();
    if !strict.is_empty() {
        *results = strict;
    }
}

fn page_priority(result: &BootResult) -> i64 {
    let haystack = normalize_text(&format!(
        "{} {} {}",
        result.title, result.snippet, result.url
    ));
    let mut score = 0;
    for (term, points) in [
        ("firmware", 8),
        ("flash file", 8),
        ("stock", 5),
        ("boot", 4),
        ("download", 4),
        ("rom", 3),
        ("official", 3),
    ] {
        if haystack.contains(term) {
            score += points;
        }
    }
    if trusted_domain(&result.url) {
        score += 3;
    }
    score
}

fn enrich_downloads(results: &mut Vec<BootResult>) {
    let mut pages: Vec<(i64, String, String)> = results
        .iter()
        .filter(|result| !result.download)
        .map(|result| {
            (
                page_priority(result),
                result.title.clone(),
                result.url.clone(),
            )
        })
        .collect();
    pages.sort_by(|a, b| b.0.cmp(&a.0));
    let pages: Vec<(String, String)> = pages
        .into_iter()
        .take(5)
        .map(|(_, title, url)| (title, url))
        .collect();
    if pages.is_empty() {
        return;
    }

    let fetched: Vec<(String, String, Vec<String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = pages
            .into_iter()
            .map(|(title, url)| {
                let page_url = url.clone();
                scope.spawn(move || {
                    let links = fetch_page_links(&page_url).unwrap_or_default();
                    (title, url, links)
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect()
    });

    let mut seen: HashSet<String> = results.iter().map(|result| result.url.clone()).collect();
    let mut added = 0;
    for (page_title, page_url, links) in fetched {
        for link in links {
            if added >= 6 {
                break;
            }
            let url = direct_download_url(&absolutize(&page_url, &link));
            if url.is_empty() || !seen.insert(url.clone()) {
                continue;
            }
            let Some(kind) = download_kind(&url) else {
                continue;
            };
            let host = host_of(&url);
            let (title, snippet, direct) = if kind == "img" {
                (
                    format!("boot.img — {page_title}"),
                    format!("Прямая ссылка на .img найдена на {host}"),
                    true,
                )
            } else {
                (
                    format!("Файл прошивки — {page_title}"),
                    format!("Архив/файл найден на {host}. Обычно внутри прошивки есть boot.img."),
                    false,
                )
            };
            results.push(BootResult {
                title: truncate(&title, 180),
                url,
                snippet: truncate(&snippet, 220),
                direct,
                download: true,
            });
            added += 1;
        }
    }
}

fn fetch_page_links(url: &str) -> Result<Vec<String>, String> {
    let html = curl_page(url, 12)?;
    Ok(extract_hrefs(&html))
}

fn extract_hrefs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0;

    while let Some(rel) = lower[pos..].find("href") {
        let key_end = pos + rel + 4;
        let mut i = key_end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            pos = key_end;
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let (value_start, value_end) = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i] as char;
            let start = i + 1;
            let end = html[start..]
                .find(quote)
                .map(|offset| start + offset)
                .unwrap_or(html.len());
            (start, end)
        } else {
            let start = i;
            let end = html[start..]
                .find(|c: char| c.is_whitespace() || c == '>')
                .map(|offset| start + offset)
                .unwrap_or(html.len());
            (start, end)
        };

        if value_end > value_start {
            out.push(decode_entities(&html[value_start..value_end]));
        }
        pos = value_end.max(key_end);
    }
    out
}

fn absolutize(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.starts_with("mailto:")
        || href.starts_with("javascript:")
        || href.starts_with("data:")
    {
        return String::new();
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if let Some(rest) = href.strip_prefix("//") {
        return format!("https://{rest}");
    }
    if href.starts_with('/') {
        if let Some(scheme_end) = base.find("://") {
            let after_scheme = &base[scheme_end + 3..];
            let host_end = after_scheme
                .find('/')
                .map(|offset| scheme_end + 3 + offset)
                .unwrap_or(base.len());
            return format!("{}{}", &base[..host_end], href);
        }
    }

    let clean_base = base.split(['?', '#']).next().unwrap_or(base);
    let dir = clean_base
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or(clean_base);
    format!("{dir}/{href}")
}

fn direct_download_url(url: &str) -> String {
    if let Some(rest) = url.split("/file/d/").nth(1) {
        let id = rest.split(['/', '?', '#']).next().unwrap_or("");
        if !id.is_empty() {
            return format!(
                "https://drive.usercontent.google.com/download?id={id}&export=download"
            );
        }
    }
    url.to_string()
}

fn download_kind(url: &str) -> Option<&'static str> {
    let lower = url.to_ascii_lowercase();
    if [
        "facebook.com",
        "twitter.com",
        "x.com",
        "whatsapp.com",
        "pinterest.com",
        "linkedin.com",
        "line.me",
        "t.me/share",
    ]
    .iter()
    .any(|blocked| lower.contains(blocked))
    {
        return None;
    }

    let path = lower.split(['?', '#']).next().unwrap_or(&lower);
    if path.ends_with(".img") || path.contains(".img/") {
        Some("img")
    } else if path.ends_with(".zip")
        || path.ends_with(".rar")
        || path.ends_with(".7z")
        || path.ends_with(".tar")
        || path.ends_with(".tar.gz")
        || path.ends_with(".tgz")
        || path.ends_with(".gz")
        || path.ends_with(".xz")
    {
        Some("archive")
    } else if lower.contains("drive.usercontent.google.com/download")
        || lower.contains("drive.google.com/file/d/")
        || lower.contains("mega.nz/")
        || lower.contains("mediafire.com/file/")
        || (lower.contains("sourceforge.net/projects/") && lower.contains("/download"))
        || (lower.contains("github.com/") && lower.contains("/releases/download/"))
    {
        Some("file")
    } else {
        None
    }
}

fn host_of(url: &str) -> String {
    let after = url.split("://").nth(1).unwrap_or(url);
    after
        .split('/')
        .next()
        .unwrap_or(after)
        .trim_start_matches("www.")
        .to_string()
}

fn rank(results: &mut [BootResult], model: &str, mode: SearchMode) {
    let model_norm = normalize_text(model);
    let tokens: Vec<String> = model_norm
        .split_whitespace()
        .filter(|token| token.chars().count() > 1)
        .map(|token| token.to_string())
        .collect();

    results.sort_by(|a, b| {
        score(b, &model_norm, &tokens, mode).cmp(&score(a, &model_norm, &tokens, mode))
    });
}

fn score(result: &BootResult, model: &str, tokens: &[String], mode: SearchMode) -> i64 {
    let title = normalize_text(&result.title);
    let haystack = normalize_text(&format!(
        "{} {} {}",
        result.title, result.snippet, result.url
    ));
    let compact: String = model.chars().filter(|c| c.is_alphanumeric()).collect();
    let haystack_compact: String = haystack.chars().filter(|c| c.is_alphanumeric()).collect();
    let mut score = 0;

    if !model.is_empty() && title.contains(model) {
        score += 40;
    } else if !model.is_empty() && haystack.contains(model) {
        score += 24;
    } else if !compact.is_empty() && haystack_compact.contains(&compact) {
        score += 20;
    }

    for token in tokens {
        if haystack.contains(token) {
            score += 6;
        } else {
            score -= 8;
        }
    }

    if numeric_mismatch(&title, model) || token_suffix_mismatch(&title, model) {
        score -= if mode == SearchMode::Precise { 24 } else { 18 };
    }

    let variants = ["pro", "plus", "max", "lite", "ultra", "se", "5g", "4g"];
    let haystack_tokens: HashSet<&str> = haystack.split_whitespace().collect();
    let model_tokens: HashSet<&str> = model.split_whitespace().collect();
    for variant in variants {
        if haystack_tokens.contains(variant) && !model_tokens.contains(variant) {
            score -= if mode == SearchMode::Precise { 18 } else { 12 };
        }
    }

    if result.direct {
        score += 12;
        if mode == SearchMode::Precise {
            score += 4;
        }
    }
    if result.download {
        score += 10;
    }
    if trusted_domain(&result.url) {
        score += 8;
    }
    if haystack.contains("official")
        || haystack.contains("stock")
        || haystack.contains("firmware")
        || haystack.contains("fastboot")
        || haystack.contains("rom")
    {
        score += 5;
    }
    if haystack.contains("boot") {
        score += 4;
    }
    if mode == SearchMode::General && haystack.contains("download") {
        score += 3;
    }
    if haystack.contains("magisk")
        || haystack.contains("patched")
        || haystack.contains("custom")
        || haystack.contains("twrp")
        || haystack.contains("root")
    {
        score -= if mode == SearchMode::Precise { 8 } else { 2 };
    }
    score
}

fn device_variant_mismatch(title: &str, model: &str) -> bool {
    if numeric_mismatch(title, model) || token_suffix_mismatch(title, model) {
        return true;
    }
    let title_norm = normalize_text(title);
    let model_norm = normalize_text(model);
    let model_tokens: HashSet<&str> = model_norm.split_whitespace().collect();
    let variants = ["pro", "plus", "max", "lite", "ultra", "se", "5g", "4g"];
    title_norm
        .split_whitespace()
        .any(|token| variants.contains(&token) && !model_tokens.contains(token))
}

fn token_suffix_mismatch(title: &str, model: &str) -> bool {
    let title_norm = normalize_text(title);
    let model_norm = normalize_text(model);
    let model_tokens: Vec<&str> = model_norm.split_whitespace().collect();
    let title_tokens: Vec<&str> = title_norm.split_whitespace().collect();

    for model_token in &model_tokens {
        if !model_token.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        for title_token in &title_tokens {
            if title_token.len() > model_token.len()
                && title_token.starts_with(model_token)
                && title_token[model_token.len()..]
                    .chars()
                    .any(|c| c.is_ascii_alphabetic())
            {
                let suffix = &title_token[model_token.len()..];
                if !model_tokens.iter().any(|token| *token == suffix) {
                    return true;
                }
            }
        }
    }
    false
}

fn numeric_mismatch(title: &str, model: &str) -> bool {
    let title = normalize_text(title);
    let model_numbers: HashSet<&str> = model
        .split_whitespace()
        .filter(|token| token.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if model_numbers.is_empty() {
        return false;
    }

    let tokens: Vec<&str> = title.split_whitespace().collect();
    for (i, token) in tokens.iter().enumerate() {
        if *token != "note" {
            continue;
        }
        let lo = i.saturating_sub(2);
        let hi = (i + 4).min(tokens.len());
        for nearby in &tokens[lo..hi] {
            let digits: String = nearby.chars().filter(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() && !model_numbers.contains(digits.as_str()) {
                return true;
            }
        }
    }
    false
}

fn trusted_domain(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    [
        "sourceforge.net",
        "github.com",
        "androidfilehost.com",
        "xiaomirom.com",
        "firmware.mobi",
        "xdaforums.com",
        "miui.com",
        "xiaomi.com",
        "droidwin.com",
        "getdroidtips.com",
        "firmware4mobile.com",
        "mifirm.net",
        "filewale.com",
        "hovatek.com",
        "androidbiits.com",
        "twrp.me",
    ]
    .iter()
    .any(|domain| lower.contains(domain))
}

fn normalize_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut space = false;
    for c in input.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

fn parse(html: &str) -> Vec<BootResult> {
    let mut out: Vec<BootResult> = Vec::new();
    let marker = "uddg=";
    let mut pos = 0;

    while let Some(rel) = html[pos..].find(marker) {
        let value_start = pos + rel + marker.len();
        let rest = &html[value_start..];
        let encoded_end = rest
            .find('&')
            .or_else(|| rest.find('"'))
            .unwrap_or(rest.len());
        let raw_url = &rest[..encoded_end];
        let url = direct_download_url(&percent_decode(raw_url));
        if url.is_empty() {
            pos = value_start + encoded_end.max(1);
            continue;
        }

        let attr_end = rest
            .find('"')
            .map(|i| value_start + i)
            .unwrap_or(value_start + encoded_end);
        let open_end = html[attr_end..]
            .find('>')
            .map(|i| attr_end + i + 1)
            .unwrap_or(attr_end);
        let close = html[open_end..]
            .find("</a>")
            .map(|i| open_end + i)
            .unwrap_or(open_end);

        let title = decode_entities(&strip_tags(&html[open_end..close]))
            .trim()
            .to_string();
        let title = if title.is_empty() { url.clone() } else { title };
        let snippet = extract_snippet(html, close);
        let direct = is_direct(&url);
        let download = direct || download_kind(&url).is_some();

        if !out.iter().any(|r| r.url == url) {
            out.push(BootResult {
                title,
                url,
                snippet,
                direct,
                download,
            });
            if out.len() >= MAX_RESULTS {
                break;
            }
        }
        pos = close.max(value_start + 1);
    }

    out
}

fn extract_snippet(html: &str, from: usize) -> String {
    let window = &html[from..];
    let next_link = window.find("result-link").unwrap_or(window.len());
    let Some(snippet_pos) = window.find("result-snippet") else {
        return String::new();
    };
    if snippet_pos > next_link {
        return String::new();
    }

    let start = from + snippet_pos;
    let open = html[start..]
        .find('>')
        .map(|i| start + i + 1)
        .unwrap_or(start);
    let end = html[open..].find("</td>").map(|i| open + i).unwrap_or(open);
    let text = decode_entities(&strip_tags(&html[open..end]))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate(&text, 220)
}

fn is_direct(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("boot.img")
        || lower.ends_with(".img")
        || lower.contains(".img?")
        || lower.contains(".img/")
        || lower.ends_with(".img.zip")
        || lower.contains(".img&")
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for c in input.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        let Some(end) = after.find(';') else {
            out.push('&');
            rest = &after[1..];
            continue;
        };
        let entity = &after[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => decode_numeric(entity),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_numeric(entity: &str) -> Option<char> {
    let value = if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        u32::from_str_radix(hex, 16).ok()?
    } else if let Some(dec) = entity.strip_prefix('#') {
        dec.parse::<u32>().ok()?
    } else {
        return None;
    };
    char::from_u32(value)
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_percent_and_entities() {
        assert_eq!(
            percent_decode("https%3A%2F%2Fexample.com%2Fboot.img"),
            "https://example.com/boot.img"
        );
        assert_eq!(decode_entities("A &amp; B &#39;ok&#39;"), "A & B 'ok'");
    }

    #[test]
    fn parses_ddg_lite() {
        let html = r#"
        <a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fboot.img&amp;rut=1" class='result-link'>Example <b>boot.img</b></a>
        <td class='result-snippet'>Test snippet</td>
        <a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fguide&amp;rut=2" class='result-link'>Guide</a>
        "#;
        let results = parse(html);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].url, "https://example.com/boot.img");
        assert!(results[0].direct);
        assert!(results[0].download);
        assert_eq!(results[0].title, "Example boot.img");
        assert_eq!(results[0].snippet, "Test snippet");
        assert!(!results[1].direct);
        assert!(!results[1].download);
    }

    #[test]
    fn parses_bing_redirect() {
        let encoded = "aHR0cHM6Ly9leGFtcGxlLmNvbS9ib290LmltZw";
        assert_eq!(
            decode_bing_url(&format!("https://www.bing.com/ck/a?u=a1{encoded}&ntb=1")),
            "https://example.com/boot.img"
        );
    }

    #[test]
    fn rejects_device_suffix_variant() {
        assert!(device_variant_mismatch(
            "Tecno Spark 20C BG7n Firmware",
            "tecno spark 20"
        ));
        assert!(!device_variant_mismatch(
            "Tecno Spark 20 KJ5 Stock ROM",
            "tecno spark 20"
        ));
    }

    #[test]
    fn recognizes_download_links() {
        assert_eq!(download_kind("https://example.com/boot.img"), Some("img"));
        assert_eq!(
            download_kind("https://example.com/firmware.zip"),
            Some("archive")
        );
        assert!(download_kind("https://drive.google.com/file/d/ABC/view").is_some());
        assert_eq!(download_kind("https://example.com/guide"), None);
    }

    #[test]
    fn normalizes_google_drive_file() {
        assert_eq!(
            direct_download_url("https://drive.google.com/file/d/ABC_123/view?usp=drive_link"),
            "https://drive.usercontent.google.com/download?id=ABC_123&export=download"
        );
    }

    #[test]
    fn parses_modes() {
        assert_eq!(SearchMode::parse("precise"), Some(SearchMode::Precise));
        assert_eq!(SearchMode::parse("точный"), Some(SearchMode::Precise));
        assert_eq!(SearchMode::parse("general"), Some(SearchMode::General));
        assert_eq!(SearchMode::parse("общий"), Some(SearchMode::General));
        assert_eq!(SearchMode::parse("nope"), None);
    }
}
