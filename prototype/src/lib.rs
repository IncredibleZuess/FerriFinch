#![cfg_attr(target_os = "none", no_std)]
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop()
    }
}

// One active image. The first pass seeds all four pixels of every 2x2 block.
#[repr(C)]
#[derive(Default)]
pub struct Transfer {
    sender: u32,
    id: u32,
    seen: u8,
}

impl Transfer {
    fn accept(&mut self, sender: u32, packet: &[u8], image: &mut [u8; 576]) -> bool {
        if packet.len() != 152 || &packet[..3] != b"FF1" || packet[3] > 3 {
            return false;
        }
        let pass = packet[3];
        let id = u32::from_le_bytes(packet[4..8].try_into().unwrap());
        if self.seen == 0 || (sender, id) != (self.sender, self.id) {
            if pass != 0 {
                return false;
            }
            *self = Self {
                sender,
                id,
                seen: 0,
            };
        }
        if self.seen & (1 << pass) != 0 {
            return false;
        }
        for (i, b) in packet[8..].iter().enumerate() {
            for bit in 0..8 {
                let sample = i * 8 + bit;
                let start = sample / 48 * 24 + sample % 48 / 4;
                let shift = sample % 4 * 2;
                let on = b & (1 << bit) != 0;
                if pass == 0 {
                    for row in [start, start + 12] {
                        let mask = 3 << shift;
                        image[row] = (image[row] & !mask) | if on { mask } else { 0 };
                    }
                } else {
                    let byte = &mut image[start + 12 * usize::from(pass / 2)];
                    let mask = 1 << (shift + usize::from(pass % 2));
                    *byte = (*byte & !mask) | if on { mask } else { 0 };
                }
            }
        }
        self.seen |= 1 << pass;
        true
    }
}

/// # Safety
/// The caller provides exclusive, initialized state and 576 output bytes,
/// plus a separate readable packet of len bytes for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn finch_receive(
    state: &mut Transfer,
    sender: u32,
    data: *const u8,
    len: usize,
    image: &mut [u8; 576],
) -> bool {
    state.accept(
        sender,
        unsafe { core::slice::from_raw_parts(data, len) },
        image,
    )
}
