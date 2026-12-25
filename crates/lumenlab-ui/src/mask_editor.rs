//! Making pixel masks by picking objects out of the scan and by painting. The canvas tools and
//! the assistant connection both go through here, so they share one undo list.

use lumenlab_core::{
    MaskOp, PickKind, PixelMask, Point2D, ProjectionSurface, SurfaceEditMode, pick_for_surface,
};

use crate::commands::AppStoreEntity;

const MAX_UNDO: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaskTool {
    #[default]
    Object,
    Color,
    Brush,
}

impl MaskTool {
    pub fn pick_kind(self) -> Option<PickKind> {
        match self {
            Self::Object => Some(PickKind::Object),
            Self::Color => Some(PickKind::Color),
            Self::Brush => None,
        }
    }
}

/// One pick, kept so that changing the reach can redo it.
#[derive(Debug, Clone)]
pub struct Pick {
    pub surface_id: String,
    pub at: Point2D,
    pub kind: PickKind,
    pub op: MaskOp,
}

/// Settings of the mask tools and the steps to undo. Not saved.
#[derive(Debug)]
pub struct MaskEditor {
    pub tool: MaskTool,
    pub op: MaskOp,
    /// How different things may be and still be picked, from 0 to 1.
    pub reach: f64,
    /// Radius of the brush as a part of the width of the shape.
    pub brush: f64,
    last_pick: Option<Pick>,
    undo: Vec<(String, Option<PixelMask>)>,
}

impl Default for MaskEditor {
    fn default() -> Self {
        Self {
            tool: MaskTool::default(),
            op: MaskOp::default(),
            reach: 0.45,
            brush: 0.012,
            last_pick: None,
            undo: Vec::new(),
        }
    }
}

pub const NO_SCAN: &str = "Scan the scene first, or load a saved scan. The brush works without one";

impl AppStoreEntity {
    fn surface(&self, id: &str) -> Option<&ProjectionSurface> {
        self.state.projection.surfaces.iter().find(|s| s.id == id)
    }

    /// Adds a shape covering the whole picture with nothing lit yet, ready to pick objects.
    pub fn add_mask_shape(&mut self, name: Option<String>) -> String {
        let number = self.state.projection.surfaces.len() + 1;
        let name = name.unwrap_or_else(|| format!("Mask {number}"));
        let id = (self.state).edit_shapes(|state| state.add_projection_surface(Some(name)));
        self.state.update_projection_surface(&id, |s| {
            s.points = ProjectionSurface::default().points;
            s.mask = Some(PixelMask::empty());
        });
        self.edit_mask();
        id
    }

    /// Opens the mask tools for the selected shape.
    pub fn edit_mask(&mut self) {
        let projection = &mut self.state.projection;
        projection.editing_surfaces = true;
        projection.calibrating = false;
        projection.surface_edit_mode = SurfaceEditMode::Paint;
        if self.scan.ready {
            self.scan.show = true;
        } else {
            // The other tools pick from the scan.
            self.masks.tool = MaskTool::Brush;
        }
    }

    pub fn is_editing_mask(&self) -> bool {
        let projection = &self.state.projection;
        projection.editing_surfaces && projection.surface_edit_mode == SurfaceEditMode::Paint
    }

    /// Replaces the mask of a shape as one step to undo. Returns `false` if it is gone.
    pub fn set_mask(&mut self, surface_id: &str, mask: Option<PixelMask>) -> bool {
        if !self.keep_for_undo(surface_id) {
            return false;
        }
        self.masks.last_pick = None;
        self.state
            .update_projection_surface(surface_id, |s| s.mask = mask)
    }

    /// Remembers the mask as it is, before changing it.
    pub fn keep_for_undo(&mut self, surface_id: &str) -> bool {
        let Some(before) = self.surface(surface_id).map(|s| s.mask.clone()) else {
            return false;
        };
        if self.masks.undo.len() == MAX_UNDO {
            self.masks.undo.remove(0);
        }
        self.masks.undo.push((surface_id.to_string(), before));
        true
    }

    /// Undo for the keys and the button: the mask while its tools are open, else everything else.
    pub fn undo(&mut self) -> bool {
        if self.is_editing_mask() {
            self.undo_mask()
        } else {
            // Redo then brings back the chosen look and not a blend.
            self.finish_look_transition();
            self.state.undo()
        }
    }

    pub fn can_undo(&self) -> bool {
        if self.is_editing_mask() {
            self.can_undo_mask()
        } else {
            self.state.history.can_undo()
        }
    }

    /// Masks have no redo, so there is none while their tools are open.
    pub fn redo(&mut self) -> bool {
        self.can_redo() && self.state.redo()
    }

    pub fn can_redo(&self) -> bool {
        !self.is_editing_mask() && self.state.history.can_redo()
    }

    pub fn can_undo_mask(&self) -> bool {
        !self.masks.undo.is_empty()
    }

    pub fn undo_mask(&mut self) -> bool {
        self.masks.last_pick = None;
        while let Some((id, mask)) = self.masks.undo.pop() {
            if self.state.update_projection_surface(&id, |s| s.mask = mask) {
                return true;
            }
        }
        false
    }

    pub fn pick(&mut self, pick: Pick, reach: f64) -> Result<(), &'static str> {
        let selection = self.select(&pick, reach)?;
        let before = self.surface(&pick.surface_id).and_then(|s| s.mask.clone());
        let mask = PixelMask::combine(before.as_ref(), pick.op, &selection);
        self.set_mask(&pick.surface_id, Some(mask));
        self.masks.last_pick = Some(pick);
        Ok(())
    }

    /// What `pick` takes, without changing the mask.
    pub fn select(&self, pick: &Pick, reach: f64) -> Result<PixelMask, &'static str> {
        let scene = self.scene.as_ref().ok_or(NO_SCAN)?;
        let surface = self.surface(&pick.surface_id).ok_or("That shape is gone")?;
        pick_for_surface(&self.state, surface, scene, pick.at, pick.kind, reach)
            .ok_or("That point is outside the scan")
    }

    /// Changes the reach. If the last change was a pick, it is redone with the new reach.
    pub fn set_reach(&mut self, reach: f64) {
        self.masks.reach = reach.clamp(0.0, 1.0);
        let Some(pick) = self.masks.last_pick.clone() else {
            return;
        };
        let Some((_, before)) = self.masks.undo.last() else {
            return;
        };
        if let Ok(selection) = self.select(&pick, self.masks.reach) {
            let mask = PixelMask::combine(before.as_ref(), pick.op, &selection);
            self.state
                .update_projection_surface(&pick.surface_id, |s| s.mask = Some(mask));
        }
    }

    /// Paints along `path`. Call [`Self::keep_for_undo`] once before each stroke.
    pub fn paint(&mut self, surface_id: &str, path: &[Point2D], radius: f64, op: MaskOp) {
        self.masks.last_pick = None;
        self.state.update_projection_surface(surface_id, |s| {
            let blank = || {
                let empty = PixelMask::empty();
                // Erasing from a fully lit shape leaves the rest lit.
                if op == MaskOp::Remove {
                    empty.inverted()
                } else {
                    empty
                }
            };
            s.mask
                .get_or_insert_with(blank)
                .paint(path, radius, op != MaskOp::Remove);
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lumenlab_core::{AppState, ProjectorView, SceneScan};

    use super::*;

    /// A red square on the left half of a blue wall.
    fn store() -> AppStoreEntity {
        let mut store = AppStoreEntity::new(AppState::default());
        let (width, height) = (320u32, 180u32);
        let rgba8 = (0..width * height)
            .flat_map(|i| {
                let (x, y) = (i % width, i / width);
                if (40..120).contains(&x) && (50..130).contains(&y) {
                    [200, 40, 30, 255]
                } else {
                    [40, 60, 160, 255]
                }
            })
            .collect();
        let picture = ProjectorView {
            width,
            height,
            rgba8,
        };
        store.scene = Some(Arc::new(SceneScan::new(picture, None, None)));
        store
    }

    fn coverage(store: &AppStoreEntity, id: &str) -> f64 {
        store.surface(id).unwrap().mask.as_ref().unwrap().coverage()
    }

    #[test]
    fn picks_an_object_and_undoes_each_step() {
        let mut store = store();
        let id = store.add_mask_shape(None);
        assert_eq!(coverage(&store, &id), 0.0);

        let pick = Pick {
            surface_id: id.clone(),
            at: Point2D::new(0.25, 0.5),
            kind: PickKind::Object,
            op: MaskOp::Add,
        };
        store.pick(pick.clone(), 0.4).unwrap();
        let square = 80.0 * 80.0 / (320.0 * 180.0);
        assert!((coverage(&store, &id) - square).abs() < 0.003);

        // A reach that takes in everything redoes the same pick, still as one step.
        store.set_reach(1.0);
        store.set_reach(0.4);
        assert!((coverage(&store, &id) - square).abs() < 0.003);

        store.keep_for_undo(&id);
        store.paint(&id, &[Point2D::new(0.8, 0.5)], 0.05, MaskOp::Add);
        assert!(coverage(&store, &id) > square + 0.005);
        assert!(store.undo_mask());
        assert!((coverage(&store, &id) - square).abs() < 0.003);
        assert!(store.undo_mask());
        assert_eq!(coverage(&store, &id), 0.0);
        assert!(!store.undo_mask());
    }

    #[test]
    fn mask_tools_have_their_own_undo() {
        let mut store = store();
        let id = store.add_mask_shape(None);
        assert!(store.is_editing_mask());
        // Making the shape is a step, but not one for the mask tools.
        assert!(!store.can_undo() && !store.undo());
        store.set_mask(&id, Some(PixelMask::empty().inverted()));
        assert!(store.undo());
        assert_eq!(coverage(&store, &id), 0.0);
        store.set_mask(&id, Some(PixelMask::empty().inverted()));

        store.state.projection.editing_surfaces = false;
        assert!(store.undo());
        assert!(store.surface(&id).is_none());
        assert!(store.redo());
        assert_eq!(coverage(&store, &id), 1.0);
        store.undo();
        store.edit_mask();
        assert!(!store.can_redo() && !store.redo());
    }

    #[test]
    fn picking_needs_a_scan() {
        let mut store = AppStoreEntity::new(AppState::default());
        let id = store.add_mask_shape(None);
        let pick = Pick {
            surface_id: id,
            at: Point2D::new(0.5, 0.5),
            kind: PickKind::Color,
            op: MaskOp::Add,
        };
        assert_eq!(store.pick(pick, 0.4), Err(NO_SCAN));
        assert!(!store.can_undo_mask());
    }
}
