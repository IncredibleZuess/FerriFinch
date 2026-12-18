use embedded_storage::nor_flash::NorFlash;
use md5::{Digest, Md5};

use crate::{Aligned, Error, SECTOR, erased};

const TABLE: u32 = 0x8000;
const MAX_ENTRIES: usize = 0xc00 / 32;
pub(crate) const SIZE: u32 = 0x70000;

// M5Launcher relocates partitions and may reuse one by label. Never use the
// offset in the SD installer, which describes the package, not installed flash.
pub(crate) fn discover<F: NorFlash>(flash: &mut F) -> Result<u32, Error<F::Error>> {
    if F::ERASE_SIZE != SECTOR as usize
        || !matches!(F::READ_SIZE, 1 | 2 | 4)
        || !matches!(F::WRITE_SIZE, 1 | 2 | 4)
    {
        return Err(Error::Geometry);
    }

    let mut ranges = [(0, 0); MAX_ENTRIES];
    let mut digest = Md5::new();
    let mut target = None;
    let mut launcher = false;
    let mut ota_data = false;
    let mut verified = false;
    let mut entry = Aligned([0; 32]);
    for i in 0..MAX_ENTRIES {
        flash
            .read(TABLE + 32 * i as u32, &mut entry.0)
            .map_err(Error::Flash)?;
        let bytes = &entry.0;
        if verified {
            if !erased(bytes) {
                return Err(Error::Table);
            }
            continue;
        }
        if bytes[..2] == [0xeb, 0xeb] {
            if !erased(&bytes[2..16]) || digest.finalize_reset()[..] != bytes[16..] {
                return Err(Error::Table);
            }
            verified = true;
            continue;
        }
        if bytes[..2] != [0xaa, 0x50] || bytes[12] == 0 {
            return Err(Error::Table);
        }
        digest.update(bytes);
        let start = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let end = start.checked_add(len).ok_or(Error::Table)?;
        if start < TABLE + SECTOR
            || len == 0
            || end as usize > flash.capacity()
            || start % SECTOR != 0
            || len % SECTOR != 0
            || (bytes[2] == 0 && start % 0x10000 != 0)
            || ranges[..i].iter().any(|&(a, b)| start < b && a < end)
        {
            return Err(Error::Table);
        }
        ranges[i] = (start, end);
        launcher |= matches!((bytes[2], bytes[3]), (0, 0 | 0x20));
        ota_data |= bytes[2..4] == [1, 0];

        if bytes[12..20] == *b"ffprefs\0" {
            if target.is_some() || bytes[2..4] != [1, 0x82] || len != SIZE || bytes[20..] != [0; 12]
            {
                return Err(Error::Partition);
            }
            target = Some(start);
        }
    }
    if !verified || !launcher || !ota_data {
        return Err(Error::Table);
    }
    target.ok_or(Error::Missing)
}
