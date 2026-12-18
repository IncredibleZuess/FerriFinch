use super::{Console, Overlay};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::Rgb565 as Color,
    prelude::*,
    text::{Baseline, Text},
};
use finch_radio::Clock;
use finch_ui::{Screen, Ui};
use heapless::format;

const BG: Color = Color::new(1, 5, 5);
const INK: Color = Color::new(29, 61, 30);
const MINT: Color = Color::new(10, 57, 24);
const AMBER: Color = Color::new(31, 46, 9);

fn clock_name(clock: Clock) -> &'static str {
    match clock {
        Clock::Tcxo1V8 => "TCXO 1.8 V",
        Clock::Tcxo3V0 => "TCXO 3.0 V",
        Clock::Crystal => "Passive crystal",
    }
}

impl Console {
    pub fn draw<D: DrawTarget<Color = Color>>(
        &mut self,
        ui: &Ui,
        d: &mut D,
    ) -> Result<(), D::Error> {
        if ui.screen() != Screen::Settings {
            self.cancel();
            return ui.draw(d);
        }
        if matches!(self.overlay, Overlay::Closed) {
            ui.draw(d)?;
        } else {
            d.clear(BG)?;
        }
        let mut line = |y, text: &str, color| {
            Text::with_baseline(
                text,
                Point::new(6, y),
                MonoTextStyle::new(&FONT_6X10, color),
                Baseline::Top,
            )
            .draw(d)
            .map(|_| ())
        };
        match &self.overlay {
            Overlay::Closed => line(106, "C radio clock    P image + voice peer", AMBER),
            Overlay::Clock => {
                line(5, "Radio clock  /  Cap LoRa-1262", MINT)?;
                let current = self.clock.map(clock_name).unwrap_or("Off");
                line(22, &format!(38; "This boot    {current}").unwrap(), INK)?;
                line(39, "Match your hardware. Never guess.", AMBER)?;
                line(56, "1   TCXO 1.8 V", INK)?;
                line(70, "3   TCXO 3.0 V", INK)?;
                line(84, "X   Passive crystal", INK)?;
                line(101, "Apply region separately in Setup.", INK)?;
                line(120, "0 disable radio    Esc cancel", MINT)
            }
            Overlay::Review(clock) | Overlay::Confirm(clock) => {
                line(5, "Authorize radio for this boot?", MINT)?;
                line(24, clock_name(*clock), INK)?;
                line(43, "Check the oscillator on your cap.", AMBER)?;
                line(57, "Wrong voltage can damage hardware.", AMBER)?;
                line(76, "LongFast is public.", AMBER)?;
                let region = ui.settings().region.unwrap_or("Unset");
                line(
                    93,
                    &format!(38; "Saved region: {region}   Check limits").unwrap(),
                    INK,
                )?;
                line(120, "Y authorize   0 disable   Esc cancel", MINT)?;
                self.overlay = Overlay::Confirm(*clock);
                Ok(())
            }
            Overlay::Peer(digits) => {
                line(5, "Known peer  /  FF1 images and voice", MINT)?;
                line(22, "LongFast is public.", AMBER)?;
                line(
                    39,
                    &format!(38; "Local ID    !{:08X}", self.local).unwrap(),
                    INK,
                )?;
                let current = self.peer.map(|id| format!(9; "!{id:08X}").unwrap());
                line(
                    53,
                    &format!(38; "Peer        {}", current.as_deref().unwrap_or("None")).unwrap(),
                    INK,
                )?;
                line(72, &format!(38; "New ID      !{digits:_<8}").unwrap(), MINT)?;
                line(
                    90,
                    super::peer_id(digits, self.local)
                        .err()
                        .unwrap_or("Check the ID before saving."),
                    AMBER,
                )?;
                line(120, "Enter save    Del clear    Esc cancel", MINT)
            }
        }
    }
}
