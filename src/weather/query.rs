//! Single-line editor. Both ends of the selection are byte offsets at grapheme boundaries.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub struct Query {
    text: String,
    anchor: usize,
    caret: usize,
}
impl From<&str> for Query {
    fn from(text: &str) -> Self {
        let mut query = Self::default();
        query.insert(text);
        query
    }
}
impl Query {
    pub(crate) fn needle(&self) -> &str {
        let term = self.text.trim();
        if term.chars().nth(1).is_some() {
            term
        } else {
            ""
        }
    }
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
    pub(crate) fn caret(&self) -> usize {
        self.caret
    }
    pub(crate) fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    fn place(&mut self, at: usize, extend: bool) {
        self.caret = at;
        if !extend {
            self.anchor = at;
        }
    }
    pub(crate) fn insert(&mut self, text: &str) -> bool {
        let range = self.selection();
        let remaining =
            self.text[..range.start].chars().count() + self.text[range.end..].chars().count();
        let mut pos = range.start;
        let mut changed = !range.is_empty();
        if changed {
            self.text.drain(range);
        }
        for ch in text
            .chars()
            .take_while(|c| !matches!(c, '\r' | '\n' | '\0'))
            .filter(|c| !c.is_control())
            .take(80 - remaining)
        {
            self.text.insert(pos, ch);
            pos += ch.len_utf8();
            changed = true;
        }
        // A combining character to the right may have joined the inserted text.
        let end = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= pos)
            .unwrap_or(self.text.len());
        self.place(end, false);
        changed
    }
}

#[cfg(any(windows, test))]
impl Query {
    pub(crate) fn point(&mut self, mut x: f32, extend: bool, mut advance: impl FnMut(&str) -> f32) {
        let mut index = self.text.len();
        for (i, cluster) in self.text.grapheme_indices(true) {
            let w = advance(cluster);
            if x < w * 0.5 {
                index = i;
                break;
            }
            x -= w;
        }
        self.place(index, extend);
    }
    pub(crate) fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }
    pub(crate) fn home(&mut self, extend: bool) {
        self.place(0, extend);
    }
    pub(crate) fn end(&mut self, extend: bool) {
        self.place(self.text.len(), extend);
    }
    pub(crate) fn walk(&mut self, forward: bool, extend: bool) {
        let range = self.selection();
        let at = if !extend && !range.is_empty() {
            if forward { range.end } else { range.start }
        } else if forward {
            self.caret
                + self.text[self.caret..]
                    .graphemes(true)
                    .next()
                    .map_or(0, str::len)
        } else {
            self.text[..self.caret]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        self.place(at, extend);
    }
    pub(crate) fn delete(&mut self, forward: bool) -> bool {
        if self.selection().is_empty() {
            self.walk(forward, true);
        }
        self.insert("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_drag_never_splits_a_combining_character() {
        let mut q = Query::from("Орёл и\u{306}");
        q.point(100., false, |_| 10.);
        q.point(53., true, |_| 10.);
        assert_eq!(&q.text()[q.selection()], "и\u{306}");
        q.point(-1., true, |_| 10.);
        assert_eq!(&q.text()[q.selection()], q.text());
        q.point(16., false, |_| 10.);
        q.insert("-");
        assert_eq!(q.text(), "Ор-ёл и\u{306}");
    }
    #[test]
    fn deleting_accents_and_replacing_selected_city_preserves_whole_letters() {
        let mut q = Query::from("Ки\u{306}а");
        q.walk(false, false);
        q.delete(false);
        assert_eq!(q.text(), "Ка");
        q.home(false);
        q.delete(true);
        assert_eq!(q.text(), "а");
        assert_eq!(q.needle(), "");
        q.end(false);
        q.insert("б");
        q.select_all();
        q.insert("Тула\r\nМосква");
        assert_eq!(q.needle(), "Тула");
        q.walk(false, true);
        q.walk(false, true);
        assert_eq!(&q.text()[q.selection()], "ла");
        q.insert("рин");
        assert_eq!(q.text(), "Турин");
        q.insert(&"я".repeat(120));
        assert_eq!(q.text().chars().count(), 80);
        assert!(!q.insert("ы"));
    }
}
