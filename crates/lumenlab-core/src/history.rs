//! 20-step undo/redo history with 750ms gesture coalescing (ported from `src/store/useStore.js`).

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::movers::Movers;
use crate::state::{
    CanvasState, ColorState, DisplacementState, EffectsState, FluxState, GeneratorState,
    SymmetryState, TilingState, TransformsState, WarpState,
};

/// Maximum number of undo/redo steps retained.
pub const UNDO_LIMIT: usize = 20;

/// Edits arriving within this window (ms) collapse into a single undo step.
pub const UNDO_COALESCE_MS: u64 = 750;

/// Tracked slice of state saved on the undo/redo stack.
///
/// Mirrors `captureUndoState` in `src/store/useStore.js`: captures `canvas` plus the
/// 8 scene-parameter sections (draft-aware when editing a saved look).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoSnapshot {
    pub canvas: CanvasState,
    pub transforms: TransformsState,
    pub symmetry: SymmetryState,
    pub warp: WarpState,
    pub displacement: DisplacementState,
    pub tiling: TilingState,
    pub generator: GeneratorState,
    pub color: ColorState,
    pub effects: EffectsState,
    pub movers: Movers,
    #[serde(default)]
    pub flux: FluxState,
    #[serde(default)]
    pub bpm: f64,
    #[serde(default)]
    pub sensitivity: f64,
}

/// Manages the 20-step undo/redo stacks and gesture-coalescing timestamp.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UndoHistory {
    pub undo_stack: VecDeque<UndoSnapshot>,
    pub redo_stack: VecDeque<UndoSnapshot>,
    last_undoable_edit_at_ms: u64,
}

impl UndoHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the current wall-clock timestamp in milliseconds since Unix epoch.
    pub fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Explicitly pushes a new undo boundary regardless of coalescing window
    /// (used by `randomize`, `resetParams`, media upload, etc.).
    pub fn push_explicit(&mut self, snapshot: UndoSnapshot, now_ms: u64) {
        self.last_undoable_edit_at_ms = now_ms;
        self.undo_stack.push_front(snapshot);
        self.undo_stack.truncate(UNDO_LIMIT);
        self.redo_stack.clear();
    }

    /// Records an undo step if more than `UNDO_COALESCE_MS` has elapsed since the
    /// previous undoable edit. Returns `true` if a new step was pushed.
    pub fn record_coalesced(&mut self, snapshot: UndoSnapshot, now_ms: u64) -> bool {
        let starts_new_step =
            now_ms.saturating_sub(self.last_undoable_edit_at_ms) > UNDO_COALESCE_MS;
        self.last_undoable_edit_at_ms = now_ms;
        if !starts_new_step {
            return false;
        }
        self.undo_stack.push_front(snapshot);
        self.undo_stack.truncate(UNDO_LIMIT);
        self.redo_stack.clear();
        true
    }

    /// Pops the most recent undo snapshot and pushes `current` onto the redo stack.
    pub fn pop_undo(&mut self, current: UndoSnapshot) -> Option<UndoSnapshot> {
        let previous = self.undo_stack.pop_front()?;
        self.last_undoable_edit_at_ms = 0;
        self.redo_stack.push_front(current);
        self.redo_stack.truncate(UNDO_LIMIT);
        Some(previous)
    }

    /// Pops the most recent redo snapshot and pushes `current` onto the undo stack.
    pub fn pop_redo(&mut self, current: UndoSnapshot) -> Option<UndoSnapshot> {
        let next = self.redo_stack.pop_front()?;
        self.last_undoable_edit_at_ms = 0;
        self.undo_stack.push_front(current);
        self.undo_stack.truncate(UNDO_LIMIT);
        Some(next)
    }

    /// Clears both stacks and resets the coalescing timer.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_undoable_edit_at_ms = 0;
    }

    /// Resets only the coalescing timestamp (useful in deterministic tests).
    pub fn reset_coalesce_timer(&mut self) {
        self.last_undoable_edit_at_ms = 0;
    }
}
