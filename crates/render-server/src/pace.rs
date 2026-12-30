//! When a window is drawn.

use std::time::{Duration, Instant};

/// The least time from the start of one drawing of a window to that of the next: one frame of a display with 60 a second.
pub(crate) const FRAME: Duration = Duration::from_millis(16);

/// When a window was drawn, and why it is to be drawn again.
#[derive(Debug)]
pub(crate) struct Pace {
    /// What was drawn is not what there is now.
    stale: bool,
    /// When an animation in it goes on.
    moves: Option<Instant>,
    /// When the last drawing began.
    drawn: Option<Instant>,
}

impl Pace {
    /// A window that was never drawn, and has to be.
    pub(crate) const fn new() -> Self {
        Self {
            stale: true,
            moves: None,
            drawn: None,
        }
    }

    /// Something changed. However often that is before the next drawing, one shows it all.
    pub(crate) const fn want(&mut self) {
        self.stale = true;
    }

    /// The window is drawn at `now`, and moves again after `next`, if anything in it does.
    pub(crate) fn drawn(&mut self, now: Instant, next: Option<Duration>) {
        self.stale = false;
        self.moves = next.and_then(|next| now.checked_add(next));
        self.drawn = Some(now);
    }

    /// When to draw the window, as seen at `now`. `None` if there is no reason to. A change after a quiet time is shown at once.
    pub(crate) fn due(&self, now: Instant) -> Option<Instant> {
        let wanted = if self.stale { Some(now) } else { self.moves };
        let earliest = self.drawn.map_or(now, |drawn| drawn + FRAME);
        wanted.map(|at| at.max(earliest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_change_after_a_quiet_time_is_drawn_at_once_and_the_next_one_a_frame_later() {
        let start = Instant::now();
        let mut pace = Pace::new();
        assert_eq!(pace.due(start), Some(start));
        pace.drawn(start, None);
        assert_eq!(pace.due(start + 1000 * MS), None);
        pace.want();
        assert_eq!(pace.due(start + 1000 * MS), Some(start + 1000 * MS));
        pace.drawn(start + 1000 * MS, None);
        pace.want();
        pace.want();
        assert_eq!(pace.due(start + 1003 * MS), Some(start + 1000 * MS + FRAME));
    }

    #[test]
    fn an_animation_goes_on_when_it_says_but_not_faster_than_the_display() {
        let start = Instant::now();
        let mut pace = Pace::new();
        pace.drawn(start, Some(Duration::ZERO));
        assert_eq!(pace.due(start + MS), Some(start + FRAME));
        pace.drawn(start + FRAME, Some(500 * MS));
        assert_eq!(pace.due(start + 20 * MS), Some(start + FRAME + 500 * MS));
        // A change does not wait for it.
        pace.want();
        assert_eq!(pace.due(start + 100 * MS), Some(start + 100 * MS));
        pace.drawn(start + 100 * MS, None);
        assert_eq!(pace.due(start + 200 * MS), None);
        // So far away that there is no such time.
        pace.drawn(start + 200 * MS, Some(Duration::MAX));
        assert_eq!(pace.due(start + 300 * MS), None);
    }
}
