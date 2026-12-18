use super::{Aircraft, State, Time};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_5X8},
    pixelcolor::Rgb565 as Color,
    prelude::*,
    primitives::{Circle, Line, PrimitiveStyle, Rectangle},
    text::{Baseline, Text},
};
use finch_geo::{Gnss, Map};
use heapless::{String, format};

fn coordinate(value: i32) -> String<10> {
    let sign = if value < 0 { '-' } else { '+' };
    let units = (value.unsigned_abs() + 500) / 1000;
    format!(10; "{sign}{}.{:04}", units / 10000, units % 10000).unwrap()
}

impl Aircraft {
    /// Redraw the entire north-up 240 by 135 RGB565 frame at least once per second.
    pub fn draw<D: DrawTarget<Color = Color>>(
        &self,
        display: &mut D,
        now: Time,
        gnss: &Gnss,
        radius_m: u32,
    ) -> Result<(), D::Error> {
        display.clear(Color::BLACK)?;
        let map = Map::new(gnss, now.ms / 1000, radius_m);
        let mut label = |x, y, text: &str, color| {
            let style = MonoTextStyle::new(&FONT_5X8, color);
            Text::with_baseline(text, Point::new(x, y), style, Baseline::Top)
                .draw(display)
                .map(|_| ())
        };
        label(2, 4, "ADS-B", Color::CYAN)?;
        label(2, 18, "Observer", Color::CYAN)?;
        if let Some(map) = &map {
            let point = map.observer();
            label(2, 30, &coordinate(point.latitude_i()), Color::WHITE)?;
            label(2, 41, &coordinate(point.longitude_i()), Color::WHITE)?;
            label(2, 62, "Radius", Color::CYAN)?;
            label(
                2,
                74,
                &format!(10; "{} m", map.radius_m()).unwrap(),
                Color::WHITE,
            )?;
        } else {
            label(2, 30, "No map", Color::YELLOW)?;
        }
        label(2, 120, "NO NAV", Color::YELLOW)?;
        label(118, 0, "N", Color::CYAN)?;
        label(186, 18, "Feed", Color::CYAN)?;
        let feed = self.feed(now);
        if now.utc().is_none() {
            label(186, 30, "No UTC", Color::YELLOW)?;
        } else {
            let age;
            let status = match self.state {
                State::Idle => "Idle",
                State::Waiting { .. } if self.waiting(now) => "Waiting",
                State::Waiting { .. } | State::TimedOut => "Timeout",
                State::Expired => "Expired",
                State::Ready { .. } if feed.is_none() => "Expired",
                State::Ready { .. } => {
                    let (snapshot, utc) = feed.as_ref().unwrap();
                    let seconds = snapshot.age_s(*utc).unwrap();
                    age = format!(10; "{seconds} s").unwrap();
                    &age
                }
            };
            label(186, 30, status, Color::WHITE)?;
            if !self.waiting(now) {
                label(186, 108, "[Enter]", Color::CYAN)?;
                label(186, 120, "Request", Color::WHITE)?;
            }
        }
        let Some(map) = map else { return Ok(()) };
        let center = Point::new(Map::CENTER.0.into(), Map::CENTER.1.into());
        let guide = PrimitiveStyle::with_stroke(Color::CYAN, 1);
        Circle::with_center(center, u32::from(Map::RADIUS_PX) * 2 + 1)
            .into_styled(guide)
            .draw(display)?;
        for offset in [Point::new(3, 0), Point::new(0, 3)] {
            Line::new(center - offset, center + offset)
                .into_styled(guide)
                .draw(display)?;
        }
        if let Some((snapshot, utc)) = feed {
            for plot in snapshot.plots(&map, utc) {
                let at = Point::new(plot.x.into(), plot.y.into());
                Rectangle::with_center(at, Size::new(3, 3))
                    .into_styled(PrimitiveStyle::with_fill(Color::YELLOW))
                    .draw(display)?;
            }
        }
        Ok(())
    }
}
