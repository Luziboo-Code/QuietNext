//! EPUB 电子书解析: opens the ZIP package, reads the OPF package (title,
//! author, spine order, navigation), and turns each XHTML chapter into
//! headings, paragraphs, quotes, lists, code and dividers for the reader.
//! Pure Rust: stored/deflated ZIP entries and a light XHTML block extractor.

use std::collections::HashMap;
use regex::Regex;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, String),
    Paragraph(String),
    Quote(String),
    Code(String),
    List(String),
    Divider,
    Image(String),
}

#[derive(Clone, Debug)]
pub struct Chapter {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub struct TocEntry {
    pub title: String,
    pub chapter: usize,
    /// Index of the block inside the chapter where this section begins.
    pub start: usize,
}

#[derive(Clone, Debug)]
struct TocLink {
    title: String,
    path: String,
    fragment: String,
}

#[derive(Clone, Debug, Default)]
pub struct Book {
    pub title: String,
    pub author: String,
    pub chapters: Vec<Chapter>,
    pub toc: Vec<TocEntry>,
}

impl Book {
    /// Plain text of the whole book for the assistant, capped to `max_chars`
    /// so a long novel does not overflow the model context.
    pub fn plain_text(&self, max_chars: usize) -> String {
        let mut out = String::new();
        if !self.author.is_empty() {
            out.push_str(&format!("作者：{}\n\n", self.author));
        }
        if !self.toc.is_empty() {
            out.push_str("目录：\n");
            for t in &self.toc {
                out.push_str(&format!("- {}\n", t.title));
            }
            out.push('\n');
        }
        for ch in &self.chapters {
            out.push_str(&format!("## {}\n", ch.title));
            for b in &ch.blocks {
                match b {
                    Block::Heading(_, t) => { out.push_str(t); out.push_str("\n\n"); }
                    Block::Paragraph(t) | Block::List(t) | Block::Quote(t) => { out.push_str(t); out.push_str("\n\n"); }
                    Block::Code(t) => { out.push_str(t); out.push_str("\n\n"); }
                    Block::Image(c) => { out.push_str(&format!("[图片：{c}]\n\n")); }
                    Block::Divider => {}
                }
            }
        }
        if out.chars().count() > max_chars {
            let cut: String = out.chars().take(max_chars).collect();
            format!("{cut}\n\n（内容过长，后面已截断）")
        } else {
            out.trim().to_string()
        }
    }
}

/// Parse an EPUB file into a book.
pub fn parse(bytes: &[u8]) -> Result<Book, String> {
    let zip = Zip::open(bytes)?;
    let container = zip.text("META-INF/container.xml").ok_or_else(|| "不是有效的 EPUB：缺少 META-INF/container.xml".to_string())?;
    let opf_path = attr_in_first_tag(&container, "rootfile", "full-path")
        .map(|p| percent_decode(&p))
        .or_else(|| zip.entry_names().into_iter().find(|n| n.to_ascii_lowercase().ends_with(".opf")))
        .ok_or_else(|| "找不到 EPUB 的 OPF 内容清单".to_string())?;
    let opf = zip.text(&opf_path).ok_or_else(|| format!("无法读取 EPUB 清单：{opf_path}"))?;

    let title = first_element_text(&opf, "title")
        .or_else(|| first_element_text(&opf, "dc:title"))
        .or_else(|| first_element_text(&opf, "dc:title".trim_start_matches("dc:")))
        .unwrap_or_default();
    let author = first_element_text(&opf, "creator")
        .or_else(|| first_element_text(&opf, "dc:creator"))
        .unwrap_or_default();

    let item_re = Regex::new(r"(?is)<item\b[^>]*>").unwrap();
    let mut manifest: HashMap<String, ManifestItem> = HashMap::new();
    for m in item_re.find_iter(&opf) {
        let tag = m.as_str();
        let (Some(id), Some(href)) = (tag_attr(tag, "id"), tag_attr(tag, "href")) else { continue };
        let href = percent_decode(&href);
        let media = tag_attr(tag, "media-type").unwrap_or_default();
        let props = tag_attr(tag, "properties").unwrap_or_default();
        let path = resolve(&opf_path, &href);
        manifest.insert(id, ManifestItem { path, media, props });
    }

    let spine_tag = Regex::new(r"(?is)<spine\b[^>]*>").unwrap()
        .find(&opf).map(|m| m.as_str().to_string()).unwrap_or_default();
    let spine_body = Regex::new(r"(?is)<spine\b[^>]*>(.*?)</spine>").unwrap()
        .captures(&opf).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
    let itemref_re = Regex::new(r"(?is)<itemref\b[^>]*>").unwrap();
    let mut chapter_paths: Vec<String> = vec![];
    for m in itemref_re.find_iter(&spine_body) {
        let tag = m.as_str();
        if tag_attr(tag, "linear").is_some_and(|v| v.eq_ignore_ascii_case("no")) { continue }
        let Some(idref) = tag_attr(tag, "idref") else { continue };
        let Some(item) = manifest.get(&idref) else { continue };
        chapter_paths.push(item.path.clone());
    }
    if chapter_paths.is_empty() {
        return Err("EPUB 没有可阅读的章节".into());
    }

    let nav_path = manifest.values().find(|it| it.props.split_whitespace().any(|p| p.eq_ignore_ascii_case("nav"))).map(|it| it.path.clone());
    let ncx_id = tag_attr(&spine_tag, "toc");
    let ncx_path = ncx_id.and_then(|id| manifest.get(&id)).map(|it| it.path.clone())
        .or_else(|| manifest.values().find(|it| it.media.eq_ignore_ascii_case("application/x-dtbncx+xml")).map(|it| it.path.clone()));

    let path_index: HashMap<String, usize> = chapter_paths.iter().enumerate().map(|(i, p)| (p.clone(), i)).collect();
    let lower_index: HashMap<String, usize> = chapter_paths.iter().enumerate().map(|(i, p)| (normalize_path(p), i)).collect();

    // Parse every spine document first, recording anchor ids → block indexes so
    // a contents entry can point inside a single-file chapter.
    let mut parsed: Vec<(Vec<Block>, HashMap<String, usize>)> = Vec::with_capacity(chapter_paths.len());
    let mut chapters: Vec<Chapter> = Vec::with_capacity(chapter_paths.len());
    for (i, path) in chapter_paths.iter().enumerate() {
        let text = zip.text(path).unwrap_or_default();
        let (blocks, anchors) = parse_xhtml(&text);
        let first_heading = blocks.iter().find_map(|b| match b {
            Block::Heading(_, t) if !t.trim().is_empty() => Some(t.clone()),
            _ => None,
        });
        chapters.push(Chapter {
            title: first_heading.unwrap_or_else(|| format!("第 {} 节", i + 1)),
            blocks: blocks.clone(),
        });
        parsed.push((blocks, anchors));
    }

    let nav_toc = nav_path.as_deref().and_then(|p| zip.text(p)).map(|nav| {
        let links = nav_links(&nav, nav_path.as_deref().unwrap_or(""));
        entries_from_links(&links, &path_index, &lower_index, &parsed)
    }).unwrap_or_default();
    let ncx_toc = ncx_path.as_deref().and_then(|p| zip.text(p)).map(|ncx| {
        let links = ncx_links(&ncx, ncx_path.as_deref().unwrap_or(""));
        entries_from_links(&links, &path_index, &lower_index, &parsed)
    }).unwrap_or_default();
    let mut toc = if nav_toc.len() >= ncx_toc.len() { nav_toc } else { ncx_toc };
    // A missing, partial or anchor-less contents list: fall back to the
    // document's headings (common for single-file EPUBs).
    let headings = heading_toc(&chapters);
    let collapsed = toc.is_empty()
        || toc.len() <= 1
        || toc.iter().all(|t| t.chapter == toc[0].chapter && t.start == toc[0].start);
    if collapsed && !headings.is_empty() {
        toc = headings;
    }
    if toc.is_empty() {
        toc = chapters.iter().enumerate().map(|(i, c)| TocEntry { title: c.title.clone(), chapter: i, start: 0 }).collect();
    }
    for (i, ch) in chapters.iter_mut().enumerate() {
        let from_toc = toc.iter().find(|t| t.chapter == i && t.start == 0 && !t.title.trim().is_empty())
            .or_else(|| toc.iter().find(|t| t.chapter == i && !t.title.trim().is_empty()));
        if let Some(t) = from_toc {
            ch.title = t.title.clone();
        }
    }
    let fallback_title = chapter_paths.first().and_then(|p| p.rsplit('/').next()).and_then(|n| n.rsplit_once('.').map(|(s, _)| s.to_string())).unwrap_or_else(|| "EPUB".into());
    Ok(Book {
        title: if title.trim().is_empty() { fallback_title } else { title.trim().to_string() },
        author: author.trim().to_string(),
        chapters,
        toc,
    })
}

fn normalize_path(p: &str) -> String {
    p.trim_start_matches('/').replace('\\', "/").to_ascii_lowercase()
}

fn split_href(href: &str) -> (String, String) {
    let (path, frag) = href.split_once('#').map(|(p, f)| (p, Some(f))).unwrap_or((href, None));
    let path = path.split('?').next().unwrap_or("").to_string();
    let fragment = frag.map(percent_decode).unwrap_or_default();
    (path, fragment)
}

fn nav_links(nav: &str, nav_path: &str) -> Vec<TocLink> {
    // Prefer the <nav epub:type="toc"> (or role="doc-toc") section; fall back
    // to the first <nav>, then to the whole document.
    let section = {
        let re = Regex::new(r"(?is)<nav\b([^>]*)>(.*?)</nav>").unwrap();
        let mut first: Option<&str> = None;
        let mut toc: Option<&str> = None;
        for c in re.captures_iter(nav) {
            let body = c.get(2).map(|m| m.as_str()).unwrap_or("");
            if first.is_none() { first = Some(body); }
            let attrs = c.get(1).map(|m| m.as_str()).unwrap_or("");
            let typ = tag_attr(attrs, "epub:type").or_else(|| tag_attr(attrs, "type")).unwrap_or_default().to_ascii_lowercase();
            let role = tag_attr(attrs, "role").unwrap_or_default().to_ascii_lowercase();
            if typ.split_whitespace().any(|p| p == "toc") || role == "doc-toc" {
                toc = Some(body);
                break;
            }
        }
        toc.or(first).unwrap_or(nav)
    };
    let re = Regex::new(r"(?is)<a\b([^>]*)>(.*?)</a>").unwrap();
    let mut out: Vec<TocLink> = vec![];
    for c in re.captures_iter(section) {
        let Some(href) = tag_attr(&c[1], "href") else { continue };
        let title = clean_text(&c[2]);
        if title.is_empty() { continue }
        let (path, fragment) = split_href(&href);
        out.push(TocLink { title, path: resolve(nav_path, &percent_decode(&path)), fragment });
    }
    out
}

fn ncx_links(ncx: &str, ncx_path: &str) -> Vec<TocLink> {
    let re = Regex::new(r#"(?is)<(?:\w+:)?navLabel\b[^>]*>\s*<(?:\w+:)?text\b[^>]*>(.*?)</(?:\w+:)?text>\s*(?:</(?:\w+:)?navLabel>\s*)?<(?:\w+:)?content\b([^>]*)>"#).unwrap();
    let mut out: Vec<TocLink> = vec![];
    for c in re.captures_iter(ncx) {
        let title = clean_text(&c[1]);
        if title.is_empty() { continue }
        let Some(attrs) = c.get(2).map(|m| m.as_str()) else { continue };
        let Some(src) = tag_attr(attrs, "src") else { continue };
        let (path, fragment) = split_href(&src);
        out.push(TocLink { title, path: resolve(ncx_path, &percent_decode(&path)), fragment });
    }
    if out.is_empty() {
        let fallback = Regex::new(r#"(?is)<(?:\w+:)?text\b[^>]*>(.*?)</(?:\w+:)?text>.*?<(?:\w+:)?content\b[^>]*?\bsrc\s*=\s*["']([^"']+)["']"#).unwrap();
        for c in fallback.captures_iter(ncx) {
            let title = clean_text(&c[1]);
            if title.is_empty() { continue }
            let src = decode_entities(&c[2]);
            let (path, fragment) = split_href(&src);
            out.push(TocLink { title, path: resolve(ncx_path, &percent_decode(&path)), fragment });
        }
    }
    out
}

fn entries_from_links(
    links: &[TocLink],
    paths: &HashMap<String, usize>,
    lower: &HashMap<String, usize>,
    parsed: &[(Vec<Block>, HashMap<String, usize>)],
) -> Vec<TocEntry> {
    let mut out: Vec<TocEntry> = vec![];
    for link in links {
        let idx = paths.get(&link.path).copied()
            .or_else(|| lower.get(&normalize_path(&link.path)).copied());
        let Some(idx) = idx else { continue };
        let start = if link.fragment.is_empty() {
            0
        } else {
            parsed.get(idx).and_then(|(_, a)| a.get(&link.fragment)).copied().unwrap_or(0)
        };
        if out.iter().any(|t| t.chapter == idx && t.start == start && t.title == link.title) { continue }
        out.push(TocEntry { title: link.title.clone(), chapter: idx, start });
    }
    out
}

fn heading_toc(chapters: &[Chapter]) -> Vec<TocEntry> {
    let mut out = vec![];
    for (ci, ch) in chapters.iter().enumerate() {
        let mut found = false;
        for (bi, b) in ch.blocks.iter().enumerate() {
            if let Block::Heading(_, title) = b
                && !title.trim().is_empty() {
                out.push(TocEntry { title: title.clone(), chapter: ci, start: bi });
                found = true;
            }
        }
        if !found {
            out.push(TocEntry { title: ch.title.clone(), chapter: ci, start: 0 });
        }
    }
    out
}

struct ManifestItem {
    path: String,
    media: String,
    props: String,
}

fn parse_xhtml(html: &str) -> (Vec<Block>, HashMap<String, usize>) {
    let body = Regex::new(r"(?is)<body\b[^>]*>(.*?)</body>").unwrap();
    let partial = body.captures(html).and_then(|c| c.get(1)).map(|m| m.as_str()).unwrap_or(html);
    let mut blocks: Vec<Block> = vec![];
    let mut anchors: HashMap<String, usize> = HashMap::new();
    let mut kind: Option<BlockKind> = None;
    let mut buf = String::new();
    let mut skip = 0usize;
    let mut i = 0usize;
    let src = partial;
    while i < src.len() {
        let Some(rel) = src[i..].find('<') else {
            if skip == 0 { buf.push_str(&decode_entities(&src[i..])); }
            break;
        };
        if rel > 0 && skip == 0 {
            buf.push_str(&decode_entities(&src[i..i + rel]));
        }
        let tag_start = i + rel;
        let Some(end_rel) = src[tag_start..].find('>') else { break };
        let tag_end = tag_start + end_rel;
        let tag = &src[tag_start + 1..tag_end];
        i = tag_end + 1;
        let closing = tag.starts_with('/');
        let body_part = tag.trim_start_matches('/').trim();
        let name = body_part.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        if matches!(name.as_str(), "script" | "style" | "head") {
            if !closing { skip += 1; } else { skip = skip.saturating_sub(1); }
            continue;
        }
        if skip > 0 { continue; }
        if closing {
            match name.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "blockquote" | "pre" | "li" | "div" | "section" | "article" | "body" | "td" | "th" | "figcaption" => {
                    flush_block(&mut kind, &mut buf, &mut blocks);
                }
                _ => {}
            }
            continue;
        }
        match name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                flush_block(&mut kind, &mut buf, &mut blocks);
                kind = Some(BlockKind::Heading(name[1..].parse().unwrap_or(1)));
            }
            "p" | "div" | "section" | "article" | "body" | "td" | "th" | "figcaption" => {
                if kind.is_some() {
                    flush_block(&mut kind, &mut buf, &mut blocks);
                }
                kind = Some(BlockKind::Paragraph);
            }
            "blockquote" => {
                flush_block(&mut kind, &mut buf, &mut blocks);
                kind = Some(BlockKind::Quote);
            }
            "pre" => {
                flush_block(&mut kind, &mut buf, &mut blocks);
                kind = Some(BlockKind::Code);
            }
            "li" => {
                flush_block(&mut kind, &mut buf, &mut blocks);
                kind = Some(BlockKind::List);
            }
            "hr" => {
                flush_block(&mut kind, &mut buf, &mut blocks);
                blocks.push(Block::Divider);
            }
            "br" => {
                if kind.is_some() { buf.push('\n'); }
            }
            "img" => {
                let alt = tag_attr(body_part, "alt").unwrap_or_default();
                if !alt.trim().is_empty() {
                    if kind.is_some() {
                        buf.push_str(&format!("[图片：{}]", clean_text(&alt)));
                    } else {
                        kind = Some(BlockKind::Image);
                        buf.push_str(&clean_text(&alt));
                        flush_block(&mut kind, &mut buf, &mut blocks);
                    }
                }
            }
            _ => {}
        }
        if let Some(id) = tag_attr(body_part, "id").or_else(|| tag_attr(body_part, "name"))
            && !id.trim().is_empty() {
            anchors.entry(id).or_insert(blocks.len());
        }
    }
    flush_block(&mut kind, &mut buf, &mut blocks);
    if blocks.is_empty() {
        let text = clean_text(partial);
        if !text.is_empty() { blocks.push(Block::Paragraph(text)); }
    }
    (blocks, anchors)
}

#[derive(Clone, Copy)]
enum BlockKind {
    Heading(u8),
    Paragraph,
    Quote,
    Code,
    List,
    Image,
}

fn flush_block(kind: &mut Option<BlockKind>, buf: &mut String, out: &mut Vec<Block>) {
    let Some(k) = kind.take() else {
        buf.clear();
        return;
    };
    let raw = std::mem::take(buf);
    let text = if matches!(k, BlockKind::Code) {
        raw.lines().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n").trim().to_string()
    } else {
        raw.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    if text.is_empty() { return }
    match text.is_empty() {
        true => {}
        false => match k {
            BlockKind::Heading(level) => out.push(Block::Heading(level, text)),
            BlockKind::Paragraph => out.push(Block::Paragraph(text)),
            BlockKind::Quote => out.push(Block::Quote(text)),
            BlockKind::Code => out.push(Block::Code(text)),
            BlockKind::List => out.push(Block::List(text)),
            BlockKind::Image => out.push(Block::Image(text)),
        },
    }
}

fn first_element_text(xml: &str, tag: &str) -> Option<String> {
    let pattern = format!(r"(?is)<{tag}\b[^>]*>(.*?)</{tag}>");
    let re = Regex::new(&pattern).ok()?;
    let c = re.captures(xml)?;
    let text = clean_text(&c[1]);
    (!text.is_empty()).then_some(text)
}

fn clean_text(s: &str) -> String {
    let no_tags = Regex::new(r"(?is)<[^>]+>").ok().map(|r| r.replace_all(s, " ")).unwrap_or_else(|| s.into());
    let decoded = decode_entities(&no_tags);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tag_attr(tag: &str, key: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"(?i)(?:^|[\s/]){key}\s*=\s*(?:"([^"]*)"|'([^']*)')"#)).ok()?;
    let c = re.captures(tag)?;
    let v = c.get(1).or_else(|| c.get(2))?.as_str().to_string();
    Some(decode_entities(&v))
}

fn attr_in_first_tag(xml: &str, tag: &str, key: &str) -> Option<String> {
    let re = Regex::new(&format!(r"(?is)<{tag}\b[^>]*>")).ok()?;
    let m = re.find(xml)?;
    tag_attr(m.as_str(), key)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        if let Some(end) = tail.find(';').filter(|end| *end <= 12) {
            let ent = &tail[1..end];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = decoded {
                out.push(c);
                rest = &tail[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Resolve `href` (a path with optional `#fragment`) relative to the file that
/// contains it.
fn resolve(base_file: &str, href: &str) -> String {
    let path = href.split('#').next().unwrap_or("").split('?').next().unwrap_or("");
    let path = path.replace('\\', "/");
    let mut parts: Vec<&str> = if path.starts_with('/') {
        vec![]
    } else {
        let dir = base_file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => { parts.pop(); }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

// ---- minimal ZIP reader (stored + deflate)

struct ZipEntry {
    name: String,
    method: u16,
    csize: usize,
    usize: usize,
    offset: usize,
}

pub(crate) struct Zip {
    data: Vec<u8>,
    entries: Vec<ZipEntry>,
}

impl Zip {
    pub(crate) fn open(data: &[u8]) -> Result<Self, String> {
        if data.len() < 22 || &data[..2] != b"PK" {
            return Err("不是有效的 ZIP 文件".into());
        }
        let start = data.len().saturating_sub(65_557);
        let eocd = (start..data.len() - 3).rev()
            .find(|&i| &data[i..i + 4] == b"PK\x05\x06")
            .ok_or_else(|| "ZIP 目录损坏".to_string())?;
        let count = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
        let cd_size = u32::from_le_bytes(data[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
        let cd_off = u32::from_le_bytes(data[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        if cd_off.saturating_add(cd_size) > data.len() {
            return Err("ZIP 目录越界".into());
        }
        let mut entries = Vec::with_capacity(count);
        let mut at = cd_off;
        for _ in 0..count {
            if at + 46 > data.len() || &data[at..at + 4] != b"PK\x01\x02" { break }
            let method = u16::from_le_bytes([data[at + 10], data[at + 11]]);
            let csize = u32::from_le_bytes(data[at + 20..at + 24].try_into().unwrap()) as usize;
            let usize = u32::from_le_bytes(data[at + 24..at + 28].try_into().unwrap()) as usize;
            let nlen = u16::from_le_bytes([data[at + 28], data[at + 29]]) as usize;
            let elen = u16::from_le_bytes([data[at + 30], data[at + 31]]) as usize;
            let clen = u16::from_le_bytes([data[at + 32], data[at + 33]]) as usize;
            let off = u32::from_le_bytes(data[at + 42..at + 46].try_into().unwrap()) as usize;
            let name_start = at + 46;
            let name = String::from_utf8_lossy(data.get(name_start..name_start + nlen).unwrap_or(&[])).replace('\\', "/");
            entries.push(ZipEntry { name, method, csize, usize, offset: off });
            at = at.saturating_add(46 + nlen + elen + clen);
        }
        Ok(Self { data: data.to_vec(), entries })
    }

    pub(crate) fn entry_names(&self) -> Vec<String> { self.entries.iter().map(|e| e.name.clone()).collect() }

    fn find(&self, name: &str) -> Option<&ZipEntry> {
        let wanted = name.trim_start_matches('/');
        self.entries.iter().find(|e| e.name == wanted)
            .or_else(|| self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(wanted)))
    }

    pub(crate) fn get(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.find(name)?;
        let off = e.offset;
        if off + 30 > self.data.len() || &self.data[off..off + 4] != b"PK\x03\x04" { return None }
        let nlen = u16::from_le_bytes([self.data[off + 26], self.data[off + 27]]) as usize;
        let elen = u16::from_le_bytes([self.data[off + 28], self.data[off + 29]]) as usize;
        let start = off + 30 + nlen + elen;
        let end = start.checked_add(e.csize)?;
        let compressed = self.data.get(start..end.min(self.data.len()))?;
        if e.method == 0 {
            return Some(compressed.to_vec());
        }
        if e.method == 8 {
            let out = miniz_oxide::inflate::decompress_to_vec_with_limit(compressed, 64 * 1024 * 1024).ok()?;
            return Some(if e.usize > 0 && out.len() > e.usize { out[..e.usize].to_vec() } else { out });
        }
        None
    }

    pub(crate) fn text(&self, name: &str) -> Option<String> {
        let bytes = self.get(name)?;
        Some(String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes)).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_stored(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in files {
            let off = out.len() as u32;
            let crc = crc32(data);
            let len = data.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x0800u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x0800u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn zip_deflated(files: &[(&str, &[u8])]) -> Vec<u8> {
        let compressed: Vec<(String, Vec<u8>, Vec<u8>)> = files.iter().map(|(n, d)| {
            (n.to_string(), miniz_oxide::deflate::compress_to_vec(d, 6), d.to_vec())
        }).collect();
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, comp, orig) in &compressed {
            let off = out.len() as u32;
            let crc = crc32(orig);
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x0800u16.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(orig.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(comp);
            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x0800u16.to_le_bytes());
            central.extend_from_slice(&8u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            central.extend_from_slice(&(orig.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    fn sample_epub(deflate: bool) -> Vec<u8> {
        let container = br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
        let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>测试图书</dc:title><dc:creator>作者甲</dc:creator></metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>"#;
        let nav = r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><nav epub:type="toc"><ol>
          <li><a href="text/ch1.xhtml">第一章 起点</a></li>
          <li><a href="text/ch2.xhtml#s1">第二章 远方</a></li>
        </ol></nav></body></html>"#;
        let ch1 = r#"<html><body><h1>第一章 起点</h1><p>Hello &amp; 世界。这是一段<b>正文</b>。</p><blockquote>引用一句。</blockquote></body></html>"#;
        let ch2 = r#"<html><body><h2 id="s1">第二章 远方</h2><p>第二页内容。</p><ul><li>列表项</li></ul><hr/><pre>  代码块  </pre></body></html>"#;
        let files: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", opf.as_bytes()),
            ("OEBPS/nav.xhtml", nav.as_bytes()),
            ("OEBPS/text/ch1.xhtml", ch1.as_bytes()),
            ("OEBPS/text/ch2.xhtml", ch2.as_bytes()),
        ];
        if deflate { zip_deflated(&files) } else { zip_stored(&files) }
    }

    #[test]
    fn parses_stored_and_deflated_epubs_with_toc_and_blocks() {
        for deflate in [false, true] {
            let book = parse(&sample_epub(deflate)).unwrap();
            assert_eq!(book.title, "测试图书");
            assert_eq!(book.author, "作者甲");
            assert_eq!(book.chapters.len(), 2);
            assert_eq!(book.toc.len(), 2);
            assert_eq!(book.toc[1].title, "第二章 远方");
            assert_eq!(book.chapters[0].title, "第一章 起点");
            assert_eq!(book.chapters[0].blocks[0], Block::Heading(1, "第一章 起点".into()));
            assert_eq!(book.chapters[0].blocks[1], Block::Paragraph("Hello & 世界。这是一段正文。".into()));
            assert_eq!(book.chapters[0].blocks[2], Block::Quote("引用一句。".into()));
            assert_eq!(book.chapters[1].blocks[0], Block::Heading(2, "第二章 远方".into()));
            assert!(book.chapters[1].blocks.contains(&Block::List("列表项".into())));
            assert!(book.chapters[1].blocks.contains(&Block::Divider));
            assert!(book.chapters[1].blocks.iter().any(|b| matches!(b, Block::Code(c) if c.contains("代码块"))));
            let text = book.plain_text(10_000);
            assert!(text.contains("作者甲"));
            assert!(text.contains("Hello & 世界"));
            assert!(text.contains("第一章 起点"));
            let short = book.plain_text(12);
            assert!(short.contains("后面已截断"));
        }
    }

    #[test]
    fn resolves_relative_paths() {
        assert_eq!(resolve("OEBPS/content.opf", "text/ch1.xhtml#a"), "OEBPS/text/ch1.xhtml");
        assert_eq!(resolve("OEBPS/nav/toc.xhtml", "../text/ch 1.xhtml"), "OEBPS/text/ch 1.xhtml");
        assert_eq!(resolve("OEBPS/content.opf", "/text/a.xhtml"), "text/a.xhtml");
    }

    #[test]
    fn ncx_contents_resolve_from_the_ncx_folder_and_map_anchors() {
        let container = br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
        let opf = r#"<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>旧式书</dc:title></metadata>
<manifest>
<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
<item id="c1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
</manifest>
<spine toc="ncx"><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>"#;
        let ncx = r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap>
<navPoint id="n1"><navLabel><text>第一章</text></navLabel><content src="text/ch1.xhtml"/></navPoint>
<navPoint id="n2"><navLabel><text>第二节</text></navLabel><content src="text/ch2.xhtml#s1"/></navPoint>
</navMap></ncx>"#;
        let ch1 = r#"<html><body><h1>第一章</h1><p>甲。</p></body></html>"#;
        let ch2 = r#"<html><body><p>引子。</p><h2 id="s1">第二节</h2><p>乙。</p></body></html>"#;
        let files: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", opf.as_bytes()),
            ("OEBPS/toc.ncx", ncx.as_bytes()),
            ("OEBPS/text/ch1.xhtml", ch1.as_bytes()),
            ("OEBPS/text/ch2.xhtml", ch2.as_bytes()),
        ];
        let book = parse(&zip_stored(&files)).unwrap();
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].title, "第一章");
        assert_eq!(book.toc[0].chapter, 0);
        assert_eq!(book.toc[0].start, 0);
        assert_eq!(book.toc[1].title, "第二节");
        assert_eq!(book.toc[1].chapter, 1);
        assert_eq!(book.toc[1].start, 1);
    }

    #[test]
    fn single_file_chapter_contents_keep_anchor_sections_and_heading_fallback() {
        let container = br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
        let book_html = r#"<html><body><h1 id="a1">第一节</h1><p>甲。</p><h2 id="a2">第二节</h2><p>乙。</p></body></html>"#;
        let opf_nav = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>单文件</dc:title></metadata>
<manifest>
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="book" href="text/book.xhtml" media-type="application/xhtml+xml"/>
</manifest>
<spine><itemref idref="book"/></spine>
</package>"#;
        let nav = r#"<html><body><nav epub:type="toc"><ol>
<li><a href="text/book.xhtml#a1">第一节</a></li>
<li><a href="text/book.xhtml#a2">第二节</a></li>
</ol></nav></body></html>"#;
        let files: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", opf_nav.as_bytes()),
            ("OEBPS/nav.xhtml", nav.as_bytes()),
            ("OEBPS/text/book.xhtml", book_html.as_bytes()),
        ];
        let book = parse(&zip_stored(&files)).unwrap();
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].chapter, 0);
        assert_eq!(book.toc[0].start, 0);
        assert_eq!(book.toc[1].chapter, 0);
        assert_eq!(book.toc[1].start, 2);

        let opf_plain = opf_nav.replace(r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#, "");
        let files: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", opf_plain.as_bytes()),
            ("OEBPS/text/book.xhtml", book_html.as_bytes()),
        ];
        let book = parse(&zip_stored(&files)).unwrap();
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[1].title, "第二节");
        assert_eq!(book.toc[1].start, 2);
    }
}
