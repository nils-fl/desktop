//! Requests about one thread each (a change, a label) take turns: a few go out at once and
//! the rest wait, in the order they were made. Each one holds a background thread while it
//! waits on the server, so hundreds at once (Mark done on everything picked) would take
//! every thread the app has, and opening a mailbox or reading what is stored would wait
//! behind them all.
//!
//! Each account has a line of its own (`Lines`): one whose server is slow to answer holds up
//! only its own changes, never another account's.
//!
//! The turns live on the main thread: a task waits for its turn before it hands its
//! request to the background, and gives the turn back when the answer is in.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::rc::Rc;

use futures::channel::oneshot;

/// How many of one account's go out at once.
pub const AT_ONCE: usize = 4;

/// Every account's line, by account id.
#[derive(Default)]
pub struct Lines(HashMap<String, Turns>);

impl Lines {
    /// A turn in `account`'s line (`Turns::wait`).
    pub fn wait(&mut self, account: &str) -> impl Future<Output = Turn> + 'static {
        self.0.entry(account.to_string()).or_default().wait()
    }
}

#[derive(Clone)]
pub struct Turns(Rc<RefCell<Line>>);

struct Line {
    free: usize,
    /// Those waiting, first in first served.
    waiting: VecDeque<oneshot::Sender<Turn>>,
}

/// A turn, given back when it is dropped.
pub struct Turn(Option<Turns>);

impl Default for Turns {
    fn default() -> Self {
        Self::new(AT_ONCE)
    }
}

impl Turns {
    pub fn new(at_once: usize) -> Self {
        Self(Rc::new(RefCell::new(Line {
            free: at_once.max(1),
            waiting: VecDeque::new(),
        })))
    }

    /// A turn, now if one is free, else after those already waiting. The place in line is
    /// taken when this is called, not when the future is first polled.
    pub fn wait(&self) -> impl Future<Output = Turn> + 'static {
        let mut line = self.0.borrow_mut();
        let ready = if line.free > 0 {
            line.free -= 1;
            Ok(Turn(Some(self.clone())))
        } else {
            let (send, receive) = oneshot::channel();
            line.waiting.push_back(send);
            Err(receive)
        };
        let turns = self.clone();
        async move {
            match ready {
                Ok(turn) => turn,
                // Only when the line itself is gone, which nothing waits on.
                // (Built only then: a turn made and dropped would be given back.)
                Err(receive) => receive.await.unwrap_or_else(|_| Turn(Some(turns))),
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let Some(turns) = self.0.take() else {
            return;
        };
        let mut line = turns.0.borrow_mut();
        // To the next one still waiting; one that gave up is passed over.
        while let Some(next) = line.waiting.pop_front() {
            match next.send(Turn(Some(turns.clone()))) {
                Ok(()) => return,
                // Unsent: emptied first, so it is not given back from in here, which would
                // borrow the line again.
                Err(mut turn) => drop(turn.0.take()),
            }
        }
        line.free += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::FutureExt;

    #[test]
    fn a_few_go_at_once_and_the_rest_wait_in_order() {
        let turns = Turns::new(2);
        let first = turns.wait().now_or_never().expect("free");
        let second = turns.wait().now_or_never().expect("free");
        let mut third = Box::pin(turns.wait());
        let mut fourth = Box::pin(turns.wait());
        assert!((&mut third).now_or_never().is_none());
        assert!((&mut fourth).now_or_never().is_none());
        // One done: the first waiting goes, not the one after it.
        drop(second);
        let third = third.now_or_never().expect("its turn");
        assert!((&mut fourth).now_or_never().is_none());
        drop(first);
        let fourth = fourth.now_or_never().expect("its turn");
        drop((third, fourth));
        // All given back.
        let a = turns.wait().now_or_never();
        let b = turns.wait().now_or_never();
        assert!(a.is_some() && b.is_some());
        assert!(turns.wait().now_or_never().is_none());
    }

    #[test]
    fn a_slow_account_holds_up_only_its_own() {
        let mut lines = Lines::default();
        // Every turn of one account is out with a server that does not answer.
        let slow: Vec<_> = (0..AT_ONCE)
            .map(|_| lines.wait("slow").now_or_never().expect("free"))
            .collect();
        let mut next = Box::pin(lines.wait("slow"));
        assert!((&mut next).now_or_never().is_none());
        // The other account's go out all the same, as many at once as ever.
        let other: Vec<_> = (0..AT_ONCE)
            .map(|_| lines.wait("other").now_or_never().expect("free"))
            .collect();
        assert!(lines.wait("other").now_or_never().is_none());
        // A turn given back goes to its own account's line.
        drop(other);
        assert!((&mut next).now_or_never().is_none());
        drop(slow);
        assert!((&mut next).now_or_never().is_some());
    }

    #[test]
    fn a_waiter_that_gave_up_is_passed_over() {
        let turns = Turns::new(1);
        let first = turns.wait().now_or_never().expect("free");
        let gave_up = turns.wait();
        let mut next = Box::pin(turns.wait());
        drop(gave_up);
        drop(first);
        assert!((&mut next).now_or_never().is_some());
    }

    #[test]
    fn a_turn_sent_to_one_that_gives_up_before_taking_it_comes_back() {
        let turns = Turns::new(1);
        let first = turns.wait().now_or_never().expect("free");
        let late = turns.wait();
        drop(first); // sent to `late`, which never looks
        drop(late);
        assert!(turns.wait().now_or_never().is_some());
    }
}
