#![no_std]

#[cfg(target_arch = "xtensa")]
pub mod cap;
mod gnss;
mod position;

pub use gnss::{Fix, Gnss, Quality};
pub use position::{POSITION_APP, Point};

/// Times in the local fix and map APIs are monotonic seconds since boot.
pub const FIX_TTL_S: u64 = 10;

mod map;
pub use map::{Map, NODE_TTL_S, Plot};

pub mod aircraft;
