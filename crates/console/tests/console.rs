use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::Rgb565,
    prelude::*,
    text::{Baseline, Text},
};
use finch_console::{Action, Console};
use finch_radio::Clock;
use finch_ui::{
    Event,
    Key::*,
    Screen::{self, Settings},
    Ui,
};
use std::convert::Infallible;

const LOCAL: u32 = 0x00ab_cdef;

struct Frame(Vec<Rgb565>);

impl OriginDimensions for Frame {
    fn size(&self) -> Size {
        Size::new(240, 135)
    }
}

impl DrawTarget for Frame {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Infallible> {
        for Pixel(p, c) in pixels {
            assert!(self.bounding_box().contains(p), "off screen at {p:?}");
            self.0[p.y as usize * 240 + p.x as usize] = c;
        }
        Ok(())
    }
}

impl Frame {
    fn blank() -> Self {
        Self(vec![Rgb565::MAGENTA; 240 * 135])
    }

    fn label(&self, y: usize, text: &str) {
        let mut reference = Self::blank();
        Text::with_baseline(
            text,
            Point::new(6, 0),
            MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE),
            Baseline::Top,
        )
        .draw(&mut reference)
        .unwrap();
        let row = &self.0[y * 240..(y + 10) * 240];
        for (i, c) in row.iter().enumerate() {
            assert_eq!(
                *c != row[0],
                reference.0[i] == Rgb565::WHITE,
                "{text} at pixel {i}"
            );
        }
    }
}

fn render(console: &mut Console) -> Frame {
    let mut ui = Ui::new(&["US"]);
    for key in [Tab, Down, Down] {
        ui.update(Event::Key(key));
    }
    let mut frame = Frame::blank();
    console.draw(&ui, &mut frame).unwrap();
    assert!(!frame.0.contains(&Rgb565::MAGENTA));
    frame
}

fn type_keys(console: &mut Console, text: &str) {
    for key in text.chars() {
        assert_eq!(console.key(Settings, Char(key)), Action::Handled);
    }
}

#[test]
fn only_setup_intercepts_shortcuts_and_region_still_uses_ui() {
    let mut console = Console::new(LOCAL);
    let mut ui = Ui::new(&["US"]);
    for screen in [
        Screen::Messages,
        Screen::Compose,
        Screen::Audio,
        Screen::Image,
        Screen::Map,
    ] {
        for key in "cCpP".chars() {
            assert_eq!(console.key(screen, Char(key)), Action::Pass);
        }
    }
    for key in [Tab, Right, Char('C'), Escape, Enter] {
        if console.key(ui.screen(), key) == Action::Pass
            && let Some(finch_ui::Action::Apply(s)) = ui.update(Event::Key(key))
        {
            ui.update(Event::Settings(s));
        }
    }
    assert_eq!(ui.settings().region, Some("US"));
    assert_eq!(console.clock(), None);
    let frame = render(&mut console);
    frame.label(106, "C radio clock    P image + voice peer");
    frame.label(122, "Applied   Tab image   Esc messages");
}

#[test]
fn each_clock_needs_a_rendered_warning_then_explicit_authorization() {
    for (choice, clock, label) in [
        ('1', Clock::Tcxo1V8, "TCXO 1.8 V"),
        ('3', Clock::Tcxo3V0, "TCXO 3.0 V"),
        ('X', Clock::Crystal, "Passive crystal"),
    ] {
        let mut console = Console::new(LOCAL);
        type_keys(&mut console, "cy");
        render(&mut console).label(22, "This boot    Off");
        for key in [Enter, Tab, Char(choice), Char('Y')] {
            assert_eq!(console.key(Settings, key), Action::Handled);
        }
        assert_eq!(console.clock(), None);
        let frame = render(&mut console);
        frame.label(24, label);
        frame.label(57, "Wrong voltage can damage hardware.");
        frame.label(76, "LongFast is public.");
        assert_eq!(console.key(Settings, Enter), Action::Handled);
        assert_eq!(console.key(Settings, Char('y')), Action::Radio(Some(clock)));
        assert_eq!(console.clock(), Some(clock));
        type_keys(&mut console, "C");
        render(&mut console).label(22, &format!("This boot    {label}"));
        assert_eq!(console.key(Settings, Char('0')), Action::Radio(None));
        assert_eq!(console.clock(), None);
    }
}

#[test]
fn pairing_can_cancel_a_pending_confirmation() {
    let mut console = Console::new(LOCAL);
    type_keys(&mut console, "cx");
    render(&mut console);
    console.cancel();
    assert_eq!(console.key(Settings, Char('Y')), Action::Pass);
    assert_eq!(console.clock(), None);
}

#[test]
fn peer_edits_preserve_leading_zeroes_and_can_be_cancelled_or_cleared() {
    let mut console = Console::new(LOCAL);
    type_keys(&mut console, "p000000a");
    let frame = render(&mut console);
    frame.label(22, "LongFast is public.");
    frame.label(39, "Local ID    !00ABCDEF");
    frame.label(72, "New ID      !000000A_");
    assert_eq!(console.key(Settings, Backspace), Action::Handled);
    type_keys(&mut console, "0A");
    assert_eq!(console.key(Settings, Enter), Action::Peer(Some(10)));
    type_keys(&mut console, "P1234aBcD");
    render(&mut console).label(53, "Peer        !0000000A");
    assert_eq!(console.key(Settings, Escape), Action::Handled);
    assert_eq!(console.peer(), Some(10));
    type_keys(&mut console, "p");
    assert_eq!(console.key(Settings, Delete), Action::Peer(None));
    assert_eq!(console.peer(), None);
}

#[test]
fn reject_invalid_peer_without_replacing_the_previous_one() {
    let mut console = Console::new(LOCAL);
    type_keys(&mut console, "pFfFfFfFe");
    assert_eq!(
        console.key(Settings, Enter),
        Action::Peer(Some(0xffff_fffe))
    );
    for id in [
        "",
        "0000000",
        "00000000",
        "00000001",
        "00000009",
        "ffffffff",
        "00abcdef",
        "12345678g",
        "123g45678",
        "123456789",
    ] {
        type_keys(&mut console, "P");
        type_keys(&mut console, id);
        assert_eq!(console.key(Settings, Enter), Action::Handled, "{id}");
        render(&mut console);
        assert_eq!(console.key(Settings, Escape), Action::Handled);
        assert_eq!(console.peer(), Some(0xffff_fffe));
        assert_eq!(console.clock(), None);
    }
}
