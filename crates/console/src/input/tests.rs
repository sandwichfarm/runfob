use super::*;
use runfob_ui::{Control, Setting, Snapshot};

fn prompt() -> Input {
    let mut input = Input::new();
    input.action(Action::Settings, true);
    input.ui.setting = input
        .ui
        .settings()
        .iter()
        .position(|s| *s == Setting::Save)
        .unwrap();
    input.action(Action::Enter, true);
    assert_eq!(input.ui.panel, Panel::Save);
    input
}

#[test]
fn keyboard_maps_unmodified_shortcuts_and_only_repeats_navigation() {
    use Action::*;
    for (code, action) in [
        (KeyCode::Up, Up),
        (KeyCode::BackTab, Up),
        (KeyCode::Down, Down),
        (KeyCode::Tab, Down),
        (KeyCode::Left, Left),
        (KeyCode::Right, Right),
        (KeyCode::PageUp, PageUp),
        (KeyCode::PageDown, PageDown),
        (KeyCode::Enter, Enter),
        (KeyCode::Esc, Back),
        (KeyCode::Char('S'), Settings),
        (KeyCode::Char('m'), Sound),
        (KeyCode::Char('p'), Pause),
        (KeyCode::Char('r'), Runs),
        (KeyCode::Char('h'), Host),
        (KeyCode::Char('q'), Shutdown),
        (KeyCode::Char('x'), Retry),
        (KeyCode::Char('w'), Worker),
        (KeyCode::Char('t'), Period),
        (KeyCode::Char('o'), Order),
        (KeyCode::Char('c'), Chart),
    ] {
        let mut key = KeyEvent::from(code);
        assert_eq!(shortcut(key), Some(action));
        key.kind = KeyEventKind::Release;
        assert_eq!(shortcut(key), None);
        key.kind = KeyEventKind::Repeat;
        assert_eq!(
            shortcut(key).is_some(),
            matches!(action, Up | Down | Left | Right | PageUp | PageDown)
        );
    }
    assert_eq!(
        shortcut(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::ALT)),
        None
    );
    assert_eq!(shortcut(KeyCode::Char('z').into()), None);
    assert_eq!(shortcut(KeyCode::F(2).into()), None);
}

#[test]
fn save_buffer_is_keyboard_only_redacted_and_utf8_aware() {
    let mut input = prompt();
    assert!(input.keyboard(KeyCode::Enter.into()).is_none());
    assert!(!input.ui.notice.is_empty());
    let mut release = KeyEvent::from(KeyCode::Char('Z'));
    release.kind = KeyEventKind::Release;
    input.keyboard(release);
    input.keyboard(KeyCode::F(1).into());
    for c in "árvízX".chars() {
        input.keyboard(KeyCode::Char(c).into());
    }
    input.keyboard(KeyCode::Backspace.into());
    assert_eq!(input.ui.mask_len, 5);
    assert!(!format!("{:?}", input.ui).contains("árvíz"));
    assert!(input.action(Action::Enter, true).is_none());
    assert!(input.action(Action::Back, true).is_none());
    assert_eq!(input.ui.panel, Panel::Save);
    let request = input.keyboard(KeyCode::Enter.into()).unwrap();
    assert_eq!(request.command, Control::Save);
    assert_eq!(request.secret.unwrap().as_str(), "árvíz");
    assert!(input.unlock.secret.is_empty());
    assert_eq!(input.ui.mask_len, 0);
    assert_eq!(input.ui.panel, Panel::Settings);
}

#[test]
fn routine_refresh_preserves_an_in_progress_unlock_without_exposing_it() {
    let mut input = prompt();
    input.keyboard(KeyCode::Char('é').into());
    input.update(Some(input.ui.snapshot.clone()));
    assert_eq!(input.ui.panel, Panel::Save);
    assert_eq!(input.ui.mask_len, 1);
    assert_eq!(input.ui.notice, "");
    let save = input.keyboard(KeyCode::Enter.into()).unwrap();
    assert_eq!(save.secret.unwrap().as_str(), "é");
}

#[test]
fn oversized_input_is_not_silently_truncated() {
    let mut input = prompt();
    for _ in 0..=MAX_SECRET / 2 {
        input.keyboard(KeyCode::Char('é').into());
    }
    assert_eq!(input.ui.mask_len, MAX_SECRET / 2);
    assert!(input.keyboard(KeyCode::Enter.into()).is_none());
    assert!(input.ui.notice.contains("256"));
    input.keyboard(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert!(input.unlock.secret.is_empty());
    input.keyboard(KeyCode::Char('s').into());
    input.keyboard(KeyCode::Esc.into());
    assert_eq!(input.ui.panel, Panel::Settings);
    assert!(input.unlock.secret.is_empty());
}

#[test]
fn disconnect_timeout_and_detachment_wipe_edits() {
    let mut input = prompt();
    input.keyboard(KeyCode::Char('m').into());
    assert!(!input.expire(Instant::now()));
    assert!(input.expire(Instant::now() + Duration::from_secs(60)));
    assert!(input.unlock.secret.is_empty());
    assert_eq!(input.ui.panel, Panel::Settings);
    input.keyboard(KeyCode::Enter.into());
    input.keyboard(KeyCode::Char('s').into());
    input.update(None);
    assert!(input.unlock.secret.is_empty());
    assert_eq!(input.ui.notice, DISCONNECTED);
    input.update(Some(Snapshot::default()));
    assert!(input.ui.notice.is_empty());
    input.keyboard(KeyCode::Enter.into());
    input.keyboard(KeyCode::Char('q').into());
    input.update(Some(Snapshot {
        detached: true,
        ..Snapshot::default()
    }));
    assert!(input.unlock.secret.is_empty());
    assert_eq!(input.ui.panel, Panel::Settings);
}

#[test]
fn controller_and_keyboard_use_same_controls_without_passphrase() {
    let mut input = Input::new();
    let first = input.action(Action::Pause, true).unwrap();
    assert!(input.ui.gamepad);
    let second = input.keyboard(KeyCode::Char('p').into()).unwrap();
    assert!(!input.ui.gamepad);
    assert_eq!(first.command, second.command);
    assert!(first.secret.is_none() && second.secret.is_none());
}
