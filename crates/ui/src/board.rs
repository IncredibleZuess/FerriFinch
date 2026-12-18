//! ESP32-S3 adapter for cardputer-adv 0.5.

use crate::{Key, Ui};
use cardputer_adv::{
    Backlight, Error, Frame, FrameDisplay, Keyboard, Percent,
    keys::{Arrow, KeyInput},
};

pub fn key(input: KeyInput) -> Option<Key> {
    Some(match input {
        KeyInput::Char(c) => Key::Char(c),
        KeyInput::Enter => Key::Enter,
        KeyInput::Backspace => Key::Backspace,
        KeyInput::Delete => Key::Delete,
        KeyInput::Tab => Key::Tab,
        KeyInput::Escape => Key::Escape,
        KeyInput::Arrow(Arrow::Up) => Key::Up,
        KeyInput::Arrow(Arrow::Down) => Key::Down,
        KeyInput::Arrow(Arrow::Left) => Key::Left,
        KeyInput::Arrow(Arrow::Right) => Key::Right,
        _ => return None,
    })
}

pub async fn keys(keyboard: &mut Keyboard) -> Result<impl Iterator<Item = Key> + use<>, Error> {
    Ok(keyboard.wait_for_inputs().await?.filter_map(key))
}

pub async fn present(
    ui: &Ui,
    frame: &mut Frame,
    display: &mut FrameDisplay,
    light: &mut Backlight,
) -> Result<(), Error> {
    let Ok(()) = ui.draw(frame);
    display.flush(frame).await?;
    light.set_brightness(Percent::new(ui.settings().brightness))
}

/// Local-only keyboard and display exercise for issue 18. Run from an
/// initialized Embassy executor. No radio, storage or phone is required.
pub async fn loopback(
    keyboard: &mut Keyboard,
    battery: &mut cardputer_adv::Battery,
    frame: &mut Frame,
    display: &mut FrameDisplay,
    light: &mut Backlight,
) -> Result<(), Error> {
    use crate::{Action, Event, Radio, Status, TEXT_LIMIT};
    let mut ui = Ui::new(&[]);
    loop {
        ui.update(Event::Status(Status {
            battery_percent: Some(battery.percent().get()),
            radio: Radio::Loopback,
            ..Status::default()
        }));
        present(&ui, frame, display, light).await?;
        for input in keys(keyboard).await? {
            match ui.update(Event::Key(input)) {
                Some(Action::Send(text)) => {
                    let echo = heapless::String::<TEXT_LIMIT>::try_from(text).unwrap();
                    ui.update(Event::SendResult { accepted: true });
                    ui.update(Event::Incoming {
                        from: "Loopback",
                        text: &echo,
                    });
                }
                Some(Action::Apply(mut settings)) => {
                    settings.share_position = false;
                    ui.update(Event::Settings(settings));
                }
                _ => {}
            }
        }
    }
}
