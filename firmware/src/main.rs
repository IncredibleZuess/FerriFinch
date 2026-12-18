#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_time::{Instant, Timer};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_10X20},
    pixelcolor::Rgb565,
    prelude::*,
    text::Text,
};
use esp_backtrace as _;
use esp_hal::timer::timg::TimerGroup;
use esp_println::println;

esp_bootloader_esp_idf::esp_app_desc!();

const BUILD: &str = env!("FINCH_BUILD_ID");

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    let p = esp_hal::init(esp_hal::Config::default());
    let timers = TimerGroup::new(p.TIMG0);
    esp_rtos::start(timers.timer0, p.FROM_CPU_INTR0);

    println!("FerriFinch boot {}", BUILD);
    let board = cardputer_adv::board!(p).await.expect("Cardputer-Adv");
    let (mut display, _backlight) = cardputer_adv::display(board.display).expect("LCD");
    display.clear(Rgb565::BLACK).unwrap();
    let style = MonoTextStyle::new(&FONT_10X20, Rgb565::WHITE);
    Text::new("FerriFinch", Point::new(70, 56), style)
        .draw(&mut display)
        .unwrap();
    Text::new(BUILD, Point::new(60, 86), style)
        .draw(&mut display)
        .unwrap();

    loop {
        Timer::after_secs(1).await;
        println!(
            "heartbeat {} uptime_ms={}",
            BUILD,
            Instant::now().as_millis()
        );
    }
}
