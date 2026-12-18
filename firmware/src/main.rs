#![no_std]
#![no_main]

use cardputer_adv::{Backlight, Battery, Frame, FrameDisplay, Keyboard};
use embassy_executor::Spawner;
use embassy_futures::select::{Either3, select3};
use embassy_time::{Instant, Timer};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_10X20},
    pixelcolor::Rgb565,
    prelude::*,
    text::Text,
};
use esp_hal::{clock::CpuClock, efuse, peripherals::BT, timer::timg::TimerGroup};
use esp_println::println;
use finch_boot::{
    panel::{self, DRAFTS},
    phone::{Bridge, Identity, LINK, Link},
    runtime::{BLE, COMMANDS, GNSS, Inbox, RADIO, STORAGE, UI, UiEvent},
};
use finch_phone::{Session, ble};
use finch_ui::{Connection, Status, Ui, board};
use static_cell::ConstStaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

const BUILD: &str = env!("FINCH_BUILD_ID");
static NATIVE: &[u8; 29] = b"FerriFinch native v1\0ffprefs\0";
static FRAME: ConstStaticCell<Frame> = ConstStaticCell::new(Frame::new());

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    println!("FerriFinch panic {}", BUILD);
    loop {
        core::hint::spin_loop()
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    core::hint::black_box(NATIVE);
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_alloc::heap_allocator!(size: 96 * 1024);
    esp_rtos::start(TimerGroup::new(p.TIMG0).timer0, p.FROM_CPU_INTR0);
    println!("FerriFinch boot {}", BUILD);

    let board = cardputer_adv::board!(p).await.expect("Cardputer-Adv");
    let (display, light) = cardputer_adv::frame_display(board.display, p.DMA_CH1).expect("LCD");
    let identity = Identity::from_mac(efuse::base_mac_address().as_bytes());
    spawner.spawn(heartbeat().unwrap());
    spawner.spawn(phone(p.BT, identity).unwrap());
    screen(board.keyboard, board.battery, display, light).await
}

#[embassy_executor::task]
async fn phone(bt: BT<'static>, identity: Identity) {
    let mut session = Session::new(identity.profile(BUILD)).unwrap();
    let mut bridge = Bridge::default();
    bridge.reset(Link::Disconnected);
    let name = heapless::format!(20; "FerriFinch {:04X}", identity.node & 0xffff).unwrap();
    let _ = ble::run(bt, identity.address, &name, &mut session, &mut bridge).await;
    bridge.reset(Link::Unavailable);
    println!("BLE unavailable");
}

async fn screen(
    mut keyboard: Keyboard,
    mut battery: Battery,
    mut display: FrameDisplay,
    mut light: Backlight,
) -> ! {
    let frame = FRAME.take();
    let mut ui = Ui::new(&[]);
    let mut status = Status::default();
    let mut link = Link::Unavailable;
    prompt(frame, "FerriFinch", BUILD);
    display.flush(frame).await.unwrap();
    Timer::after_millis(800).await;
    loop {
        status.battery_percent = Some(battery.percent().get());
        status.phone = match link {
            Link::Unavailable => Connection::Unavailable,
            Link::Live => Connection::Connected,
            _ => Connection::Disconnected,
        };
        panel::update(&mut ui, &mut status, UiEvent::Refresh);
        if let Link::Pairing(value) = link {
            prompt(frame, "BLE pairing", &panel::digits(value));
            display.flush(frame).await.unwrap();
        } else {
            board::present(&ui, frame, &mut display, &mut light)
                .await
                .unwrap();
        }
        match select3(LINK.wait(), board::keys(&mut keyboard), UI.receive()).await {
            Either3::First(state) => link = state,
            Either3::Second(Ok(keys)) => {
                if !matches!(link, Link::Pairing(_)) {
                    for input in keys {
                        panel::key(&mut ui, input);
                    }
                }
            }
            Either3::Second(Err(_)) => Timer::after_millis(100).await,
            Either3::Third(event) => panel::update(&mut ui, &mut status, event),
        }
    }
}

fn prompt(frame: &mut Frame, title: &str, detail: &str) {
    frame.clear(Rgb565::BLACK).unwrap();
    let style = MonoTextStyle::new(&FONT_10X20, Rgb565::WHITE);
    for (line, y) in [(title, 56), (detail, 86)] {
        Text::new(line, Point::new(120 - line.len() as i32 * 5, y), style)
            .draw(frame)
            .unwrap();
    }
}

#[embassy_executor::task]
async fn heartbeat() {
    loop {
        for report in [
            || report("ui", &UI),
            || report("radio", &RADIO),
            || report("storage", &STORAGE),
            || report("gnss", &GNSS),
            || report("ble", &BLE),
            || report("commands", &COMMANDS),
            || report("drafts", &DRAFTS),
        ] {
            Timer::after_secs(1).await;
            let _ = UI.try_send(UiEvent::Refresh);
            let heap = esp_alloc::HEAP.stats();
            println!(
                "heartbeat {} uptime_ms={} heap_used={} heap_peak={}",
                BUILD,
                Instant::now().as_millis(),
                heap.current_usage,
                heap.max_usage
            );
            report();
        }
    }
}

fn report<T, const N: usize>(name: &str, inbox: &Inbox<T, N>) {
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
