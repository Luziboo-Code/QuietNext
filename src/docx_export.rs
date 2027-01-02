//! 下载为 → Word 文档 (.docx): a real OOXML package built from the
//! document model (headings, lists, marks, links, code, quotes, tables,
//! bookmarks, images). The ZIP is written with stored entries so it needs no
//! extra crate; Word opens stored DEFLATE-less packages fine.

use crate::model::*;
use gpui::Hsla;
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// The exported document as `.docx` bytes.
pub fn export(doc: &Document) -> Vec<u8> {
    let mut w = Writer::new();
    if !doc.title.text.trim().is_empty() {
        let style = Style { bold: true, size: Some(36), ..Default::default() };
        let runs = w.inline_xml(&doc.title, &style);
        let ppr = w.ppr(Some("Title"), Align::Left, 0, false, None, Some(160), None);
        w.push_para(&ppr, &runs);
    }
    w.blocks(&doc.blocks, 0);
    if w.body.trim().is_empty() {
        w.body.push_str("<w:p/>");
    }

    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{}{}</w:body></w:document>",
        w.body, SECT_PR
    );

    let rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
        w.rels.iter().map(|r| {
            let mode = if r.external { " TargetMode=\"External\"" } else { "" };
            format!(
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{mode}/>",
                esc(&r.id), esc(&r.kind), esc(&r.target)
            )
        }).collect::<String>()
    );

    let mut ext_set: BTreeSet<&'static str> = BTreeSet::new();
    for (name, _) in &w.media {
        if let Some(ext) = name.rsplit('.').next() {
            ext_set.insert(match ext { "png" => "png", "jpeg" => "jpeg", "gif" => "gif", _ => "bmp" });
        }
    }
    let mut types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    );
    for ext in &ext_set {
        let mime = match *ext { "png" => "image/png", "jpeg" => "image/jpeg", "gif" => "image/gif", _ => "image/bmp" };
        let _ = write!(types, "<Default Extension=\"{ext}\" ContentType=\"{mime}\"/>");
    }
    types.push_str(
        "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
         </Types>",
    );

    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), types.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.as_bytes().to_vec()),
        ("word/document.xml".into(), document.into_bytes()),
        ("word/styles.xml".into(), STYLES.as_bytes().to_vec()),
        ("word/_rels/document.xml.rels".into(), rels.into_bytes()),
    ];
    files.extend(w.media);
    zip_store(&files)
}

const SECT_PR: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
<w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr>";

const ROOT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
</Relationships>";

const STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Microsoft YaHei\" w:cs=\"Calibri\"/><w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/></w:rPr></w:rPrDefault>\
<w:pPrDefault><w:pPr><w:spacing w:after=\"140\" w:line=\"300\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:rPr><w:b/><w:sz w:val=\"36\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"120\"/><w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"32\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"200\" w:after=\"100\"/><w:outlineLvl w:val=\"1\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"28\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"160\" w:after=\"80\"/><w:outlineLvl w:val=\"2\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"26\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading4\"><w:name w:val=\"heading 4\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"140\" w:after=\"80\"/><w:outlineLvl w:val=\"3\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading5\"><w:name w:val=\"heading 5\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"120\" w:after=\"60\"/><w:outlineLvl w:val=\"4\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"22\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading6\"><w:name w:val=\"heading 6\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"120\" w:after=\"60\"/><w:outlineLvl w:val=\"5\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"21\"/></w:rPr></w:style>\
</w:styles>";

#[derive(Clone, Default)]
struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
    color: Option<String>,
    bg: Option<String>,
    /// Half-points, as Word's `w:sz` wants.
    size: Option<u32>,
}

struct Rel {
    id: String,
    kind: String,
    target: String,
    external: bool,
}

struct Writer {
    body: String,
    rels: Vec<Rel>,
    next_rid: u32,
    media: Vec<(String, Vec<u8>)>,
    next_image: u32,
    /// How many quote blocks wrap the current recursion.
    quotes: u32,
    /// Callout fill and border while inside a callout.
    callout: Option<(String, String)>,
    next_doc_pr: u32,
}

impl Writer {
    fn new() -> Self {
        Self {
            body: String::new(),
            rels: Vec::new(),
            next_rid: 1,
            media: Vec::new(),
            next_image: 1,
            quotes: 0,
            callout: None,
            next_doc_pr: 1,
        }
    }

    fn add_rel(&mut self, kind: &str, target: String, external: bool) -> String {
        let id = format!("rId{}", self.next_rid);
        self.next_rid += 1;
        self.rels.push(Rel { id: id.clone(), kind: kind.to_string(), target, external });
        id
    }

    fn link_rel(&mut self, url: &str) -> String {
        self.add_rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
            url.to_string(),
            true,
        )
    }

    fn push_para(&mut self, ppr: &str, runs: &str) {
        if ppr.is_empty() {
            let _ = write!(self.body, "<w:p>{runs}</w:p>");
        } else {
            let _ = write!(self.body, "<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>");
        }
    }

    fn ppr(
        &self,
        style: Option<&str>,
        align: Align,
        indent: u32,
        keep_next: bool,
        bg: Option<&str>,
        after: Option<u32>,
        border: Option<&str>,
    ) -> String {
        let mut out = String::new();
        if let Some(s) = style { let _ = write!(out, "<w:pStyle w:val=\"{s}\"/>"); }
        if keep_next { out.push_str("<w:keepNext/>"); }
        if let Some(b) = border {
            out.push_str(b);
        } else if let Some((_, line)) = &self.callout {
            let _ = write!(out, "<w:pBdr><w:left w:val=\"single\" w:sz=\"24\" w:space=\"8\" w:color=\"{line}\"/></w:pBdr>");
        } else if self.quotes > 0 {
            out.push_str("<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"C9CDD4\"/></w:pBdr>");
        }
        let fill = bg.or_else(|| self.callout.as_ref().map(|(fill, _)| fill.as_str()));
        if let Some(f) = fill { let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{f}\"/>"); }
        let _ = write!(out, "<w:spacing w:after=\"{}\"/>", after.unwrap_or(140));
        let left = indent + self.quotes * 240 + if self.callout.is_some() { 240 } else { 0 };
        if left > 0 { let _ = write!(out, "<w:ind w:left=\"{left}\"/>"); }
        match align {
            Align::Center => out.push_str("<w:jc w:val=\"center\"/>"),
            Align::Right => out.push_str("<w:jc w:val=\"right\"/>"),
            Align::Left => {}
        }
        out
    }

    fn runs_text(&self, text: &str, style: &Style) -> String {
        if text.is_empty() { return String::new() }
        let mut rpr = String::new();
        if style.code {
            rpr.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:eastAsia=\"Consolas\" w:cs=\"Consolas\"/>");
        }
        if style.bold { rpr.push_str("<w:b/>"); }
        if style.italic { rpr.push_str("<w:i/>"); }
        if style.strike { rpr.push_str("<w:strike/>"); }
        if let Some(c) = &style.color { let _ = write!(rpr, "<w:color w:val=\"{c}\"/>"); }
        if let Some(sz) = style.size { let _ = write!(rpr, "<w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/>"); }
        if style.underline { rpr.push_str("<w:u w:val=\"single\"/>"); }
        if let Some(bg) = &style.bg {
            let _ = write!(rpr, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{bg}\"/>");
        } else if style.code {
            rpr.push_str("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F1F3F5\"/>");
        }
        let mut out = String::new();
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                out.push_str("<w:r>");
                if !rpr.is_empty() { let _ = write!(out, "<w:rPr>{rpr}</w:rPr>"); }
                out.push_str("<w:br/></w:r>");
            }
            if line.is_empty() { continue }
            out.push_str("<w:r>");
            if !rpr.is_empty() { let _ = write!(out, "<w:rPr>{rpr}</w:rPr>"); }
            let _ = write!(out, "<w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(line));
        }
        out
    }

    fn inline_xml(&mut self, t: &RichText, base: &Style) -> String {
        let mut out = String::new();
        for (r, marks) in t.spans() {
            let slice = &t.text[r];
            let replacement: String = if let Some(obj) = &marks.inline {
                let text = match &obj.kind {
                    InlineKind::File(f) => f.name.clone(),
                    _ => match obj.equation() {
                        Some(src) => src.to_string(),
                        None => {
                            let (text, link) = crate::docxml::raw_summary(&obj.xml);
                            if let Some(link) = link {
                                // Keep object mentions readable even when they are not plain text.
                                if text.is_empty() { link } else { text }
                            } else { text }
                        }
                    },
                };
                let replacement: String = text.chars().collect();
                slice.chars().map(|_| replacement.as_str()).collect::<String>()
            } else {
                slice.to_string()
            };
            if replacement.is_empty() { continue }
            let mut style = base.clone();
            style.bold |= marks.bold;
            style.italic |= marks.italic;
            style.underline |= marks.underline;
            style.strike |= marks.strike;
            style.code |= marks.code;
            if let Some(c) = marks.text_color.as_ref().and_then(|c| crate::theme::text_color(&c.0)) {
                style.color = Some(hex(c));
            }
            if let Some(c) = marks.bg_color.as_ref().and_then(|c| crate::theme::bg_color(&c.0)) {
                style.bg = Some(hex(c));
            }
            if let Some(url) = marks.link.as_deref().filter(|u| crate::paste::link_ok(u)) {
                let rid = self.link_rel(url);
                let mut link_style = style.clone();
                if link_style.color.is_none() { link_style.color = Some("0563C1".into()); }
                link_style.underline = true;
                let runs = self.runs_text(&replacement, &link_style);
                let _ = write!(out, "<w:hyperlink r:id=\"{rid}\">{runs}</w:hyperlink>");
            } else {
                out.push_str(&self.runs_text(&replacement, &style));
            }
        }
        out
    }

    fn blocks_to_string(&mut self, list: &[Block], depth: u32) -> String {
        let saved = std::mem::take(&mut self.body);
        self.blocks(list, depth);
        std::mem::replace(&mut self.body, saved)
    }

    fn blocks(&mut self, list: &[Block], depth: u32) {
        let mut ordered = 0u32;
        for b in list {
            let align = b.align;
            let indent = depth * 360;
            let block_bg = b.bg.as_ref().and_then(|c| crate::theme::block_bg(&c.0)).map(hex);
            let plain = Style::default();
            match &b.kind {
                BlockKind::Text => {
                    let runs = self.inline_xml(&b.text, &plain);
                    let ppr = self.ppr(None, align, indent, false, block_bg.as_deref(), None, None);
                    self.push_para(&ppr, &runs);
                    self.blocks(&b.children, depth + 1);
                }
                BlockKind::Heading { level, .. } => {
                    let sz = match level { 1 => 32, 2 => 28, 3 => 26, 4 => 24, 5 => 22, _ => 21 };
                    let style = Style { bold: true, size: Some(sz), ..Default::default() };
                    let runs = self.inline_xml(&b.text, &style);
                    let sid = format!("Heading{}", (*level).clamp(1, 6));
                    let ppr = self.ppr(Some(&sid), align, indent, true, block_bg.as_deref(), Some(100), None);
                    self.push_para(&ppr, &runs);
                    self.blocks(&b.children, depth + 1);
                }
                BlockKind::Bullet => {
                    let runs = format!("{} {}", self.runs_text("•", &plain), self.inline_xml(&b.text, &plain));
                    let ppr = self.ppr(None, align, indent + 180, false, block_bg.as_deref(), Some(60), None);
                    self.push_para(&ppr, &runs);
                    self.blocks(&b.children, depth + 1);
                }
                BlockKind::Ordered { seq } => {
                    ordered += 1;
                    let n = seq.unwrap_or(ordered);
                    let marker = format!("{n}. ");
                    let runs = format!("{}{}", self.runs_text(&marker, &plain), self.inline_xml(&b.text, &plain));
                    let ppr = self.ppr(None, align, indent + 180, false, block_bg.as_deref(), Some(60), None);
                    self.push_para(&ppr, &runs);
                    self.blocks(&b.children, depth + 1);
                }
                BlockKind::Todo { done } => {
                    let marker = if *done { "☑ " } else { "☐ " };
                    let style = Style { strike: *done, color: (*done).then(|| "8A8F99".to_string()), ..Default::default() };
                    let runs = format!("{}{}", self.runs_text(marker, &style), self.inline_xml(&b.text, &style));
                    let ppr = self.ppr(None, align, indent + 180, false, block_bg.as_deref(), Some(60), None);
                    self.push_para(&ppr, &runs);
                    self.blocks(&b.children, depth + 1);
                }
                BlockKind::Code { lang, caption, .. } => {
                    let ppr = "<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"D0D4DA\"/></w:pBdr>\
                        <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F6F8FA\"/>\
                        <w:spacing w:before=\"80\" w:after=\"140\" w:line=\"240\" w:lineRule=\"auto\"/>\
                        <w:ind w:left=\"240\" w:right=\"120\"/>".to_string();
                    let style = Style { code: true, size: Some(19), ..Default::default() };
                    let runs = self.runs_text(&b.text.text, &style);
                    self.push_para(&ppr, &runs);
                    if lang != "Plain Text" && !lang.is_empty() {
                        let cap = self.runs_text(lang, &Style { size: Some(17), color: Some("8A8F99".into()), ..Default::default() });
                        let ppr = self.ppr(None, align, indent, false, None, Some(60), None);
                        self.push_para(&ppr, &cap);
                    }
                    if let Some(c) = caption.as_ref().filter(|c| !c.is_empty()) {
                        let runs = self.runs_text(c, &Style { size: Some(17), color: Some("8A8F99".into()), ..Default::default() });
                        let ppr = self.ppr(None, align, indent, false, None, Some(100), None);
                        self.push_para(&ppr, &runs);
                    }
                }
                BlockKind::Quote => {
                    self.quotes += 1;
                    if b.children.is_empty() && !b.text.text.is_empty() {
                        let runs = self.inline_xml(&b.text, &plain);
                        let ppr = self.ppr(None, align, indent, false, block_bg.as_deref(), None, None);
                        self.push_para(&ppr, &runs);
                    }
                    self.blocks(&b.children, depth);
                    self.quotes -= 1;
                }
                BlockKind::Callout { emoji, bg, border, .. } => {
                    let fill = bg.as_ref().and_then(|c| crate::theme::callout_bg(&c.0))
                        .map(hex).unwrap_or_else(|| "FFF3E8".into());
                    let line = border.as_ref().and_then(|c| crate::theme::callout_border(&c.0))
                        .map(hex).unwrap_or_else(|| "FFD8BC".into());
                    let old = self.callout.replace((fill, line));
                    if b.children.is_empty() && !b.text.text.is_empty() {
                        let text = if emoji.is_empty() { b.text.text.clone() } else { format!("{emoji} {}", b.text.text) };
                        let runs = self.runs_text(&text, &plain);
                        let ppr = self.ppr(None, align, indent, false, block_bg.as_deref(), None, None);
                        self.push_para(&ppr, &runs);
                    }
                    self.blocks(&b.children, depth);
                    self.callout = old;
                }
                BlockKind::Divider => {
                    let ppr = "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"C9CDD4\"/></w:pBdr>\
                        <w:spacing w:before=\"120\" w:after=\"120\"/>".to_string();
                    self.push_para(&ppr, "");
                }
                BlockKind::Image { src, width, height, caption, .. } => {
                    self.image(src, *width, *height, align, indent);
                    if let Some(c) = caption.as_ref().filter(|c| !c.is_empty()) {
                        let runs = self.runs_text(c, &Style { size: Some(18), color: Some("8A8F99".into()), ..Default::default() });
                        let ppr = self.ppr(None, align, indent, false, None, Some(120), None);
                        self.push_para(&ppr, &runs);
                    }
                }
                BlockKind::Table(t) => self.table(t, indent),
                BlockKind::Grid => {
                    for col in &b.children {
                        self.blocks(&col.children, depth + 1);
                    }
                }
                BlockKind::Column { .. } => self.blocks(&b.children, depth + 1),
                BlockKind::File(f) => {
                    let runs = self.runs_text(&f.name, &plain);
                    let ppr = self.ppr(None, align, indent, false, block_bg.as_deref(), None, None);
                    self.push_para(&ppr, &runs);
                }
                BlockKind::Bookmark(bm) => self.bookmark(bm, align, indent),
                BlockKind::DataTable(t) => {
                    let rows = fdl_core::table::block_grid(&crate::store::Store::root_dir(), t);
                    self.string_table(&rows, indent);
                }
                BlockKind::Board(_) => {}
                BlockKind::Countdown(c) => {
                    let left = c.remaining(crate::time::now_ms());
                    let text = format!("{:02}:{:02}:{:02}:{:02}", left / 86_400, left / 3600 % 24, left / 60 % 60, left % 60);
                    let runs = self.runs_text(&text, &Style { size: Some(30), bold: true, color: Some(c.color.trim_start_matches('#').to_string()), ..Default::default() });
                    let ppr = self.ppr(None, align, indent, false, None, None, None);
                    self.push_para(&ppr, &runs);
                }
                BlockKind::SubPageList => {}
                BlockKind::Raw { xml, .. } => match crate::docxml::raw_summary(xml) {
                    (text, Some(link)) if crate::paste::link_ok(&link) => {
                        let label = if text.is_empty() { link.clone() } else { text };
                        let rid = self.link_rel(&link);
                        let style = Style { color: Some("0563C1".into()), underline: true, ..Default::default() };
                        let runs = format!("<w:hyperlink r:id=\"{rid}\">{}</w:hyperlink>", self.runs_text(&label, &style));
                        let ppr = self.ppr(None, align, indent, false, None, None, None);
                        self.push_para(&ppr, &runs);
                    }
                    (text, _) if !text.is_empty() => {
                        let runs = self.runs_text(&text, &plain);
                        let ppr = self.ppr(None, align, indent, false, None, None, None);
                        self.push_para(&ppr, &runs);
                    }
                    _ => {}
                },
            }
        }
    }

    fn bookmark(&mut self, bm: &Bookmark, align: Align, indent: u32) {
        let title = if bm.title.trim().is_empty() { &bm.url } else { &bm.title };
        let link_ok = crate::paste::link_ok(&bm.url);
        let mut runs = if link_ok {
            let rid = self.link_rel(&bm.url);
            let style = Style { bold: true, size: Some(24), color: Some("0563C1".into()), underline: true, ..Default::default() };
            format!("<w:hyperlink r:id=\"{rid}\">{}</w:hyperlink>", self.runs_text(title, &style))
        } else {
            self.runs_text(title, &Style { bold: true, size: Some(24), ..Default::default() })
        };
        let mut ppr = self.ppr(None, align, indent, false, None, Some(40), None);
        self.push_para(&ppr, &runs);
        if !bm.description.trim().is_empty() {
            runs = self.runs_text(bm.description.trim(), &Style { size: Some(19), color: Some("5F6368".into()), ..Default::default() });
            ppr = self.ppr(None, align, indent, false, None, Some(40), None);
            self.push_para(&ppr, &runs);
        }
        if link_ok && !bm.url.trim().is_empty() {
            let rid = self.link_rel(&bm.url);
            let style = Style { size: Some(17), color: Some("8A8F99".into()), underline: false, ..Default::default() };
            let runs = format!("<w:hyperlink r:id=\"{rid}\">{}</w:hyperlink>", self.runs_text(&bm.url, &style));
            let ppr = self.ppr(None, align, indent, false, None, Some(140), None);
            self.push_para(&ppr, &runs);
        }
    }

    fn image(&mut self, src: &str, width: Option<f32>, height: Option<f32>, align: Align, indent: u32) {
        let Some((bytes, ext)) = load_image(src) else {
            let runs = self.runs_text("图片不可用", &Style { size: Some(18), color: Some("8A8F99".into()), ..Default::default() });
            let ppr = self.ppr(None, align, indent, false, None, None, None);
            self.push_para(&ppr, &runs);
            return;
        };
        let (nw, nh) = image_size(&bytes, ext).unwrap_or((400., 300.));
        let nw = nw.max(1.);
        let nh = nh.max(1.);
        let mut w = width.unwrap_or(nw);
        let mut h = match (width, height) {
            (Some(_), Some(h)) => h,
            _ => w * nh / nw,
        };
        if w > 600. { let s = 600. / w; w *= s; h *= s; }
        if h > 800. { let s = 800. / h; w *= s; h *= s; }
        let cx = (w * 9525.).round().max(1.) as u64;
        let cy = (h * 9525.).round().max(1.) as u64;
        let index = self.next_image;
        self.next_image += 1;
        let target = format!("media/image{index}.{ext}");
        let rid = self.add_rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            target.clone(),
            false,
        );
        self.media.push((format!("word/{target}"), bytes));
        let doc_pr = self.next_doc_pr;
        self.next_doc_pr += 1;
        let drawing = format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
             <wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{doc_pr}\" name=\"Picture {doc_pr}\"/>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
             <pic:pic><pic:nvPicPr><pic:cNvPr id=\"{doc_pr}\" name=\"image{index}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
             </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        );
        let ppr = self.ppr(None, align, indent, false, None, Some(100), None);
        self.push_para(&ppr, &drawing);
    }

    fn table(&mut self, t: &Table, indent: u32) {
        let total: f32 = t.col_widths.iter().sum::<f32>().max(1.);
        let avail = (9000u32).saturating_sub(indent).max(2000);
        let widths: Vec<u32> = t.col_widths.iter()
            .map(|w| ((w / total) * avail as f32).round().max(400.) as u32)
            .collect();
        let mut out = String::new();
        out.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>");
        for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            let _ = write!(out, "<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"C9CDD4\"/>");
        }
        out.push_str("</w:tblBorders><w:tblCellMar><w:left w:w=\"80\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>");
        for w in &widths {
            let _ = write!(out, "<w:gridCol w:w=\"{w}\"/>");
        }
        out.push_str("</w:tblGrid>");
        for row in &t.rows {
            out.push_str("<w:tr>");
            for (c, cell) in row.iter().enumerate() {
                if cell.is_covered() { continue; }
                let span = (cell.colspan.max(1)) as usize;
                let width: u32 = (c..(c + span).min(widths.len())).filter_map(|i| widths.get(i)).sum::<u32>().max(400);
                out.push_str("<w:tc><w:tcPr>");
                let _ = write!(out, "<w:tcW w:w=\"{width}\" w:type=\"dxa\"/>");
                if cell.colspan > 1 { let _ = write!(out, "<w:gridSpan w:val=\"{}\"/>", cell.colspan); }
                if let Some(fill) = cell.bg.as_ref().and_then(|b| crate::theme::block_bg(&b.0)).map(hex) {
                    let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
                }
                if let Some(v) = cell.valign.as_deref().filter(|v| *v == "center" || *v == "bottom") {
                    let _ = write!(out, "<w:vAlign w:val=\"{v}\"/>");
                }
                out.push_str("</w:tcPr>");
                let body = self.blocks_to_string(&cell.blocks, 0);
                if body.trim().is_empty() {
                    out.push_str("<w:p/>");
                } else {
                    out.push_str(&body);
                }
                out.push_str("</w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        self.body.push_str(&out);
        let ppr = self.ppr(None, Align::Left, indent, false, None, Some(80), None);
        self.push_para(&ppr, "");
    }

    fn string_table(&mut self, rows: &[Vec<String>], indent: u32) {
        if rows.is_empty() { return }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let table = Table {
            col_widths: vec![100.; cols],
            header_rows: 1,
            header_col: false,
            rows: rows.iter().map(|row| {
                row.iter().map(|cell| TableCell {
                    blocks: vec![Block::text(cell.as_str())],
                    bg: None,
                    valign: None,
                    colspan: 1,
                    rowspan: 1,
                }).collect()
            }).collect(),
        };
        self.table(&table, indent);
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn hex(c: Hsla) -> String {
    let c = c.to_rgb();
    format!(
        "{:02X}{:02X}{:02X}",
        (c.r * 255.).round().clamp(0., 255.) as u8,
        (c.g * 255.).round().clamp(0., 255.) as u8,
        (c.b * 255.).round().clamp(0., 255.) as u8,
    )
}

fn load_image(src: &str) -> Option<(Vec<u8>, &'static str)> {
    use base64::Engine as _;
    let bytes = if let Some(rest) = src.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',')?;
        if !meta.contains(";base64") { return None }
        base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()?
    } else {
        let remote = src.starts_with("http://") || src.starts_with("https://");
        let path = if remote { crate::editor::image::cached_remote(src) } else { crate::store::export_path(src) }?;
        crate::store::read_bounded(&path, 20 * 1024 * 1024).ok()?
    };
    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else {
        return None;
    };
    Some((bytes, ext))
}

fn image_size(bytes: &[u8], ext: &str) -> Option<(f32, f32)> {
    let be = |o: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
    };
    let le16 = |o: usize| -> Option<u16> {
        Some(u16::from_le_bytes(bytes.get(o..o + 2)?.try_into().ok()?))
    };
    let le32 = |o: usize| -> Option<i32> {
        Some(i32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
    };
    match ext {
        "png" => Some((be(16)? as f32, be(20)? as f32)),
        "gif" => Some((le16(6)? as f32, le16(8)? as f32)),
        "bmp" => Some((le32(18)?.unsigned_abs() as f32, le32(22)?.unsigned_abs() as f32)),
        "jpeg" => {
            let mut i = 2;
            while i + 9 < bytes.len() {
                if bytes[i] != 0xFF { i += 1; continue }
                let marker = bytes[i + 1];
                if marker == 0xFF { i += 1; continue }
                if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) { i += 2; continue }
                let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
                if matches!(marker, 0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF) {
                    let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as f32;
                    let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as f32;
                    return Some((w, h));
                }
                i += 2 + len;
            }
            None
        }
        _ => None,
    }
}

// ---- stored ZIP writer

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

fn zip_store(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut count: u16 = 0;
    for (name, data) in files {
        let offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let len = data.len() as u32;
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
        count += 1;
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    // End of central directory.
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_entry<'a>(bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
        let mut i = 0usize;
        while i + 30 <= bytes.len() {
            if &bytes[i..i + 4] != b"PK\x03\x04" { break }
            let method = u16::from_le_bytes([bytes[i + 8], bytes[i + 9]]);
            let size = u32::from_le_bytes(bytes[i + 18..i + 22].try_into().ok()?) as usize;
            let nlen = u16::from_le_bytes([bytes[i + 26], bytes[i + 27]]) as usize;
            let elen = u16::from_le_bytes([bytes[i + 28], bytes[i + 29]]) as usize;
            let start = i + 30 + nlen + elen;
            let n = std::str::from_utf8(bytes.get(i + 30..i + 30 + nlen)?).ok()?;
            if method != 0 { return None }
            if n == name { return bytes.get(start..start + size) }
            i = start + size;
        }
        None
    }

    #[test]
    fn crc_matches_the_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn export_is_a_valid_docx_with_the_document_content() {
        let bold = Block::text("Hello 你好");
        let table = Block::new(BlockKind::Table(Table {
            col_widths: vec![100., 100.],
            header_rows: 1,
            header_col: false,
            rows: vec![
                vec![
                    TableCell { blocks: vec![Block::text("A")], bg: None, valign: None, colspan: 1, rowspan: 1 },
                    TableCell { blocks: vec![Block::text("B")], bg: None, valign: None, colspan: 1, rowspan: 1 },
                ],
                vec![
                    TableCell { blocks: vec![Block::text("1")], bg: None, valign: None, colspan: 1, rowspan: 1 },
                    TableCell { blocks: vec![Block::text("2")], bg: None, valign: None, colspan: 1, rowspan: 1 },
                ],
            ],
        }), RichText::default());
        let doc = Document {
            title: RichText::plain("导出标题"),
            blocks: vec![
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("第一章")),
                bold,
                Block::new(BlockKind::Bullet, RichText::plain("列表项")),
                Block::new(BlockKind::Divider, RichText::default()),
                table,
                Block::new(BlockKind::Bookmark(Bookmark {
                    url: "https://www.bilibili.com/video/BV1GJ411x7h7".into(),
                    title: "示例视频".into(),
                    description: "视频描述".into(),
                    thumbnail: String::new(),
                }), RichText::default()),
                Block::new(BlockKind::Image {
                    src_kind: "src".into(),
                    src: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=".into(),
                    width: Some(120.),
                    height: Some(80.),
                    caption: Some("图片说明".into()),
                    crop: None,
                }, RichText::default()),
                Block::new(BlockKind::Code { lang: "Rust".into(), caption: None, wrap: false }, RichText::plain("fn main() {}")),
            ],
            ..Default::default()
        };
        let bytes = export(&doc);
        assert!(bytes.starts_with(b"PK\x03\x04"));
        let eocd = bytes.len() - 22;
        assert_eq!(&bytes[eocd..eocd + 4], b"PK\x05\x06");
        let count = u16::from_le_bytes(bytes[eocd + 10..eocd + 12].try_into().unwrap());
        assert_eq!(count, 6, "content types, rels, document, styles, document rels, image");
        let cd_off = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        assert_eq!(&bytes[cd_off..cd_off + 4], b"PK\x01\x02");
        let document = zip_entry(&bytes, "word/document.xml").expect("document.xml");
        let xml = String::from_utf8_lossy(document);
        // The XML is well-formed.
        let mut reader = quick_xml::Reader::from_str(&xml);
        loop {
            match reader.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("invalid document.xml: {e}\n{xml}"),
            }
        }
        for needle in ["导出标题", "第一章", "Hello 你好", "列表项", "示例视频", "视频描述", "图片说明", "<w:tbl>", "fn main() {}", "<w:hyperlink", "<w:drawing>"] {
            assert!(xml.contains(needle), "missing {needle} in document.xml");
        }
        let rels = String::from_utf8_lossy(zip_entry(&bytes, "word/_rels/document.xml.rels").unwrap());
        assert!(rels.contains("https://www.bilibili.com/video/BV1GJ411x7h7"));
        assert!(rels.contains("media/image1.png"));
        let png = zip_entry(&bytes, "word/media/image1.png").expect("embedded image");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(zip_entry(&bytes, "word/styles.xml").is_some());
        assert!(zip_entry(&bytes, "[Content_Types].xml").is_some());
    }
}
