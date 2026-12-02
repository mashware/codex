use super::*;
use crate::render::renderable::Renderable;
use crossterm::event::KeyModifiers;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

fn long_question(options: bool) -> AsyncQuestions {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut editor = AsyncQuestions::new(
        AppEventSender::new(tx),
        true,
        true,
        true,
        RuntimeKeymap::defaults(),
    );
    let title = (1..=24)
        .map(|line| format!("PROMPT_{line:02}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    editor.append(
        "long",
        &[AsyncUserInputQuestion {
            title: format!("{title}\n\nPROMPT_END"),
            options: options.then(|| vec!["ANSWER_ONE".into(), "ANSWER_TWO".into()]),
        }],
    );
    editor.set_expanded(true);
    editor
}

fn paint(editor: &AsyncQuestions, width: u16) -> String {
    let area = Rect::new(0, 0, width, 12);
    let mut buffer = Buffer::empty(area);
    editor.render(area, &mut buffer);
    (0..area.height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn page_to_end(editor: &mut AsyncQuestions, width: u16) -> String {
    let mut text = paint(editor, width);
    for _ in 0..100 {
        if text.contains("PROMPT_END") {
            return text;
        }
        editor.handle_key_event(KeyCode::PageDown.into());
        text = paint(editor, width);
    }
    panic!("the complete question is unreachable: {text}");
}

#[test]
fn paging_a_long_prompt_reveals_every_line_without_changing_the_answer() {
    let mut editor = long_question(true);
    let first = paint(&editor, 40);
    assert!(
        first.contains("ANSWER_ONE"),
        "an answer must remain visible: {first}"
    );
    assert!(
        first.contains("scroll question"),
        "paging must be discoverable: {first}"
    );
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(
        editor.submission.is_none(),
        "an unread prompt must not authorize its choice"
    );

    let mut seen = first;
    for _ in 0..100 {
        if seen.contains("PROMPT_END") {
            break;
        }
        editor.handle_key_event(KeyCode::PageDown.into());
        assert_eq!(editor.selected_option_index(), Some(0));
        seen.push_str(&paint(&editor, 40));
    }
    for line in 1..=24 {
        assert!(seen.contains(&format!("PROMPT_{line:02}")));
    }
    assert!(seen.contains("PROMPT_END"));
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(
        editor.submission.is_some(),
        "reading the question should enable its visible choice"
    );
}

#[test]
fn prompt_paging_preserves_other_and_freeform_drafts() {
    for options in [false, true] {
        let mut editor = long_question(options);
        if options {
            editor.focus_other();
        }
        editor.handle_paste("my retained answer".into());
        paint(&editor, 40);
        let page = KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE);
        assert!(
            !editor.handles_key_as_editing(page),
            "the prompt page must escape composer routing"
        );
        let last = page_to_end(&mut editor, 40);
        assert!(last.contains("PROMPT_END"));
        assert!(last.contains("my retained answer"));
        assert_eq!(editor.composer.current_text(), "my retained answer");
        assert!(editor.submission.is_none());
    }
}

#[test]
fn skipped_prompt_pages_or_reflow_do_not_authorize_unread_text() {
    let mut editor = long_question(true);
    paint(&editor, 40);
    editor.handle_key_event(KeyCode::PageDown.into());
    editor.handle_key_event(KeyCode::PageDown.into());
    page_to_end(&mut editor, 40);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(
        editor.submission.is_none(),
        "two page events before a paint skipped unread lines"
    );

    for _ in 0..100 {
        editor.handle_key_event(KeyCode::PageUp.into());
        if paint(&editor, 40).contains("PROMPT_01") {
            break;
        }
    }
    page_to_end(&mut editor, 40);
    paint(&editor, 30);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(
        editor.submission.is_none(),
        "reflow must invalidate previous line coverage"
    );
    page_to_end(&mut editor, 30);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(editor.submission.is_some());
}

#[test]
fn prompt_and_oversized_option_can_both_be_read_without_moving_selection() {
    let mut editor = long_question(true);
    editor.state.pending[0].question.options.as_mut().unwrap()[0] =
        format!("{}OPTION_END", "Detail.\n\n".repeat(30));
    page_to_end(&mut editor, 40);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(
        editor.submission.is_none(),
        "the choice still has unread lines"
    );
    let mut text = paint(&editor, 40);
    for _ in 0..200 {
        if text.contains("OPTION_END") {
            break;
        }
        editor.handle_key_event(KeyCode::PageDown.into());
        text = paint(&editor, 40);
        assert_eq!(editor.selected_option_index(), Some(0));
    }
    assert!(text.contains("OPTION_END"));
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(editor.submission.take().is_some());
    editor.handle_key_event(KeyCode::PageUp.into());
    let previous = paint(&editor, 40);
    assert!(
        previous.contains("PROMPT_END"),
        "PageUp should read the choice before leaving the prompt's last page"
    );
    assert!(!previous.contains("OPTION_END"));
}

#[test]
fn a_replacement_question_at_the_same_index_requires_its_own_rendered_pages() {
    let mut editor = long_question(true);
    page_to_end(&mut editor, 40);
    editor.accept_answer();
    editor.append(
        "replacement",
        &[AsyncUserInputQuestion {
            title: format!("{}PROMPT_END", "New prompt.\n\n".repeat(24)),
            options: Some(vec!["Replacement answer".into()]),
        }],
    );
    paint(&editor, 40);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(editor.submission.is_none());
    page_to_end(&mut editor, 40);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(editor.submission.is_some());
}

#[test]
fn layout_queries_and_collapsed_or_empty_views_do_not_authorize_prompt_lines() {
    let mut editor = long_question(true);
    paint(&editor, 40);
    editor.cursor_pos(Rect::new(0, 0, 40, 1000));
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(
        editor.submission.is_none(),
        "a large layout query is not a painted question"
    );
    page_to_end(&mut editor, 40);
    let empty = Rect::new(0, 0, 0, 0);
    editor.render(empty, &mut Buffer::empty(empty));
    paint(&editor, 40);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(editor.submission.is_none());
    paint(&editor, 40);
    page_to_end(&mut editor, 40);
    editor.set_expanded(false);
    editor.set_expanded(true);
    paint(&editor, 40);
    editor.handle_key_event(KeyCode::Enter.into());
    assert!(editor.submission.is_none());
}

#[test]
fn configured_chat_actions_keep_priority_over_prompt_paging() {
    let mut editor = long_question(true);
    let config =
        toml::from_str("[chat]\nskip_question = 'f12'\n[list]\npage_down = 'f12'").unwrap();
    editor.set_keymap(&RuntimeKeymap::from_config(&config).unwrap());
    paint(&editor, 40);
    editor.handle_key_event(KeyCode::F(12).into());
    assert_eq!(
        editor.unanswered_count(),
        0,
        "the configured skip must not scroll the prompt instead"
    );
    assert!(editor.submission.is_none());
}

#[test]
fn inline_history_search_keeps_its_page_keys_while_the_prompt_overflows() {
    for options in [false, true] {
        let mut editor = long_question(options);
        if options {
            editor.focus_other();
        }
        editor.composer.record_replayed_user_message_history(
            crate::bottom_pane::HistoryEntry::new("earlier answer".into()),
        );
        editor.handle_paste("original answer".into());
        paint(&editor, 40);
        let saved = editor.capture();
        editor.handle_key_event(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        editor.handle_key_event(KeyCode::Char('e').into());
        let page = KeyEvent::from(KeyCode::PageDown);
        assert!(editor.handles_key_as_editing(page));
        editor.handle_key_event(page);
        assert!(paint(&editor, 40).contains("PROMPT_01"));
        assert_eq!(editor.capture(), saved);
        assert!(editor.submission.is_none());
    }
}
