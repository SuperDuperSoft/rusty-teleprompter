//! Where to point on screen. The recognizer is always late: by the time it
//! reports a word, the reader is a word or two further on. `Lead` runs the
//! on-screen cursor ahead of the heard words at the reader's own pace, so the
//! highlighted word is the one being said, not one already said.
use crate::Tracker;

/// Typical time from the end of a spoken word to its arrival from the
/// recognizer.
pub const LATENCY_MS: u64 = 800;
/// The cursor never runs more than this many words past the heard words.
pub const MAX_LEAD: f64 = 4.0;
/// New speech this recent means the reader is still talking.
pub const TALKING_MS: u64 = 600;
/// The flow closes a gap to where the reader is likely to be at about this
/// time constant, on top of moving at their pace.
const CATCH_MS: f64 = 250.0;
/// Heard words further than this past the flow are a skip: jump there.
const SNAP: f64 = 6.0;
const SLOWEST: f64 = 90.0 / 60_000.0;
const FASTEST: f64 = 240.0 / 60_000.0;

#[derive(Clone, Debug)]
pub struct Lead {
    /// The smooth "you are here" position (see `flow_after`).
    flow: f64,
    /// Next word to say going by the heard words alone, when last looked.
    head: usize,
    /// Talking time since the heard words last moved.
    since_ms: u64,
    /// Words heard and the talking time they took (recent, decaying).
    words: f64,
    ms: f64,
    /// Words per ms before enough has been heard to measure.
    start_rate: f64,
    /// Time since the heard words last moved, talking or not.
    still_ms: u64,
    /// How long this reader usually pauses between sentences (learned).
    pause_ms: f64,
    /// Extra time to run ahead by, from the reader's settings.
    latency_ms: u64,
    /// Script words were heard in this stretch of talking. Speech that
    /// matched nothing yet (a cough, a comment) must not move the cursor.
    following: bool,
}
impl Lead {
    pub fn new(wpm: f64) -> Self {
        Self {
            flow: 0.0,
            head: 0,
            since_ms: 0,
            words: 0.0,
            ms: 0.0,
            start_rate: wpm / 60_000.0,
            still_ms: 0,
            pause_ms: 450.0,
            latency_ms: LATENCY_MS,
            following: false,
        }
    }
    pub fn set_wpm(&mut self, wpm: f64) {
        self.start_rate = wpm / 60_000.0;
    }
    /// How late the recognizer is assumed to be.
    pub fn set_latency_ms(&mut self, ms: u64) {
        self.latency_ms = ms;
    }
    /// The reader's pace in words per ms.
    pub fn rate(&self) -> f64 {
        let measured = if self.ms >= 2500.0 { self.words / self.ms } else { self.start_rate };
        measured.clamp(SLOWEST, FASTEST)
    }
    fn head_of(tracker: &Tracker) -> usize {
        tracker.position.map_or(0, |p| p + 1)
    }
    /// Where the cursor would be `ahead_ms` from now. Pure.
    pub fn cursor_after(&self, tracker: &Tracker, ahead_ms: u64, talking: bool) -> Option<usize> {
        let last = tracker.words.len().checked_sub(1)?;
        let flow = self.flow_after(tracker, ahead_ms, talking)?;
        // The flow may glide a moment behind a burst of heard words; the
        // highlight never trails them.
        let head = Self::head_of(tracker);
        Some((flow.floor() as usize).max(head).min(last))
    }
    pub fn cursor(&self, tracker: &Tracker, talking: bool) -> Option<usize> {
        self.cursor_after(tracker, 0, talking)
    }
    /// Where the reader is likely to be `ahead_ms` after the latest news, as a
    /// continuous word position: `n + f` is `f` of the way through word `n`.
    fn reach(&self, tracker: &Tracker, ahead_ms: u64, talking: bool) -> f64 {
        let head = Self::head_of(tracker);
        if !(talking && self.following) {
            return head as f64;
        }
        // Time the reader has had since the last heard word was said.
        let time = (self.latency_ms + self.since_ms + ahead_ms) as f64;
        let rate = self.rate();
        let words = (time * rate).min(MAX_LEAD);
        // Readers pause between sentences: on reaching a sentence's first
        // word, allow for this reader's usual pause before moving on.
        let start = tracker.sentence_starts.iter().find(|&&s| s >= head);
        head as f64
            + match start {
                Some(&start) if (head as f64 + words) >= start as f64 => {
                    let to_start = (start - head) as f64;
                    let left = time - to_start / rate - self.pause_ms;
                    to_start + (left.max(0.0) * rate).min(words - to_start)
                }
                _ => words,
            }
    }
    /// The smooth "you are here" position `ahead_ms` from now, as a
    /// continuous word position (see `reach`). It glides toward where the
    /// reader is likely to be at their own pace instead of hopping each time
    /// the microphone reports a word, so the script can scroll steadily.
    /// Pure. None on an empty slide.
    pub fn flow_after(&self, tracker: &Tracker, ahead_ms: u64, talking: bool) -> Option<f64> {
        self.advance(tracker, ahead_ms, ahead_ms, talking)
    }
    /// One step of the flow: `dt` ms of gliding toward the reach
    /// `reach_ahead` ms past the latest news.
    fn advance(&self, tracker: &Tracker, reach_ahead: u64, dt: u64, talking: bool) -> Option<f64> {
        let end = tracker.words.len().checked_sub(1)? as f64 + 0.999;
        let head = Self::head_of(tracker);
        if head < self.head {
            // Moved back (re-read, retake, tap): start again from there.
            return Some((head as f64).min(end));
        }
        // A burst of heard words (the microphone catching up after a pause)
        // is glided to, not jumped to; only a real skip ahead jumps.
        let mut flow = self.flow.max(head as f64 - SNAP);
        let reach = self.reach(tracker, reach_ahead, talking);
        if reach > flow {
            // Move at the reader's pace while they talk, plus a catch-up
            // that closes the gap smoothly; never pass the reach. When the
            // reader goes quiet the reach falls back to the heard words and
            // the flow simply holds: it never slides back while reading on.
            let pace = if talking && self.following { self.rate() } else { 0.0 };
            let speed = pace + (reach - flow) / CATCH_MS;
            flow = (flow + speed * dt as f64).min(reach);
        }
        Some(flow.min(head as f64 + MAX_LEAD).min(end))
    }
    /// How fast the flow is moving now, in words per ms (0 when holding).
    pub fn flow_speed(&self, tracker: &Tracker, talking: bool) -> f64 {
        match (self.flow_after(tracker, 0, talking), self.flow_after(tracker, 50, talking)) {
            (Some(now), Some(soon)) => ((soon - now) / 50.0).max(0.0),
            _ => 0.0,
        }
    }
    /// Time passes while reading.
    pub fn tick(&mut self, tracker: &Tracker, elapsed_ms: u64, talking: bool) {
        if Self::head_of(tracker) != self.head {
            // Moved by hand (tap, retake, next slide), not by the voice.
            self.following = false;
            self.since_ms = 0;
        }
        self.still_ms = self.still_ms.saturating_add(elapsed_ms);
        if talking {
            self.since_ms = self.since_ms.saturating_add(elapsed_ms);
        } else {
            self.following = false;
        }
        self.settle(tracker, elapsed_ms, talking);
    }
    /// The position was moved by hand (tap, retake, another slide, a restored
    /// session): the flow starts again at the heard words instead of gliding
    /// there, which it only does while reading.
    pub fn moved(&mut self, tracker: &Tracker) {
        self.head = Self::head_of(tracker);
        let end = tracker.words.len().saturating_sub(1) as f64 + 0.999;
        self.flow = (self.head as f64).min(end);
        self.since_ms = 0;
        self.still_ms = 0;
        self.following = false;
    }
    /// The tracker took in new speech.
    pub fn heard(&mut self, tracker: &Tracker, talking: bool) {
        let head = Self::head_of(tracker);
        if head > self.head {
            let moved = head - self.head;
            // Steady reading only: a jump or a long silence says nothing
            // about pace.
            if moved <= 6 && self.since_ms > 0 && self.since_ms < 2500 {
                self.words += moved as f64;
                self.ms += self.since_ms as f64;
                if self.ms > 8000.0 {
                    self.words /= 2.0;
                    self.ms /= 2.0;
                }
            }
            // Crossing into a new sentence shows how long this reader
            // pauses there: the time the heard words rested on its first
            // word, less the time it takes to say that word.
            if let Some(&start) = tracker.sentence_starts.iter().find(|&&s| s >= self.head) {
                if start > 0 && start < head {
                    let rested = if start == self.head { self.still_ms as f64 } else { 0.0 };
                    let pause = (rested - 1.0 / self.rate()).clamp(0.0, 1500.0);
                    self.pause_ms += (pause - self.pause_ms) * 0.3;
                }
            }
            self.since_ms = 0;
            self.still_ms = 0;
            self.following = true;
        } else if head < self.head {
            self.following = false;
        }
        self.settle(tracker, 0, talking);
    }
    /// Moves the flow on by `dt` ms and remembers the heard words.
    fn settle(&mut self, tracker: &Tracker, dt: u64, talking: bool) {
        self.flow = self.advance(tracker, 0, dt, talking).unwrap_or(0.0);
        self.head = Self::head_of(tracker);
    }
}
