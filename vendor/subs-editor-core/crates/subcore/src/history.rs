//! Undo/Redo history stack for interactive subtitle editing.

use crate::model::Subtitle;

/// Snapshot entry stored inside [`HistoryStack`].
#[derive(Debug, Clone)]
struct HistoryEntry {
    label: String,
    snapshot: Subtitle,
}

/// Bounded undo/redo stack for [`Subtitle`] documents.
#[derive(Debug, Clone)]
pub struct HistoryStack {
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    max_depth: usize,
}

impl Default for HistoryStack {
    fn default() -> Self {
        Self::new(100)
    }
}

impl HistoryStack {
    /// Creates a new history stack with a maximum undo depth.
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    /// Records the current state before applying a mutation.
    pub fn checkpoint(&mut self, label: impl Into<String>, current: &Subtitle) {
        self.redo_stack.clear();
        if self.undo_stack.len() >= self.max_depth {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(HistoryEntry {
            label: label.into(),
            snapshot: current.clone(),
        });
    }

    /// Runs `op` on `doc`, pushing a checkpoint only if `op` actually mutates `doc`.
    pub fn execute<F, R>(&mut self, label: impl Into<String>, doc: &mut Subtitle, op: F) -> R
    where
        F: FnOnce(&mut Subtitle) -> R,
    {
        let before = doc.clone();
        let result = op(doc);
        if *doc != before {
            self.redo_stack.clear();
            if self.undo_stack.len() >= self.max_depth {
                self.undo_stack.remove(0);
            }
            self.undo_stack.push(HistoryEntry {
                label: label.into(),
                snapshot: before,
            });
        }
        result
    }

    /// Undoes the last operation, returning its label if available.
    pub fn undo(&mut self, doc: &mut Subtitle) -> Option<String> {
        let entry = self.undo_stack.pop()?;
        let current = std::mem::replace(doc, entry.snapshot);
        self.redo_stack.push(HistoryEntry {
            label: entry.label.clone(),
            snapshot: current,
        });
        Some(entry.label)
    }

    /// Redoes the last undone operation, returning its label if available.
    pub fn redo(&mut self, doc: &mut Subtitle) -> Option<String> {
        let entry = self.redo_stack.pop()?;
        let current = std::mem::replace(doc, entry.snapshot);
        self.undo_stack.push(HistoryEntry {
            label: entry.label.clone(),
            snapshot: current,
        });
        Some(entry.label)
    }

    /// Returns whether an undo step is available.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns whether a redo step is available.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Returns the number of undo steps currently stored.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Returns the number of redo steps currently stored.
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Clears all undo and redo entries.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}
