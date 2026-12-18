use crate::{Error as ProtocolError, Frame, Session};
use trouble_host::att::AttRsp;
use trouble_host::prelude::*;

pub(crate) const SERVICE_UUID: u128 = 0x6ba1b218_15a8_461f_9fa8_5dcae273eafd;

#[gatt_server(connections_max = 1)]
pub(crate) struct Server {
    pub(crate) mesh: Mesh,
}

#[gatt_service(uuid = SERVICE_UUID)]
pub(crate) struct Mesh {
    #[characteristic(
        uuid = "f75c76d2-129e-4dad-a1dd-7866124401e7",
        write,
        permissions(authenticated)
    )]
    pub(crate) to_radio: heapless::Vec<u8, 504>,
    #[characteristic(
        uuid = "2c55e69e-4993-11ed-b878-0242ac120002",
        read,
        permissions(authenticated)
    )]
    pub(crate) from_radio: heapless::Vec<u8, 510>,
    #[characteristic(
        uuid = "ed9da18c-a800-4f66-a670-aa7547e34453",
        read,
        notify,
        permissions(authenticated)
    )]
    pub(crate) from_num: u32,
}

#[test]
fn stock_characteristics_require_authenticated_access() {
    use PermissionLevel::{AuthenticationRequired, NotAllowed};

    let server = Server::new_default("Test").unwrap();
    let table = server.table();
    let mesh = &server.mesh;
    let mut service = [0; 16];
    assert_eq!(
        table
            .read(mesh.to_radio.handle - 2, 0, &mut service)
            .unwrap(),
        16
    );
    assert_eq!(
        service,
        0x6ba1b218_15a8_461f_9fa8_5dcae273eafdu128.to_le_bytes()
    );
    for (handle, uuid, read, write) in [
        (
            mesh.to_radio.handle,
            0xf75c76d2_129e_4dad_a1dd_7866124401e7u128,
            NotAllowed,
            AuthenticationRequired,
        ),
        (
            mesh.from_radio.handle,
            0x2c55e69e_4993_11ed_b878_0242ac120002,
            AuthenticationRequired,
            NotAllowed,
        ),
        (
            mesh.from_num.handle,
            0xed9da18c_a800_4f66_a670_aa7547e34453,
            AuthenticationRequired,
            NotAllowed,
        ),
    ] {
        assert_eq!(table.uuid(handle), Some(Uuid::new_long(uuid.to_le_bytes())));
        let permissions = table.permissions(handle).unwrap();
        assert_eq!(permissions.read, read);
        assert_eq!(permissions.write, write);
    }
    let cccd = mesh.from_num.cccd_handle().unwrap().handle();
    assert_eq!(
        table.permissions(cccd).unwrap().write,
        AuthenticationRequired
    );
}

pub(crate) fn att_error(error: ProtocolError) -> AttErrorCode {
    match error {
        ProtocolError::Unauthorized => AttErrorCode::INSUFFICIENT_AUTHENTICATION,
        ProtocolError::NotSynced => AttErrorCode::INSUFFICIENT_AUTHORISATION,
        ProtocolError::Malformed => AttErrorCode::VALUE_NOT_ALLOWED,
        ProtocolError::TooLong => AttErrorCode::INVALID_ATTRIBUTE_VALUE_LENGTH,
        ProtocolError::Full => AttErrorCode::INSUFFICIENT_RESOURCES,
        ProtocolError::Unsupported => AttErrorCode::REQUEST_NOT_SUPPORTED,
    }
}

/// ATT Read Blob must continue the previous read without advancing the FIFO.
#[derive(Default)]
pub(crate) struct ReadCursor(Frame);

impl ReadCursor {
    pub(crate) fn response(
        &mut self,
        session: &mut Session<'_>,
        offset: Option<u16>,
        mtu: u16,
    ) -> Result<AttRsp<'_>, AttErrorCode> {
        if offset.is_none() {
            self.0 = session.read().map_err(att_error)?;
        }
        let rest = self
            .0
            .get(usize::from(offset.unwrap_or(0))..)
            .ok_or(AttErrorCode::INVALID_OFFSET)?;
        let data = &rest[..rest.len().min(usize::from(mtu.saturating_sub(1)))];
        Ok(if offset.is_some() {
            AttRsp::ReadBlob { data }
        } else {
            AttRsp::Read { data }
        })
    }
}

#[test]
fn read_blob_continues_one_value() {
    use crate::{Node, Profile};

    let mut session = Session::new(Profile {
        local: Node {
            num: 12345,
            long_name: "Finch",
            short_name: "F",
            position: None,
        },
        peers: &[],
        firmware_version: "test",
        channels: &[""],
        region: 0,
        modem_preset: 0,
        hop_limit: 3,
        tx_enabled: false,
    })
    .unwrap();
    session.authenticated();
    session.write(&[24, 1]).unwrap();
    let mut cursor = ReadCursor::default();
    cursor.response(&mut session, None, 23).unwrap();
    let AttRsp::Read { data } = cursor.response(&mut session, None, 23).unwrap() else {
        panic!()
    };
    assert_eq!(data.len(), 22);
    assert_eq!(data[0], 0x22);
    let AttRsp::ReadBlob { data } = cursor.response(&mut session, Some(22), 23).unwrap() else {
        panic!()
    };
    assert!(data.ends_with(b"\x1a\x01F"));
    assert!(matches!(
        cursor.response(&mut session, Some(u16::MAX), 23),
        Err(AttErrorCode::INVALID_OFFSET)
    ));
    let AttRsp::Read { data } = cursor.response(&mut session, None, 23).unwrap() else {
        panic!()
    };
    assert_eq!(data[0], 0x6a);
}
