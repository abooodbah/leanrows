//! A bounded, capacity-one mailbox for coalescing superseded work.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// Whether a send occupied an empty slot or replaced stale work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SendOutcome {
    /// The mailbox was empty.
    Accepted,
    /// Pending work was atomically replaced by newer work.
    Replaced,
}

/// Returned when a sender targets a closed mailbox.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MailboxClosed;

/// How a wait with a deadline ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimedTake<T> {
    Value(T),
    /// The mailbox is closed and drained.
    Closed,
    /// The deadline passed with no value.
    TimedOut,
}

#[derive(Debug)]
struct State<T> {
    pending: Option<T>,
    closed: bool,
}

/// A fixed-capacity mailbox that retains only the newest pending value.
///
/// It cannot grow with event rate: capacity is exactly one. Replacing pending
/// viewport work is intentional because only the latest viewport remains useful.
#[derive(Debug)]
pub struct CoalescingMailbox<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

impl<T> Default for CoalescingMailbox<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> CoalescingMailbox<T> {
    /// Creates an open, empty mailbox.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                pending: None,
                closed: false,
            }),
            ready: Condvar::new(),
        }
    }

    /// Stores the latest value, replacing any pending stale value.
    ///
    /// # Errors
    ///
    /// Returns [`MailboxClosed`] after the receiver closes the mailbox.
    pub fn send(&self, value: T) -> Result<SendOutcome, MailboxClosed> {
        let mut state = self.lock_state();
        if state.closed {
            return Err(MailboxClosed);
        }
        let outcome = if state.pending.replace(value).is_some() {
            SendOutcome::Replaced
        } else {
            SendOutcome::Accepted
        };
        self.ready.notify_one();
        Ok(outcome)
    }

    /// Takes the current value without waiting.
    pub fn try_take(&self) -> Option<T> {
        self.lock_state().pending.take()
    }

    /// Waits for one value, or returns `None` after close and drain.
    pub fn wait_take(&self) -> Option<T> {
        let mut state = self.lock_state();
        loop {
            if let Some(value) = state.pending.take() {
                return Some(value);
            }
            if state.closed {
                return None;
            }
            state = match self.ready.wait(state) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }

    /// Waits for one value like [`Self::wait_take`], but no longer than until
    /// `deadline` when there is one.
    pub fn wait_take_until(&self, deadline: Option<Instant>) -> TimedTake<T> {
        let Some(deadline) = deadline else {
            return self.wait_take().map_or(TimedTake::Closed, TimedTake::Value);
        };
        let mut state = self.lock_state();
        loop {
            if let Some(value) = state.pending.take() {
                return TimedTake::Value(value);
            }
            if state.closed {
                return TimedTake::Closed;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return TimedTake::TimedOut;
            }
            state = match self.ready.wait_timeout(state, left) {
                Ok((guard, _)) => guard,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }

    /// Prevents future sends and wakes a waiting receiver.
    pub fn close(&self) {
        let mut state = self.lock_state();
        state.closed = true;
        self.ready.notify_all();
    }

    fn lock_state(&self) -> MutexGuard<'_, State<T>> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{CoalescingMailbox, MailboxClosed, SendOutcome, TimedTake};

    #[test]
    fn newer_work_replaces_stale_work() {
        let mailbox = CoalescingMailbox::new();
        assert_eq!(mailbox.send(10), Ok(SendOutcome::Accepted));
        assert_eq!(mailbox.send(11), Ok(SendOutcome::Replaced));
        assert_eq!(mailbox.try_take(), Some(11));
        assert_eq!(mailbox.try_take(), None);
    }

    #[test]
    fn close_drains_then_rejects() {
        let mailbox = CoalescingMailbox::new();
        assert_eq!(mailbox.send(5), Ok(SendOutcome::Accepted));
        mailbox.close();
        assert_eq!(mailbox.wait_take(), Some(5));
        assert_eq!(mailbox.wait_take(), None);
        assert_eq!(mailbox.send(6), Err(MailboxClosed));
    }

    #[test]
    fn a_wait_with_a_deadline_ends_with_a_value_a_close_or_the_time() {
        let mailbox = CoalescingMailbox::new();
        let soon = Instant::now() + Duration::from_millis(5);
        assert_eq!(mailbox.wait_take_until(Some(soon)), TimedTake::TimedOut);
        assert!(Instant::now() >= soon);
        assert_eq!(mailbox.send(5), Ok(SendOutcome::Accepted));
        assert_eq!(mailbox.wait_take_until(Some(soon)), TimedTake::Value(5));
        mailbox.close();
        assert_eq!(mailbox.wait_take_until(Some(soon)), TimedTake::Closed);
        assert_eq!(mailbox.wait_take_until(None), TimedTake::Closed);
    }
}
