use esp_hal::{
    Async,
    peripherals::{GPIO15, UART1},
    uart::{Config, ConfigError, UartRx},
};

/// Cardputer-Adv + Cap LoRa-1262. Leave the GNSS command pin (GPIO13) alone.
pub fn receiver<'d>(uart: UART1<'d>, rx: GPIO15<'d>) -> Result<UartRx<'d, Async>, ConfigError> {
    Ok(UartRx::new(uart, Config::default().with_baudrate(115_200))?
        .with_rx(rx)
        .into_async())
}
