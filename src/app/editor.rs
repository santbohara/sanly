//! The text in the search box, with its cursor and selection.

#[derive(Default)]
pub struct Editor {
    text: Vec<char>,
    caret: usize,
    /// The other end of the selection; equal to `caret` without one.
    anchor: usize,
}

/// Words end at spaces, and at the folders of a path.
fn ends_word(c: char) -> bool {
    matches!(c, ' ' | '/' | '\\')
}

impl Editor {
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Cursor and selection start, in characters.
    pub fn caret(&self) -> (usize, usize) {
        (self.caret, self.anchor)
    }

    pub fn set(&mut self, text: &str) {
        self.text = text.chars().collect();
        self.caret = self.text.len();
        self.anchor = self.caret;
    }

    pub fn selection(&self) -> Option<String> {
        let (from, to) = self.range();
        (from != to).then(|| self.text[from..to].iter().collect())
    }

    fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn delete_selection(&mut self) -> bool {
        let (from, to) = self.range();
        self.text.drain(from..to);
        self.caret = from;
        self.anchor = from;
        from != to
    }

    /// Types `text` over the selection. Control characters are dropped.
    pub fn insert(&mut self, text: &str) {
        self.delete_selection();
        for c in text.chars() {
            let c = if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            };
            if !c.is_control() && self.text.len() < 2000 {
                self.text.insert(self.caret, c);
                self.caret += 1;
            }
        }
        self.anchor = self.caret;
    }

    fn word_left(&self) -> usize {
        let mut i = self.caret;
        while i > 0 && ends_word(self.text[i - 1]) {
            i -= 1;
        }
        while i > 0 && !ends_word(self.text[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_right(&self) -> usize {
        let mut i = self.caret;
        while i < self.text.len() && !ends_word(self.text[i]) {
            i += 1;
        }
        while i < self.text.len() && ends_word(self.text[i]) {
            i += 1;
        }
        i
    }

    fn move_to(&mut self, caret: usize, select: bool) {
        self.caret = caret.min(self.text.len());
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn left(&mut self, word: bool, select: bool) {
        let to = if word {
            self.word_left()
        } else if !select && self.caret != self.anchor {
            self.range().0
        } else {
            self.caret.saturating_sub(1)
        };
        self.move_to(to, select);
    }

    pub fn right(&mut self, word: bool, select: bool) {
        let to = if word {
            self.word_right()
        } else if !select && self.caret != self.anchor {
            self.range().1
        } else {
            self.caret + 1
        };
        self.move_to(to, select);
    }

    pub fn home(&mut self, select: bool) {
        self.move_to(0, select);
    }

    pub fn end(&mut self, select: bool) {
        self.move_to(self.text.len(), select);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    pub fn backspace(&mut self, word: bool) {
        if self.delete_selection() {
            return;
        }
        self.anchor = if word {
            self.word_left()
        } else {
            self.caret.saturating_sub(1)
        };
        self.delete_selection();
    }

    pub fn delete(&mut self, word: bool) {
        if self.delete_selection() {
            return;
        }
        self.anchor = if word {
            self.word_right()
        } else {
            (self.caret + 1).min(self.text.len())
        };
        self.delete_selection();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_at_the_cursor() {
        let mut editor = Editor::default();
        editor.insert("open the file");
        editor.backspace(true);
        assert_eq!(editor.text(), "open the ");
        editor.home(false);
        editor.right(true, true);
        assert_eq!(editor.selection().as_deref(), Some("open "));
        editor.insert("see\n");
        assert_eq!(editor.text(), "see the ");
        editor.delete(false);
        assert_eq!(editor.text(), "see he ");
        editor.select_all();
        editor.backspace(false);
        assert!(editor.is_empty());
        editor.backspace(false);
        editor.delete(true);
        assert!(editor.is_empty());
    }

    #[test]
    fn deleting_a_word_goes_up_one_folder() {
        let mut editor = Editor::default();
        editor.insert("~/Documents/notes");
        editor.backspace(true);
        assert_eq!(editor.text(), "~/Documents/");
        editor.backspace(true);
        assert_eq!(editor.text(), "~/");
    }
}
