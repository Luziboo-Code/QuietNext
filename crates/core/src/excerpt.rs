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

/// Every marked region in the document, in reading order: one entry per
/// contiguous stretch of marked text, so a highlighted passage is a single
/// excerpt however many sentences it contains. Repeats of the same region in a
/// row (a heading echoed in a paragraph, say) collapse.
pub fn marked_regions(doc: &Document) -> Vec<Excerpt> {
    let mut out = Vec::new();
    walk(&doc.blocks, &mut out);
    out.dedup();
    out
}

fn walk(blocks: &[Block], out: &mut Vec<Excerpt>) {
    for block in blocks {
        regions(&block.text, block.id, out);
        walk(&block.children, out);
    }
}

/// The marked stretches of one block's text: a run starts at the first marked
/// character and ends at the last one before unmarked text. Punctuation and line
/// breaks inside it are ordinary characters, not separators.
fn regions(text: &RichText, block: BlockId, out: &mut Vec<Excerpt>) {
    let mut buf = String::new();
    let mut bits = 0u8;
    let mut start = 0usize;
    let mut end = 0usize;
    for (range, marks) in text.spans() {
        let mark = bits_of(marks);
        for (i, c) in text.text[range.clone()].char_indices() {
            let off = range.start + i;
            if mark == 0 {
                flush(&mut buf, &mut bits, (start, end), block, out);
                continue;
            }
            // An inline object is one U+FFFC: it holds a place in the run but
            // contributes no prose.
            if c == '\u{fffc}' {
                if !buf.is_empty() { end = off + c.len_utf8() }
                continue;
            }
            if buf.is_empty() { start = off }
            buf.push(c);
            bits |= mark;
            end = off + c.len_utf8();
        }
    }
    flush(&mut buf, &mut bits, (start, end), block, out);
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
    use super::{marked_regions, Mark};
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

    fn block_of(runs: &[(&str, Marks)]) -> Document {
        let text: String = runs.iter().map(|(t, _)| *t).collect();
        let mut doc = Document::default();
        doc.blocks = vec![Block::new(BlockKind::Text, RichText {
            text,
            runs: runs.iter().map(|(t, m)| Run { len: t.len(), marks: m.clone() }).collect(),
        })];
        doc
    }

    fn bold() -> Marks { Marks { bold: true, ..Marks::default() } }

    /// A marked passage is one excerpt, however many sentences it holds.
    #[test]
    fn keeps_marked_regions_only() {
        let doc = doc_with(&[
            ("普通的一句话。", Marks::default()),
            ("加粗的一句话。另一句。", bold()),
        ]);
        let out = marked_regions(&doc);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "加粗的一句话。另一句。");
        assert_eq!(out[0].marks, vec![Mark::Bold]);
    }

    #[test]
    fn a_region_can_carry_several_marks() {
        let marks = Marks { italic: true, underline: true, bg_color: Some(crate::model::ColorName("yellow".into())), ..Marks::default() };
        let out = marked_regions(&doc_with(&[("重点在这里！", marks)]));
        assert_eq!(out[0].marks, vec![Mark::Italic, Mark::Underline, Mark::Highlight]);
    }

    /// Unmarked text between two marked stretches separates them.
    #[test]
    fn unmarked_text_splits_regions() {
        let doc = block_of(&[
            ("普通", Marks::default()), ("重点", bold()), ("普通", Marks::default()),
        ]);
        let out = marked_regions(&doc);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "重点");
        assert_eq!(out[0].range, "普通".len().."普通重点".len());
    }

    /// Punctuation and line breaks are ordinary characters inside a region.
    #[test]
    fn punctuation_and_line_breaks_stay_inside() {
        let out = marked_regions(&doc_with(&[("第一行\n第二行。结束。", bold())]));
        assert_eq!(out.len(), 1, "one region, not three sentences");
        assert_eq!(out[0].text, "第一行\n第二行。结束。");
        // Dotted tokens do not split either.
        let out = marked_regions(&doc_with(&[("size:1mb..10mb 表示区间。", bold())]));
        assert_eq!(out[0].text, "size:1mb..10mb 表示区间。");
    }

    /// Each excerpt carries the block and the byte range of its region, so the
    /// panel can select it again.
    #[test]
    fn each_region_points_at_its_text() {
        let doc = block_of(&[
            ("前一句。", Marks::default()), ("加粗这一句！", bold()), ("后面普通。", Marks::default()),
        ]);
        let out = marked_regions(&doc);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].block, doc.blocks[0].id);
        assert_eq!(&doc.blocks[0].text.text[out[0].range.clone()], "加粗这一句！");
        assert_eq!(out[0].range.start, "前一句。".len());
    }

    /// The same words in two paragraphs are two excerpts: each points at its own
    /// place in the note, so the panel must not merge them.
    #[test]
    fn identical_paragraphs_stay_separate() {
        let doc = doc_with(&[("重复。", bold()), ("重复。", bold())]);
        let out = marked_regions(&doc);
        assert_eq!(out.len(), 2);
        assert_ne!(out[0].block, out[1].block);
    }
}
