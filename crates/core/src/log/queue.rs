// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! The queue between the log calls and a thread that writes their records
//! ([`super::Writer`]).
//!
//! A log call copies its record behind those that wait ([`Queue::push`])
//! and goes on. The thread takes all that wait at once, and writes them with
//! no lock held ([`Queue::write_with`]), so a write that takes long holds up
//! no log call. The two trade buffers when it takes them: once both buffers
//! have grown to what a burst of records needs, nothing is allocated.

use std::io;
use std::mem;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use super::{lock, missing_line};

/// The most bytes of records that wait at once: about 10,000 lines. A longer
/// record still gets in, if no other waits.
pub(super) const CAPACITY: usize = 1024 * 1024;

/// Records on their way to the thread that writes them.
pub(super) struct Queue {
    waiting: Mutex<Waiting>,
    /// Wakes the thread: a record came, or the queue was closed.
    wake: Condvar,
    /// Wakes those in [`Queue::wait_written`]: records were written.
    written: Condvar,
}

/// What a queue holds, and how far its thread is.
#[derive(Default)]
struct Waiting {
    records: Records,
    /// How many records found no room after those in `records`.
    missing: u64,
    /// How many records ever came, with those that found no room.
    came: u64,
    /// How many of them the thread is done with: written, or counted in the
    /// line that says how many are missing.
    done: u64,
    /// Whether the thread ends once nothing waits.
    closed: bool,
}

impl Queue {
    /// Starts a thread named `name` that writes each record with `write`,
    /// and returns the queue it takes them from. The thread ends after
    /// [`close`](Self::close).
    pub(super) fn start(
        name: &str,
        write: impl FnMut(&str) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let queue = Arc::new(Self::new());
        let taken = Arc::clone(&queue);
        thread::Builder::new()
            .name(name.to_string())
            .spawn(move || taken.write_with(write))?;
        Ok(queue)
    }

    fn new() -> Self {
        Self {
            waiting: Mutex::new(Waiting::default()),
            wake: Condvar::new(),
            written: Condvar::new(),
        }
    }

    /// Adds `record`, which ends in a line break, behind those that wait. If
    /// they leave it no room ([`CAPACITY`]), it is only counted.
    pub(super) fn push(&self, record: &str) {
        let mut waiting = lock(&self.waiting);
        waiting.came += 1;
        // After one that found no room, none gets in until the thread has
        // taken the rest: so all that are missing are missing at one place,
        // which the thread can name.
        if waiting.missing == 0 && waiting.records.has_room_for(record) {
            waiting.records.push(record);
        } else {
            waiting.missing += 1;
        }
        drop(waiting);
        self.wake.notify_one();
    }

    /// Waits until every record pushed before this call is written, for
    /// `limit` at most. Returns whether they are.
    pub(super) fn wait_written(&self, limit: Duration) -> bool {
        let came = lock(&self.waiting).came;
        self.wait_done(came, limit)
    }

    /// Waits until the thread is done with the first `count` records, for
    /// `limit` at most, whatever comes after them. Returns whether it is.
    fn wait_done(&self, count: u64, limit: Duration) -> bool {
        let (waiting, waited) = self
            .written
            .wait_timeout_while(lock(&self.waiting), limit, |waiting| waiting.done < count)
            .unwrap_or_else(PoisonError::into_inner);
        drop(waiting);
        !waited.timed_out()
    }

    /// Has the thread end, once it has written what waits.
    pub(super) fn close(&self) {
        lock(&self.waiting).closed = true;
        self.wake.notify_one();
    }

    /// The thread's work: writes each record with `write`, in the order they
    /// came, until the queue is closed and nothing waits. Where records
    /// found no room, it writes a line that says how many.
    fn write_with(&self, mut write: impl FnMut(&str)) {
        let mut records = Records::default();
        loop {
            let mut waiting = self
                .wake
                .wait_while(lock(&self.waiting), |waiting| {
                    waiting.records.is_empty() && !waiting.closed
                })
                .unwrap_or_else(PoisonError::into_inner);
            if waiting.records.is_empty() {
                return;
            }
            mem::swap(&mut waiting.records, &mut records);
            let missing = mem::take(&mut waiting.missing);
            drop(waiting);

            for record in records.iter() {
                write(record);
            }
            if missing > 0 {
                write(&missing_line(missing));
            }
            lock(&self.waiting).done += records.len() as u64 + missing;
            self.written.notify_all();
            records.clear();
        }
    }
}

/// Records, one after another in one buffer.
#[derive(Default)]
struct Records {
    text: String,
    /// Where each record ends in `text`.
    ends: Vec<usize>,
}

impl Records {
    fn len(&self) -> usize {
        self.ends.len()
    }

    fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    fn has_room_for(&self, record: &str) -> bool {
        self.is_empty() || self.text.len() + record.len() <= CAPACITY
    }

    fn push(&mut self, record: &str) {
        self.text.push_str(record);
        self.ends.push(self.text.len());
    }

    /// Each record, the oldest first.
    fn iter(&self) -> impl Iterator<Item = &str> {
        let starts = [0].into_iter().chain(self.ends.iter().copied());
        starts
            .zip(&self.ends)
            .map(|(start, &end)| &self.text[start..end])
    }

    fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::time::Instant;

    use super::*;

    /// How long a test waits for a thread that should come at once.
    pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

    /// A queue whose thread stops in each write, as at a busy disk, until
    /// the test lets it go on, or for [`PATIENCE`]: so a push that waits for
    /// the write, which is a bug, fails its test, and does not hang it.
    pub(crate) struct Stuck {
        pub(crate) queue: Arc<Queue>,
        /// Each record, as its write begins.
        begins: Receiver<String>,
        /// Lets a write end. Dropped, it lets them all.
        go: Option<Sender<()>>,
    }

    impl Stuck {
        pub(crate) fn new() -> Self {
            let (began, begins) = mpsc::channel();
            let (go, goes) = mpsc::channel();
            let queue = Queue::start("stuck", move |record| {
                // The test may be over.
                let _ = began.send(record.to_string());
                let _ = goes.recv_timeout(PATIENCE);
            });
            Self {
                queue: queue.expect("start the thread"),
                begins,
                go: Some(go),
            }
        }

        /// The record whose write has begun, and is stuck.
        pub(crate) fn writing(&self) -> String {
            self.begins.recv_timeout(PATIENCE).expect("a write begins")
        }

        /// Ends the write that is stuck.
        pub(crate) fn go_on(&self) {
            let go = self.go.as_ref().expect("a write is stuck");
            go.send(()).expect("the thread waits");
        }

        /// Ends the write that is stuck, and lets the next ones through.
        pub(crate) fn let_go(&mut self) {
            self.go = None;
        }

        /// Whether the thread has ended, with no write after those read.
        pub(crate) fn has_ended(&self) -> bool {
            self.begins.recv_timeout(PATIENCE) == Err(RecvTimeoutError::Disconnected)
        }
    }

    /// A record of `bytes` bytes, with its line break.
    fn record_of(bytes: usize) -> String {
        format!("{}\n", "x".repeat(bytes - 1))
    }

    /// Whether `line` says that `records` are missing in its place.
    fn says_missing(line: &str, records: &str) -> bool {
        line.ends_with(&format!(
            "Z WARN  nadir_core::log: {records} missing here: records came faster than they could \
             be written\n"
        ))
    }

    #[test]
    fn records_are_written_whole_and_in_order_and_the_thread_ends_after_the_last() {
        let mut stuck = Stuck::new();
        let records = ["one\n", "two, of\ntwo lines\n", "\n", "tr\u{e8}s\n"];
        for record in records {
            stuck.queue.push(record);
        }
        // Closed before the thread has written them.
        stuck.queue.close();
        stuck.let_go();
        assert_eq!(records.map(|_| stuck.writing()), records);
        assert!(stuck.has_ended());
        assert!(stuck.queue.wait_written(Duration::ZERO));
    }

    #[test]
    fn closing_a_queue_wakes_its_thread_to_end() {
        // The thread may be on its way to wait as the queue is closed, which
        // needs no waking: so this is done often.
        for _ in 0..20 {
            let mut stuck = Stuck::new();
            stuck.let_go();
            stuck.queue.push("one\n");
            assert!(stuck.queue.wait_written(PATIENCE));
            stuck.queue.close();
            assert_eq!(stuck.writing(), "one\n");
            assert!(stuck.has_ended());
        }
    }

    #[test]
    fn a_push_returns_while_a_write_is_stuck() {
        let mut stuck = Stuck::new();
        stuck.queue.push("one\n");
        assert_eq!(stuck.writing(), "one\n");
        let start = Instant::now();
        stuck.queue.push("two\n");
        stuck.queue.push("three\n");
        assert!(start.elapsed() < PATIENCE);
        assert_eq!(lock(&stuck.queue.waiting).records.text, "two\nthree\n");
        stuck.let_go();
        assert_eq!(stuck.writing(), "two\n");
        assert_eq!(stuck.writing(), "three\n");
    }

    #[test]
    fn a_full_queue_leaves_records_out_and_says_how_many_in_their_place() {
        assert_eq!(CAPACITY, 1024 * 1024);
        let stuck = Stuck::new();
        stuck.queue.push("before\n");
        assert_eq!(stuck.writing(), "before\n");
        // Two records fill it to the last byte.
        let half = record_of(CAPACITY / 2);
        stuck.queue.push(&half);
        stuck.queue.push(&half);
        stuck.queue.push("left out\n");
        stuck.queue.push("left out too\n");
        stuck.go_on();
        // The thread has taken them, so there is room again.
        assert!(stuck.writing() == half);
        stuck.queue.push("after\n");
        stuck.go_on();
        assert!(stuck.writing() == half);
        stuck.go_on();
        let line = stuck.writing();
        assert!(says_missing(&line, "2 records are"), "{line}");
        // It counts as written only once that line is.
        assert!(!stuck.queue.wait_done(5, Duration::ZERO));
        stuck.go_on();
        assert_eq!(stuck.writing(), "after\n");
        assert!(stuck.queue.wait_done(5, Duration::ZERO));
        assert!(!stuck.queue.wait_written(Duration::ZERO));
        stuck.go_on();
        assert!(stuck.queue.wait_written(PATIENCE));
    }

    #[test]
    fn after_a_record_without_room_none_gets_in_until_the_thread_comes_back() {
        let mut stuck = Stuck::new();
        stuck.queue.push("before\n");
        assert_eq!(stuck.writing(), "before\n");
        let half = record_of(CAPACITY / 2);
        stuck.queue.push(&half);
        // One byte more than the room, then one that would fit.
        stuck.queue.push(&record_of(CAPACITY / 2 + 1));
        stuck.queue.push("short\n");
        stuck.let_go();
        assert!(stuck.writing() == half);
        let line = stuck.writing();
        assert!(says_missing(&line, "2 records are"), "{line}");
        assert!(stuck.queue.wait_written(PATIENCE));
        stuck.queue.push("after\n");
        assert_eq!(stuck.writing(), "after\n");
    }

    #[test]
    fn a_record_longer_than_the_queue_gets_in_alone() {
        let mut stuck = Stuck::new();
        stuck.queue.push("before\n");
        assert_eq!(stuck.writing(), "before\n");
        let long = record_of(CAPACITY + 1);
        stuck.queue.push(&long);
        stuck.queue.push("left out\n");
        stuck.let_go();
        assert!(stuck.writing() == long);
        let line = stuck.writing();
        assert!(says_missing(&line, "1 record is"), "{line}");
    }

    #[test]
    fn waiting_ends_with_the_records_before_it_or_at_its_limit() {
        let stuck = Stuck::new();
        assert!(stuck.queue.wait_written(Duration::ZERO));
        stuck.queue.push("one\n");
        assert_eq!(stuck.writing(), "one\n");
        assert!(!stuck.queue.wait_written(Duration::from_millis(5)));
        stuck.queue.push("two\n");
        stuck.go_on();
        // The first is written, and the second is stuck.
        assert_eq!(stuck.writing(), "two\n");
        assert!(stuck.queue.wait_done(1, Duration::ZERO));
        assert!(!stuck.queue.wait_done(2, Duration::ZERO));
        assert!(!stuck.queue.wait_written(Duration::ZERO));
        stuck.go_on();
        assert!(stuck.queue.wait_written(Duration::MAX));
    }

    #[test]
    fn the_two_buffers_are_used_in_turn_and_grow_no_more() {
        let stuck = Stuck::new();
        let buffers = || {
            let waiting = lock(&stuck.queue.waiting);
            let Records { text, ends } = &waiting.records;
            (text.as_ptr(), text.capacity(), ends.as_ptr())
        };
        stuck.queue.push("warm\n");
        stuck.writing();
        stuck.queue.push("warm\n");
        let one = buffers();
        stuck.go_on();
        stuck.writing();
        let other = buffers();
        assert_ne!(one.0, other.0);
        for expected in [other, one, other, one] {
            stuck.queue.push("next\n");
            assert_eq!(buffers(), expected);
            stuck.go_on();
            stuck.writing();
        }
    }
}
