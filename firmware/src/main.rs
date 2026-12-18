#![no_std]
#![no_main]

mod audio;

use cardputer_adv::{Backlight, Battery, Frame, FrameDisplay, Percent};
use embassy_executor::Spawner;
use embassy_time::{Instant, Timer};
use embedded_storage::nor_flash::NorFlash;
use esp_hal::{
    clock::CpuClock,
    efuse,
    peripherals::{BT, GPIO11},
    system::Stack,
    timer::timg::TimerGroup,
};
use esp_println::println;
use esp_rtos::embassy::Executor;
use esp_storage::FlashStorage;
use finch_boot::{
    panel::{self, Panel, Request},
    phone::{Bridge, Identity, LINK, Link},
    runtime::{BLE, COMMANDS, Inbox, UI},
};
use finch_cap::{Board, Cap, Event, Ingress, Pins, gnss_task, receiver};
use finch_phone::{Session, ble};
use finch_provision::{Provision, Store};
use finch_runtime::Output;
use finch_ui::{Connection, board};
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

const BUILD: &str = env!("FINCH_BUILD_ID");
static NATIVE: &[u8; 29] = b"FerriFinch native v1\0ffprefs\0";
static GNSS: Ingress = Ingress::new();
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
    let local = identity.node;
    let cap = Cap::new(Pins {
        spi: p.SPI3,
        sck: p.GPIO40,
        miso: p.GPIO39,
        mosi: p.GPIO14,
        nss: p.GPIO5,
        reset: p.GPIO3,
        busy: p.GPIO6,
        dio1: p.GPIO4,
        sd_cs: p.GPIO12,
    })
    .expect("SPI3");
    let mut panel = Panel::new(local);
    match receiver(p.UART1, p.GPIO15) {
        Ok(rx) => spawner.spawn(gnss_task(rx, &GNSS).unwrap()),
        Err(_) => panel.notice = Some("GNSS unavailable"),
    }
    let mut store = Store::open(FlashStorage::new(p.FLASH).multicore_auto_park());
    let provision = store
        .as_mut()
        .ok()
        .and_then(|store| Provision::boot(store).ok());
    if provision.is_none() {
        panel.notice = Some("No storage   Local only   No saves");
    }
    let mut device = init_board(cap, provision);
    device.defer_saves();
    finch_boot::phone::radio(device.session().settings().region, false);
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
    screen(
        &mut device,
        panel,
        cardputer_adv::battery(board.battery),
        display,
        light,
    )
    .await
}

// Keep the board constructor off the BLE initialization and RF dispatch stacks.
#[inline(never)]
fn init_board<'a>(
    cap: Cap,
    provision: Option<Provision<'a, FlashStorage<'static>>>,
) -> Board<'a, FlashStorage<'static>, Cap> {
    Board::new(cap, provision).expect("cap reset")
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

async fn screen<F: NorFlash>(
    device: &mut Board<'_, F, Cap>,
    mut panel: Panel,
    mut battery: Battery,
    mut display: FrameDisplay,
    mut light: Backlight,
) -> ! {
    let frame = FRAME.take();
    let mut link = Link::Unavailable;
    panel::prompt(frame, "FerriFinch", BUILD).unwrap();
    display.flush(frame).await.unwrap();
    Timer::after_millis(800).await;
    let mut refresh = 0;
    let mut saving = false;
    loop {
        let mut change = None;
        let event = device
            .service(async |session| {
                let now = Instant::now().as_millis();
                let mut dirty = now >= refresh || (saving && !session.saving());
                if let Some(state) = LINK.try_take() {
                    if matches!(state, Link::Pairing(_)) {
                        audio::submit(Request::Stop);
                        panel.console.cancel();
                    }
                    if matches!(link, Link::Pairing(_)) || matches!(state, Link::Pairing(_)) {
                        UI.cancel_pending();
                    }
                    link = state;
                    dirty = true;
                }
                GNSS.drain(session.app());
                dirty |= audio::update(&mut panel, session.app());
                dirty |= panel.notes(session.app());
                if !matches!(link, Link::Pairing(_))
                    && !session.saving()
                    && let Some(key) = UI.try_receive()
                {
                    UI.sample_stack();
                    change = panel.key(session, now, key, audio::submit);
                    dirty = true;
                }
                finch_boot::phone::radio(session.settings().region, session.connected());
                if matches!(link, Link::Live)
                    && let Some(packet) = COMMANDS.try_receive()
                {
                    COMMANDS.sample_stack();
                    if finch_boot::phone::outgoing(session.app(), &packet).is_err() {
                        panel.notice = Some("Phone request rejected");
                        dirty = true;
                    }
                }
                if !dirty {
                    return;
                }
                saving = session.saving();
                refresh = now + 1000;
                let connection = match link {
                    Link::Unavailable => Connection::Unavailable,
                    Link::Live => Connection::Connected,
                    _ => Connection::Disconnected,
                };
                let app = session.app();
                app.status(Some(battery.percent().get()), connection);
                let reviewing = panel.console.reviewing();
                panel.draw(app, now, link, frame).unwrap();
                display.flush(frame).await.unwrap();
                light
                    .set_brightness(Percent::new(app.ui().settings().brightness))
                    .unwrap();
                if reviewing {
                    // Discard keys typed before the hardware warning was visible.
                    UI.cancel_pending();
                }
            })
            .await;
        if !matches!(event, Ok(Event::Idle)) {
            refresh = 0;
        }
        match event {
            Ok(Event::Received(_, rx)) => {
                if let Some(receipt) = &rx.receipt {
                    panel.notice = Some(if receipt.error == 0 {
                        "Message acknowledged"
                    } else {
                        "Message rejected"
                    });
                }
                if rx.dropped_response {
                    panel.notice = Some("Reply queue full   Response lost");
                }
                if matches!(link, Link::Live)
                    && !LINK.signaled()
                    && let Some(packet) = finch_boot::phone::incoming(rx)
                    && BLE.try_send(packet).is_err()
                {
                    panel.notice = Some("Phone queue full   Update lost");
                }
            }
            Ok(Event::Runtime(output)) => {
                panel.notice = Some(match output {
                    Output::TimedOut(_) => "No acknowledgement",
                    Output::ImageDelivered => "Image acknowledged",
                    Output::ImageIncomplete { .. } => "Image incomplete",
                    Output::Transmit(_) => unreachable!("Board owns transmission"),
                })
            }
            Ok(Event::Idle) => {
                if let Some(change) = change {
                    panel.apply(device, change).await;
                    refresh = 0;
                }
            }
            Ok(Event::Sent) => {}
            Err(error) => panel.notice = Some(panel::error_message(error)),
        }
        let session = device.session();
        if !session.connected() {
            panel.console.revoke();
        }
        finch_boot::phone::radio(session.settings().region, session.connected());
    }
}

#[embassy_executor::task]
async fn heartbeat() {
    loop {
        for report in [
            || report("ui", &UI),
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
