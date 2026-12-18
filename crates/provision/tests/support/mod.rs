use embedded_storage::nor_flash::{ErrorType, NorFlash, NorFlashErrorKind, ReadNorFlash};
use md5::{Digest, Md5};
use std::cell::Cell;

pub const PREFS: usize = 0x30000;
const SIZE: usize = 0x70000;

pub struct Flash<'a> {
    pub bytes: Vec<u8>,
    cut: &'a Cell<Option<usize>>,
}

impl<'a> Flash<'a> {
    pub fn new(cut: &'a Cell<Option<usize>>, partitions: usize) -> Self {
        let mut bytes = vec![0xff; PREFS + 2 * SIZE];
        let mut offset = 0x8000;
        let mut entry = |kind, subtype, base: usize, size: usize, name: &[u8]| {
            let row = &mut bytes[offset..offset + 32];
            row.fill(0);
            row[..4].copy_from_slice(&[0xaa, 0x50, kind, subtype]);
            row[4..8].copy_from_slice(&(base as u32).to_le_bytes());
            row[8..12].copy_from_slice(&(size as u32).to_le_bytes());
            row[12..12 + name.len()].copy_from_slice(name);
            offset += 32;
        };
        entry(1, 0, 0xe000, 0x2000, b"otadata");
        entry(0, 0, 0x10000, 0x10000, b"launcher");
        entry(0, 0x10, 0x20000, 0x10000, b"app");
        for i in 0..partitions {
            entry(1, 0x82, PREFS + i * SIZE, SIZE, b"ffprefs");
        }
        let digest = Md5::digest(&bytes[0x8000..offset]);
        bytes[offset..offset + 2].fill(0xeb);
        bytes[offset + 16..offset + 32].copy_from_slice(&digest);
        Self { bytes, cut }
    }

    fn mutate(
        &mut self,
        start: u32,
        len: usize,
        data: Option<&[u8]>,
    ) -> Result<(), NorFlashErrorKind> {
        let start = start as usize;
        assert!(PREFS <= start && start + len <= PREFS + SIZE);
        let remaining = self.cut.get().unwrap_or(usize::MAX);
        let written = remaining.min(len);
        let dest = &mut self.bytes[start..start + written];
        if let Some(data) = data {
            assert!(dest.iter().all(|&x| x == 0xff));
            dest.copy_from_slice(&data[..written]);
        } else {
            dest.fill(0xff);
        }
        if remaining <= len {
            self.cut.set(Some(0));
            return Err(NorFlashErrorKind::Other);
        }
        self.cut.set(self.cut.get().map(|n| n - len));
        Ok(())
    }
}

impl ErrorType for Flash<'_> {
    type Error = NorFlashErrorKind;
}

impl ReadNorFlash for Flash<'_> {
    const READ_SIZE: usize = 4;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        let start = offset as usize;
        bytes.copy_from_slice(&self.bytes[start..start + bytes.len()]);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.bytes.len()
    }
}

impl NorFlash for Flash<'_> {
    const ERASE_SIZE: usize = 4096;
    const WRITE_SIZE: usize = 4;

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.mutate(offset, bytes.len(), Some(bytes))
    }

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.mutate(from, (to - from) as usize, None)
    }
}
