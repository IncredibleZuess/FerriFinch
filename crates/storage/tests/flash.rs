use embedded_storage::nor_flash::{ErrorType, NorFlash, NorFlashErrorKind, ReadNorFlash};
use finch_store::{Error, MAX_SETTINGS, Store};
use md5::{Digest, Md5};

const BASE: usize = 0x50000;
const SIZE: usize = 0x70000;
const SECTOR: usize = 4096;
const TABLE: usize = 0x8000;
const IO: NorFlashErrorKind = NorFlashErrorKind::Other;

fn entry(kind: u8, subtype: u8, start: u32, size: u32, label: &[u8]) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[..4].copy_from_slice(&[0xaa, 0x50, kind, subtype]);
    bytes[4..8].copy_from_slice(&start.to_le_bytes());
    bytes[8..12].copy_from_slice(&size.to_le_bytes());
    bytes[12..12 + label.len()].copy_from_slice(label);
    bytes
}

fn prefs(start: usize) -> [u8; 32] {
    entry(1, 0x82, start as u32, SIZE as u32, b"ffprefs")
}

struct Flash {
    bytes: Vec<u8>,
    base: usize,
    words: usize,
    cut: Option<usize>,
    drop_write: bool,
    read_error: Option<u32>,
}

impl Flash {
    fn new(base: usize) -> Self {
        let mut flash = Self {
            bytes: vec![0x55; 0x200000],
            base,
            words: 0,
            cut: None,
            drop_write: false,
            read_error: None,
        };
        flash.bytes[base..base + SIZE].fill(0xff);
        flash.table(&[prefs(base)]);
        flash
    }

    fn table(&mut self, extra: &[[u8; 32]]) {
        let fixed = [
            entry(1, 2, 0x9000, 0x5000, b"nvs"),
            entry(1, 0, 0xe000, 0x2000, b"otadata"),
            entry(0, 0, 0x10000, 0x20000, b"Launcher"),
            entry(0, 0x10, 0x30000, 0x20000, b"FerriFinch"),
            entry(0, 0x11, 0x1e0000, 0x20000, b"Other"),
        ];
        let table = &mut self.bytes[TABLE..TABLE + SECTOR];
        table.fill(0xff);
        let mut pos = 0;
        for row in fixed.iter().chain(extra) {
            table[pos..pos + 32].copy_from_slice(row);
            pos += 32;
        }
        let hash = Md5::digest(&table[..pos]);
        table[pos..pos + 2].fill(0xeb);
        table[pos + 16..pos + 32].copy_from_slice(&hash);
    }

    fn mutation(&mut self, start: u32, len: usize) -> &mut [u8] {
        let offset = start as usize;
        assert!(offset >= self.base && offset + len <= self.base + 2 * SECTOR);
        assert_eq!((offset % 4, len % 4), (0, 0));
        let words = (len / 4).min(self.cut.unwrap_or(usize::MAX) - self.words);
        self.words += words;
        &mut self.bytes[offset..offset + words * 4]
    }

    fn power(&self) -> Result<(), NorFlashErrorKind> {
        if self.cut == Some(self.words) {
            Err(IO)
        } else {
            Ok(())
        }
    }
}

impl ErrorType for Flash {
    type Error = NorFlashErrorKind;
}

impl ReadNorFlash for Flash {
    const READ_SIZE: usize = 4;

    fn capacity(&self) -> usize {
        self.bytes.len()
    }

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        assert_eq!((offset % 4, bytes.len() % 4), (0, 0));
        if self.read_error == Some(offset) {
            return Err(IO);
        }
        let start = offset as usize;
        bytes.copy_from_slice(&self.bytes[start..start + bytes.len()]);
        Ok(())
    }
}

impl NorFlash for Flash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = SECTOR;

    fn write(&mut self, start: u32, data: &[u8]) -> Result<(), Self::Error> {
        if std::mem::take(&mut self.drop_write) {
            return Ok(());
        }
        let dest = self.mutation(start, data.len());
        assert!(dest.iter().all(|&x| x == 0xff));
        dest.copy_from_slice(&data[..dest.len()]);
        self.power()
    }

    fn erase(&mut self, start: u32, end: u32) -> Result<(), Self::Error> {
        assert_eq!(start as usize % SECTOR, 0);
        assert_eq!((end - start) as usize, SECTOR);
        self.mutation(start, SECTOR).fill(0xff);
        self.power()
    }
}

fn rejected(mut flash: Flash, expected: Error<NorFlashErrorKind>) {
    let before = flash.bytes.clone();
    assert_eq!(Store::open(&mut flash).err(), Some(expected));
    assert_eq!(flash.words, 0);
    assert_eq!(flash.bytes, before);
}

#[test]
fn requires_a_valid_installed_partition_table() {
    let mut flags = prefs(BASE);
    flags[28] = 1;
    let mut wrong_padding = prefs(BASE);
    wrong_padding[27] = 0x55;
    for (rows, expected) in [
        (vec![], Error::Missing),
        (
            vec![entry(1, 0x82, BASE as u32, SIZE as u32, b"ffprefs2")],
            Error::Missing,
        ),
        (
            vec![entry(1, 2, BASE as u32, SIZE as u32, b"ffprefs")],
            Error::Partition,
        ),
        (
            vec![entry(0, 0x11, BASE as u32, SIZE as u32, b"ffprefs")],
            Error::Partition,
        ),
        (
            vec![entry(1, 0x82, BASE as u32, 0x2000, b"ffprefs")],
            Error::Partition,
        ),
        (vec![flags], Error::Partition),
        (vec![wrong_padding], Error::Partition),
        (vec![prefs(BASE), prefs(0xd0000)], Error::Partition),
        (
            vec![prefs(BASE), entry(1, 2, 0xbf000, 4096, b"other")],
            Error::Table,
        ),
        (vec![prefs(BASE - SECTOR)], Error::Table),
        (vec![prefs(TABLE)], Error::Table),
        (vec![prefs(BASE + 1)], Error::Table),
        (vec![prefs(0x200000)], Error::Table),
        (vec![prefs(0xfffff000)], Error::Table),
    ] {
        let mut flash = Flash::new(BASE);
        flash.table(&rows);
        rejected(flash, expected);
    }
    for pos in [0, 12, 6 * 32, 6 * 32 + 16, 7 * 32] {
        let mut flash = Flash::new(BASE);
        flash.bytes[TABLE + pos] ^= 1;
        rejected(flash, Error::Table);
    }
}

#[test]
fn rejects_hybrid_full_and_stray_data_without_formatting() {
    for pos in [8, SECTOR + 8, SECTOR * 2, SIZE - 8] {
        let mut flash = Flash::new(BASE);
        flash.bytes[BASE + pos..BASE + pos + 8].copy_from_slice(b"littlefs");
        rejected(flash, Error::ForeignData);
    }
    let mut flash = Flash::new(BASE);
    flash.bytes[BASE..BASE + SIZE].fill(0);
    rejected(flash, Error::ForeignData);
    let mut flash = Flash::new(BASE);
    Store::open(&mut flash).unwrap().save(1, b"ok").unwrap();
    flash.words = 0;
    flash.bytes[BASE + SECTOR - 32] = 0;
    rejected(flash, Error::ForeignData);
}

#[test]
fn relocates_migrates_and_removes_both_copies_without_touching_neighbors() {
    let base = 0x121000;
    let mut flash = Flash::new(base);
    let before = flash.bytes.clone();
    let mut store = Store::open(&mut flash).unwrap();
    assert!(store.load().unwrap().settings().is_none());
    assert_eq!(store.save(0, b"bad"), Err(Error::Schema));
    assert_eq!(store.save(1, &[0; MAX_SETTINGS + 1]), Err(Error::TooLarge));
    store.save(1, &[7; MAX_SETTINGS]).unwrap();
    assert_eq!(store.reserve(32), Ok(1..=32));
    let mut store = Store::open(store.into_inner()).unwrap();
    assert_eq!(
        store.load().unwrap().settings(),
        Some((1, &[7; MAX_SETTINGS][..]))
    );
    assert_eq!(store.save(2, b"changed"), Err(Error::Schema));
    assert_eq!(store.migrate(3, 2, b"changed"), Err(Error::Schema));
    store.migrate(1, 2, b"example").unwrap();
    assert_eq!(
        store.load().unwrap().settings(),
        Some((2, b"example".as_slice()))
    );
    store.clear().unwrap();
    let mut store = Store::open(store.into_inner()).unwrap();
    assert!(store.load().unwrap().settings().is_none());
    let flash = store.into_inner();
    assert!(
        !flash.bytes[base..base + SIZE]
            .windows(7)
            .any(|w| w == b"example")
    );
    assert_eq!(Store::open(&mut *flash).unwrap().reserve(1), Ok(33..=33));
    assert_eq!(flash.bytes[..base], before[..base]);
    assert_eq!(
        flash.bytes[base + 2 * SECTOR..],
        before[base + 2 * SECTOR..]
    );
}

#[test]
fn never_wraps_or_reissues_a_reservation_after_one_bad_copy() {
    for sector in [BASE, BASE + SECTOR] {
        let mut flash = Flash::new(BASE);
        let mut store = Store::open(&mut flash).unwrap();
        assert_eq!(store.reserve(0), Err(Error::EmptyReservation));
        assert_eq!(store.reserve(u32::MAX - 1), Ok(1..=u32::MAX - 1));
        flash.bytes[sector + 24] ^= 1;
        let mut store = Store::open(&mut flash).unwrap();
        assert_eq!(store.reserve(2), Err(Error::Exhausted));
        assert_eq!(store.reserve(1), Ok(u32::MAX..=u32::MAX));
        assert_eq!(store.reserve(1), Err(Error::Exhausted));
    }
}

#[test]
fn recovers_one_corrupt_record_but_never_resets_two_bad_copies() {
    let mut flash = Flash::new(BASE);
    Store::open(&mut flash).unwrap().save(1, b"hello").unwrap();
    flash.bytes[BASE + 28] ^= 1;
    let snapshot = Store::open(&mut flash).unwrap().load().unwrap();
    assert_eq!(snapshot.settings(), Some((1, b"hello".as_slice())));
    flash.bytes[BASE + SECTOR + 12] ^= 1;
    flash.words = 0;
    rejected(flash, Error::Corrupt);
}

#[test]
fn io_errors_and_unverified_writes_fail_closed() {
    for offset in [TABLE, BASE, BASE + SECTOR, BASE + 2 * SECTOR] {
        let mut flash = Flash::new(BASE);
        flash.read_error = Some(offset as u32);
        rejected(flash, Error::Flash(IO));
    }
    let mut flash = Flash::new(BASE);
    Store::open(&mut flash).unwrap().reserve(8).unwrap();
    flash.drop_write = true;
    assert_eq!(
        Store::open(&mut flash).unwrap().reserve(8),
        Err(Error::Verify)
    );
    assert_eq!(Store::open(&mut flash).unwrap().reserve(1), Ok(9..=9));
}

#[test]
fn every_word_cut_during_updates_recovers_a_complete_snapshot() {
    let mut flash = Flash::new(BASE);
    let mut store = Store::open(&mut flash).unwrap();
    store.save(1, b"old").unwrap();
    store.reserve(64).unwrap();
    let sectors = BASE..BASE + 2 * SECTOR;
    let original = flash.bytes[sectors.clone()].to_vec();

    for operation in ["migrate", "reserve", "clear"] {
        let mut cut = 0;
        loop {
            flash.bytes[sectors.clone()].copy_from_slice(&original);
            flash.words = 0;
            flash.cut = Some(cut);
            let mut store = Store::open(&mut flash).unwrap();
            let result = match operation {
                "migrate" => store.migrate(1, 2, b"replacement"),
                "reserve" => store.reserve(16).map(|range| assert_eq!(range, 65..=80)),
                _ => store.clear(),
            };
            flash.cut = None;
            let mut reboot =
                Store::open(&mut flash).unwrap_or_else(|e| panic!("{operation} cut {cut}: {e:?}"));
            let recovered = reboot.load().unwrap();
            let old = (Some((1, b"old".as_slice())), 64);
            let new = match operation {
                "migrate" => (Some((2, b"replacement".as_slice())), 64),
                "reserve" => (old.0, 80),
                _ => (None, 64),
            };
            let state = (recovered.settings(), recovered.reserved_through());
            if result.is_ok() {
                assert_eq!(state, new);
                break;
            }
            assert_eq!(result, Err(Error::Flash(IO)));
            assert!(
                state == old || state == new,
                "{operation} cut {cut}: {state:?}"
            );
            let id = state.1 + 1;
            assert_eq!(reboot.reserve(1), Ok(id..=id));
            cut += 1;
        }
    }
}

#[test]
fn no_implicit_reinitialization_after_a_torn_first_record() {
    let mut flash = Flash::new(BASE);
    flash.cut = Some(SECTOR / 4 + 10);
    assert_eq!(
        Store::open(&mut flash).unwrap().reserve(1),
        Err(Error::Flash(IO))
    );
    flash.cut = None;
    flash.words = 0;
    rejected(flash, Error::Corrupt);
}

#[test]
fn never_downgrades_an_unknown_record_format() {
    let mut flash = Flash::new(BASE);
    Store::open(&mut flash).unwrap().save(1, b"ok").unwrap();
    let record = &mut flash.bytes[BASE..BASE + SECTOR];
    record[8..10].copy_from_slice(&2u16.to_le_bytes());
    let crc = crc32fast::hash(&record[..1052]);
    record[1052..1056].copy_from_slice(&crc.to_le_bytes());
    flash.words = 0;
    rejected(flash, Error::UnsupportedFormat);
}
