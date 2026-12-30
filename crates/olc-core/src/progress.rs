//! Thread-safe asynchronous progress tracker for long-running I/O or import jobs.

use std::sync::{Arc, Mutex};

/// Immutable snapshot of the current background task progress.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProgressSnapshot {
    pub active: bool,
    pub title: String,
    pub detail: String,
    pub fraction: Option<f32>,
}

/// Thread-safe handle for reporting progress from background threads to the UI.
#[derive(Debug, Clone, Default)]
pub struct ProgressTracker {
    inner: Arc<Mutex<ProgressSnapshot>>,
}

impl ProgressTracker {
    /// Create a new idle [`ProgressTracker`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark a background job as active with `title` and indeterminate progress.
    pub fn start(&self, title: impl Into<String>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.active = true;
            guard.title = title.into();
            guard.detail.clear();
            guard.fraction = None;
        }
    }

    /// Update the active job's `detail` message and optional completion `fraction` (`0.0..=1.0`).
    pub fn update(&self, detail: impl Into<String>, fraction: Option<f32>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.detail = detail.into();
            guard.fraction = fraction.map(|f| f.clamp(0.0, 1.0));
        }
    }

    /// Mark the background job as finished and clear its state.
    pub fn finish(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.active = false;
            guard.title.clear();
            guard.detail.clear();
            guard.fraction = None;
        }
    }

    /// Return a cloned snapshot of the current progress state.
    pub fn snapshot(&self) -> ProgressSnapshot {
        self.inner.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Return `true` when a background job is currently active.
    pub fn is_active(&self) -> bool {
        self.inner.lock().is_ok_and(|g| g.active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lifecycle_transitions_cleanly() {
        let tracker = ProgressTracker::new();
        assert!(!tracker.is_active());

        tracker.start("Importing MVR");
        assert!(tracker.is_active());
        let snap = tracker.snapshot();
        assert_eq!(snap.title, "Importing MVR");
        assert_eq!(snap.fraction, None);

        tracker.update("Parsing scene geometry", Some(0.45));
        let snap = tracker.snapshot();
        assert_eq!(snap.detail, "Parsing scene geometry");
        assert_eq!(snap.fraction, Some(0.45));

        tracker.finish();
        assert!(!tracker.is_active());
        assert_eq!(tracker.snapshot(), ProgressSnapshot::default());
    }
}
