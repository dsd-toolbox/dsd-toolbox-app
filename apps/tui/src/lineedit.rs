//! Single-line text input with a cursor (character index), shared by the path input and the PS3 fields.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    /// Cursor position in characters (0..=char count).
    pub cur: usize,
}

impl LineEdit {
    pub fn new(s: impl Into<String>) -> Self {
        let text: String = s.into();
        let cur = text.chars().count();
        LineEdit { text, cur }
    }
    pub fn set(&mut self, s: impl Into<String>) {
        *self = LineEdit::new(s);
    }
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    fn byte(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(self.text.len())
    }
    pub fn insert(&mut self, c: char) {
        let b = self.byte(self.cur);
        self.text.insert(b, c);
        self.cur += 1;
    }
    pub fn backspace(&mut self) {
        if self.cur > 0 {
            let b = self.byte(self.cur - 1);
            self.text.remove(b);
            self.cur -= 1;
        }
    }
    pub fn delete(&mut self) {
        if self.cur < self.len() {
            let b = self.byte(self.cur);
            self.text.remove(b);
        }
    }
    pub fn kill_to_start(&mut self) {
        let b = self.byte(self.cur);
        self.text.drain(..b);
        self.cur = 0;
    }
    pub fn kill_to_end(&mut self) {
        let b = self.byte(self.cur);
        self.text.truncate(b);
    }
    pub fn kill_word(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cur;
        while i > 0 && chars[i - 1] == '/' {
            i -= 1;
        }
        while i > 0 && chars[i - 1] != '/' && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        let (a, b) = (self.byte(i), self.byte(self.cur));
        self.text.drain(a..b);
        self.cur = i;
    }
    /// Text before and after the cursor, for drawing.
    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.byte(self.cur))
    }
    /// Returns true when the key was an editing key and was consumed.
    pub fn key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Left => self.cur = self.cur.saturating_sub(1),
            KeyCode::Right => self.cur = (self.cur + 1).min(self.len()),
            KeyCode::Home => self.cur = 0,
            KeyCode::End => self.cur = self.len(),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
            KeyCode::Char('a') if ctrl => self.cur = 0,
            KeyCode::Char('e') if ctrl => self.cur = self.len(),
            KeyCode::Char('b') if ctrl => self.cur = self.cur.saturating_sub(1),
            KeyCode::Char('f') if ctrl => self.cur = (self.cur + 1).min(self.len()),
            KeyCode::Char('u') if ctrl => self.kill_to_start(),
            KeyCode::Char('k') if ctrl => self.kill_to_end(),
            KeyCode::Char('w') if ctrl => self.kill_word(),
            KeyCode::Char('d') if ctrl => self.delete(),
            KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => self.insert(c),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }
    #[test]
    fn cursor_editing() {
        let mut e = LineEdit::new("abd");
        e.key(key(KeyCode::Left));
        e.key(key(KeyCode::Char('c')));
        assert_eq!(e.text, "abcd");
        assert_eq!(e.cur, 3);
        e.key(key(KeyCode::Home));
        e.key(key(KeyCode::Delete));
        assert_eq!(e.text, "bcd");
        e.key(key(KeyCode::End));
        e.key(key(KeyCode::Backspace));
        assert_eq!(e.text, "bc");
        assert_eq!(e.split(), ("bc", ""));
    }
    #[test]
    fn unicode_and_word_kill() {
        let mut e = LineEdit::new("/a/bé");
        e.key(key(KeyCode::Left));
        e.key(key(KeyCode::Char('ü')));
        assert_eq!(e.text, "/a/büé");
        e.cur = e.len();
        e.kill_word();
        assert_eq!(e.text, "/a/");
    }
}
