//! Minimal text editing primitives for the TUI form.
//!
//! Kept dependency-free on purpose: a single-line field and a multi-line prompt
//! area with word/line deletion, select-all, and fast bulk paste.

/// Character class for word-boundary navigation and deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Word,
    Punct,
}

fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Whitespace
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// Find the start index of the word immediately preceding `cursor` in `chars`.
fn prev_word_boundary(chars: &[char], cursor: usize) -> usize {
    let mut i = cursor.min(chars.len());
    while i > 0 && char_class(chars[i - 1]) == CharClass::Whitespace {
        i -= 1;
    }
    if i == 0 {
        return 0;
    }
    let target = char_class(chars[i - 1]);
    while i > 0 && char_class(chars[i - 1]) == target {
        i -= 1;
    }
    i
}

/// Find the end index of the word immediately following `cursor` in `chars`.
fn next_word_boundary(chars: &[char], cursor: usize) -> usize {
    let len = chars.len();
    let mut i = cursor.min(len);
    while i < len && char_class(chars[i]) == CharClass::Whitespace {
        i += 1;
    }
    if i >= len {
        return len;
    }
    let target = char_class(chars[i]);
    while i < len && char_class(chars[i]) == target {
        i += 1;
    }
    i
}

/// Single-line text field with a character-index cursor and select-all support.
#[derive(Debug, Clone, Default)]
pub struct TextInput {
    chars: Vec<char>,
    cursor: usize,
    all_selected: bool,
}

impl TextInput {
    pub fn new(value: &str) -> Self {
        let chars: Vec<char> = value.chars().collect();
        let cursor = chars.len();
        Self {
            chars,
            cursor,
            all_selected: false,
        }
    }

    pub fn value(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_all_selected(&self) -> bool {
        self.all_selected && !self.chars.is_empty()
    }

    pub fn select_all(&mut self) {
        if !self.chars.is_empty() {
            self.all_selected = true;
            self.cursor = self.chars.len();
        }
    }

    pub fn clear_selection(&mut self) {
        self.all_selected = false;
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.cursor = 0;
        self.all_selected = false;
    }

    pub fn set_value(&mut self, value: &str) {
        self.chars = value.chars().collect();
        self.cursor = self.chars.len();
        self.all_selected = false;
    }

    /// Replace character range `start..end` with `replacement` and place the cursor after it.
    pub fn replace_range(&mut self, start: usize, end: usize, replacement: &str) {
        let len = self.chars.len();
        let s = start.min(len);
        let e = end.min(len).max(s);
        let rep: Vec<char> = replacement.chars().collect();
        let rep_len = rep.len();
        self.chars.splice(s..e, rep);
        self.cursor = s + rep_len;
        self.all_selected = false;
    }

    pub fn insert(&mut self, c: char) {
        if self.all_selected {
            self.clear();
        }
        let at = self.cursor.min(self.chars.len());
        self.chars.insert(at, c);
        self.cursor = at + 1;
    }

    /// Insert pasted text in one operation, normalizing newlines to spaces.
    pub fn insert_str(&mut self, s: &str) {
        if self.all_selected {
            self.clear();
        }
        let normalized = s.replace("\r\n", " ").replace(['\r', '\n'], " ");
        let inserted: Vec<char> = normalized.chars().collect();
        if inserted.is_empty() {
            return;
        }
        let at = self.cursor.min(self.chars.len());
        let count = inserted.len();
        self.chars.splice(at..at, inserted);
        self.cursor = at + count;
    }

    pub fn backspace(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete_word_back(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        let start = prev_word_boundary(&self.chars, self.cursor);
        if start < self.cursor {
            self.chars.drain(start..self.cursor);
            self.cursor = start;
        }
    }

    pub fn delete_word_forward(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        let end = next_word_boundary(&self.chars, self.cursor);
        if end > self.cursor {
            self.chars.drain(self.cursor..end);
        }
    }

    pub fn delete_to_start(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.cursor > 0 {
            self.chars.drain(0..self.cursor);
            self.cursor = 0;
        }
    }

    pub fn delete_to_end(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.cursor < self.chars.len() {
            self.chars.truncate(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.all_selected = false;
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.all_selected = false;
        if self.cursor < self.chars.len() {
            self.cursor += 1;
        }
    }

    pub fn word_left(&mut self) {
        self.all_selected = false;
        self.cursor = prev_word_boundary(&self.chars, self.cursor);
    }

    pub fn word_right(&mut self) {
        self.all_selected = false;
        self.cursor = next_word_boundary(&self.chars, self.cursor);
    }

    pub fn home(&mut self) {
        self.all_selected = false;
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.all_selected = false;
        self.cursor = self.chars.len();
    }

    /// Left offset (in characters) that keeps the cursor inside `width` columns.
    pub fn scroll_offset(&self, width: usize) -> usize {
        if width == 0 {
            return 0;
        }
        self.cursor.saturating_sub(width.saturating_sub(1))
    }

    /// Characters visible for `width` columns starting at `offset`.
    pub fn visible(&self, offset: usize, width: usize) -> String {
        self.chars.iter().skip(offset).take(width).collect()
    }
}

/// Multi-line text area with a (row, column) cursor, vertical scrolling, and select-all.
#[derive(Debug, Clone)]
pub struct TextArea {
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
    scroll: usize,
    all_selected: bool,
}

impl Default for TextArea {
    fn default() -> Self {
        Self {
            lines: vec![Vec::new()],
            row: 0,
            col: 0,
            scroll: 0,
            all_selected: false,
        }
    }
}

impl TextArea {
    /// Build an editable area from existing text (cursor at the end).
    pub fn from_text(text: &str) -> Self {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines: Vec<Vec<char>> = normalized
            .split('\n')
            .map(|l| l.chars().collect())
            .collect();
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        let row = lines.len() - 1;
        let col = lines[row].len();
        Self {
            lines,
            row,
            col,
            scroll: 0,
            all_selected: false,
        }
    }

    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    pub fn is_all_selected(&self) -> bool {
        self.all_selected && !self.is_empty()
    }

    pub fn select_all(&mut self) {
        if !self.is_empty() {
            self.all_selected = true;
            self.row = self.lines.len() - 1;
            self.col = self.lines[self.row].len();
        }
    }

    pub fn clear_selection(&mut self) {
        self.all_selected = false;
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.lines.push(Vec::new());
        self.row = 0;
        self.col = 0;
        self.scroll = 0;
        self.all_selected = false;
    }

    pub fn row(&self) -> usize {
        self.row
    }

    pub fn col(&self) -> usize {
        self.col
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    #[cfg(test)]
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// Return `(row, at_col, query)` when the cursor is inside an `@query` token on the current line.
    /// Avoids triggering on email addresses like `user@example.com`.
    pub fn active_at_token(&self) -> Option<(usize, usize, String)> {
        let line = self.lines.get(self.row)?;
        let cursor = self.col.min(line.len());
        let mut start = cursor;
        while start > 0 && !matches!(line[start - 1], ' ' | '\t' | ',' | ';' | '(' | '[' | '"') {
            start -= 1;
        }
        if start < cursor && line[start] == '@' {
            let query: String = line[start + 1..cursor].iter().collect();
            Some((self.row, start, query))
        } else {
            None
        }
    }

    /// Replace `start_col..end_col` on `row` with `replacement` and place the cursor after it.
    pub fn replace_in_row(
        &mut self,
        row: usize,
        start_col: usize,
        end_col: usize,
        replacement: &str,
    ) {
        let Some(line) = self.lines.get_mut(row) else {
            return;
        };
        let len = line.len();
        let s = start_col.min(len);
        let e = end_col.min(len).max(s);
        let rep: Vec<char> = replacement.chars().collect();
        let rep_len = rep.len();
        line.splice(s..e, rep);
        self.row = row;
        self.col = s + rep_len;
        self.all_selected = false;
    }

    pub fn insert_char(&mut self, c: char) {
        if self.all_selected {
            self.clear();
        }
        let line = &mut self.lines[self.row];
        let at = self.col.min(line.len());
        line.insert(at, c);
        self.col = at + 1;
    }

    pub fn insert_newline(&mut self) {
        if self.all_selected {
            self.clear();
        }
        let at = self.col.min(self.lines[self.row].len());
        let tail = self.lines[self.row].split_off(at);
        self.lines.insert(self.row + 1, tail);
        self.row += 1;
        self.col = 0;
    }

    /// Insert arbitrary (possibly huge, multi-line) pasted text efficiently in one operation.
    pub fn insert_str(&mut self, s: &str) {
        if self.all_selected {
            self.clear();
        }
        if s.is_empty() {
            return;
        }
        let normalized = s.replace("\r\n", "\n").replace('\r', "\n");
        let mut parts = normalized.split('\n');
        let first: Vec<char> = parts.next().unwrap_or("").chars().collect();
        let rest: Vec<Vec<char>> = parts.map(|p| p.chars().collect()).collect();

        let at = self.col.min(self.lines[self.row].len());
        if rest.is_empty() {
            let count = first.len();
            self.lines[self.row].splice(at..at, first);
            self.col = at + count;
            return;
        }

        let tail = self.lines[self.row].split_off(at);
        self.lines[self.row].extend(first);

        let mut new_lines = rest;
        let last_col = new_lines.last().map_or(0, Vec::len);
        if let Some(last) = new_lines.last_mut() {
            last.extend(tail);
        }
        let added = new_lines.len();
        let insert_pos = self.row + 1;
        self.lines.splice(insert_pos..insert_pos, new_lines);
        self.row += added;
        self.col = last_col;
    }

    pub fn backspace(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.col > 0 {
            self.col -= 1;
            self.lines[self.row].remove(self.col);
        } else if self.row > 0 {
            let current = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].len();
            self.lines[self.row].extend(current);
        }
    }

    pub fn delete(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.col < self.lines[self.row].len() {
            self.lines[self.row].remove(self.col);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].extend(next);
        }
    }

    pub fn delete_word_back(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.col == 0 {
            self.backspace();
            return;
        }
        let line = &mut self.lines[self.row];
        let start = prev_word_boundary(line, self.col);
        if start < self.col {
            line.drain(start..self.col);
            self.col = start;
        }
    }

    pub fn delete_word_forward(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        let line_len = self.lines[self.row].len();
        if self.col >= line_len {
            self.delete();
            return;
        }
        let line = &mut self.lines[self.row];
        let end = next_word_boundary(line, self.col);
        if end > self.col {
            line.drain(self.col..end);
        }
    }

    /// Delete from the start of the current line to the cursor; if already at
    /// column 0, remove the current line (or merge with the previous line).
    pub fn delete_to_line_start(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.col > 0 {
            self.lines[self.row].drain(0..self.col);
            self.col = 0;
        } else if self.lines.len() > 1 {
            self.lines.remove(self.row);
            if self.row >= self.lines.len() {
                self.row = self.lines.len() - 1;
            }
            self.col = self.col.min(self.lines[self.row].len());
        } else {
            self.lines[0].clear();
        }
    }

    /// Delete from the cursor to the end of the current line; if already at the
    /// end of the line, join with the next line.
    pub fn delete_to_line_end(&mut self) {
        if self.all_selected {
            self.clear();
            return;
        }
        if self.col < self.lines[self.row].len() {
            self.lines[self.row].truncate(self.col);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].extend(next);
        }
    }

    pub fn left(&mut self) {
        self.all_selected = false;
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].len();
        }
    }

    pub fn right(&mut self) {
        self.all_selected = false;
        if self.col < self.lines[self.row].len() {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn word_left(&mut self) {
        self.all_selected = false;
        if self.col == 0 {
            if self.row > 0 {
                self.row -= 1;
                self.col = self.lines[self.row].len();
            }
            return;
        }
        self.col = prev_word_boundary(&self.lines[self.row], self.col);
    }

    pub fn word_right(&mut self) {
        self.all_selected = false;
        if self.col >= self.lines[self.row].len() {
            if self.row + 1 < self.lines.len() {
                self.row += 1;
                self.col = 0;
            }
            return;
        }
        self.col = next_word_boundary(&self.lines[self.row], self.col);
    }

    pub fn up(&mut self) {
        self.all_selected = false;
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(self.lines[self.row].len());
        }
    }

    pub fn down(&mut self) {
        self.all_selected = false;
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.lines[self.row].len());
        }
    }

    pub fn page_up(&mut self, step: usize) {
        self.all_selected = false;
        self.row = self.row.saturating_sub(step);
        self.col = self.col.min(self.lines[self.row].len());
    }

    pub fn page_down(&mut self, step: usize) {
        self.all_selected = false;
        self.row = (self.row + step).min(self.lines.len() - 1);
        self.col = self.col.min(self.lines[self.row].len());
    }

    pub fn home(&mut self) {
        self.all_selected = false;
        self.col = 0;
    }

    pub fn end(&mut self) {
        self.all_selected = false;
        self.col = self.lines[self.row].len();
    }

    pub fn jump_top(&mut self) {
        self.all_selected = false;
        self.row = 0;
        self.col = 0;
    }

    pub fn jump_bottom(&mut self) {
        self.all_selected = false;
        self.row = self.lines.len() - 1;
        self.col = self.lines[self.row].len();
    }

    /// Keep the cursor row inside a viewport of `height` rows.
    #[cfg(test)]
    pub fn ensure_visible(&mut self, height: usize) {
        if height == 0 {
            return;
        }
        if self.row < self.scroll {
            self.scroll = self.row;
        } else if self.row >= self.scroll + height {
            self.scroll = self.row + 1 - height;
        }
    }

    /// Render-ready lines for the current viewport.
    #[cfg(test)]
    pub fn visible_lines(&self, height: usize, h_offset: usize, width: usize) -> Vec<String> {
        self.lines
            .iter()
            .skip(self.scroll)
            .take(height)
            .map(|line| line.iter().skip(h_offset).take(width).collect())
            .collect()
    }

    /// Soft-wrap all logical lines to `width`, update vertical visual scroll to keep the cursor
    /// inside `height`, and return `(visible_lines, cursor_y_in_viewport, cursor_x_in_viewport)`.
    pub fn wrapped_view(&mut self, width: usize, height: usize) -> (Vec<String>, usize, usize) {
        if width == 0 || height == 0 {
            return (Vec::new(), 0, 0);
        }

        let mut visual_lines: Vec<String> = Vec::new();
        let mut cur_vrow = 0usize;
        let mut cur_vcol = 0usize;

        for (r_idx, line) in self.lines.iter().enumerate() {
            let chunks = wrap_char_line(line, width);
            let is_cur_row = r_idx == self.row;
            let mut placed_cursor = false;

            for (c_idx, &(start, end)) in chunks.iter().enumerate() {
                let vrow_idx = visual_lines.len();
                let chunk_str: String = line[start..end].iter().collect();
                visual_lines.push(chunk_str);

                if is_cur_row && !placed_cursor {
                    let is_last_chunk = c_idx + 1 == chunks.len();
                    if self.col < end || (is_last_chunk && self.col <= end) {
                        let offset = self.col.saturating_sub(start);
                        if offset >= width {
                            // Cursor sits right past a completely full visual row -> show on next line.
                            if is_last_chunk {
                                visual_lines.push(String::new());
                            }
                            cur_vrow = vrow_idx + 1;
                            cur_vcol = 0;
                        } else {
                            cur_vrow = vrow_idx;
                            cur_vcol = offset;
                        }
                        placed_cursor = true;
                    }
                }
            }

            if is_cur_row && !placed_cursor {
                cur_vrow = visual_lines.len().saturating_sub(1);
                cur_vcol = 0;
            }
        }

        if visual_lines.is_empty() {
            visual_lines.push(String::new());
        }

        if cur_vrow < self.scroll {
            self.scroll = cur_vrow;
        } else if cur_vrow >= self.scroll + height {
            self.scroll = cur_vrow + 1 - height;
        }
        let max_scroll = visual_lines.len().saturating_sub(height);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }

        let visible: Vec<String> = visual_lines
            .into_iter()
            .skip(self.scroll)
            .take(height)
            .collect();
        let cy = cur_vrow.saturating_sub(self.scroll).min(height - 1);
        let cx = cur_vcol.min(width - 1);
        (visible, cy, cx)
    }
}

/// Split `line` into `(start, end)` char-index slices of at most `width` chars, preferring
/// word-boundary breaks on spaces when possible.
fn wrap_char_line(line: &[char], width: usize) -> Vec<(usize, usize)> {
    if line.is_empty() || width == 0 {
        return vec![(0, 0)];
    }
    let mut slices = Vec::new();
    let mut start = 0usize;
    let len = line.len();
    while start < len {
        let remaining = len - start;
        if remaining <= width {
            slices.push((start, len));
            break;
        }
        let hard_end = start + width;
        // Prefer breaking right after the last space within the slice.
        let mut break_at = None;
        for i in (start + 1..=hard_end).rev() {
            if line[i - 1].is_whitespace() {
                break_at = Some(i);
                break;
            }
        }
        let end = match break_at {
            Some(pos) if pos > start => pos,
            _ => hard_end,
        };
        slices.push((start, end));
        start = end;
    }
    slices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_input_edits_and_scrolls() {
        let mut input = TextInput::new("abc");
        assert_eq!(input.cursor(), 3);
        input.backspace();
        input.insert('X');
        input.home();
        input.insert('>');
        assert_eq!(input.value(), ">abX");
        assert_eq!(input.cursor(), 1);
        input.right();
        input.delete();
        assert_eq!(input.value(), ">aX");

        let long = TextInput::new("0123456789");
        assert_eq!(long.scroll_offset(4), 7);
        assert_eq!(long.visible(7, 4), "789");
    }

    #[test]
    fn textarea_soft_wraps_and_tracks_cursor() {
        let mut area = TextArea::from_text("task manager da hala gozukuyor agentmux");
        let (lines, cy, cx) = area.wrapped_view(16, 5);
        assert!(lines.len() >= 3, "should wrap across multiple visual rows");
        assert!(lines.iter().all(|l| l.chars().count() <= 16));
        assert_eq!(cy, lines.len() - 1);
        assert_eq!(cx, lines.last().unwrap().chars().count());
    }

    #[test]
    fn text_input_fast_delete_select_all_and_paste() {
        let mut input = TextInput::new("hello world foo");
        input.delete_word_back();
        assert_eq!(input.value(), "hello world ");
        input.delete_word_back();
        assert_eq!(input.value(), "hello ");

        input.insert_str("new\r\nline");
        assert_eq!(input.value(), "hello new line");

        input.word_left();
        input.delete_word_forward();
        assert_eq!(input.value(), "hello new ");

        input.select_all();
        assert!(input.is_all_selected());
        input.backspace();
        assert_eq!(input.value(), "");
        assert!(!input.is_all_selected());

        input.set_value("alpha beta gamma");
        input.word_left();
        input.delete_to_start();
        assert_eq!(input.value(), "gamma");
        input.right();
        input.delete_to_end();
        assert_eq!(input.value(), "g");
    }

    #[test]
    fn text_area_multiline_editing() {
        let mut area = TextArea::default();
        for c in "hi".chars() {
            area.insert_char(c);
        }
        area.insert_newline();
        for c in "yo".chars() {
            area.insert_char(c);
        }
        assert_eq!(area.text(), "hi\nyo");
        assert_eq!((area.row(), area.col()), (1, 2));

        area.backspace();
        assert_eq!(area.text(), "hi\ny");
        area.up();
        area.end();
        area.backspace();
        assert_eq!(area.text(), "h\ny");
        area.delete();
        assert_eq!(area.text(), "hy");
        assert_eq!(area.line_count(), 1);
    }

    #[test]
    fn text_area_fast_delete_paste_and_select_all() {
        let mut area = TextArea::default();
        area.insert_str("first line\r\nsecond line here\nthird line");
        assert_eq!(area.line_count(), 3);
        assert_eq!((area.row(), area.col()), (2, 10));

        // Delete word backward on last line
        area.delete_word_back();
        assert_eq!(area.text(), "first line\nsecond line here\nthird ");

        // Delete to line start, then delete empty line
        area.delete_to_line_start();
        assert_eq!(area.text(), "first line\nsecond line here\n");
        area.delete_to_line_start();
        assert_eq!(area.text(), "first line\nsecond line here");

        // Jump top and delete to line end
        area.jump_top();
        area.word_right();
        area.delete_to_line_end();
        assert_eq!(area.text(), "first\nsecond line here");

        // Select all then replace by typing
        area.select_all();
        assert!(area.is_all_selected());
        area.insert_char('Z');
        assert_eq!(area.text(), "Z");
        assert!(!area.is_all_selected());

        // Select all then backspace clears completely
        area.insert_str(" multi\nline\nprompt");
        area.select_all();
        area.backspace();
        assert_eq!(area.text(), "");
        assert_eq!(area.line_count(), 1);
    }

    #[test]
    fn text_area_keeps_cursor_visible() {
        let mut area = TextArea::default();
        for _ in 0..10 {
            area.insert_newline();
        }
        area.ensure_visible(4);
        assert_eq!(area.row(), 10);
        assert_eq!(area.scroll(), 7);
        area.up();
        area.up();
        area.up();
        area.up();
        area.up();
        area.ensure_visible(4);
        assert_eq!(area.scroll(), 5);
        assert_eq!(area.visible_lines(4, 0, 10).len(), 4);

        area.page_up(10);
        assert_eq!(area.row(), 0);
        area.page_down(5);
        assert_eq!(area.row(), 5);
        area.jump_bottom();
        assert_eq!(area.row(), 10);
    }
}
