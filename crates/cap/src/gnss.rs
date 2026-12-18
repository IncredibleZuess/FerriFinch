use core::cell::RefCell;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use finch_runtime::App;
use heapless::{Deque, Vec};

type Line = Vec<u8, 129>;
const DEPTH: usize = 8;

struct Lines {
    started_ms: u64,
    partial: Line,
    ready: Deque<(u64, Line), DEPTH>,
}

/// One UART producer and one app consumer. Overflow evicts the oldest
/// complete sentence, so dropped bytes cannot splice two fixes together.
pub struct Ingress(Mutex<CriticalSectionRawMutex, RefCell<Lines>>);

impl Default for Ingress {
    fn default() -> Self {
        Self::new()
    }
}

impl Ingress {
    pub const fn new() -> Self {
        Self(Mutex::new(RefCell::new(Lines {
            started_ms: 0,
            partial: Line::new(),
            ready: Deque::new(),
        })))
    }

    pub fn reset_line(&self) {
        self.0.lock(|lines| lines.borrow_mut().partial.clear());
    }

    pub fn push(&self, received_ms: u64, bytes: &[u8]) {
        for chunk in bytes.split_inclusive(|&b| b == b'\n') {
            let start = chunk.iter().rposition(|&b| b == b'$');
            self.0.lock(|lines| {
                let mut lines = lines.borrow_mut();
                let chunk = if let Some(start) = start {
                    lines.started_ms = received_ms;
                    lines.partial.clear();
                    &chunk[start..]
                } else if lines.partial.is_empty() {
                    return;
                } else {
                    chunk
                };
                if lines.partial.extend_from_slice(chunk).is_err() {
                    lines.partial.clear();
                } else if lines.partial.last() == Some(&b'\n') {
                    let entry = (lines.started_ms, core::mem::take(&mut lines.partial));
                    if lines.ready.is_full() {
                        lines.ready.pop_front();
                    }
                    let _ = lines.ready.push_back(entry);
                }
            });
        }
    }

    pub fn drain(&self, app: &mut App) {
        for _ in 0..DEPTH {
            let Some((at, line)) = self.0.lock(|lines| lines.borrow_mut().ready.pop_front()) else {
                break;
            };
            app.gnss(at, &line);
        }
    }
}
