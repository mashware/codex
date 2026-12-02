use super::*;
use crossterm::event::KeyModifiers;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::widgets::Widget;

#[derive(Default)]
pub(super) struct QuestionViewport {
    question_id: Option<String>,
    area: Rect,
    offset: usize,
    total: usize,
    seen_end: usize,
}

impl QuestionViewport {
    fn can_page(&self, down: bool) -> bool {
        self.area.height > 0
            && if down {
                self.offset + usize::from(self.area.height) < self.total
            } else {
                self.offset > 0
            }
    }
}

impl AsyncQuestions {
    fn question_page_direction(&self, key: KeyEvent) -> Option<bool> {
        if key.kind == KeyEventKind::Release
            || self.keymap.chat.interrupt_turn.is_pressed(key)
            || self.keymap.chat.skip_question.is_pressed(key)
            || self.keymap.chat.edit_queued_message.is_pressed(key)
            || self.keymap.chat.prompt_stack_back.is_pressed(key)
            || self.keymap.composer.submit.is_pressed(key)
            || self.keymap.composer.queue.is_pressed(key)
            || (self.focus_is_notes() && self.composer.handles_key_as_editing(key))
        {
            return None;
        }
        // List remaps must never consume a freeform answer's text.
        let down = if self.focus_is_notes() {
            match (key.code, key.modifiers) {
                (KeyCode::PageDown, KeyModifiers::NONE) => true,
                (KeyCode::PageUp, KeyModifiers::NONE) => false,
                _ => return None,
            }
        } else {
            match self.keymap.list.action_for(key) {
                Some(ListAction::PageDown) => true,
                Some(ListAction::PageUp) => false,
                _ => return None,
            }
        };
        if !down
            && !self.focus_is_notes()
            && self.option_viewport.borrow().selected_page(false).is_some()
        {
            return None;
        }
        self.question_viewport
            .borrow()
            .can_page(down)
            .then_some(down)
    }

    pub(super) fn page_prompt(&mut self, key: KeyEvent) -> bool {
        let Some(down) = self.question_page_direction(key) else {
            return false;
        };
        let viewport = self.question_viewport.get_mut();
        let page = usize::from(viewport.area.height);
        viewport.offset = if down {
            viewport
                .offset
                .saturating_add(page)
                .min(viewport.total.saturating_sub(page))
        } else {
            viewport.offset.saturating_sub(page)
        };
        true
    }

    pub(super) fn prompt_fully_seen(&self) -> bool {
        let viewport = self.question_viewport.borrow();
        self.current_answer().is_some_and(|answer| {
            viewport.question_id.as_deref() == Some(answer.question_id.as_str())
                && viewport.seen_end == viewport.total
        })
    }

    pub(super) fn render_question(&self, area: Rect, buf: &mut Buffer, lines: &[HyperlinkLine]) {
        let mut viewport = self.question_viewport.borrow_mut();
        let Some(answer) = self.current_answer() else {
            *viewport = QuestionViewport::default();
            return;
        };
        if area.width == 0 || (area.height == 0 && !lines.is_empty()) {
            *viewport = QuestionViewport::default();
            return;
        }
        if viewport.question_id.as_deref() != Some(answer.question_id.as_str())
            || viewport.area.width != area.width
            || viewport.total != lines.len()
        {
            *viewport = QuestionViewport {
                question_id: Some(answer.question_id.clone()),
                area,
                total: lines.len(),
                ..Default::default()
            };
        }
        viewport.area = area;
        let height = usize::from(area.height);
        viewport.offset = viewport.offset.min(lines.len().saturating_sub(height));
        let end = viewport.offset.saturating_add(height).min(lines.len());
        crate::terminal_hyperlinks::HyperlinkParagraph::new(
            &lines[viewport.offset..end],
            crate::style::accent_style().not_bold(),
        )
        .render(area, buf);
        for index in viewport.offset..end {
            let line = &lines[index];
            // Layout and cursor queries are not evidence that the person saw a line.
            if index == viewport.seen_end && line.line.width() <= usize::from(area.width) {
                viewport.seen_end += 1;
            }
        }
    }

    pub(super) fn prompt_scroll_tip(&self) -> ratatui::text::Span<'static> {
        let label = if self.focus_is_notes() {
            "pgup/pgdn".to_string()
        } else {
            ["page_up", "page_down"]
                .into_iter()
                .filter_map(|action| self.keymap.primary_hint(KeymapContext::List, action))
                .map(|hint| hint.display_label())
                .collect::<Vec<_>>()
                .join("/")
        };
        format!("{label} scroll question").dim()
    }
}
