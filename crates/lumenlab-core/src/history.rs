//! 20-step undo/redo history with 750ms gesture coalescing (ported from `src/store/useStore.js`).

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::homography::Point2D;
use crate::movers::Movers;
use crate::state::{
    AudioReactivity, CanvasState, ColorState, DisplacementState, EffectsState, GeneratorState,
    ProjectionSurface, SceneRecord, SceneStateSnapshot, SnapshotRecord, SymmetryState, TilingState,
    TransformsState, WarpState,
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
    /// The shape look that these settings belong to, or `None` for the main visual.
    #[serde(default)]
    pub scene_id: Option<String>,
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
    pub bpm: f64,
    #[serde(default)]
    pub sensitivity: f64,
    #[serde(default)]
    pub reactivity: AudioReactivity,
}

/// The mapped shapes and the line up corners.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapesSnapshot {
    /// Without the mask of a shape that is still there, as masks have their own undo.
    pub surfaces: Vec<ProjectionSurface>,
    pub corners: Option<[Point2D; 4]>,
    pub selected_surface_id: Option<String>,
}

/// A shape edit can create one private look or change an existing one.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneChange {
    Remove(String),
    Insert(usize, Box<SceneRecord>),
    Restore(String, Box<SceneStateSnapshot>),
}

/// What one step of undo or redo puts back. Each kind leaves the others alone.
#[derive(Debug, Clone, PartialEq)]
pub enum UndoStep {
    Look(Box<UndoSnapshot>),
    Shapes(ShapesSnapshot),
    ShapeEdit {
        surface: Box<ProjectionSurface>,
        selection: Option<String>,
        scene: Option<SceneChange>,
    },
    /// The whole main visual with its picture or video, as it was before an AI app changed it.
    MainLook(Box<SceneStateSnapshot>),
    RestoreSavedLook {
        index: usize,
        look: Box<SnapshotRecord>,
    },
    DeleteSavedLook {
        id: String,
    },
    RenameSavedLook {
        id: String,
        name: String,
    },
    RestoreShapeLook {
        index: usize,
        look: Box<SceneRecord>,
        /// The shapes that showed it.
        shapes: Vec<String>,
    },
    DeleteShapeLook {
        id: String,
    },
}

/// Manages the 20-step undo/redo stacks and gesture-coalescing timestamp.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UndoHistory {
    pub undo_stack: VecDeque<UndoStep>,
    pub redo_stack: VecDeque<UndoStep>,
    last_undoable_edit_at_ms: u64,
    /// What the last step nudged, so that a run of arrow keys is one step.
    last_nudged: Option<String>,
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
    pub fn push_explicit(&mut self, step: UndoStep, now_ms: u64) {
        self.last_undoable_edit_at_ms = now_ms;
        self.last_nudged = None;
        self.undo_stack.push_front(step);
        self.undo_stack.truncate(UNDO_LIMIT);
        self.redo_stack.clear();
    }

    /// Records a change to a look, unless it comes within `UNDO_COALESCE_MS` of the last
    /// change to the same look. Returns `true` if a new step was pushed.
    pub fn record_coalesced(&mut self, snapshot: UndoSnapshot, now_ms: u64) -> bool {
        let same_look = matches!(
            self.undo_stack.front(),
            Some(UndoStep::Look(last)) if last.scene_id == snapshot.scene_id
        );
        if same_look && self.is_soon(now_ms) {
            self.last_undoable_edit_at_ms = now_ms;
            return false;
        }
        self.push_explicit(UndoStep::Look(Box::new(snapshot)), now_ms);
        true
    }

    /// Records a nudge of `corner`, unless it comes right after another one of that corner.
    pub fn record_nudge(&mut self, before: ShapesSnapshot, corner: String, now_ms: u64) {
        if self.last_nudged.as_ref() == Some(&corner) && self.is_soon(now_ms) {
            self.last_undoable_edit_at_ms = now_ms;
            return;
        }
        self.push_explicit(UndoStep::Shapes(before), now_ms);
        self.last_nudged = Some(corner);
    }

    fn is_soon(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_undoable_edit_at_ms) <= UNDO_COALESCE_MS
    }

    /// Takes the step to undo. Its opposite goes to [`Self::push_redo`].
    pub fn pop_undo(&mut self) -> Option<UndoStep> {
        self.reset_coalesce_timer();
        self.undo_stack.pop_front()
    }

    /// Takes the step to redo. Its opposite goes to [`Self::push_undone`].
    pub fn pop_redo(&mut self) -> Option<UndoStep> {
        self.reset_coalesce_timer();
        self.redo_stack.pop_front()
    }

    pub fn push_redo(&mut self, step: UndoStep) {
        self.redo_stack.push_front(step);
        self.redo_stack.truncate(UNDO_LIMIT);
    }

    /// Puts a redone step back on the undo stack and keeps the rest to redo.
    pub fn push_undone(&mut self, step: UndoStep) {
        self.undo_stack.push_front(step);
        self.undo_stack.truncate(UNDO_LIMIT);
    }

    /// Clears both stacks and resets the coalescing timer.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.reset_coalesce_timer();
    }

    /// Resets only the coalescing timestamp (useful in deterministic tests).
    pub fn reset_coalesce_timer(&mut self) {
        self.last_undoable_edit_at_ms = 0;
        self.last_nudged = None;
    }
}
