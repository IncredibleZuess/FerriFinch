use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::Rgb565,
    prelude::*,
    text::{Baseline, Text},
};
use finch_ui::{Audio, Connection, Event, Fix, Key, Node, Radio, Settings, Status, Ui};
use std::{convert::Infallible, fs};

struct Display(Vec<Rgb565>);

impl OriginDimensions for Display {
    fn size(&self) -> Size {
        Size::new(240, 135)
    }
}

impl DrawTarget for Display {
    type Color = Rgb565;
    type Error = Infallible;
    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Infallible> {
        for Pixel(p, c) in pixels {
            assert!(self.bounding_box().contains(p), "out of bounds {p:?}");
            self.0[p.y as usize * 240 + p.x as usize] = c;
        }
        Ok(())
    }
}

impl Display {
    fn pixel(&self, x: usize, y: usize) -> Rgb565 {
        self.0[240 * y + x]
    }

    fn check_label(&self, x: usize, y: usize, expected: &str) {
        let mut reference = Display(vec![Rgb565::BLACK; 240 * 135]);
        Text::with_baseline(
            expected,
            Point::zero(),
            MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE),
            Baseline::Top,
        )
        .draw(&mut reference)
        .unwrap();
        let background = self.pixel(x, y);
        for dy in 0..10 {
            for dx in 0..6 * expected.len() {
                assert_eq!(
                    self.pixel(x + dx, y + dy) != background,
                    reference.pixel(dx, dy) == Rgb565::WHITE,
                    "{expected} at {dx},{dy}"
                );
            }
        }
    }
}

fn render(ui: &Ui, name: &str) -> Display {
    let mut d = Display(vec![Rgb565::MAGENTA; 240 * 135]);
    ui.draw(&mut d).unwrap();
    assert!(!d.0.contains(&Rgb565::MAGENTA));
    if std::env::var_os("FINCH_SCREENS").is_some() {
        fs::create_dir_all("target/screens").unwrap();
        let mut ppm = b"P6\n240 135\n255\n".to_vec();
        for c in &d.0 {
            ppm.extend_from_slice(&[c.r() << 3, c.g() << 2, c.b() << 3]);
        }
        fs::write(format!("target/screens/{name}.ppm"), ppm).unwrap();
    }
    d
}

#[test]
fn messages_and_cursor_fit_with_and_without_peripherals() {
    let mut ui = Ui::new(&["EU_868"]);
    render(&ui, "empty").check_label(6, 3, "BAT N/A  RF N/A  BLE N/A");
    ui.update(Event::Status(Status {
        battery_percent: Some(86),
        radio: Radio::Ready,
        phone: Connection::Connected,
    }));
    ui.update(Event::Settings(Settings {
        region: Some("EU_868"),
        ..Settings::default()
    }));
    ui.update(Event::Incoming {
        from: "Alex",
        text: "On the ridge. Can you see the beacon?",
    });
    let d = render(&ui, "message");
    d.check_label(6, 3, "BAT 86%  RF EU_868  BLE ON");
    d.check_label(6, 23, "Alex");
    d.check_label(6, 40, "On the ridge. Can you see the beacon?");
    for c in "Yes, heading north.".chars() {
        ui.update(Event::Key(Key::Char(c)));
    }
    ui.update(Event::Incoming {
        from: "Alex",
        text: "Still there?",
    });
    let d = render(&ui, "compose");
    d.check_label(216, 3, "NEW");
    d.check_label(6, 40, "Yes, heading north.");
    assert_eq!(d.pixel(120, 50), Rgb565::new(31, 46, 9));
    for _ in 0..200 {
        ui.update(Event::Key(Key::Char('A')));
    }
    let d = render(&ui, "full");
    d.check_label(6, 100, "AAAAAAAAAA");
    assert_eq!(d.pixel(66, 110), Rgb565::new(31, 46, 9));
    ui.update(Event::Key(Key::Tab));
    let d = render(&ui, "settings");
    d.check_label(107, 43, "EU_868");
    d.check_label(107, 66, "Off - local only");
}

#[test]
fn xbm_is_lsb_first_at_both_edges_and_across_rows() {
    let mut ui = Ui::new(&[]);
    for _ in 0..2 {
        ui.update(Event::Key(Key::Tab));
    }
    let mut pixels = [0; 576];
    pixels[0] = 0x81;
    pixels[1] = 0x02;
    pixels[12] = 0x01;
    pixels[575] = 0x80;
    ui.update(Event::Image {
        pixels: &pixels,
        passes: 2,
    });
    let d = render(&ui, "image");
    for y in 0..96 {
        for x in 0..192 {
            let on = matches!((x / 2, y / 2), (0 | 7 | 9, 0) | (0, 1) | (95, 47));
            assert_eq!(
                d.pixel(24 + x, 19 + y),
                if on { Rgb565::WHITE } else { Rgb565::BLACK }
            );
        }
    }
    d.check_label(6, 122, "2/4  Receiving");
}

#[test]
fn local_map_zoom_stale_fix_and_audio() {
    let mut ui = Ui::new(&[]);
    for _ in 0..3 {
        ui.update(Event::Key(Key::Tab));
    }
    let nodes = [
        Node {
            east_m: 500,
            north_m: 500,
        },
        Node {
            east_m: i32::MIN,
            north_m: 0,
        },
    ];
    ui.update(Event::Map {
        fix: Fix::Live {
            latitude_e7: -12345678,
            longitude_e7: 23000000,
        },
        nodes: &nodes,
    });
    let d = render(&ui, "map");
    d.check_label(106, 58, "Lat -1.23456");
    let dot = Rgb565::new(31, 46, 9);
    assert_eq!(d.pixel(72, 46), dot);
    ui.update(Event::Key(Key::Up));
    assert_eq!(render(&ui, "zoom").pixel(94, 24), dot);
    ui.update(Event::Map {
        fix: Fix::Stale,
        nodes: &nodes,
    });
    let d = render(&ui, "stale");
    assert_ne!(d.pixel(94, 24), dot);
    d.check_label(106, 42, "Stale fix");
    ui.update(Event::Key(Key::Tab));
    render(&ui, "unavailable").check_label(6, 54, "Audio unavailable");
    ui.update(Event::Audio(Audio::Recorded));
    render(&ui, "audio").check_label(6, 78, "P play   R record again");
}
