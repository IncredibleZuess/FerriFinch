use crate::{Gnss, Point};
use libm::{atan2, hypot, round, sincos};

pub const NODE_TTL_S: u64 = 15 * 60;

/// A single north-up frame on the 240 by 135 Cardputer display.
pub struct Map {
    observer: Point,
    radius_m: u32,
    now_s: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    pub x: u8,
    pub y: u8,
    pub distance_m: u32,
}

impl Map {
    pub const CENTER: (u8, u8) = (120, 67);
    pub const RADIUS_PX: u8 = 60;

    /// Rebuild each frame so a lost observer fix also hides all targets.
    pub fn new(gnss: &Gnss, now_s: u64, radius_m: u32) -> Option<Self> {
        if !(1..=200_000).contains(&radius_m) {
            return None;
        }
        Some(Self {
            observer: gnss.fresh_fix(now_s)?.point,
            radius_m,
            now_s,
        })
    }

    pub fn observer(&self) -> Point {
        self.observer
    }

    pub fn radius_m(&self) -> u32 {
        self.radius_m
    }

    pub fn node(&self, point: Point, received_s: u64) -> Option<Plot> {
        if self.now_s.checked_sub(received_s)? > NODE_TTL_S {
            return None;
        }
        self.project(point)
    }

    pub(crate) fn project(&self, target: Point) -> Option<Plot> {
        // Spherical azimuthal equidistant projection. Longitude wraps via sin/cos.
        let radians = |v: i32| (f64::from(v) * 1e-7).to_radians();
        let (sin0, cos0) = sincos(radians(self.observer.latitude_i()));
        let (sin1, cos1) = sincos(radians(target.latitude_i()));
        let (sin_d, cos_d) =
            sincos(radians(target.longitude_i()) - radians(self.observer.longitude_i()));
        let east = cos1 * sin_d;
        let north = cos0 * sin1 - sin0 * cos1 * cos_d;
        let dot = sin0 * sin1 + cos0 * cos1 * cos_d;
        let norm = hypot(east, north);
        let distance = 6_371_000.0 * atan2(norm, dot);
        if distance > f64::from(self.radius_m) {
            return None;
        }
        let pixels = distance * f64::from(Self::RADIUS_PX) / f64::from(self.radius_m);
        let scale = if norm == 0.0 { 0.0 } else { pixels / norm };
        Some(Plot {
            x: round(f64::from(Self::CENTER.0) + east * scale) as u8,
            y: round(f64::from(Self::CENTER.1) - north * scale) as u8,
            distance_m: round(distance) as u32,
        })
    }
}
