use super::{Bitmap, HEIGHT, WIDTH};

#[derive(Clone, Copy, Debug)]
pub enum Rendering {
    Threshold,
    Bayer4,
}

/// Pack a pre-sized grayscale thumbnail. Threshold matches send.py's no-dither mode.
pub fn pack(luma: &[u8; WIDTH * HEIGHT], mode: Rendering) -> Bitmap {
    const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let mut image = [0; 576];
    for (i, &value) in luma.iter().enumerate() {
        let threshold = match mode {
            Rendering::Threshold => 128,
            Rendering::Bayer4 => 16 * BAYER[i / WIDTH % 4][i % 4] + 8,
        };
        if value >= threshold {
            image[i / 8] |= 1 << (i % 8);
        }
    }
    image
}
