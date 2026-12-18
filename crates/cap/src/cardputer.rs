use super::{Clock, Packet, Radio, RadioError, Region};
use crate::Ingress;
use embassy_time::Timer;
use esp_hal::{Async, uart::UartRx};
pub use finch_geo::cap::receiver;
pub use finch_radio::cardputer::{Cap, Pins};

// LongFast takes about 2.16 seconds for a full 255-byte packet. The radio
// driver's host deadline must cover the entire packet, even after sync.
const WINDOW_MS: u32 = 3000;

impl Radio for Cap {
    fn reset(&mut self) -> Result<(), RadioError> {
        Cap::reset(self)
    }

    async fn init(&mut self, region: Region, clock: Clock) -> Result<(), RadioError> {
        Cap::init(self, region, clock).await
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        Cap::send(self, bytes, WINDOW_MS).await
    }

    async fn receive(&mut self, bytes: &mut [u8; 255]) -> Result<Packet, RadioError> {
        Cap::receive(self, bytes, WINDOW_MS).await
    }
}

#[embassy_executor::task]
pub async fn gnss_task(mut rx: UartRx<'static, Async>, ingress: &'static Ingress) {
    let mut bytes = [0; 128];
    loop {
        match rx.read_async(&mut bytes).await {
            Ok(0) | Err(_) => {
                ingress.reset_line();
                Timer::after_millis(10).await;
            }
            Ok(n) => ingress.push(super::now(), &bytes[..n]),
        }
    }
}
