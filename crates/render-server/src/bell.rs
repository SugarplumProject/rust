//! What wakes the thread that draws.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use rustc_hash::FxHashSet;
use sugarplum_models::LayerContextId;

/// Rung by the threads that hear of something, and waited for by the one that draws.
#[derive(Default)]
pub(crate) struct Bell {
    heard: Mutex<Heard>,
    rung: Condvar,
}

/// What happened since the last wait.
#[derive(Default)]
struct Heard {
    /// The contexts that were committed, each once, however often that was.
    commits: FxHashSet<LayerContextId>,
    /// WindowServer said something.
    news: bool,
}

impl Bell {
    fn lock(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An app committed a context.
    pub(crate) fn committed(&self, context: LayerContextId) {
        self.lock().commits.insert(context);
        self.rung.notify_one();
    }

    /// WindowServer said something.
    pub(crate) fn news(&self) {
        self.lock().news = true;
        self.rung.notify_one();
    }

    /// Sleep until something happens, or until `deadline` if there is one. Returns the contexts that were committed since the
    /// last call.
    pub(crate) fn wait(&self, deadline: Option<Instant>) -> FxHashSet<LayerContextId> {
        let mut heard = self.lock();
        while heard.commits.is_empty() && !heard.news {
            let Some(deadline) = deadline else {
                heard = self
                    .rung
                    .wait(heard)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let woken = self.rung.wait_timeout(heard, left);
            heard = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
        std::mem::take(&mut *heard).commits
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn it_wakes_for_what_was_heard_before_and_while_it_waits() {
        let bell = Arc::new(Bell::default());
        bell.committed(LayerContextId(1));
        bell.committed(LayerContextId(2));
        bell.committed(LayerContextId(1));
        let mut commits: Vec<_> = bell.wait(None).into_iter().collect();
        commits.sort_unstable();
        assert_eq!(commits, [LayerContextId(1), LayerContextId(2)]);
        let ringer = Arc::clone(&bell);
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            ringer.news();
        });
        assert!(bell.wait(None).is_empty());
        thread.join().unwrap();
    }

    #[test]
    fn it_wakes_at_the_deadline() {
        let bell = Bell::default();
        let deadline = Instant::now() + Duration::from_millis(20);
        assert!(bell.wait(Some(deadline)).is_empty());
        assert!(Instant::now() >= deadline);
        // One that is over does not wait at all.
        assert!(bell.wait(Some(deadline)).is_empty());
    }
}
