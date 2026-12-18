use Event::Key;
use finch_ui::{Action, Audio, Event, Key::*, Radio, Screen, Settings, Status, TEXT_LIMIT, Ui};

fn radio(radio: Radio) -> Event<'static> {
    Event::Status(Status {
        radio,
        ..Status::default()
    })
}

#[test]
fn edit_cancel_retry_and_loopback() {
    let mut ui = Ui::new(&[]);
    ui.update(radio(Radio::Loopback));
    for key in [Char('x'), Escape, Enter, Char(' '), Enter] {
        assert_eq!(ui.update(Key(key)), None);
    }
    assert_eq!(ui.draft(), " ");
    for key in [
        Backspace,
        Char('h'),
        Char('x'),
        Char('!'),
        Left,
        Left,
        Delete,
        Char('i'),
    ] {
        ui.update(Key(key));
    }
    assert_eq!(ui.draft(), "hi!");
    ui.update(Event::Incoming {
        from: "Alex",
        text: "Ready?",
    });
    assert_eq!(ui.screen(), Screen::Compose);
    assert_eq!(ui.message(), Some(("Alex", "Ready?")));
    assert_eq!(ui.update(Key(Enter)), Some(Action::Send("hi!")));
    assert_eq!(ui.update(Key(Enter)), None);
    ui.update(Key(Escape));
    ui.update(Event::SendResult { accepted: false });
    assert_eq!(ui.draft(), "hi!");
    ui.update(Key(Enter));
    let Some(Action::Send(payload)) = ui.update(Key(Enter)) else {
        panic!()
    };
    let echo = payload.to_owned();
    ui.update(Event::SendResult { accepted: true });
    assert_eq!(ui.draft(), "");
    ui.update(Event::Incoming {
        from: "Loop",
        text: &echo,
    });
    assert_eq!(ui.screen(), Screen::Messages);
    assert_eq!(ui.message(), Some(("Loop", "hi!")));
    ui.update(Key(Up));
    assert_eq!(ui.message(), Some(("You", "hi!")));
    ui.update(Key(Up));
    assert_eq!(ui.message(), Some(("Alex", "Ready?")));
}

#[test]
fn draft_and_history_have_bounds() {
    let mut ui = Ui::new(&[]);
    for c in "a".repeat(TEXT_LIMIT + 1).chars() {
        ui.update(Key(Char(c)));
    }
    assert_eq!(ui.draft(), "a".repeat(TEXT_LIMIT));
    ui.update(Key(Escape));
    for i in 0..10 {
        ui.update(Event::Incoming {
            from: &i.to_string(),
            text: "\n🚀",
        });
    }
    for _ in 0..10 {
        ui.update(Key(Up));
    }
    assert_eq!(ui.message(), Some(("2", " ?")));
    ui.update(Event::Incoming {
        from: "next",
        text: &"x".repeat(201),
    });
    assert_eq!(ui.message(), Some(("3", " ?")));
    ui.update(Key(Escape));
    assert!(ui.message().unwrap().1.ends_with("..."));
}

#[test]
fn only_applied_regions_unlock_sending_and_sharing_is_opt_in() {
    let mut ui = Ui::new(&["EU_868", "US"]);
    ui.update(radio(Radio::Ready));
    ui.update(Key(Char('a')));
    assert_eq!(ui.update(Key(Enter)), None);
    for key in [Tab, Right, Down, Right, Escape] {
        ui.update(Key(key));
    }
    assert_eq!(ui.settings(), Settings::default());
    for key in [Tab, Left, Down, Down, Left] {
        ui.update(Key(key));
    }
    let applied = Settings {
        region: Some("US"),
        share_position: false,
        brightness: 60,
    };
    assert_eq!(ui.update(Key(Enter)), Some(Action::Apply(applied)));
    ui.update(Event::Settings(Settings {
        region: Some("unknown"),
        ..applied
    }));
    ui.update(Key(Escape));
    ui.update(Key(Enter));
    assert_eq!(ui.update(Key(Enter)), None);
    ui.update(Event::Settings(applied));
    assert_eq!(ui.update(Key(Enter)), Some(Action::Send("a")));
    for key in [Tab, Down, Right] {
        ui.update(Key(key));
    }
    assert_eq!(
        ui.update(Key(Enter)),
        Some(Action::Apply(Settings {
            share_position: true,
            ..applied
        }))
    );
}

#[test]
fn media_actions_require_the_right_state() {
    let mut ui = Ui::new(&[]);
    ui.update(Key(Tab));
    ui.update(Key(Tab));
    let pixels = [42; 576];
    ui.update(Event::Image {
        pixels: &pixels,
        passes: 4,
    });
    assert_eq!(ui.update(Key(Enter)), None);
    ui.update(radio(Radio::Loopback));
    ui.update(Event::Image {
        pixels: &pixels,
        passes: 3,
    });
    assert_eq!(ui.update(Key(Enter)), None);
    ui.update(Event::Image {
        pixels: &pixels,
        passes: 4,
    });
    assert_eq!(ui.update(Key(Enter)), Some(Action::SendImage(&pixels)));
    ui.update(Key(Tab));
    assert_eq!(ui.update(Key(Enter)), Some(Action::RefreshMap));
    ui.update(Key(Tab));
    assert_eq!(ui.update(Key(Char('r'))), None);
    ui.update(Event::Audio(Audio::Idle));
    assert_eq!(ui.update(Key(Char('r'))), Some(Action::Record));
    ui.update(Event::Audio(Audio::Recording));
    assert_eq!(ui.update(Key(Enter)), Some(Action::Stop));
    ui.update(Event::Audio(Audio::Recorded));
    assert_eq!(ui.update(Key(Char('p'))), Some(Action::Play));
    ui.update(Event::Audio(Audio::Playing));
    assert_eq!(ui.update(Key(Tab)), Some(Action::Stop));
    assert_eq!(ui.screen(), Screen::Messages);
}
