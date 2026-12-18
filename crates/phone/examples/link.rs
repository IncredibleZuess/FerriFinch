//! Link check only. No display or radio bridge is attached.
#![cfg_attr(target_arch = "xtensa", no_std)]
#![cfg_attr(target_arch = "xtensa", no_main)]

#[cfg(not(target_arch = "xtensa"))]
fn main() {}

#[cfg(target_arch = "xtensa")]
mod target {
    use esp_hal::{clock::CpuClock, timer::timg::TimerGroup};
    use finch_phone::{Node, Profile, Session, ble};

    esp_bootloader_esp_idf::esp_app_desc!();

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {
            core::hint::spin_loop()
        }
    }

    struct LinkCheck;

    impl ble::Bridge for LinkCheck {
        fn passkey(&mut self, _value: Option<u32>) {}
        fn poll(&mut self, _session: &mut Session<'_>) {}
    }

    #[esp_rtos::main]
    async fn main(_spawner: embassy_executor::Spawner) {
        let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
        esp_alloc::heap_allocator!(size: 96 * 1024);
        esp_rtos::start(TimerGroup::new(p.TIMG0).timer0, p.FROM_CPU_INTR0);
        let mut session = Session::new(Profile {
            local: Node {
                num: 12345,
                long_name: "Test",
                short_name: "T",
                position: None,
            },
            peers: &[],
            firmware_version: env!("CARGO_PKG_VERSION"),
            channels: &[""],
            region: 0,
            modem_preset: 0,
            hop_limit: 3,
            tx_enabled: false,
        })
        .unwrap();
        let mut address = [0; 6];
        esp_hal::rng::Rng::new().read(&mut address);
        address[5] |= 0xc0;
        let _ = ble::run(
            p.BT,
            address,
            "Finch link test",
            &mut session,
            &mut LinkCheck,
        )
        .await;
    }
}
