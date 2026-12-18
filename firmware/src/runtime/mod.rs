//! One bounded inbox per peripheral owner. Producers never wait for space.

use core::cell::Cell;
use embassy_futures::yield_now;
use embassy_sync::{
    blocking_mutex::{CriticalSectionMutex, raw::CriticalSectionRawMutex},
    channel::{Channel, TrySendError},
};

pub static RADIO: Inbox<u32, 8> = Inbox::new();
pub static UI: Inbox<UiEvent, 4> = Inbox::new();
pub static STORAGE: Inbox<u32, 4> = Inbox::new();
pub static GNSS: Inbox<u32, 2> = Inbox::new();
pub static BLE: Inbox<finch_phone::Incoming, 4> = Inbox::new();
pub static COMMANDS: Inbox<finch_phone::Packet, 4> = Inbox::new();

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep incoming text inline in four fixed slots"
)]
pub enum UiEvent {
    Refresh,
    SendResult { accepted: bool },
    Radio(finch_ui::Radio),
    Incoming { from: u32, text: finch_phone::Text },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub depth: usize,
    pub high_water: usize,
    pub rejected: u32,
    pub cancelled: u32,
    pub sampled_stack_peak: usize,
}

pub struct Inbox<T, const N: usize> {
    queue: Channel<CriticalSectionRawMutex, T, N>,
    stats: CriticalSectionMutex<Cell<Stats>>,
}

impl<T, const N: usize> Inbox<T, N> {
    pub(crate) const fn new() -> Self {
        Self {
            queue: Channel::new(),
            stats: CriticalSectionMutex::new(Cell::new(Stats {
                depth: 0,
                high_water: 0,
                rejected: 0,
                cancelled: 0,
                sampled_stack_peak: 0,
            })),
        }
    }

    /// Reject the newest item on overload, returning it to its producer.
    pub fn try_send(&self, item: T) -> Result<(), T> {
        self.stats.lock(|cell| {
            let mut stats = cell.get();
            let result = self.queue.try_send(item);
            if result.is_err() {
                stats.rejected = stats.rejected.saturating_add(1);
            }
            stats.high_water = stats.high_water.max(self.queue.len());
            cell.set(stats);
            result.map_err(|TrySendError::Full(item)| item)
        })
    }

    pub(crate) fn is_full(&self) -> bool {
        self.queue.is_full()
    }

    pub(crate) fn peek(&self) -> Option<T>
    where
        T: Clone,
    {
        self.queue.try_peek().ok()
    }

    pub fn try_receive(&self) -> Option<T> {
        self.queue.try_receive().ok()
    }

    /// Yield once even with a full inbox. Dropping a waiting future consumes nothing.
    pub async fn receive(&self) -> T {
        yield_now().await;
        let item = self.queue.receive().await;
        #[cfg(target_arch = "xtensa")]
        self.sample_stack();
        item
    }

    /// Discard queued notifications. The owner keeps any work already dispatched.
    pub fn cancel_pending(&self) -> usize {
        self.stats.lock(|cell| {
            let pending = self.queue.len();
            self.queue.clear();
            let mut stats = cell.get();
            stats.cancelled = stats.cancelled.saturating_add(pending as u32);
            cell.set(stats);
            pending
        })
    }

    pub fn stats(&self) -> Stats {
        self.stats.lock(|cell| Stats {
            depth: self.queue.len(),
            ..cell.get()
        })
    }

    /// Sample the shared CPU0 thread stack at dispatch or inside the owner.
    #[cfg(target_arch = "xtensa")]
    pub fn sample_stack(&self) {
        unsafe extern "C" {
            static _stack_start_cpu0: u32;
            static _stack_end_cpu0: u32;
        }
        let top = (&raw const _stack_start_cpu0).addr();
        let bottom = (&raw const _stack_end_cpu0).addr();
        let sp = xtensa_lx::get_stack_pointer().addr();
        if !(bottom..top).contains(&sp) {
            return;
        }
        let used = top - sp;
        self.stats.lock(|cell| {
            let mut stats = cell.get();
            stats.sampled_stack_peak = stats.sampled_stack_peak.max(used);
            cell.set(stats);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::{
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use embassy_futures::block_on;

    #[test]
    fn bursts_are_isolated_between_owners() {
        for n in 0..10 {
            assert_eq!(RADIO.try_send(n).is_ok(), n < 8);
            assert_eq!(STORAGE.try_send(n).is_ok(), n < 4);
            assert_eq!(GNSS.try_send(n).is_ok(), n < 2);
            assert_eq!(UI.try_send(UiEvent::Refresh).is_ok(), n < 4);
        }
        assert_eq!(GNSS.stats().rejected, 8);
        assert_eq!(GNSS.cancel_pending(), 2);
        GNSS.try_send(10).unwrap();
        assert_eq!(block_on(GNSS.receive()), 10);
        assert_eq!(block_on(UI.receive()), UiEvent::Refresh);
        assert_eq!(block_on(STORAGE.receive()), 0);
        assert_eq!(block_on(RADIO.receive()), 0);
    }

    #[test]
    fn saturation_preserves_fifo_and_recovers_after_a_read() {
        let inbox = Inbox::<u32, 2>::new();
        inbox.try_send(1).unwrap();
        inbox.try_send(2).unwrap();
        assert_eq!(inbox.try_send(3), Err(3));
        assert_eq!(
            inbox.stats(),
            Stats {
                depth: 2,
                high_water: 2,
                rejected: 1,
                ..Stats::default()
            }
        );
        assert_eq!(block_on(inbox.receive()), 1);
        inbox.try_send(3).unwrap();
        assert_eq!(block_on(inbox.receive()), 2);
        assert_eq!(block_on(inbox.receive()), 3);
        assert_eq!(inbox.stats().depth, 0);
        assert_eq!(inbox.stats().high_water, 2);
    }

    #[test]
    fn cancelling_a_waiter_after_wakeup_preserves_the_item() {
        let inbox = Inbox::<u32, 1>::new();
        let mut cx = Context::from_waker(Waker::noop());
        {
            let mut waiting = pin!(inbox.receive());
            assert_eq!(waiting.as_mut().poll(&mut cx), Poll::Pending);
            assert_eq!(waiting.as_mut().poll(&mut cx), Poll::Pending);
            inbox.try_send(42).unwrap();
        }
        assert_eq!(block_on(inbox.receive()), 42);
    }

    #[test]
    fn cancellation_only_discards_pending_work() {
        let inbox = Inbox::<u32, 3>::new();
        for n in 1..=3 {
            inbox.try_send(n).unwrap();
        }
        let first = block_on(inbox.receive());
        assert_eq!(inbox.cancel_pending(), 2);
        assert_eq!(inbox.cancel_pending(), 0);
        assert_eq!(inbox.stats().cancelled, 2);
        assert_eq!(first, 1);
        inbox.try_send(4).unwrap();
        assert_eq!(block_on(inbox.receive()), 4);
    }

    #[test]
    fn a_backlogged_owner_yields_between_items() {
        let inbox = Inbox::<u32, 2>::new();
        inbox.try_send(1).unwrap();
        inbox.try_send(2).unwrap();
        let mut cx = Context::from_waker(Waker::noop());
        for n in 1..=2 {
            let mut next = pin!(inbox.receive());
            assert_eq!(next.as_mut().poll(&mut cx), Poll::Pending);
            assert_eq!(next.as_mut().poll(&mut cx), Poll::Ready(n));
        }
    }
}
