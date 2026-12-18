//! ESP32-S3 peripheral. The caller owns the display and radio queues.
use crate::{Action, Session};
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Ticker};
use esp_hal::peripherals::BT;
use esp_radio::ble::controller::{BleConnector, BleConnectorError, BleInitError};
use esp_rtos as _;
use trouble_host::att::{AttClient, AttReq};
use trouble_host::prelude::*;

use crate::gatt::{Mesh, ReadCursor, SERVICE_UUID, Server, att_error};

pub trait Bridge {
    /// Render six digits including leading zeros. Clear the display on None.
    fn passkey(&mut self, value: Option<u32>);
    /// Drain pop_command and enqueue incoming packets without blocking.
    fn poll(&mut self, session: &mut Session<'_>);
}

#[derive(Debug)]
pub enum RunError {
    Init(BleInitError),
    InvalidAdvertisement,
    Host(BleHostError<BleConnectorError>),
}

/// Advertise and reconnect until the host or controller fails.
/// Supply a unique static random address in little-endian order.
pub async fn run(
    bt: BT<'_>,
    address: [u8; 6],
    name: &str,
    session: &mut Session<'_>,
    bridge: &mut impl Bridge,
) -> Result<(), RunError> {
    session.disconnect();
    let server = Server::new_default(name).map_err(|_| RunError::InvalidAdvertisement)?;
    let mut adv = [0; 31];
    let mut scan = [0; 31];
    let adv_len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteServiceUuids128(&[SERVICE_UUID.to_le_bytes()]),
        ],
        &mut adv,
    )
    .map_err(|_| RunError::InvalidAdvertisement)?;
    let scan_len = AdStructure::encode_slice(
        &[AdStructure::CompleteLocalName(name.as_bytes())],
        &mut scan,
    )
    .map_err(|_| RunError::InvalidAdvertisement)?;

    let connector = BleConnector::new(bt, Default::default()).map_err(RunError::Init)?;
    let controller = ExternalController::<_, 4>::new(connector);
    let mut resources = HostResources::<_, DefaultPacketPool, 1, 2>::new();
    let stack = trouble_host::new(controller, &mut resources)
        .set_random_address(Address::random(address))
        .set_io_capabilities(IoCapabilities::DisplayOnly)
        .build();
    let mut runner = stack.runner();
    let mut peripheral = stack.peripheral();
    let serve = async {
        loop {
            let advertiser = peripheral
                .advertise(
                    &Default::default(),
                    Advertisement::ConnectableScannableUndirected {
                        adv_data: &adv[..adv_len],
                        scan_data: &scan[..scan_len],
                    },
                )
                .await?;
            let raw = match advertiser.accept().await {
                Ok(raw) => raw,
                Err(Error::Timeout) => continue,
                Err(e) => return Err(e.into()),
            };
            let conn = raw.with_attribute_server(&server)?;
            if connected(&conn, &server.mesh, session, bridge)
                .await
                .is_err()
            {
                conn.raw().disconnect();
            }
            bridge.passkey(None);
            session.disconnect();
        }
    };
    let result = match select(runner.run(), serve).await {
        Either::First(result) | Either::Second(result) => result,
    };
    bridge.passkey(None);
    session.disconnect();
    result.map_err(RunError::Host)
}

async fn connected(
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    mesh: &Mesh,
    session: &mut Session<'_>,
    bridge: &mut impl Bridge,
) -> Result<(), Error> {
    conn.set(&mesh.from_num, &0)?;
    conn.raw().set_bondable(true)?;
    conn.raw().request_security()?;
    let mut ticker = Ticker::every(Duration::from_millis(50));
    let mut last_num = 0;
    let mut cursor = ReadCursor::default();
    loop {
        if let Either::First(event) = select(conn.next(), ticker.next()).await {
            match event {
                GattConnectionEvent::Disconnected { .. } => return Ok(()),
                GattConnectionEvent::PassKeyDisplay(key) => bridge.passkey(Some(key.value())),
                GattConnectionEvent::PairingFailed(_) | GattConnectionEvent::BondLost => {
                    return Err(Error::InvalidValue);
                }
                GattConnectionEvent::PairingComplete { security_level, .. }
                | GattConnectionEvent::Encrypted { security_level, .. } => {
                    bridge.passkey(None);
                    if !security_level.authenticated() {
                        return Err(Error::InvalidValue);
                    }
                    session.authenticated();
                }
                GattConnectionEvent::Gatt { event } => match event {
                    GattEvent::Write(write) if write.handle() == mesh.to_radio.handle => {
                        let queued = matches!(
                            write.payload().incoming(),
                            AttClient::Request(AttReq::ExecuteWrite { .. })
                        );
                        let action = write.with_data(|offset, data| {
                            if offset != 0 {
                                return Err(AttErrorCode::INVALID_OFFSET);
                            }
                            session.write(data).map_err(att_error)
                        });
                        match action {
                            Ok(action) => {
                                write.accept_unprocessed()?.send().await;
                                if action == Action::Disconnect {
                                    conn.raw().disconnect();
                                    return Ok(());
                                }
                            }
                            Err(err) => {
                                write.reject(err)?.send().await;
                                // Trouble retains rejected prepared bytes until disconnect.
                                if queued {
                                    return Err(Error::Att(err));
                                }
                            }
                        }
                    }
                    GattEvent::Read(read) if read.handle() == mesh.from_radio.handle => {
                        let offset = match read.payload().incoming() {
                            AttClient::Request(AttReq::ReadBlob { offset, .. }) => Some(offset),
                            _ => None,
                        };
                        match cursor.response(session, offset, conn.raw().att_mtu()) {
                            Ok(response) => read.into_payload().reply(response).await?,
                            Err(err) => read.reject(err)?.send().await,
                        }
                    }
                    GattEvent::Other(other)
                        if matches!(other.payload().incoming(),
                            AttClient::Request(AttReq::PrepareWrite { handle, offset, value })
                            if handle != mesh.to_radio.handle || usize::from(offset) + value.len() > 504
                        ) =>
                    {
                        other
                            .reject(AttErrorCode::INVALID_ATTRIBUTE_VALUE_LENGTH)?
                            .send()
                            .await
                    }
                    event => event.accept()?.send().await,
                },
                _ => {}
            }
        }
        if session.is_live() {
            bridge.poll(session);
        }
        if let Ok(num) = session.from_num()
            && num != last_num
        {
            mesh.from_num.notify(conn, &num, true).await?;
            last_num = num;
        }
    }
}
