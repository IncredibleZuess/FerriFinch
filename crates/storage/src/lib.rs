#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

use core::ops::RangeInclusive;
use embedded_storage::nor_flash::NorFlash;

mod partition;

const SECTOR: u32 = 4096;
pub const MAX_SETTINGS: usize = 1024;
const MAGIC: &[u8; 8] = b"FFPREFS!";
const FORMAT: u16 = 1;
const DATA: usize = 28;
const CRC: usize = DATA + MAX_SETTINGS;
const COMMIT: usize = CRC + 4;
const RECORD: usize = COMMIT + 4;
const FOOTER: u32 = SECTOR - 8;

#[repr(align(4))]
struct Aligned<const N: usize>([u8; N]);

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Flash(E),
    Geometry,
    Table,
    Missing,
    Partition,
    ForeignData,
    UnsupportedFormat,
    Corrupt,
    Schema,
    TooLarge,
    EmptyReservation,
    Exhausted,
    Verify,
}

/// A validated settings snapshot. The application owns the payload schema.
#[repr(align(4))]
pub struct Snapshot([u8; RECORD]);

impl Snapshot {
    fn generation(&self) -> u64 {
        u64::from_le_bytes(self.0[16..24].try_into().unwrap())
    }

    /// Highest packet ID already reserved, including IDs skipped at restart.
    pub fn reserved_through(&self) -> u32 {
        u32::from_le_bytes(self.0[24..28].try_into().unwrap())
    }

    /// Returns the application schema version and payload, or None after clear.
    pub fn settings(&self) -> Option<(u16, &[u8])> {
        let bytes = &self.0;
        let schema = u16::from_le_bytes([bytes[10], bytes[11]]);
        let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        (schema != 0).then_some((schema, &bytes[DATA..DATA + len]))
    }

    fn replace(&mut self, schema: u16, data: &[u8]) {
        let bytes = &mut self.0;
        bytes[10..12].copy_from_slice(&schema.to_le_bytes());
        bytes[12..16].copy_from_slice(&(data.len() as u32).to_le_bytes());
        bytes[DATA..CRC].fill(0xff);
        bytes[DATA..DATA + data.len()].copy_from_slice(data);
    }

    fn seal(&mut self) -> Option<()> {
        let generation = self.generation().checked_add(1)?;
        let bytes = &mut self.0;
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..10].copy_from_slice(&FORMAT.to_le_bytes());
        bytes[16..24].copy_from_slice(&generation.to_le_bytes());
        let crc = crc32fast::hash(&bytes[..CRC]);
        bytes[CRC..COMMIT].copy_from_slice(&crc.to_le_bytes());
        bytes[COMMIT..].fill(0);
        Some(())
    }
}

/// Exclusive owner of the flash driver. Launcher must not repartition while mounted.
pub struct Store<F> {
    flash: F,
    base: u32,
}

#[cfg(all(feature = "esp32s3", target_arch = "xtensa"))]
pub fn open_esp32s3(
    flash: esp_storage::Flash<'_>,
) -> Result<Store<esp_storage::FlashStorage<'_>>, Error<esp_storage::FlashStorageError>> {
    Store::open(esp_storage::FlashStorage::new(flash))
}

fn erased(bytes: &[u8]) -> bool {
    bytes.iter().all(|&byte| byte == 0xff)
}

fn check_blank<F: NorFlash>(
    flash: &mut F,
    mut start: u32,
    end: u32,
) -> Result<(), Error<F::Error>> {
    let mut buf = Aligned([0; 512]);
    while start < end {
        let len = buf.0.len().min((end - start) as usize);
        flash.read(start, &mut buf.0[..len]).map_err(Error::Flash)?;
        if buf.0[..len] != [0xff; 512][..len] {
            return Err(Error::ForeignData);
        }
        start += len as u32;
    }
    Ok(())
}

#[expect(
    clippy::large_enum_variant,
    reason = "Fixed stack storage on a no-alloc target"
)]
enum Slot {
    Blank,
    Damaged,
    Valid(Snapshot),
}

impl<F: NorFlash> Store<F> {
    /// Read-only discovery. Only an entirely erased partition is considered new.
    pub fn open(mut flash: F) -> Result<Self, Error<F::Error>> {
        let base = partition::discover(&mut flash)?;
        check_blank(&mut flash, base + 2 * SECTOR, base + partition::SIZE)?;
        let mut store = Self { flash, base };
        store.load()?;
        Ok(store)
    }

    pub fn into_inner(self) -> F {
        self.flash
    }

    pub fn load(&mut self) -> Result<Snapshot, Error<F::Error>> {
        self.recover().map(|(_, snapshot)| snapshot)
    }

    /// Create settings or replace an existing payload of the same schema.
    pub fn save(&mut self, schema: u16, data: &[u8]) -> Result<(), Error<F::Error>> {
        self.update(None, schema, data)
    }

    /// Install an explicitly converted payload only if the source version matches.
    pub fn migrate(&mut self, from: u16, to: u16, data: &[u8]) -> Result<(), Error<F::Error>> {
        self.update(Some(from), to, data)
    }

    fn update(
        &mut self,
        from: Option<u16>,
        schema: u16,
        data: &[u8],
    ) -> Result<(), Error<F::Error>> {
        if data.len() > MAX_SETTINGS {
            return Err(Error::TooLarge);
        }
        let (target, mut next) = self.recover()?;
        let current = next.settings().map(|(version, _)| version);
        let allowed = match from {
            Some(source) => current == Some(source),
            None => current.is_none() || current == Some(schema),
        };
        if schema == 0 || !allowed {
            return Err(Error::Schema);
        }
        next.replace(schema, data);
        self.persist(target, next)
    }

    /// Remove both settings copies, retaining packet ID history.
    pub fn clear(&mut self) -> Result<(), Error<F::Error>> {
        let (target, mut next) = self.recover()?;
        next.replace(0, &[]);
        self.persist(target, next)
    }

    /// Reserve once per batch. Discard unused IDs at reset.
    pub fn reserve(&mut self, count: u32) -> Result<RangeInclusive<u32>, Error<F::Error>> {
        if count == 0 {
            return Err(Error::EmptyReservation);
        }
        let (target, mut next) = self.recover()?;
        let old = next.reserved_through();
        let end = old.checked_add(count).ok_or(Error::Exhausted)?;
        next.0[24..28].copy_from_slice(&end.to_le_bytes());
        self.persist(target, next)?;
        Ok(old + 1..=end)
    }

    fn slot(&mut self, start: u32) -> Result<Slot, Error<F::Error>> {
        let mut record = Aligned([0; RECORD]);
        let mut footer = Aligned([0; 8]);
        self.flash
            .read(start, &mut record.0)
            .map_err(Error::Flash)?;
        self.flash
            .read(start + FOOTER, &mut footer.0)
            .map_err(Error::Flash)?;
        check_blank(&mut self.flash, start + RECORD as u32, start + FOOTER)?;
        let bytes = &record.0;
        if erased(bytes) && erased(&footer.0) {
            return Ok(Slot::Blank);
        }
        // The second tag survives an interrupted erase of the sector header.
        if bytes[..8] != *MAGIC && footer.0 != *MAGIC {
            // Only one tag word may remain after a torn program or erase.
            if (bytes[..4] == MAGIC[..4] && erased(&bytes[4..]) && erased(&footer.0))
                || (erased(bytes) && erased(&footer.0[..4]) && footer.0[4..] == MAGIC[4..])
            {
                return Ok(Slot::Damaged);
            }
            return Err(Error::ForeignData);
        }
        if bytes[COMMIT..] != [0; 4]
            || crc32fast::hash(&bytes[..CRC]).to_le_bytes() != bytes[CRC..COMMIT]
        {
            return Ok(Slot::Damaged);
        }
        if bytes[8..10] != FORMAT.to_le_bytes() {
            return Err(Error::UnsupportedFormat);
        }
        let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        if bytes[..8] != *MAGIC
            || footer.0 != *MAGIC
            || len > MAX_SETTINGS
            || (bytes[10..12] == [0; 2] && len != 0)
            || bytes[16..24] == [0; 8]
        {
            return Ok(Slot::Damaged);
        }
        Ok(Slot::Valid(Snapshot(record.0)))
    }

    // Return the sector safe to replace first and the freshest intact snapshot.
    fn recover(&mut self) -> Result<(u32, Snapshot), Error<F::Error>> {
        let a = self.base;
        let b = a + SECTOR;
        match (self.slot(a)?, self.slot(b)?) {
            (Slot::Blank, Slot::Blank) => {
                let mut empty = Snapshot([0; RECORD]);
                empty.replace(0, &[]);
                Ok((a, empty))
            }
            (Slot::Valid(left), Slot::Valid(right)) => {
                if left.generation() == right.generation() && left.0 != right.0 {
                    return Err(Error::Corrupt);
                }
                let (target, newest, older) = if left.generation() > right.generation() {
                    (b, left, right)
                } else {
                    (a, right, left)
                };
                if newest.reserved_through() < older.reserved_through() {
                    return Err(Error::Corrupt);
                }
                Ok((target, newest))
            }
            (Slot::Valid(record), _) => Ok((b, record)),
            (_, Slot::Valid(record)) => Ok((a, record)),
            _ => Err(Error::Corrupt),
        }
    }

    fn persist(&mut self, first: u32, mut next: Snapshot) -> Result<(), Error<F::Error>> {
        next.seal().ok_or(Error::Exhausted)?;
        let second = if first == self.base {
            self.base + SECTOR
        } else {
            self.base
        };
        // A returned reservation must survive loss of either copy. Always
        // verify the new copy before erasing the sole remaining old copy.
        for start in [first, second] {
            self.flash
                .erase(start, start + SECTOR)
                .map_err(Error::Flash)?;
            self.flash
                .write(start, &next.0[..8])
                .map_err(Error::Flash)?;
            self.flash
                .write(start + FOOTER, &Aligned(*MAGIC).0)
                .map_err(Error::Flash)?;
            self.flash
                .write(start + 8, &next.0[8..COMMIT])
                .map_err(Error::Flash)?;
            self.flash
                .write(start + COMMIT as u32, &next.0[COMMIT..])
                .map_err(Error::Flash)?;
            if !matches!(self.slot(start)?, Slot::Valid(copy) if copy.0 == next.0) {
                return Err(Error::Verify);
            }
        }
        Ok(())
    }
}
