use crate::{Audio, COLUMNS, Connection, Delivery, Fix, Radio, Screen, TEXT_LIMIT, Ui, printable};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::Rgb565 as Color,
    prelude::*,
    primitives::Rectangle,
    text::{Baseline, Text},
};
use heapless::format;

const BG: Color = Color::new(1, 5, 5);
const BAR: Color = Color::new(3, 12, 9);
const INK: Color = Color::new(29, 61, 30);
const MINT: Color = Color::new(10, 57, 24);
const AMBER: Color = Color::new(31, 46, 9);

fn label<D: DrawTarget<Color = Color>>(
    d: &mut D,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
) -> Result<(), D::Error> {
    Text::with_baseline(
        text,
        Point::new(x, y),
        MonoTextStyle::new(&FONT_6X10, color),
        Baseline::Top,
    )
    .draw(d)?;
    Ok(())
}

fn area(x: i32, y: i32, w: u32, h: u32) -> Rectangle {
    Rectangle::new(Point::new(x, y), Size::new(w, h))
}

impl Ui {
    /// Paint one 240 x 135 frame at the origin.
    pub fn draw<D: DrawTarget<Color = Color>>(&self, d: &mut D) -> Result<(), D::Error> {
        d.clear(BG)?;
        d.fill_solid(&area(0, 0, 240, 16), BAR)?;
        let battery = self
            .status
            .battery_percent
            .filter(|n| *n <= 100)
            .map(|n| format!(8; "{n}%").unwrap());
        let rf = match self.status.radio {
            Radio::Unavailable => "N/A",
            Radio::Offline => "OFF",
            Radio::Loopback => "LOOP",
            Radio::Ready => self.settings.region.unwrap_or("UNSET"),
        };
        let phone = match self.status.phone {
            Connection::Unavailable => "N/A",
            Connection::Connected => "ON",
            Connection::Disconnected => "OFF",
        };
        let status = format!(48;
            "BAT {}  RF {}  BLE {}",
            battery.as_deref().unwrap_or("N/A"),
            printable::<10>(rf),
            phone
        )
        .unwrap();
        label(d, 6, 3, &status, INK)?;
        if self.unread {
            label(d, 216, 3, "NEW", AMBER)?;
        }

        let mut footer = "Tab next   Esc messages";
        let info;
        match self.screen {
            Screen::Messages => {
                if let Some((from, body)) = self.message() {
                    let count = self.messages.len();
                    let title =
                        format!(48; "{}    {}/{}", from, count - self.older, count).unwrap();
                    label(d, 6, 23, &title, MINT)?;
                    message(d, body)?;
                } else {
                    label(d, 6, 24, "FerriFinch  /  Messages", MINT)?;
                    label(d, 6, 56, "No messages yet", INK)?;
                    label(d, 6, 74, "Start typing to compose.", INK)?;
                }
                footer = if self.draft.state == Delivery::Failed {
                    "Enter retry draft   Tab setup"
                } else if !self.draft.text.is_empty() {
                    "Enter resume draft   Tab setup"
                } else {
                    "Enter write   Up/Down read   Tab setup"
                };
            }
            Screen::Compose => {
                let title =
                    format!(48; "Compose   {}/{}", self.draft.text.len(), TEXT_LIMIT).unwrap();
                label(d, 6, 23, &title, MINT)?;
                message(d, self.draft())?;
                let i = self.draft.cursor;
                d.fill_solid(
                    &area(
                        6 + 6 * (i % COLUMNS) as i32,
                        50 + 12 * (i / COLUMNS) as i32,
                        5,
                        2,
                    ),
                    AMBER,
                )?;
                footer = match self.draft.state {
                    Delivery::Sending => "Sending...   Esc messages",
                    Delivery::Failed => "Send failed   Enter retry   Esc cancel",
                    Delivery::Editing => self
                        .send_block()
                        .unwrap_or("Enter send   Esc cancel   Tab setup"),
                };
            }
            Screen::Settings => {
                label(d, 6, 22, "Setup   Up/Down select   </> change", MINT)?;
                let s = self.proposed;
                let brightness = format!(8; "{}%", s.brightness).unwrap();
                for (index, (name, value)) in [
                    ("RF region", s.region.unwrap_or("Unset - TX off")),
                    (
                        "GPS sharing",
                        if s.share_position {
                            "ON"
                        } else {
                            "Off - local only"
                        },
                    ),
                    ("Backlight", &brightness),
                ]
                .iter()
                .enumerate()
                {
                    let y = 43 + 23 * index as i32;
                    let color = if self.row == index {
                        d.fill_solid(&area(4, y - 5, 232, 20), MINT)?;
                        BG
                    } else {
                        INK
                    };
                    label(d, 10, y, name, color)?;
                    label(d, 107, y, &printable::<20>(value), color)?;
                }
                footer = if s == self.settings {
                    "Applied   Tab image   Esc messages"
                } else {
                    "Enter apply   Esc discard"
                };
            }
            Screen::Image => {
                if let Some((pixels, passes)) = &self.image {
                    d.fill_contiguous(
                        &area(24, 19, 192, 96),
                        (0..96).flat_map(|y| {
                            (0..192).map(move |x| {
                                let byte = pixels[y / 2 * 12 + x / 16];
                                if byte & (1 << ((x / 2) % 8)) != 0 {
                                    Color::WHITE
                                } else {
                                    Color::BLACK
                                }
                            })
                        }),
                    )?;
                    let hint = if *passes == 4 {
                        self.send_block().unwrap_or("Enter send   Tab map")
                    } else {
                        "Receiving   Tab map"
                    };
                    info = format!(48; "{passes}/4  {hint}").unwrap();
                    footer = &info;
                } else {
                    label(d, 6, 24, "Image  /  96 x 48", MINT)?;
                    label(d, 6, 56, "No image received or loaded", INK)?;
                }
            }
            Screen::Map => {
                self.draw_map(d)?;
                footer = "Up/Down zoom   Enter fix   Tab audio";
            }
            Screen::Audio => {
                label(d, 6, 24, "Voice note", MINT)?;
                let (state, controls) = match self.audio {
                    Audio::Unavailable => ("Audio unavailable", ""),
                    Audio::Idle => ("Ready", "R record"),
                    Audio::Recorded => ("Clip ready", "P play   R record again"),
                    Audio::Playing => ("Playing", "Enter stop"),
                    Audio::Recording => ("Recording", "Enter stop"),
                };
                label(d, 6, 54, state, INK)?;
                label(d, 6, 78, controls, AMBER)?;
                footer = "Tab messages";
            }
        }
        d.fill_solid(&area(0, 118, 240, 17), BAR)?;
        label(d, 6, 122, footer, MINT)
    }

    fn draw_map<D: DrawTarget<Color = Color>>(&self, d: &mut D) -> Result<(), D::Error> {
        d.fill_solid(&area(5, 21, 93, 93), BAR)?;
        d.fill_solid(&area(51, 22, 1, 91), BG)?;
        d.fill_solid(&area(6, 67, 91, 1), BG)?;
        label(d, 9, 24, "N", INK)?;
        label(d, 106, 24, "Nearby nodes", MINT)?;
        let state = match self.fix {
            Fix::Unavailable => "GPS unavailable",
            Fix::Searching => "Seeking fix",
            Fix::Stale => "Stale fix",
            Fix::Live {
                latitude_e7,
                longitude_e7,
            } => {
                for node in &self.nodes {
                    let range = self.range_m;
                    if node.east_m.unsigned_abs().max(node.north_m.unsigned_abs()) <= range as u32 {
                        let x = 51 + node.east_m * 43 / range;
                        let y = 67 - node.north_m * 43 / range;
                        d.fill_solid(&area(x - 1, y - 1, 3, 3), AMBER)?;
                    }
                }
                d.fill_solid(&area(49, 65, 5, 5), MINT)?;
                for (y, name, value) in [(58, "Lat", latitude_e7), (71, "Lon", longitude_e7)] {
                    let n = value.unsigned_abs();
                    let sign = if value < 0 { "-" } else { "" };
                    let coord = format!(24;
                        "{name} {sign}{}.{:05}",
                        n / 10000000,
                        n % 10000000 / 100
                    )
                    .unwrap();
                    label(d, 106, y, &coord, INK)?;
                }
                "GPS live"
            }
        };
        label(d, 106, 42, state, INK)?;
        let range = format!(24; "Range {} m", self.range_m).unwrap();
        label(d, 106, 87, &range, INK)?;
        label(
            d,
            106,
            102,
            if self.settings.share_position {
                "Sharing ON"
            } else {
                "Local only"
            },
            AMBER,
        )
    }
}

fn message<D: DrawTarget<Color = Color>>(d: &mut D, text: &str) -> Result<(), D::Error> {
    for (row, bytes) in text.as_bytes().chunks(COLUMNS).enumerate() {
        label(
            d,
            6,
            40 + 12 * row as i32,
            core::str::from_utf8(bytes).unwrap(),
            INK,
        )?;
    }
    Ok(())
}
