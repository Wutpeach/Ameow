use super::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};
use unicode_segmentation::UnicodeSegmentation;

pub const OBJECT: char = '￼';
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn new_id() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("OS random source");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn valid_asset(id: &str) -> bool {
    let Some((hash, ext)) = id.split_once('.') else {
        return false;
    };
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && matches!(ext, "png" | "jpg" | "gif" | "webp")
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marks {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}
pub fn validate_link(link: &str) -> Result<()> {
    if link.chars().any(char::is_control) {
        return Err("链接不能包含换行 / Links cannot contain line breaks".into());
    }
    let url = url::Url::parse(link).map_err(|_| "请输入完整链接 / Enter a complete URL")?;
    if !matches!(url.scheme(), "https" | "http" | "mailto") || link.len() > 8192 {
        return Err("不支持此链接 / Unsupported link".into());
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Inline {
    Text {
        text: String,
        #[serde(default)]
        marks: Marks,
    },
    Image {
        asset: String,
        #[serde(default)]
        alt: String,
    },
}
impl Inline {
    pub fn len(&self) -> usize {
        match self {
            Self::Text { text, .. } => text.len(),
            Self::Image { .. } => OBJECT.len_utf8(),
        }
    }
    fn slice(&self, range: Range<usize>) -> Option<Self> {
        if range.is_empty() {
            return None;
        }
        match self {
            Self::Text { text, marks } => Some(Self::Text {
                text: text[range].into(),
                marks: marks.clone(),
            }),
            Self::Image { .. } => Some(self.clone()),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BlockKind {
    #[default]
    Paragraph,
    Heading {
        level: u8,
    },
    ListItem {
        style: ListStyle,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ListStyle {
    Unordered,
    Ordered,
    Task { checked: bool },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub id: u64,
    pub kind: BlockKind,
    pub content: Vec<Inline>,
}
impl Block {
    pub fn len(&self) -> usize {
        self.content.iter().map(Inline::len).sum()
    }
    fn slice(&self, range: Range<usize>) -> Vec<Inline> {
        let mut offset = 0;
        let mut result = Vec::new();
        for inline in &self.content {
            let end = offset + inline.len();
            let start = range.start.max(offset);
            let stop = range.end.min(end);
            if start < stop {
                if let Some(value) = inline.slice(start - offset..stop - offset) {
                    result.push(value);
                }
            }
            offset = end;
        }
        result
    }
    fn normalize(&mut self) {
        let mut merged: Vec<Inline> = Vec::new();
        for inline in std::mem::take(&mut self.content) {
            if let Inline::Text { text, marks } = &inline {
                if text.is_empty() {
                    continue;
                }
                if let Some(Inline::Text {
                    text: last,
                    marks: old,
                }) = merged.last_mut()
                {
                    if old == marks {
                        last.push_str(text);
                        continue;
                    }
                }
            }
            merged.push(inline);
        }
        self.content = merged;
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub next_id: u64,
    pub blocks: Vec<Arc<Block>>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            next_id: 2,
            blocks: vec![Arc::new(Block {
                id: 1,
                kind: BlockKind::Paragraph,
                content: Vec::new(),
            })],
        }
    }
}
impl Document {
    fn marks_at(&self, byte: usize, prefer_left: bool) -> Marks {
        let (index, local) = self.locate(byte);
        let block = &self.blocks[index];
        let mut offset = 0;
        let mut previous = Marks::default();
        for inline in &block.content {
            let end = offset + inline.len();
            if let Inline::Text { marks, .. } = inline {
                if local < end && (local > offset || !prefer_left || offset == 0) {
                    return marks.clone();
                }
                if local == offset && prefer_left && offset > 0 {
                    return previous;
                }
                previous = marks.clone();
            }
            if local < end {
                return previous;
            }
            offset = end;
        }
        previous
    }
    pub fn fragment(&self, range: Range<usize>) -> Result<Self> {
        self.boundary(range.start)?;
        self.boundary(range.end)?;
        if range.start > range.end {
            return Err("Invalid selection".into());
        }
        let (a, local_a) = self.locate(range.start);
        let (b, local_b) = self.locate(range.end);
        let mut blocks = Vec::new();
        for i in a..=b {
            let original = &self.blocks[i];
            let content = original.slice(
                if i == a { local_a } else { 0 }..if i == b { local_b } else { original.len() },
            );
            blocks.push(Arc::new(Block {
                id: (blocks.len() + 1) as u64,
                kind: original.kind.clone(),
                content,
            }));
        }
        Ok(Self {
            next_id: blocks.len() as u64 + 1,
            blocks,
        })
    }
    pub fn plain(&self) -> String {
        self.blocks
            .iter()
            .map(|b| {
                b.content
                    .iter()
                    .map(|i| match i {
                        Inline::Text { text, .. } => text.clone(),
                        Inline::Image { .. } => OBJECT.to_string(),
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn byte_len(&self) -> usize {
        self.blocks.iter().map(|b| b.len()).sum::<usize>() + self.blocks.len().saturating_sub(1)
    }
    pub fn leaves(&self) -> Vec<(Arc<Block>, usize)> {
        let mut offset = 0;
        self.blocks
            .iter()
            .map(|b| {
                let base = offset;
                offset += b.len() + 1;
                (b.clone(), base)
            })
            .collect()
    }
    pub fn title(&self) -> String {
        self.plain()
            .lines()
            .map(|s| s.replace(OBJECT, ""))
            .map(|s| s.trim().to_owned())
            .find(|s| !s.is_empty())
            .map(|s| s.graphemes(true).take(100).collect())
            .unwrap_or_default()
    }
    pub fn assets(&self) -> HashSet<String> {
        self.blocks
            .iter()
            .flat_map(|b| &b.content)
            .filter_map(|i| {
                if let Inline::Image { asset, .. } = i {
                    Some(asset.clone())
                } else {
                    None
                }
            })
            .collect()
    }
    pub fn validate(&self) -> Result<()> {
        if self.blocks.is_empty()
            || self.blocks.len() > 100_000
            || self.byte_len() > 8 * 1024 * 1024
        {
            return Err("笔记正文无效或过大 / Invalid or oversized note".into());
        }
        let mut ids = HashSet::new();
        for b in &self.blocks {
            if b.id == 0 || b.id >= self.next_id || !ids.insert(b.id) {
                return Err("Invalid block identity".into());
            }
            if matches!(b.kind, BlockKind::Heading { level } if !(1..=3).contains(&level)) {
                return Err("Invalid heading".into());
            }
            for i in &b.content {
                match i {
                    Inline::Text { text, marks } => {
                        if text.contains(['\r', '\n', OBJECT]) {
                            return Err("Invalid text run".into());
                        }
                        if let Some(link) = &marks.link {
                            validate_link(link)?;
                        }
                    }
                    Inline::Image { asset, alt } => {
                        if !valid_asset(asset) || alt.len() > 8192 {
                            return Err("Invalid image identity".into());
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn boundary(&self, byte: usize) -> Result<()> {
        if self.plain().is_char_boundary(byte) && byte <= self.byte_len() {
            Ok(())
        } else {
            Err("Range splits Unicode".into())
        }
    }
    fn locate(&self, byte: usize) -> (usize, usize) {
        let mut base = 0;
        for (i, b) in self.blocks.iter().enumerate() {
            if byte <= base + b.len() {
                return (i, byte - base);
            }
            base += b.len() + 1;
        }
        let i = self.blocks.len() - 1;
        (i, self.blocks[i].len())
    }
    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        marks: &Marks,
        image: Option<Inline>,
    ) -> Result<usize> {
        self.boundary(range.start)?;
        self.boundary(range.end)?;
        if range.start > range.end || text.contains(OBJECT) {
            return Err("Invalid replacement".into());
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.byte_len().saturating_sub(range.len())
            + text.len()
            + image.as_ref().map_or(0, Inline::len)
            > 8 * 1024 * 1024
        {
            return Err("笔记过大 / Note is too large".into());
        }
        let (a, local_a) = self.locate(range.start);
        let (b, local_b) = self.locate(range.end);
        let first = &self.blocks[a];
        let mut prefix = first.slice(0..local_a);
        let suffix = self.blocks[b].slice(local_b..self.blocks[b].len());
        let kind = first.kind.clone();
        let id = first.id;
        let mut added = Vec::new();
        let lines: Vec<_> = text.split('\n').collect();
        for (i, line) in lines.iter().enumerate() {
            let bid = if i == 0 {
                id
            } else {
                let id = self.next_id;
                self.next_id += 1;
                id
            };
            let mut content = if i == 0 {
                std::mem::take(&mut prefix)
            } else {
                Vec::new()
            };
            if !line.is_empty() {
                content.push(Inline::Text {
                    text: (*line).into(),
                    marks: marks.clone(),
                });
            }
            if i + 1 == lines.len() {
                if let Some(image) = image.clone() {
                    content.push(image);
                }
                content.extend(suffix.clone());
            }
            let mut block = Block {
                id: bid,
                kind: if i == 0 || matches!(kind, BlockKind::ListItem { .. }) {
                    kind.clone()
                } else {
                    BlockKind::Paragraph
                },
                content,
            };
            block.normalize();
            added.push(Arc::new(block));
        }
        self.blocks.splice(a..=b, added);
        Ok(range.start + text.len() + image.as_ref().map_or(0, Inline::len))
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}
impl Selection {
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub doc: Document,
    pub selection: Selection,
    pub typing_marks: Marks,
}
impl Snapshot {
    pub fn validate(&self) -> Result<()> {
        self.doc.validate()?;
        self.doc.boundary(self.selection.anchor)?;
        self.doc.boundary(self.selection.head)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub schema_version: u32,
    pub note_id: String,
    pub revision: u64,
    pub created_at: u64,
    pub modified_at: u64,
    pub deleted_at: Option<u64>,
    #[serde(default)]
    pub pinned: bool,
    pub snapshot: Snapshot,
    pub scroll: f32,
}
impl Envelope {
    pub fn blank() -> Self {
        let at = now();
        Self {
            schema_version: 1,
            note_id: new_id(),
            revision: 0,
            created_at: at,
            modified_at: at,
            deleted_at: None,
            pinned: false,
            snapshot: Snapshot::default(),
            scroll: 0.,
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != 1 || !valid_id(&self.note_id) || !self.scroll.is_finite() {
            return Err(
                "不支持或损坏的笔记，原文件已保留 / Unsupported or damaged note; original retained"
                    .into(),
            );
        }
        self.snapshot.validate()
    }
}
#[derive(Clone, Debug)]
struct Bookmark {
    selection: Selection,
    end_before_input: bool,
}
#[derive(Clone, Debug)]
struct Composition {
    before: Snapshot,
    marked: Range<usize>,
    original_range: Range<usize>,
    bookmarks: HashMap<u64, Bookmark>,
}
#[derive(Clone, Debug)]
struct Change {
    edits: Vec<(Range<usize>, usize)>,
    before: HashMap<u64, Bookmark>,
    after: HashMap<u64, Bookmark>,
}
impl Change {
    fn new(range: Range<usize>, inserted: usize) -> Self {
        Self {
            edits: vec![(range, inserted)],
            before: HashMap::new(),
            after: HashMap::new(),
        }
    }
    fn position(&self, mut p: usize) -> usize {
        for (range, inserted) in &self.edits {
            p = if p < range.start {
                p
            } else if p > range.end {
                p - range.len() + inserted
            } else {
                range.start + inserted
            };
        }
        p
    }
    fn selection(&self, s: &Selection) -> Selection {
        Selection {
            anchor: self.position(s.anchor),
            head: self.position(s.head),
        }
    }
    fn bookmark(&self, bookmark: &Bookmark) -> Bookmark {
        if !bookmark.end_before_input {
            return Bookmark {
                selection: self.selection(&bookmark.selection),
                end_before_input: false,
            };
        }
        let mut selection = bookmark.selection.clone();
        for (range, inserted) in &self.edits {
            let map = |position: usize, before: bool| {
                if position < range.start || (before && position == range.start) {
                    position
                } else if position > range.end {
                    position - range.len() + inserted
                } else {
                    range.start + inserted
                }
            };
            let anchor = map(selection.anchor, selection.anchor >= selection.head);
            let head = map(selection.head, selection.head >= selection.anchor);
            selection = Selection { anchor, head };
        }
        Bookmark {
            selection,
            end_before_input: true,
        }
    }
    fn inverse(&self) -> Self {
        Self {
            edits: self
                .edits
                .iter()
                .rev()
                .map(|(range, inserted)| (range.start..range.start + inserted, range.len()))
                .collect(),
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    Bold,
    Italic,
}
#[derive(Clone, Debug)]
pub enum FormatCommand {
    Toggle(Mark),
    Block(BlockKind),
    Link(Option<String>),
}
#[derive(Clone, Debug)]
struct InputRuleRestore {
    generation: u64,
    range: Range<usize>,
    opening: String,
    closing: String,
    content_marks: Vec<(Range<usize>, Marks)>,
    kind: BlockKind,
    marks: Marks,
}
struct InputRule {
    range: Range<usize>,
    body: Range<usize>,
    command: FormatCommand,
}
#[derive(Clone, Debug)]
pub struct Editor {
    locked: bool,
    pub state: Snapshot,
    pub revision: u64,
    pub generation: u64,
    pub modified_at: u64,
    composition: Option<Composition>,
    undo: Vec<(Arc<Snapshot>, Arc<Snapshot>, Option<Change>)>,
    redo: Vec<(Arc<Snapshot>, Arc<Snapshot>, Option<Change>)>,
    bookmarks: HashMap<u64, Bookmark>,
    next_bookmark: u64,
    pending_change: Option<Change>,
    input_rule: Option<InputRuleRestore>,
}
impl Editor {
    pub fn insert_fragment(&mut self, fragment: &Document) -> Result<()> {
        self.writable()?;
        self.ready()?;
        fragment.validate()?;
        let before = self.state.clone();
        let range = self.state.selection.range();
        if self.state.doc.byte_len().saturating_sub(range.len()) + fragment.byte_len()
            > 8 * 1024 * 1024
        {
            return Err("Note is too large".into());
        }
        let (a, local_a) = self.state.doc.locate(range.start);
        let (b, local_b) = self.state.doc.locate(range.end);
        let old = &self.state.doc.blocks[a];
        let id = old.id;
        let kind = old.kind.clone();
        let prefix = old.slice(0..local_a);
        let suffix = self.state.doc.blocks[b].slice(local_b..self.state.doc.blocks[b].len());
        let mut inserted = Vec::new();
        for (i, block) in fragment.blocks.iter().enumerate() {
            let mut block = (**block).clone();
            if i == 0 {
                block.id = id;
                let mut content = prefix.clone();
                content.extend(block.content);
                block.content = content;
                if local_a != 0 {
                    block.kind = kind.clone();
                }
            } else {
                block.id = self.state.doc.next_id;
                self.state.doc.next_id += 1;
            }
            if i + 1 == fragment.blocks.len() {
                block.content.extend(suffix.clone());
            }
            block.normalize();
            inserted.push(Arc::new(block));
        }
        self.state.doc.blocks.splice(a..=b, inserted);
        let head = range.start + fragment.byte_len();
        self.apply_change(Change::new(range, fragment.byte_len()));
        self.state.selection = Selection { anchor: head, head };
        self.commit(before);
        Ok(())
    }
    pub fn new(note: &Envelope) -> Result<Self> {
        note.validate()?;
        Ok(Self {
            locked: false,
            state: note.snapshot.clone(),
            revision: note.revision,
            generation: 0,
            modified_at: note.modified_at,
            composition: None,
            undo: Vec::new(),
            redo: Vec::new(),
            bookmarks: HashMap::new(),
            next_bookmark: 1,
            pending_change: None,
            input_rule: None,
        })
    }
    pub fn composing(&self) -> bool {
        self.composition.is_some()
    }
    pub fn committed_document(&self) -> &Document {
        self.composition.as_ref().map_or(&self.state.doc, |c| &c.before.doc)
    }
    pub fn committed_bookmark(&self, id: u64) -> Option<Selection> {
        let bookmarks = self.composition.as_ref().map_or(&self.bookmarks, |c| &c.bookmarks);
        bookmarks.get(&id).map(|bookmark| bookmark.selection.clone())
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.composition.as_ref().map(|c| c.marked.clone())
    }
    pub fn history_len(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
    pub fn ready(&self) -> Result<()> {
        if self.composing() {
            Err("请先完成输入法组合 / Finish composition first".into())
        } else {
            Ok(())
        }
    }
    pub fn is_locked(&self) -> bool {
        self.locked
    }
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }
    fn writable(&self) -> Result<()> {
        if self.locked {
            Err("Notes 正在完成退出 / Notes is finishing exit".into())
        } else {
            Ok(())
        }
    }
    fn commit(&mut self, before: Snapshot) {
        let change = self.pending_change.take();
        if before != self.state {
            self.revision += 1;
            if before.doc != self.state.doc || before.typing_marks != self.state.typing_marks {
                if before.doc != self.state.doc {
                    self.modified_at = now();
                }
                self.undo
                    .push((Arc::new(before), Arc::new(self.state.clone()), change));
                self.redo.clear();
                if self.undo.len() > 160 {
                    self.undo.remove(0);
                }
                while self.undo.len() > 1
                    && self
                        .undo
                        .iter()
                        .map(|(a, b, _)| a.doc.byte_len() + b.doc.byte_len())
                        .sum::<usize>()
                        > 32 * 1024 * 1024
                {
                    self.undo.remove(0);
                }
            }
        }
        self.generation += 1;
    }
    pub fn select(&mut self, anchor: usize, head: usize) -> Result<()> {
        self.writable()?;
        self.ready()?;
        self.state.doc.boundary(anchor)?;
        self.state.doc.boundary(head)?;
        if self.state.selection != (Selection { anchor, head }) {
            self.state.selection = Selection { anchor, head };
            self.state.typing_marks = self.state.doc.marks_at(anchor.min(head), anchor == head);
            self.revision += 1;
            self.generation += 1;
        }
        Ok(())
    }
    fn replace_range(
        &mut self,
        range: Range<usize>,
        text: &str,
        image: Option<Inline>,
    ) -> Result<()> {
        let head = self
            .state
            .doc
            .replace(range.clone(), text, &self.state.typing_marks, image)?;
        self.apply_change(Change::new(range.clone(), head - range.start));
        self.state.selection = Selection { anchor: head, head };
        Ok(())
    }
    pub fn replace(&mut self, text: &str) -> Result<()> {
        self.writable()?;
        self.ready()?;
        let before = self.state.clone();
        self.replace_text_range(self.state.selection.range(), text)?;
        self.commit(before);
        Ok(())
    }
    pub fn delete(&mut self, backward: bool) -> Result<()> {
        self.writable()?;
        self.ready()?;
        if backward {
            if let Some(rule) = self
                .input_rule
                .take()
                .filter(|r| r.generation == self.generation)
            {
                let before = self.state.clone();
                self.state.typing_marks = rule.marks.clone();
                self.replace_range(rule.range.end..rule.range.end, &rule.closing, None)?;
                self.replace_range(rule.range.start..rule.range.start, &rule.opening, None)?;
                let base = rule.range.start + rule.opening.len();
                for (range, marks) in rule.content_marks {
                    self.state.selection = Selection {
                        anchor: base + range.start,
                        head: base + range.end,
                    };
                    self.format_content(|m| *m = marks.clone());
                }
                let head = rule.range.end + rule.opening.len() + rule.closing.len();
                self.state.selection = Selection { anchor: head, head };
                let (index, _) = self.state.doc.locate(rule.range.start);
                Arc::make_mut(&mut self.state.doc.blocks[index]).kind = rule.kind;
                self.state.typing_marks = rule.marks;
                self.commit(before);
                return Ok(());
            }
        }
        let before = self.state.clone();
        let s = &self.state.selection;
        let range = if s.anchor == s.head {
            if backward {
                self.previous(s.head)..s.head
            } else {
                s.head..self.next(s.head)
            }
        } else {
            s.range()
        };
        self.replace_text_range(range, "")?;
        self.commit(before);
        Ok(())
    }
    fn replace_text_range(&mut self, range: Range<usize>, text: &str) -> Result<()> {
        let clears_note = text.is_empty() && !range.is_empty()
            && range.start == 0 && range.end == self.state.doc.byte_len();
        self.replace_range(range, text, None)?;
        if clears_note {
            self.state.typing_marks = Marks::default();
        }
        Ok(())
    }
    pub fn insert_image(&mut self, asset: String, alt: String) -> Result<()> {
        self.writable()?;
        self.ready()?;
        if !valid_asset(&asset) {
            return Err("Invalid asset".into());
        }
        let before = self.state.clone();
        self.replace_range(
            self.state.selection.range(),
            "",
            Some(Inline::Image { asset, alt }),
        )?;
        self.commit(before);
        Ok(())
    }
    fn format_content(&mut self, mut f: impl FnMut(&mut Marks)) {
        let range = self.state.selection.range();
        if range.is_empty() {
            f(&mut self.state.typing_marks);
        } else {
            f(&mut self.state.typing_marks);
            for (i, (block, base)) in self.state.doc.leaves().into_iter().enumerate() {
                let a = range.start.max(base);
                let b = range.end.min(base + block.len());
                if a >= b {
                    continue;
                }
                let mut content = block.slice(0..a - base);
                let mut middle = block.slice(a - base..b - base);
                for inline in &mut middle {
                    if let Inline::Text { marks, .. } = inline {
                        f(marks);
                    }
                }
                content.extend(middle);
                content.extend(block.slice(b - base..block.len()));
                let target = Arc::make_mut(&mut self.state.doc.blocks[i]);
                target.content = content;
                target.normalize();
            }
        }
    }
    fn toggle_content(&mut self, mark: Mark) {
        let range = self.state.selection.range();
        let flag = |m: &Marks| match mark {
            Mark::Bold => m.bold,
            Mark::Italic => m.italic,
        };
        let enabled = if range.is_empty() {
            !flag(&self.state.typing_marks)
        } else {
            !self
                .state
                .doc
                .leaves()
                .iter()
                .flat_map(|(b, base)| {
                    b.slice(
                        range.start.saturating_sub(*base).min(b.len())
                            ..range.end.saturating_sub(*base).min(b.len()),
                    )
                })
                .filter_map(|i| {
                    if let Inline::Text { marks, .. } = i {
                        Some(flag(&marks))
                    } else {
                        None
                    }
                })
                .all(|x| x)
        };
        self.format_content(|m| match mark {
            Mark::Bold => m.bold = enabled,
            Mark::Italic => m.italic = enabled,
        })
    }
    fn block_content(&mut self, kind: BlockKind) {
        let range = self.state.selection.range();
        let (a, _) = self.state.doc.locate(range.start);
        let (mut b, local) = self.state.doc.locate(range.end);
        if !range.is_empty() && local == 0 && b > a {
            b -= 1;
        }
        for block in &mut self.state.doc.blocks[a..=b] {
            Arc::make_mut(block).kind = kind.clone();
        }
    }
    pub fn toggle(&mut self, mark: Mark) -> Result<()> {
        self.command(FormatCommand::Toggle(mark))
    }
    pub fn link(&mut self, link: Option<String>) -> Result<()> {
        self.command(FormatCommand::Link(link))
    }
    pub fn block_kind(&mut self, kind: BlockKind) -> Result<()> {
        self.command(FormatCommand::Block(kind))
    }
    fn apply_command(&mut self, command: FormatCommand) {
        match command {
            FormatCommand::Toggle(mark) => self.toggle_content(mark),
            FormatCommand::Block(kind) => self.block_content(kind),
            FormatCommand::Link(link) => self.format_content(|m| m.link = link.clone()),
        }
    }
    pub fn command(&mut self, command: FormatCommand) -> Result<()> {
        self.writable()?;
        self.ready()?;
        if let FormatCommand::Link(Some(link)) = &command {
            validate_link(link)?;
        }
        let before = self.state.clone();
        self.apply_command(command);
        self.commit(before);
        Ok(())
    }
    pub fn command_replacing(&mut self, range: Range<usize>, command: FormatCommand) -> Result<()> {
        self.writable()?;
        self.ready()?;
        self.state.doc.boundary(range.start)?;
        self.state.doc.boundary(range.end)?;
        if range.start > range.end {
            return Err("Invalid command range".into());
        }
        if let FormatCommand::Link(Some(link)) = &command {
            validate_link(link)?;
        }
        let before = self.state.clone();
        self.replace_range(range, "", None)?;
        self.apply_command(command);
        self.commit(before);
        Ok(())
    }
    pub fn toggle_task(&mut self, id: u64) -> Result<()> {
        self.writable()?;
        self.ready()?;
        let before = self.state.clone();
        if let Some(b) = self.state.doc.blocks.iter_mut().find(|b| b.id == id) {
            if let BlockKind::ListItem {
                style: ListStyle::Task { checked },
            } = &mut Arc::make_mut(b).kind
            {
                *checked = !*checked;
            }
        }
        self.commit(before);
        Ok(())
    }
    pub fn undo(&mut self) -> Result<()> {
        self.writable()?;
        self.ready()?;
        if let Some((a, b, change)) = self.undo.pop() {
            if let Some(change) = &change {
                self.restore_bookmarks(&change.inverse());
            }
            self.state = (*a).clone();
            self.redo.push((a, b, change));
            self.revision += 1;
            self.generation += 1;
            self.modified_at = now();
        }
        Ok(())
    }
    pub fn redo(&mut self) -> Result<()> {
        self.writable()?;
        self.ready()?;
        if let Some((a, b, change)) = self.redo.pop() {
            if let Some(change) = &change {
                self.restore_bookmarks(change);
            }
            self.state = (*b).clone();
            self.undo.push((a, b, change));
            self.revision += 1;
            self.generation += 1;
            self.modified_at = now();
        }
        Ok(())
    }
    pub fn previous(&self, byte: usize) -> usize {
        self.state
            .doc
            .plain()
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < byte).then_some(i))
            .unwrap_or(0)
    }
    pub fn next(&self, byte: usize) -> usize {
        let s = self.state.doc.plain();
        s.grapheme_indices(true)
            .find_map(|(i, _)| (i > byte).then_some(i))
            .unwrap_or(s.len())
    }
    pub fn native_select(&mut self, range16: Range<usize>) -> Result<()> {
        let range = from_utf16(&self.state.doc.plain(), range16)?;
        let old = &self.state.selection;
        let reversed = if range == old.range() {
            old.reversed()
        } else {
            range.start != old.range().start && range.end == old.range().end
        };
        let (anchor, head) = if reversed {
            (range.end, range.start)
        } else {
            (range.start, range.end)
        };
        if self.composing() {
            self.state.selection = Selection { anchor, head };
            self.generation += 1;
            Ok(())
        } else {
            self.select(anchor, head)
        }
    }
    pub fn native_mark(
        &mut self,
        range16: Option<Range<usize>>,
        text: &str,
        selected16: Option<Range<usize>>,
    ) -> Result<()> {
        self.writable()?;
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = normalized.as_str();
        let local = selected16.map(|r| from_utf16(text, r)).transpose()?;
        let range = range16
            .map(|r| from_utf16(&self.state.doc.plain(), r))
            .transpose()?
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.state.selection.range());
        if text.is_empty() {
            self.cancel_composition();
            return Ok(());
        }
        let before = self.state.clone();
        let bookmarks = self.bookmarks.clone();
        self.replace_range(range.clone(), text, None)?;
        let marked = range.start..range.start + text.len();
        if let Some(local) = local {
            self.state.selection = Selection {
                anchor: range.start + local.start,
                head: range.start + local.end,
            };
        }
        if let Some(c) = &mut self.composition {
            c.marked = marked;
        } else {
            self.composition = Some(Composition {
                before,
                marked,
                original_range: range,
                bookmarks,
            });
        }
        self.generation += 1;
        self.pending_change = None;
        Ok(())
    }
    pub fn native_commit(&mut self, range16: Option<Range<usize>>, text: &str) -> Result<()> {
        self.writable()?;
        if text.is_empty() && self.composing() {
            self.cancel_composition();
            return Ok(());
        }
        let range = range16
            .map(|r| from_utf16(&self.state.doc.plain(), r))
            .transpose()?
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.state.selection.range());
        let before = self
            .composition
            .as_ref()
            .map(|c| c.before.clone())
            .unwrap_or_else(|| self.state.clone());
        self.replace_text_range(range, text)?;
        if let Some(c) = &self.composition {
            self.pending_change = Some(Change {
                edits: vec![(
                    c.original_range.clone(),
                    self.state.doc.byte_len() + c.original_range.len() - c.before.doc.byte_len(),
                )],
                before: c.bookmarks.clone(),
                after: self.bookmarks.clone(),
            });
        }
        self.composition = None;
        let restore = if !text.is_empty()
            && !text.contains(['\n', '\r'])
            && before.selection.range().is_empty()
        {
            self.apply_input_rule()
        } else {
            None
        };
        self.commit(before);
        self.input_rule = restore.map(|mut rule| {
            rule.generation = self.generation;
            rule
        });
        Ok(())
    }
    fn apply_input_rule(&mut self) -> Option<InputRuleRestore> {
        let head = self.state.selection.head;
        let (index, local) = self.state.doc.locate(head);
        let block = &self.state.doc.blocks[index];
        let kind = block.kind.clone();
        let base = head - local;
        let plain = self.state.doc.plain();
        let prefix = &plain[base..head];
        let rule = input_rule(prefix, base, &kind)?;
        let opening = plain[rule.range.start..rule.body.start].to_string();
        let closing = plain[rule.body.end..rule.range.end].to_string();
        let mut at = 0;
        let content_marks = block
            .slice(rule.body.start - base..rule.body.end - base)
            .into_iter()
            .filter_map(|inline| {
                let len = inline.len();
                let range = at..at + len;
                at += len;
                match inline {
                    Inline::Text { marks, .. } => Some((range, marks)),
                    _ => None,
                }
            })
            .collect();
        let marks = self.state.typing_marks.clone();
        self.replace_range(rule.body.end..rule.range.end, "", None)
            .ok()?;
        self.replace_range(rule.range.start..rule.body.start, "", None)
            .ok()?;
        let new_head = rule.range.start + rule.body.len();
        self.state.selection = Selection {
            anchor: rule.range.start,
            head: new_head,
        };
        match rule.command {
            FormatCommand::Toggle(Mark::Bold) => self.format_content(|m| m.bold = true),
            FormatCommand::Toggle(Mark::Italic) => self.format_content(|m| m.italic = true),
            command => self.apply_command(command),
        }
        self.state.selection = Selection {
            anchor: new_head,
            head: new_head,
        };
        self.state.typing_marks = marks.clone();
        Some(InputRuleRestore {
            generation: 0,
            range: rule.range.start..new_head,
            opening,
            closing,
            content_marks,
            kind,
            marks,
        })
    }
    pub fn unmark(&mut self) {
        if let Some(c) = self.composition.take() {
            self.pending_change = Some(Change {
                edits: vec![(
                    c.original_range.clone(),
                    self.state.doc.byte_len() + c.original_range.len() - c.before.doc.byte_len(),
                )],
                before: c.bookmarks.clone(),
                after: self.bookmarks.clone(),
            });
            let restore = if c.before.selection.range().is_empty() {
                self.apply_input_rule()
            } else {
                None
            };
            self.commit(c.before);
            self.input_rule = restore.map(|mut rule| {
                rule.generation = self.generation;
                rule
            });
        }
    }
    pub fn cancel_composition(&mut self) {
        if let Some(c) = self.composition.take() {
            self.state = c.before;
            self.bookmarks = c.bookmarks;
            self.pending_change = None;
            self.generation += 1;
        }
    }
    fn rebase_bookmarks(&mut self, change: &Change) {
        for target in self.bookmarks.values_mut() {
            *target = change.bookmark(target);
        }
    }
    fn restore_bookmarks(&mut self, change: &Change) {
        for (id, target) in &mut self.bookmarks {
            *target = change
                .after
                .get(id)
                .cloned()
                .unwrap_or_else(|| change.bookmark(target));
        }
    }
    fn apply_change(&mut self, mut change: Change) {
        change.before = self.bookmarks.clone();
        self.rebase_bookmarks(&change);
        change.after = self.bookmarks.clone();
        if let Some(pending) = &mut self.pending_change {
            pending.edits.extend(change.edits);
            pending.after = change.after;
        } else {
            self.pending_change = Some(change);
        }
    }
    pub fn bookmark(&mut self) -> u64 {
        self.bookmark_selection(self.state.selection.clone())
    }
    pub fn bookmark_selection(&mut self, selection: Selection) -> u64 {
        let id = self.next_bookmark;
        self.next_bookmark += 1;
        self.bookmarks.insert(
            id,
            Bookmark {
                selection,
                end_before_input: false,
            },
        );
        id
    }
    pub fn bookmarked(&self, id: u64) -> Option<&Selection> {
        self.bookmarks.get(&id).map(|b| &b.selection)
    }
    pub fn pin_bookmark_range(&mut self, id: u64) {
        if let Some(bookmark) = self.bookmarks.get_mut(&id) {
            bookmark.end_before_input = true;
        }
    }
    pub fn forget_bookmark(&mut self, id: u64) {
        self.bookmarks.remove(&id);
    }
    pub fn insert_at_bookmark(&mut self, id: u64, fragment: &Document) -> Result<()> {
        self.writable()?;
        self.ready()?;
        let target = self
            .bookmarks
            .remove(&id)
            .ok_or("Image insertion target expired")?
            .selection;
        let selection = self.state.selection.clone();
        let mut fragment = fragment.clone();
        if fragment.blocks.len() == 1
            && fragment.blocks[0].kind == BlockKind::Paragraph
            && fragment.blocks[0]
                .content
                .iter()
                .all(|i| matches!(i, Inline::Image { .. }))
        {
            let (index, _) = self.state.doc.locate(target.range().start);
            Arc::make_mut(&mut fragment.blocks[0]).kind = self.state.doc.blocks[index].kind.clone();
        }
        self.state.selection = target.clone();
        let revision = self.revision;
        let result = self.insert_fragment(&fragment);
        if result.is_err() {
            self.state.selection = selection;
            return result;
        }
        if self.revision != revision {
            if let Some((a, b, change)) = self.undo.last_mut() {
                Arc::make_mut(a).selection = selection.clone();
                if selection != target {
                    let restored = change
                        .as_ref()
                        .map_or(selection.clone(), |c| c.selection(&selection));
                    self.state.selection = restored.clone();
                    Arc::make_mut(b).selection = restored;
                }
            }
        }
        Ok(())
    }
}
fn input_rule(prefix: &str, base: usize, kind: &BlockKind) -> Option<InputRule> {
    if *kind == BlockKind::Paragraph {
        let block = match prefix {
            "# " => Some(BlockKind::Heading { level: 1 }),
            "## " => Some(BlockKind::Heading { level: 2 }),
            "### " => Some(BlockKind::Heading { level: 3 }),
            "- " => Some(BlockKind::ListItem {
                style: ListStyle::Unordered,
            }),
            "1. " => Some(BlockKind::ListItem {
                style: ListStyle::Ordered,
            }),
            "[] " | "[ ] " | "- [ ] " => Some(BlockKind::ListItem {
                style: ListStyle::Task { checked: false },
            }),
            "[x] " | "[X] " | "- [x] " | "- [X] " => Some(BlockKind::ListItem {
                style: ListStyle::Task { checked: true },
            }),
            _ => None,
        };
        if let Some(kind) = block {
            return Some(InputRule {
                range: base..base + prefix.len(),
                body: base + prefix.len()..base + prefix.len(),
                command: FormatCommand::Block(kind),
            });
        }
    }
    if matches!(
        kind,
        BlockKind::ListItem {
            style: ListStyle::Unordered
        }
    ) {
        let checked = match prefix {
            "[] " | "[ ] " => Some(false),
            "[x] " | "[X] " => Some(true),
            _ => None,
        };
        if let Some(checked) = checked {
            return Some(InputRule {
                range: base..base + prefix.len(),
                body: base + prefix.len()..base + prefix.len(),
                command: FormatCommand::Block(BlockKind::ListItem {
                    style: ListStyle::Task { checked },
                }),
            });
        }
    }
    let escaped = |at: usize| {
        prefix[..at]
            .chars()
            .rev()
            .take_while(|c| *c == '\\')
            .count()
            % 2
            != 0
    };
    for (delimiter, mark) in [("**", Mark::Bold), ("*", Mark::Italic)] {
        if let Some(body) = prefix.strip_suffix(delimiter) {
            let close = body.len();
            if escaped(close) {
                continue;
            }
            if let Some(start) = body.rfind(delimiter) {
                let text = &body[start + delimiter.len()..];
                if text.is_empty()
                    || text.trim() != text
                    || text.contains(['*', OBJECT])
                    || escaped(start)
                    || prefix[..start]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c == '*' || c.is_alphanumeric())
                {
                    continue;
                }
                return Some(InputRule {
                    range: base + start..base + prefix.len(),
                    body: base + start + delimiter.len()..base + prefix.len() - delimiter.len(),
                    command: FormatCommand::Toggle(mark),
                });
            }
        }
    }
    if let Some(body) = prefix.strip_suffix(')') {
        if let Some(middle) = body.rfind("](") {
            let url = &body[middle + 2..];
            let mut depth = 0usize;
            let balanced = url.chars().all(|c| match c {
                '(' => {
                    depth += 1;
                    true
                }
                ')' if depth > 0 => {
                    depth -= 1;
                    true
                }
                ')' => false,
                _ => true,
            }) && depth == 0;
            if balanced && validate_link(url).is_ok() {
                if let Some(start) = body[..middle].rfind('[') {
                    let text = &body[start + 1..middle];
                    if !text.is_empty() && !text.contains(['[', ']', OBJECT]) && !escaped(start) {
                        return Some(InputRule {
                            range: base + start..base + prefix.len(),
                            body: base + start + 1..base + middle,
                            command: FormatCommand::Link(Some(url.into())),
                        });
                    }
                }
            }
        }
    }
    None
}
pub fn to_utf16(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}
pub fn from_utf16(text: &str, range: Range<usize>) -> Result<Range<usize>> {
    fn offset(s: &str, wanted: usize) -> usize {
        let mut units = 0;
        for (byte, ch) in s.char_indices() {
            if units >= wanted {
                return byte;
            }
            units += ch.len_utf16();
        }
        s.len()
    }
    if range.start > range.end {
        return Err("Reversed platform range".into());
    }
    Ok(offset(text, range.start)..offset(text, range.end))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn type_native(e: &mut Editor, text: &str) {
        for ch in text.chars() {
            e.native_commit(None, &ch.to_string()).unwrap();
        }
    }
    #[test]
    fn markdown_blocks_restore_literal_and_share_one_history_step() {
        for (literal, kind) in [
            ("# ", BlockKind::Heading { level: 1 }),
            ("## ", BlockKind::Heading { level: 2 }),
            ("### ", BlockKind::Heading { level: 3 }),
            (
                "- ",
                BlockKind::ListItem {
                    style: ListStyle::Unordered,
                },
            ),
            (
                "1. ",
                BlockKind::ListItem {
                    style: ListStyle::Ordered,
                },
            ),
            (
                "[] ",
                BlockKind::ListItem {
                    style: ListStyle::Task { checked: false },
                },
            ),
            (
                "[x] ",
                BlockKind::ListItem {
                    style: ListStyle::Task { checked: true },
                },
            ),
        ] {
            let mut e = Editor::new(&Envelope::blank()).unwrap();
            type_native(&mut e, literal.trim_end());
            let before = e.state.clone();
            let history = e.history_len().0;
            e.native_commit(None, " ").unwrap();
            assert_eq!(e.state.doc.plain(), "");
            assert_eq!(e.state.doc.blocks[0].kind, kind);
            assert_eq!(e.history_len().0, history + 1);
            e.delete(true).unwrap();
            assert_eq!(e.state.doc.plain(), literal);
            assert_eq!(e.state.doc.blocks[0].kind, BlockKind::Paragraph);
            e.undo().unwrap();
            assert_eq!(e.state.doc.blocks[0].kind, kind);
            e.undo().unwrap();
            assert_eq!(e.state, before);
            e.redo().unwrap();
            type_native(&mut e, "继续");
            assert_eq!(e.state.doc.blocks[0].kind, kind);
        }
    }
    #[test]
    fn markdown_inline_closes_marks_and_retains_literals_and_valid_links() {
        for (literal, plain, bold, italic, link) in [
            ("**粗体**", "粗体", true, false, None),
            ("*斜体*", "斜体", false, true, None),
            (
                "[链接](https://example.com)",
                "链接",
                false,
                false,
                Some("https://example.com"),
            ),
        ] {
            let mut e = Editor::new(&Envelope::blank()).unwrap();
            type_native(&mut e, literal);
            assert_eq!(e.state.doc.plain(), plain);
            assert!(
                matches!(&e.state.doc.blocks[0].content[0], Inline::Text {marks,..} if marks.bold==bold && marks.italic==italic && marks.link.as_deref()==link)
            );
            assert_eq!(e.state.typing_marks, Marks::default());
            e.delete(true).unwrap();
            assert_eq!(e.state.doc.plain(), literal);
            e.undo().unwrap();
            type_native(&mut e, " normal");
            assert!(
                matches!(e.state.doc.blocks[0].content.last().unwrap(),Inline::Text {marks,..} if *marks == Marks::default())
            );
        }
        for literal in [
            r"\*literal*",
            r"\**literal**",
            "[link](javascript:bad)",
            "**unfinished",
            "C:/work/file",
            "https://example.com/path",
            "word*inside*",
        ] {
            let mut e = Editor::new(&Envelope::blank()).unwrap();
            type_native(&mut e, literal);
            assert_eq!(e.state.doc.plain(), literal);
        }
    }
    #[test]
    fn markdown_link_waits_for_outer_close_of_balanced_url_parentheses() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        let partial = "[wiki](https://en.wikipedia.org/wiki/Function_(mathematics)";
        type_native(&mut e, partial);
        assert_eq!(e.state.doc.plain(), partial);
        let before = e.state.clone();
        let history = e.history_len().0;
        e.native_commit(None, ")").unwrap();
        assert_eq!(e.state.doc.plain(), "wiki");
        assert!(
            matches!(&e.state.doc.blocks[0].content[0],Inline::Text {marks,..} if marks.link.as_deref()==Some("https://en.wikipedia.org/wiki/Function_(mathematics)"))
        );
        assert_eq!(e.history_len().0, history + 1);
        e.delete(true).unwrap();
        assert_eq!(e.state.doc.plain(), format!("{partial})"));
        e.undo().unwrap();
        assert_eq!(e.state.doc.plain(), "wiki");
        e.undo().unwrap();
        assert_eq!(e.state, before);
        e.redo().unwrap();
        assert_eq!(e.state.doc.plain(), "wiki");
    }
    #[test]
    fn pinned_trigger_range_excludes_native_continuation_and_composition_replacements() {
        for reversed in [false, true] {
            let mut e = Editor::new(&Envelope::blank()).unwrap();
            e.replace("/image").unwrap();
            let target = e.bookmark_selection(if reversed {
                Selection { anchor: 6, head: 0 }
            } else {
                Selection { anchor: 0, head: 6 }
            });
            e.pin_bookmark_range(target);
            e.native_mark(None, "n", None).unwrap();
            e.native_mark(None, "ne", None).unwrap();
            e.native_commit(None, "next").unwrap();
            assert_eq!(e.bookmarked(target).unwrap().range(), 0..6);
            assert_eq!(e.state.doc.plain(), "/imagenext");
            let before = e.state.clone();
            let history = e.history_len().0;
            let mut image = Document::default();
            Arc::make_mut(&mut image.blocks[0])
                .content
                .push(Inline::Image {
                    asset: format!("{}.png", "a".repeat(64)),
                    alt: String::new(),
                });
            e.insert_at_bookmark(target, &image).unwrap();
            assert_eq!(e.state.doc.plain(), format!("{OBJECT}next"));
            assert_eq!(e.history_len().0, history + 1);
            e.undo().unwrap();
            assert_eq!(e.state, before);
            e.redo().unwrap();
            assert_eq!(e.state.doc.plain(), format!("{OBJECT}next"));
        }
    }
    #[test]
    fn markdown_composition_cancel_and_commit_are_atomic() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.native_mark(None, "## ", None).unwrap();
        assert_eq!(e.state.doc.blocks[0].kind, BlockKind::Paragraph);
        e.cancel_composition();
        assert_eq!(e.state.doc.plain(), "");
        e.native_mark(None, "## ", None).unwrap();
        e.native_commit(None, "## ").unwrap();
        assert_eq!(e.state.doc.blocks[0].kind, BlockKind::Heading { level: 2 });
        assert_eq!(e.history_len(), (1, 0));
        e.undo().unwrap();
        assert_eq!(e.state.doc.plain(), "");
        e.native_mark(None, "[] ", None).unwrap();
        e.unmark();
        assert_eq!(
            e.state.doc.blocks[0].kind,
            BlockKind::ListItem {
                style: ListStyle::Task { checked: false }
            }
        );
        e.delete(true).unwrap();
        assert_eq!(e.state.doc.plain(), "[] ");
    }
    #[test]
    fn closing_markdown_maps_internal_import_targets_and_preserves_mixed_marks() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        type_native(&mut e, "**abc");
        e.select(3, 3).unwrap();
        let target = e.bookmark();
        e.select(3, 4).unwrap();
        e.toggle(Mark::Italic).unwrap();
        e.select(5, 5).unwrap();
        type_native(&mut e, "**");
        assert_eq!(e.state.doc.plain(), "abc");
        assert_eq!(e.bookmarked(target).unwrap().head, 1);
        assert!(
            matches!(&e.state.doc.blocks[0].content[1],Inline::Text {text,marks} if text=="b" && marks.bold && marks.italic)
        );
        e.delete(true).unwrap();
        assert_eq!(e.state.doc.plain(), "**abc**");
        assert_eq!(e.bookmarked(target).unwrap().head, 3);
        assert!(
            matches!(&e.state.doc.blocks[0].content[1],Inline::Text {text,marks} if text=="b" && !marks.bold && marks.italic)
        );
        e.undo().unwrap();
        assert_eq!(e.bookmarked(target).unwrap().head, 1);
        let mut image = Document::default();
        Arc::make_mut(&mut image.blocks[0])
            .content
            .push(Inline::Image {
                asset: format!("{}.png", "a".repeat(64)),
                alt: String::new(),
            });
        e.insert_at_bookmark(target, &image).unwrap();
        assert_eq!(e.state.doc.plain(), format!("a{OBJECT}bc"));
        e.undo().unwrap();
        assert_eq!(e.state.doc.plain(), "abc");
        e.undo().unwrap();
        assert_eq!(e.state.doc.plain(), "**abc*");
    }
    #[test]
    fn pasted_markdown_and_rules_after_moving_remain_literal() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("# pasted\n**literal**").unwrap();
        assert_eq!(e.state.doc.blocks[0].kind, BlockKind::Paragraph);
        assert_eq!(e.state.doc.plain(), "# pasted\n**literal**");
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        type_native(&mut e, "# ");
        e.replace("heading").unwrap();
        e.delete(true).unwrap();
        assert_eq!(e.state.doc.plain(), "headin");
    }
    #[test]
    fn trigger_command_replaces_only_bookmarked_range_and_undo_restores_caret() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("before /bold after").unwrap();
        e.select(12, 12).unwrap();
        let before = e.state.clone();
        let history = e.history_len().0;
        e.command_replacing(7..12, FormatCommand::Toggle(Mark::Bold))
            .unwrap();
        assert_eq!(e.state.doc.plain(), "before  after");
        assert!(e.state.typing_marks.bold);
        assert_eq!(e.history_len().0, history + 1);
        e.undo().unwrap();
        assert_eq!(e.state, before);
        e.select(e.state.doc.byte_len(), 0).unwrap();
        let selection = e.state.selection.clone();
        e.command(FormatCommand::Toggle(Mark::Italic)).unwrap();
        assert_eq!(e.state.selection, selection);
        e.undo().unwrap();
        assert_eq!(e.state.selection, selection);
    }
    #[test]
    fn saved_exit_snapshot_is_readable_but_late_edits_are_frozen() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("已保存").unwrap();
        let before = e.state.clone();
        e.set_locked(true);
        assert!(e.ready().is_ok());
        assert!(e.replace("迟到输入").is_err());
        assert!(e.native_commit(None, "迟到中文").is_err());
        assert!(e.toggle(Mark::Bold).is_err());
        assert_eq!(e.state, before);
        e.set_locked(false);
        e.replace("继续").unwrap();
        assert_eq!(e.state.doc.plain(), "已保存继续");
    }
    #[test]
    fn backspace_undo_restores_collapsed_caret_not_an_artificial_selection() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("abc").unwrap();
        let old = e.state.clone();
        e.delete(true).unwrap();
        assert_eq!(e.state.doc.plain(), "ab");
        e.undo().unwrap();
        assert_eq!(e.state, old);
        e.replace("d").unwrap();
        assert_eq!(e.state.doc.plain(), "abcd");
    }
    #[test]
    fn pending_import_position_survives_deleting_its_surroundings_and_undo() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("abcdef").unwrap();
        e.select(2, 2).unwrap();
        let target = e.bookmark();
        e.select(0, 6).unwrap();
        e.replace("").unwrap();
        e.undo().unwrap();
        let mut image = Document::default();
        Arc::make_mut(&mut image.blocks[0])
            .content
            .push(Inline::Image {
                asset: format!("{}.png", "a".repeat(64)),
                alt: String::new(),
            });
        e.insert_at_bookmark(target, &image).unwrap();
        assert_eq!(e.state.doc.plain(), format!("ab{OBJECT}cdef"));
    }
    #[test]
    fn replacement_and_composition_inherit_selected_marks_and_caret_override() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("word tail").unwrap();
        e.select(0, 4).unwrap();
        e.toggle(Mark::Bold).unwrap();
        e.toggle(Mark::Italic).unwrap();
        e.native_mark(None, "ni", None).unwrap();
        e.native_commit(None, "你").unwrap();
        assert!(
            matches!(&e.state.doc.blocks[0].content[0],Inline::Text{marks,..}if marks.bold&&marks.italic)
        );
        e.select(0, 0).unwrap();
        e.toggle(Mark::Bold).unwrap();
        e.replace("x").unwrap();
        assert!(
            matches!(&e.state.doc.blocks[0].content[0],Inline::Text{marks,..}if !marks.bold&&marks.italic)
        );
    }
    #[test]
    fn delayed_import_tracks_original_range_through_typing_undo_and_composition() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("aaaa").unwrap();
        e.select(2, 2).unwrap();
        let target = e.bookmark();
        e.select(0, 0).unwrap();
        e.replace("a").unwrap();
        e.undo().unwrap();
        e.redo().unwrap();
        e.native_mark(None, "ni", None).unwrap();
        e.cancel_composition();
        let before = e.state.clone();
        let mut image = Document::default();
        Arc::make_mut(&mut image.blocks[0])
            .content
            .push(Inline::Image {
                asset: format!("{}.png", "a".repeat(64)),
                alt: String::new(),
            });
        e.insert_at_bookmark(target, &image).unwrap();
        assert_eq!(e.state.doc.plain(), format!("aaa{OBJECT}aa"));
        e.undo().unwrap();
        assert_eq!(e.state, before);
        e.redo().unwrap();
        assert_eq!(e.state.doc.assets().len(), 1);
    }
    #[test]
    fn rich_clipboard_keeps_marks_tasks_and_merged_runs_in_one_paste() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("你好\nready").unwrap();
        e.select(0, 6).unwrap();
        e.toggle(Mark::Italic).unwrap();
        e.select(7, 12).unwrap();
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Task { checked: true },
        })
        .unwrap();
        let fragment = e.state.doc.fragment(0..12).unwrap();
        let mut next = Editor::new(&Envelope::blank()).unwrap();
        next.insert_fragment(&fragment).unwrap();
        assert_eq!(next.state.doc.plain(), "你好\nready");
        assert_eq!(next.state.doc.blocks[0].content, fragment.blocks[0].content);
        assert_eq!(next.state.doc.blocks[1].kind, fragment.blocks[1].kind);
        next.undo().unwrap();
        assert!(next.state.doc.plain().is_empty());
    }
    #[test]
    fn rich_reverse_replacement_restores_one_snapshot_and_direction() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("中文🙂é\n第二段").unwrap();
        e.select(0, 6).unwrap();
        e.toggle(Mark::Bold).unwrap();
        e.select(6, 6).unwrap();
        e.insert_image(format!("{}.png", "a".repeat(64)), "图".into())
            .unwrap();
        e.select(e.state.doc.byte_len(), 3).unwrap();
        let old = e.state.clone();
        e.replace("你").unwrap();
        assert_eq!(e.state.doc.plain(), "中你");
        e.undo().unwrap();
        assert_eq!(e.state, old);
        assert!(e.state.selection.reversed());
        e.redo().unwrap();
        assert_eq!(e.state.doc.plain(), "中你");
    }
    #[test]
    fn composition_is_uncommitted_cancel_restores_and_unmark_confirms() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("原文").unwrap();
        e.select(6, 0).unwrap();
        let old = e.state.clone();
        let rev = e.revision;
        e.native_mark(None, "ni", Some(2..2)).unwrap();
        assert!(e.ready().is_err());
        assert_eq!(e.revision, rev);
        e.native_mark(None, "", None).unwrap();
        assert_eq!(e.state, old);
        e.native_mark(None, "ni", None).unwrap();
        e.native_commit(None, "你").unwrap();
        e.undo().unwrap();
        assert_eq!(e.state, old);
        e.redo().unwrap();
        assert_eq!(e.state.doc.plain(), "你");
        e.native_mark(None, "好", None).unwrap();
        e.unmark();
        assert_eq!(e.state.doc.plain(), "你好");
    }
    #[test]
    fn runs_merge_blocks_keep_identity_and_format_task_use_same_history() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("a").unwrap();
        e.replace("b").unwrap();
        assert_eq!(e.state.doc.blocks[0].content.len(), 1);
        e.replace("\nnext").unwrap();
        let id = e.state.doc.blocks[1].id;
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Task { checked: false },
        })
        .unwrap();
        let before = e.state.clone();
        e.toggle_task(id).unwrap();
        e.undo().unwrap();
        assert_eq!(e.state, before);
        assert_eq!(e.previous(2), 1);
        assert_eq!(from_utf16("中🙂é", 1..3).unwrap(), 3..7);
    }
}
