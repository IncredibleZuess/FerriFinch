#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_time::{Instant, Timer};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_10X20},
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
    text::Text,
};
use esp_backtrace as _;
use esp_hal::timer::timg::TimerGroup;
use esp_println::println;
use finch_boot::runtime::{BLE, GNSS, Inbox, RADIO, STORAGE, UI, UiEvent};

esp_bootloader_esp_idf::esp_app_desc!();

const BUILD: &str = env!("FINCH_BUILD_ID");

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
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

    spawner.spawn(heartbeat().unwrap());
    let pulse = Rectangle::new(Point::new(116, 100), Size::new(8, 8));
    loop {
        let UiEvent::Heartbeat(lit) = UI.receive().await;
        let color = if lit { Rgb565::GREEN } else { Rgb565::BLACK };
        pulse
            .into_styled(PrimitiveStyle::with_fill(color))
            .draw(&mut display)
            .unwrap();
    }
}

#[embassy_executor::task]
async fn heartbeat() {
    let mut lit = false;
    loop {
        for report in [
            || report("ui", &UI),
            || report("radio", &RADIO),
            || report("storage", &STORAGE),
            || report("gnss", &GNSS),
            || report("ble", &BLE),
        ] {
            Timer::after_secs(1).await;
            lit = !lit;
            let _ = UI.try_send(UiEvent::Heartbeat(lit));
            println!(
                "heartbeat {} uptime_ms={}",
                BUILD,
                Instant::now().as_millis()
            );
            report();
        }
    }
}

fn report<T: Copy, const N: usize>(name: &str, inbox: &Inbox<T, N>) {
    let stats = inbox.stats();
    println!(
        "{} bytes={} depth={}/{} peak={} rejected={} cancelled={} stack_sample_max={}",
        name,
        size_of_val(inbox),
        stats.depth,
        N,
        stats.high_water,
        stats.rejected,
        stats.cancelled,
        stats.sampled_stack_peak,
    );
}
