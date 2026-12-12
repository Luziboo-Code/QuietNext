//! 摘录: the sentences a document marks up with 加粗, 斜体, 下划线, 删除线, a
//! highlight or a text colour. The panel on the right lists them; nothing is
//! stored, so the list always follows the document.

use crate::model::{Block, BlockId, Document, Marks, RichText};

/// One kind of emphasis a sentence can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
    Highlight,
    Color,
}

/// A marked sentence, the emphasis it holds, and where it sits so the panel can
/// jump back to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Excerpt {
    pub text: String,
    pub marks: Vec<Mark>,
    /// The block the sentence belongs to.
    pub block: BlockId,
    /// Byte range of the sentence (stop mark included) inside that block's text.
    pub range: std::ops::Range<usize>,
}

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const UNDERLINE: u8 = 4;
const STRIKE: u8 = 8;
const HIGHLIGHT: u8 = 16;
const COLOR: u8 = 32;

fn bits_of(m: &Marks) -> u8 {
    let mut bits = 0;
    if m.bold { bits |= BOLD }
    if m.italic { bits |= ITALIC }
    if m.underline { bits |= UNDERLINE }
    if m.strike { bits |= STRIKE }
    if m.bg_color.is_some() { bits |= HIGHLIGHT }
    if m.text_color.is_some() { bits |= COLOR }
    bits
}

fn marks_of(bits: u8) -> Vec<Mark> {
    [BOLD, ITALIC, UNDERLINE, STRIKE, HIGHLIGHT, COLOR].iter().enumerate()
        .filter(|(_, b)| bits & *b != 0)
        .map(|(i, _)| [Mark::Bold, Mark::Italic, Mark::Underline, Mark::Strike, Mark::Highlight, Mark::Color][i])
        .collect()
}

/// Every marked sentence in the document, in reading order, without repeats of
/// the same sentence in a row (a heading echoed in a paragraph, say).
pub fn marked_sentences(doc: &Document) -> Vec<Excerpt> {
    let mut out = Vec::new();
    walk(&doc.blocks, &mut out);
    out.dedup();
    out
}

fn walk(blocks: &[Block], out: &mut Vec<Excerpt>) {
    for block in blocks {
        sentences(&block.text, block.id, out);
        walk(&block.children, out);
    }
}

/// A sentence ends at CJK and western stop marks, and at a line break.
fn ends_sentence(c: char, next: Option<char>) -> bool {
    match c {
        '。' | '！' | '？' | '…' | '!' | '?' | '\n' => true,
        // A dot only ends a sentence when a space or the end follows, so
        // "size:1mb..10mb" and "1.5" stay whole.
        '.' => next.is_none_or(|n| n.is_whitespace()),
        _ => false,
    }
}

fn sentences(text: &RichText, block: BlockId, out: &mut Vec<Excerpt>) {
    // One stream of (byte offset, char, marks), so a sentence that straddles
    // two runs keeps its opening words and takes the union of their marks.
    let mut chars: Vec<(usize, char, u8)> = Vec::new();
    for (range, marks) in text.spans() {
        let mark = bits_of(marks);
        for (i, c) in text.text[range.clone()].char_indices() {
            chars.push((range.start + i, c, mark));
        }
    }
    let mut buf = String::new();
    let mut bits = 0u8;
    let mut start = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let (off, c, mark) = chars[i];
        i += 1;
        // An inline object is one U+FFFC; it is not prose.
        if c == '\u{fffc}' { continue }
        if buf.is_empty() { start = off }
        buf.push(c);
        bits |= mark;
        if ends_sentence(c, chars.get(i).map(|(_, n, _)| *n)) {
            flush(&mut buf, &mut bits, (start, off + c.len_utf8()), block, out);
        }
    }
    flush(&mut buf, &mut bits, (start, text.text.len()), block, out);
}

fn flush(buf: &mut String, bits: &mut u8, at: (usize, usize), block: BlockId, out: &mut Vec<Excerpt>) {
    let text = buf.trim();
    if !text.is_empty() && *bits != 0 {
        out.push(Excerpt { text: text.to_string(), marks: marks_of(*bits), block, range: at.0..at.1 });
    }
    buf.clear();
    *bits = 0;
}

#[cfg(test)]
mod tests {
    use super::{marked_sentences, Mark};
    use crate::model::{Block, BlockKind, Document, Marks, RichText, Run};

    fn doc_with(paragraphs: &[(&str, Marks)]) -> Document {
        let mut doc = Document::default();
        doc.blocks = paragraphs.iter().map(|(text, marks)| {
            let mut rt = RichText::plain(*text);
            rt.runs = vec![Run { len: text.len(), marks: marks.clone() }];
            Block::new(BlockKind::Text, rt)
        }).collect();
        doc
    }

    fn bold() -> Marks { Marks { bold: true, ..Marks::default() } }

    #[test]
    fn keeps_marked_sentences_only() {
        let doc = doc_with(&[
            ("普通的一句话。", Marks::default()),
            ("加粗的一句话。另一句。", bold()),
        ]);
        let out = marked_sentences(&doc);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].text, "加粗的一句话。");
        assert_eq!(out[0].marks, vec![Mark::Bold]);
        assert_eq!(out[1].text, "另一句。", "the mark carries to the next sentence");
    }

    #[test]
    fn one_sentence_can_carry_several_marks() {
        let marks = Marks { italic: true, underline: true, bg_color: Some(crate::model::ColorName("yellow".into())), ..Marks::default() };
        let out = marked_sentences(&doc_with(&[("重点在这里！", marks)]));
        assert_eq!(out[0].marks, vec![Mark::Italic, Mark::Underline, Mark::Highlight]);
    }

    #[test]
    fn a_mark_inside_a_sentence_marks_the_whole_sentence() {
        // 第一段前半句普通，后半句加粗：整句仍算摘录。
        let plain = RichText { text: "前半句，后半句。".into(), runs: vec![
            Run { len: "前半句，".len(), marks: Marks::default() },
            Run { len: "后半句。".len(), marks: bold() },
        ] };
        let mut doc = Document::default();
        doc.blocks = vec![Block::new(BlockKind::Text, plain)];
        let out = marked_sentences(&doc);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "前半句，后半句。");
        assert_eq!(out[0].marks, vec![Mark::Bold]);
    }

    #[test]
    fn decimals_and_dotted_words_stay_together() {
        let out = marked_sentences(&doc_with(&[("size:1mb..10mb 表示区间。", bold())]));
        assert_eq!(out[0].text, "size:1mb..10mb 表示区间。");
    }

    #[test]
    fn a_line_break_ends_a_sentence() {
        let out = marked_sentences(&doc_with(&[("第一行\n第二行", bold())]));
        assert_eq!(out.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["第一行", "第二行"]);
    }

    /// Each excerpt carries the block and the byte range of its sentence, so the
    /// panel can select it again.
    #[test]
    fn each_excerpt_points_at_its_sentence() {
        let text = "前一句。加粗这一句！";
        let rt = RichText { text: text.into(), runs: vec![
            Run { len: "前一句。".len(), marks: Marks::default() },
            Run { len: "加粗这一句！".len(), marks: bold() },
        ] };
        let mut doc = Document::default();
        doc.blocks = vec![Block::new(BlockKind::Text, rt)];
        let out = marked_sentences(&doc);
        assert_eq!(out.len(), 1, "only the marked sentence is an excerpt");
        assert_eq!(out[0].block, doc.blocks[0].id);
        assert_eq!(&doc.blocks[0].text.text[out[0].range.clone()], "加粗这一句！");
        assert_eq!(out[0].range.start, "前一句。".len());
    }
}
