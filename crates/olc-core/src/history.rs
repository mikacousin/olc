//! Bounded undo/redo command history (`HistoryAction`, `BatchAction`, `HistoryManager`).

use std::collections::VecDeque;

/// Reversible command operating on a mutable state `T`.
pub trait HistoryAction<T>: Send {
    /// Human-readable label shown in undo/redo UI.
    fn description(&self) -> &str;
    /// Apply (or re-apply) the action to `state`.
    fn execute(&mut self, state: &mut T);
    /// Revert the action on `state`.
    fn undo(&mut self, state: &mut T);
}

/// Groups multiple [`HistoryAction`] items into a single undoable step.
pub struct BatchAction<T> {
    description: String,
    actions: Vec<Box<dyn HistoryAction<T>>>,
}

impl<T> BatchAction<T> {
    /// Create a new batch action with `description` and ordered child actions.
    pub fn new(description: impl Into<String>, actions: Vec<Box<dyn HistoryAction<T>>>) -> Self {
        Self {
            description: description.into(),
            actions,
        }
    }
}

impl<T: Send> HistoryAction<T> for BatchAction<T> {
    fn description(&self) -> &str {
        &self.description
    }

    fn execute(&mut self, state: &mut T) {
        for action in &mut self.actions {
            action.execute(state);
        }
    }

    fn undo(&mut self, state: &mut T) {
        for action in self.actions.iter_mut().rev() {
            action.undo(state);
        }
    }
}

/// Bounded undo/redo stack for [`HistoryAction`]s.
pub struct HistoryManager<T> {
    undo_stack: VecDeque<Box<dyn HistoryAction<T>>>,
    redo_stack: Vec<Box<dyn HistoryAction<T>>>,
    max_depth: usize,
}

impl<T> Default for HistoryManager<T> {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_DEPTH)
    }
}

impl<T> HistoryManager<T> {
    /// Default maximum number of undo steps retained.
    pub const DEFAULT_MAX_DEPTH: usize = 200;

    /// Create a history manager retaining up to `max_depth` steps (minimum 1).
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    /// Execute `action` on `state` and record it on the undo stack.
    pub fn execute(&mut self, mut action: Box<dyn HistoryAction<T>>, state: &mut T) {
        action.execute(state);
        self.push_executed(action);
    }

    /// Record an already-executed `action` on the undo stack, clearing redo history.
    pub fn push_executed(&mut self, action: Box<dyn HistoryAction<T>>) {
        self.redo_stack.clear();
        if self.undo_stack.len() >= self.max_depth {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(action);
    }

    /// Undo the most recent action, returning its description if one was undone.
    pub fn undo(&mut self, state: &mut T) -> Option<&str> {
        let mut action = self.undo_stack.pop_back()?;
        action.undo(state);
        self.redo_stack.push(action);
        self.redo_stack.last().map(|a| a.description())
    }

    /// Redo the most recently undone action, returning its description if one was redone.
    pub fn redo(&mut self, state: &mut T) -> Option<&str> {
        let mut action = self.redo_stack.pop()?;
        action.execute(state);
        self.undo_stack.push_back(action);
        self.undo_stack.back().map(|a| a.description())
    }

    /// Return `true` if at least one action can be undone.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Return `true` if at least one action can be redone.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Number of currently stored undo steps.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Number of currently stored redo steps.
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Descriptions of undoable steps ordered newest-first (top of stack first).
    pub fn undo_descriptions(&self) -> Vec<&str> {
        self.undo_stack
            .iter()
            .rev()
            .map(|a| a.description())
            .collect()
    }

    /// Descriptions of redoable steps ordered next-to-redo first.
    pub fn redo_descriptions(&self) -> Vec<&str> {
        self.redo_stack
            .iter()
            .rev()
            .map(|a| a.description())
            .collect()
    }

    /// Clear both undo and redo stacks.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AppendAction {
        label: String,
        value: i32,
    }

    impl HistoryAction<Vec<i32>> for AppendAction {
        fn description(&self) -> &str {
            &self.label
        }

        fn execute(&mut self, state: &mut Vec<i32>) {
            state.push(self.value);
        }

        fn undo(&mut self, state: &mut Vec<i32>) {
            state.pop();
        }
    }

    #[test]
    fn undo_redo_and_branch_clear() {
        let mut state = Vec::new();
        let mut history = HistoryManager::new(10);

        history.execute(
            Box::new(AppendAction {
                label: "add 1".into(),
                value: 1,
            }),
            &mut state,
        );
        history.execute(
            Box::new(AppendAction {
                label: "add 2".into(),
                value: 2,
            }),
            &mut state,
        );
        assert_eq!(state, vec![1, 2]);
        assert_eq!(history.undo(&mut state), Some("add 2"));
        assert_eq!(state, vec![1]);
        assert!(history.can_redo());

        history.execute(
            Box::new(AppendAction {
                label: "add 3".into(),
                value: 3,
            }),
            &mut state,
        );
        assert!(!history.can_redo());
        assert_eq!(state, vec![1, 3]);

        assert_eq!(history.undo(&mut state), Some("add 3"));
        assert_eq!(history.redo(&mut state), Some("add 3"));
        assert_eq!(state, vec![1, 3]);
    }

    #[test]
    fn bounded_depth_evicts_oldest_and_batch_reverses_on_undo() {
        let mut state = Vec::new();
        let mut history = HistoryManager::new(2);

        let batch = BatchAction::new(
            "batch",
            vec![
                Box::new(AppendAction {
                    label: "a".into(),
                    value: 10,
                }),
                Box::new(AppendAction {
                    label: "b".into(),
                    value: 20,
                }),
            ],
        );
        history.execute(Box::new(batch), &mut state);
        history.execute(
            Box::new(AppendAction {
                label: "c".into(),
                value: 30,
            }),
            &mut state,
        );
        history.execute(
            Box::new(AppendAction {
                label: "d".into(),
                value: 40,
            }),
            &mut state,
        );
        assert_eq!(history.undo_len(), 2);
        assert_eq!(state, vec![10, 20, 30, 40]);

        history.undo(&mut state);
        history.undo(&mut state);
        assert_eq!(state, vec![10, 20]);
    }
}
