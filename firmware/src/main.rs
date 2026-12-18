#![no_std]
#![no_main]

mod audio;

use cardputer_adv::{Backlight, Battery, Frame, FrameDisplay, Percent};
use embassy_executor::Spawner;
use embassy_futures::select::{Either3, select3};
use embassy_time::{Instant, Timer};
use esp_hal::{
    clock::CpuClock,
    efuse,
    peripherals::{BT, GPIO11},
    system::Stack,
    timer::timg::TimerGroup,
};
use esp_println::println;
use esp_rtos::embassy::Executor;
use finch_boot::{
    panel::{self, Panel, Request},
    phone::{Bridge, Identity, LINK, Link},
    runtime::{BLE, COMMANDS, GNSS, Inbox, RADIO, STORAGE, UI},
};
use finch_phone::{Session, ble};
use finch_runtime::{App, Output};
use finch_ui::{Connection, board};
use static_cell::{ConstStaticCell, StaticCell};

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

    let board = cardputer_adv::board_pins!(p);
    let (display, light) = cardputer_adv::frame_display(board.display, p.DMA_CH1).expect("LCD");
    let identity = Identity::from_mac(efuse::base_mac_address().as_bytes());
    spawner.spawn(heartbeat().unwrap());
    spawner.spawn(phone(p.BT, identity).unwrap());
    // Keep synchronous speech coding off the BLE executor. The keyboard
    // shares the codec's core-local async I2C bus.
    static STACK: ConstStaticCell<Stack<24576>> = ConstStaticCell::new(Stack::new());
    static EXECUTOR: StaticCell<Executor> = StaticCell::new();
    esp_rtos::start_second_core(p.CPU_CTRL, p.FROM_CPU_INTR1, STACK.take(), move || {
        EXECUTOR.init(Executor::new()).run(|spawner| {
            let bus = cardputer_adv::i2c(board.keyboard.i2c).expect("I2C");
            spawner.spawn(keyboard(bus, board.keyboard.interrupt).unwrap());
            spawner.spawn(audio::run(board.audio, bus).unwrap());
        })
    });
    screen(cardputer_adv::battery(board.battery), display, light).await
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

#[embassy_executor::task]
async fn keyboard(bus: &'static cardputer_adv::I2cBus, interrupt: GPIO11<'static>) {
    let mut keyboard = cardputer_adv::keyboard_on(bus, interrupt)
        .await
        .expect("keyboard");
    loop {
        match board::keys(&mut keyboard).await {
            Ok(keys) => {
                for key in keys {
                    let _ = UI.try_send(key);
                }
            }
            Err(_) => Timer::after_millis(100).await,
        }
    }
}

// Keep the App constructor's stack frame out of BLE task initialization.
#[inline(never)]
fn init_app() -> &'static mut App {
    static APP: StaticCell<App> = StaticCell::new();
    APP.init_with(App::default)
}

async fn screen(mut battery: Battery, mut display: FrameDisplay, mut light: Backlight) -> ! {
    let frame = FRAME.take();
    let app = init_app();
    let mut panel = Panel::default();
    let mut link = Link::Unavailable;
    panel::prompt(frame, "FerriFinch", BUILD).unwrap();
    display.flush(frame).await.unwrap();
    Timer::after_millis(800).await;
    let mut refresh = 0;
    loop {
        let mut dirty = false;
        let key = match select3(LINK.wait(), UI.receive(), Timer::after_millis(25)).await {
            Either3::First(state) => {
                if matches!(state, Link::Pairing(_)) {
                    audio::submit(Request::Stop);
                }
                if matches!(link, Link::Pairing(_)) || matches!(state, Link::Pairing(_)) {
                    UI.cancel_pending();
                }
                link = state;
                dirty = true;
                None
            }
            Either3::Second(key) => Some(key),
            Either3::Third(()) => None,
        };
        let now = Instant::now().as_millis();
        if let Some(key) = key
            && !matches!(link, Link::Pairing(_))
        {
            if let Some(save) = panel.key(app, now, key, audio::submit) {
                // Replace with the durable storage result before taking the next key.
                app.persisted(save, false);
                panel.notice = Some("Not saved   Storage unavailable");
            }
            dirty = true;
        }
        dirty |= audio::update(&mut panel, app);
        if matches!(link, Link::Live)
            && let Some(packet) = COMMANDS.try_receive()
        {
            COMMANDS.sample_stack();
            if finch_boot::phone::outgoing(app, &packet).is_err() {
                panel.notice = Some("Phone request rejected");
                dirty = true;
            }
        }
        // Feed app.gnss(now, bytes) and app.receive(now, raw) before polling.
        let notice = match app.poll(now) {
            Ok(None) => None,
            Ok(Some(Output::Transmit(_))) | Err(_) => {
                // Dispatch immediately once the cap is attached. Never retain a frame.
                app.radio_off(true);
                Some("Radio unavailable")
            }
            Ok(Some(Output::TimedOut(_))) => Some("No acknowledgement"),
            Ok(Some(Output::ImageDelivered)) => Some("Image acknowledged"),
            Ok(Some(Output::ImageIncomplete { .. })) => Some("Image incomplete"),
        };
        if notice.is_some() {
            panel.notice = notice;
            dirty = true;
        }
        if !dirty && now < refresh {
            continue;
        }
        refresh = now + 1000;
        let connection = match link {
            Link::Unavailable => Connection::Unavailable,
            Link::Live => Connection::Connected,
            _ => Connection::Disconnected,
        };
        app.status(Some(battery.percent().get()), connection);
        panel.draw(app, link, frame).unwrap();
        display.flush(frame).await.unwrap();
        light
            .set_brightness(Percent::new(app.ui().settings().brightness))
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
        ] {
            Timer::after_secs(1).await;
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
