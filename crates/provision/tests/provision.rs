mod support;
use finch_mesh::{BROADCAST, Channel, Header, Message, Policy, Router};
use finch_provision::{BATCH, Clock, Error, Provision, Region, Settings, Store};
use finch_store::Error as StoreError;
use std::cell::Cell;
use support::{Flash, PREFS};

const CONFIGURED: [u8; 3] = [1, 2, 60];

#[test]
fn no_writes_on_blank_boot_and_both_radio_choices_are_required() {
    let cut = Cell::new(Some(0));
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    let mut session = Provision::boot(&mut store).unwrap();
    assert_eq!(session.settings(), Settings::new(None, None, 70).unwrap());
    assert!(!session.share_position);
    assert!(session.ids().is_none());
    assert_eq!(session.refill(), Err(Error::Disabled));
    cut.set(None);
    for (region, clock) in [(Some(Region::Us), None), (None, Some(Clock::Crystal))] {
        let mut session = Provision::boot(&mut store).unwrap();
        session
            .save(Settings::new(region, clock, 10).unwrap())
            .unwrap();
        let mut restarted = Provision::boot(&mut store).unwrap();
        assert!(restarted.settings().radio().is_none());
        assert!(restarted.ids().is_none());
        assert_eq!(restarted.refill(), Err(Error::Disabled));
    }
    assert_eq!(store.load().unwrap().reserved_through(), 0);
}

#[test]
fn roundtrip_and_reset_gps_permission() {
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    for (r, region) in [(1, Region::Eu868), (2, Region::Us)] {
        for (c, clock) in [
            (1, Clock::Crystal),
            (2, Clock::Tcxo1V8),
            (3, Clock::Tcxo3V0),
        ] {
            let mut session = Provision::boot(&mut store).unwrap();
            session.share_position = true;
            let settings = Settings::new(Some(region), Some(clock), 100).unwrap();
            session.save(settings).unwrap();
            assert_eq!(
                store.load().unwrap().settings(),
                Some((1, [r, c, 100].as_slice()))
            );
            let session = Provision::boot(&mut store).unwrap();
            assert_eq!(session.settings().radio(), Some((region, clock)));
            assert_eq!(session.settings().brightness(), 100);
            assert!(!session.share_position);
        }
    }
}

#[test]
fn unsupported_payloads_are_untouched() {
    assert!(Settings::new(None, None, 9).is_none());
    assert!(Settings::new(None, None, 101).is_none());
    for (schema, bytes) in [
        (2, CONFIGURED.as_slice()),
        (1, &[1, 2]),
        (1, &[1, 2, 60, 1]),
        (1, &[3, 1, 70]),
        (1, &[2, 4, 70]),
        (1, &[1, 1, 9]),
        (1, &[1, 1, 101]),
    ] {
        let cut = Cell::new(None);
        let mut flash = Flash::new(&cut, 1);
        let mut store = Store::open(&mut flash).unwrap();
        store.save(schema, bytes).unwrap();
        cut.set(Some(0));
        assert_eq!(
            Provision::boot(&mut store).err(),
            Some(Error::InvalidSettings)
        );
        assert_eq!(store.load().unwrap().settings(), Some((schema, bytes)));
    }
}

#[test]
fn missing_duplicate_hybrid_and_corrupt_stores_never_mount() {
    let cut = Cell::new(None);
    for (count, expected) in [
        (0, StoreError::Missing),
        (2, StoreError::Partition),
        (1, StoreError::ForeignData),
    ] {
        let mut flash = Flash::new(&cut, count);
        if count == 1 {
            flash.bytes[PREFS + 8..PREFS + 16].copy_from_slice(b"littlefs");
        }
        let before = flash.bytes.clone();
        assert_eq!(Store::open(&mut flash).err(), Some(expected));
        assert_eq!(flash.bytes, before);
    }
    let mut flash = Flash::new(&cut, 1);
    Store::open(&mut flash)
        .unwrap()
        .save(1, &CONFIGURED)
        .unwrap();
    flash.bytes[PREFS + 28] ^= 1;
    flash.bytes[PREFS + 4096 + 28] ^= 1;
    let before = flash.bytes.clone();
    assert_eq!(Store::open(&mut flash).err(), Some(StoreError::Corrupt));
    assert_eq!(flash.bytes, before);
}

#[test]
fn router_exhaustion_refill_reboot_and_clear() {
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    let mut session = Provision::boot(&mut store).unwrap();
    session
        .save(Settings::new(Some(Region::Us), Some(Clock::Crystal), 80).unwrap())
        .unwrap();
    let mut router = Router::<4, 1>::new(
        1,
        Channel::new("LongFast", &[1]).unwrap(),
        Policy {
            hops: 1,
            relay: false,
            retry_ms: 100,
            retries: 0,
            history_ms: 500,
        },
    )
    .unwrap();
    let mut send = |ids: &mut finch_mesh::PacketIds| {
        let frame = router.send(0, ids, BROADCAST, Message::Text("test"), false)?;
        Ok(Header::parse(frame.as_bytes())?.0.id)
    };
    let mut ids = session.take_ids().unwrap();
    assert!(session.take_ids().is_none());
    assert!(session.ids().is_none());
    for id in 1..=BATCH {
        assert_eq!(send(&mut ids), Ok(id));
    }
    assert_eq!(send(&mut ids), Err(finch_mesh::Error::IdsExhausted));
    session.refill().unwrap();
    assert_eq!(send(session.ids().unwrap()), Ok(BATCH + 1));
    let mut store = Store::open(&mut flash).unwrap();
    let mut session = Provision::boot(&mut store).unwrap();
    assert_eq!(send(session.ids().unwrap()), Ok(2 * BATCH + 1));
    session.save(Settings::default()).unwrap();
    assert!(session.ids().is_none());
    store.clear().unwrap();
    let mut session = Provision::boot(&mut store).unwrap();
    assert!(session.ids().is_none());
    session
        .save(Settings::new(Some(Region::Eu868), Some(Clock::Crystal), 70).unwrap())
        .unwrap();
    assert_eq!(send(session.ids().unwrap()), Ok(3 * BATCH + 1));
}

#[test]
fn power_loss_during_refill_never_reissues_a_returned_id() {
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    store.save(1, &CONFIGURED).unwrap();
    let mut session = Provision::boot(&mut store).unwrap();
    cut.set(Some(usize::MAX));
    session.refill().unwrap();
    let length = usize::MAX - cut.get().unwrap();
    assert!(length > 0);
    for bytes in (0..=length).step_by(4) {
        let cut = Cell::new(None);
        let mut flash = Flash::new(&cut, 1);
        let mut store = Store::open(&mut flash).unwrap();
        store.save(1, &CONFIGURED).unwrap();
        let mut session = Provision::boot(&mut store).unwrap();
        assert_eq!(session.ids().unwrap().take(), Ok(1));
        session.share_position = true;
        cut.set(Some(bytes));
        assert!(matches!(
            session.refill(),
            Err(Error::Store(StoreError::Flash(_)))
        ));
        assert!(session.ids().is_none());
        assert!(session.settings().radio().is_none());
        assert!(!session.share_position);
        cut.set(None);
        let mut store = Store::open(&mut flash).unwrap();
        let previous = store.load().unwrap().reserved_through();
        assert!(previous == BATCH || previous == BATCH * 2);
        if bytes == length {
            assert_eq!(previous, 2 * BATCH);
        }
        let mut session = Provision::boot(&mut store).unwrap();
        assert_eq!(session.ids().unwrap().take(), Ok(previous + 1));
    }
}

#[test]
fn uncertain_settings_writes_and_counter_exhaustion_disable_ids() {
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    store.save(1, &CONFIGURED).unwrap();
    let mut session = Provision::boot(&mut store).unwrap();
    cut.set(Some(4608));
    assert!(matches!(
        session.save(Settings::default()),
        Err(Error::Store(StoreError::Flash(_)))
    ));
    assert!(session.ids().is_none());
    assert_eq!(session.refill(), Err(Error::Disabled));
    cut.set(None);
    store.reserve(u32::MAX - BATCH).unwrap();
    assert_eq!(
        Provision::boot(&mut store).err(),
        Some(Error::Store(StoreError::Exhausted))
    );
}
