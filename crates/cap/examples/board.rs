#![no_std]
#![cfg(target_arch = "xtensa")]

use embassy_executor::Spawner;
use esp_hal::peripherals::{FLASH, GPIO15, UART1};
use finch_cap::{Board, Cap, Clock, Event, Ingress, Pins, gnss_task, receiver};
use finch_mesh::Channel;
use finch_provision::{Provision, open_esp32s3};
use finch_ui::{Key, Ui};

static GNSS: Ingress = Ingress::new();

pub struct Grant {
    pub local: u32,
    pub channel: Channel,
    pub image_peer: Option<u32>,
}

pub struct Controls {
    pub report: fn(&str),
    pub clock_change: fn() -> Option<Option<Clock>>,
    pub grant: fn() -> Option<Grant>,
    pub revoke: fn() -> bool,
    pub next_key: fn() -> Option<Key>,
    pub draw_if_dirty: fn(&Ui),
    pub forward: fn(u32, &str),
}

/// Call after starting esp-rtos. Keep the cap owned and in reset if flash fails.
pub async fn serve(
    spawner: Spawner,
    pins: Pins,
    flash: FLASH<'static>,
    uart: UART1<'static>,
    rx: GPIO15<'static>,
    controls: Controls,
) -> ! {
    let cap = Cap::new(pins).expect("SPI3");
    if let Ok(rx) = receiver(uart, rx) {
        spawner.spawn(gnss_task(rx, &GNSS).unwrap());
    }
    let mut store = open_esp32s3(flash);
    let Some(provision) = store
        .as_mut()
        .ok()
        .and_then(|store| Provision::boot(store).ok())
    else {
        (controls.report)("Storage unavailable");
        core::future::pending().await
    };
    let mut board = Board::new(cap, provision).expect("reset");
    loop {
        if let Some(clock) = (controls.clock_change)()
            && board.set_clock(clock).is_err()
        {
            (controls.report)("Clock setting failed");
        }
        if !board.session().connected()
            && let Some(grant) = (controls.grant)()
            && board
                .connect(grant.local, grant.channel, grant.image_peer, false)
                .await
                .is_err()
        {
            (controls.report)("Radio unavailable");
        }
        let event = board
            .service(async |s| {
                if (controls.revoke)() {
                    s.disconnect();
                }
                GNSS.drain(s.app());
                if let Some(key) = (controls.next_key)()
                    && s.key(key).is_err()
                {
                    (controls.report)("Input failed");
                }
                (controls.draw_if_dirty)(s.ui());
            })
            .await;
        match event {
            Ok(Event::Received(_, rx)) => {
                if let Some((from, text)) = rx.text {
                    (controls.forward)(from, &text);
                }
            }
            Err(_) => (controls.report)("Radio service failed"),
            _ => {}
        }
    }
}
