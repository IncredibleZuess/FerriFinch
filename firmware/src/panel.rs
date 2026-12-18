use crate::runtime::{Inbox, UiEvent};
use finch_ui::{Action, Event, Key, Status, Ui};
use heapless::{String, format};

pub type Draft = String<{ finch_ui::TEXT_LIMIT }>;
pub static DRAFTS: Inbox<Draft, 1> = Inbox::new();

pub fn key(ui: &mut Ui, input: Key) {
    match ui.update(Event::Key(input)) {
        Some(Action::Apply(mut settings)) => {
            settings.share_position = false;
            ui.update(Event::Settings(settings));
        }
        Some(Action::Send(text)) => {
            let draft = Draft::try_from(text).unwrap();
            if DRAFTS.try_send(draft).is_err() {
                ui.update(Event::SendResult { accepted: false });
            }
        }
        _ => {}
    }
}

pub fn update(ui: &mut Ui, status: &mut Status, event: UiEvent) {
    match event {
        UiEvent::Refresh => {}
        UiEvent::Radio(radio) => status.radio = radio,
        UiEvent::Incoming { from, text } => {
            let sender = format!(9; "!{from:08x}").unwrap();
            ui.update(Event::Incoming {
                from: &sender,
                text: &text,
            });
        }
        UiEvent::SendResult { accepted } => {
            ui.update(Event::SendResult { accepted });
        }
    }
    ui.update(Event::Status(*status));
}

pub fn digits(value: u32) -> String<6> {
    format!(6; "{value:06}").unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use finch_ui::{Radio, Screen};

    #[test]
    fn passkey_preserves_leading_zeroes() {
        assert_eq!(digits(42), "000042");
    }

    #[test]
    fn offline_edits_and_incoming_traffic_preserve_the_draft_until_acceptance() {
        let mut ui = Ui::new(&["US"]);
        let mut status = Status::default();
        for input in [Key::Char('a'), Key::Escape, Key::Char('b'), Key::Enter] {
            key(&mut ui, input);
        }
        assert_eq!(ui.draft(), "b");
        assert!(DRAFTS.try_receive().is_none());
        update(
            &mut ui,
            &mut status,
            UiEvent::Incoming {
                from: 9,
                text: "hello".try_into().unwrap(),
            },
        );
        assert_eq!(ui.message(), Some(("!00000009", "hello")));
        update(&mut ui, &mut status, UiEvent::Radio(Radio::Ready));
        for input in [
            Key::Tab,
            Key::Right,
            Key::Down,
            Key::Right,
            Key::Down,
            Key::Left,
            Key::Enter,
            Key::Escape,
            Key::Enter,
            Key::Enter,
        ] {
            key(&mut ui, input);
        }
        assert_eq!(ui.settings().brightness, 60);
        assert!(!ui.settings().share_position);
        assert_eq!(DRAFTS.try_receive().unwrap(), "b");
        assert_eq!(ui.screen(), Screen::Compose);
        update(
            &mut ui,
            &mut status,
            UiEvent::SendResult { accepted: false },
        );
        assert_eq!(ui.draft(), "b");
        key(&mut ui, Key::Enter);
        assert_eq!(DRAFTS.try_receive().unwrap(), "b");
        update(&mut ui, &mut status, UiEvent::SendResult { accepted: true });
        assert_eq!(ui.message(), Some(("You", "b")));
        assert!(ui.draft().is_empty());
    }
}
