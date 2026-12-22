//! Projection surface source resolution, validation, metadata, and render-source
//! deduplication (ported from `src/utils/projectionSources.js`).

use std::collections::HashSet;

use crate::presets::BuiltinPreset;
use crate::state::{
    GeneratorType, MediaAsset, ProjectionState, ProjectionSurface, SceneRecord, SceneStateSnapshot,
    SurfaceSourceMode, UserPreset,
};

/// Context required to resolve and validate projection surface sources.
#[derive(Debug, Clone)]
pub struct ProjectionSourceContext<'a> {
    pub live_state: Option<SceneStateSnapshot>,
    pub media_library: &'a [MediaAsset],
    pub scenes: &'a [SceneRecord],
    pub user_presets: &'a [UserPreset],
    pub builtin_presets: Vec<BuiltinPreset>,
    pub active_scene_id: Option<&'a str>,
    pub active_scene_draft_state: Option<&'a SceneStateSnapshot>,
}

/// Resolved metadata describing a surface's assigned source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceSourceMeta {
    pub source_mode: SurfaceSourceMode,
    pub source_id: String,
    pub is_live: bool,
    pub is_valid: bool,
    pub label: String,
    pub detail: String,
}

/// Renderable non-live source definition collected for multi-surface rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceSourceDefinition {
    pub key: String,
    pub meta: SurfaceSourceMeta,
    pub media_descriptor: Option<MediaAsset>,
    pub state_override: Option<SceneStateSnapshot>,
}

/// Returns the active authored draft when `scene` is currently being edited, else `scene.state`.
pub fn get_draft_aware_scene_state<'a>(
    scene: Option<&'a SceneRecord>,
    active_scene_id: Option<&str>,
    active_scene_draft_state: Option<&'a SceneStateSnapshot>,
) -> Option<&'a SceneStateSnapshot> {
    let scene = scene?;
    if let (Some(draft), Some(active_id)) = (active_scene_draft_state, active_scene_id)
        && scene.id == active_id
    {
        return Some(draft);
    }
    Some(&scene.state)
}

/// Returns the deduplication key for a projection surface's source (`"live"` or `"{mode}:{id}"`).
pub fn get_projection_source_key(surface: &ProjectionSurface) -> String {
    if surface.source_mode == SurfaceSourceMode::Live || surface.source_id.is_empty() {
        return "live".to_string();
    }
    format!("{}:{}", surface.source_mode.as_str(), surface.source_id)
}

/// Resolves validity and human-readable metadata for a surface's source.
pub fn get_projection_surface_source_meta(
    surface: &ProjectionSurface,
    ctx: &ProjectionSourceContext<'_>,
) -> SurfaceSourceMeta {
    let source_mode = surface.source_mode;
    let source_id = if surface.source_id.is_empty() {
        "live".to_string()
    } else {
        surface.source_id.clone()
    };

    match source_mode {
        SurfaceSourceMode::Live => SurfaceSourceMeta {
            source_mode,
            source_id: "live".to_string(),
            is_live: true,
            is_valid: true,
            label: "LIVE OUTPUT".to_string(),
            detail: "Follows the main generator, geometry, color, and effect controls.".to_string(),
        },
        SurfaceSourceMode::Media => {
            let asset = ctx.media_library.iter().find(|e| e.id == source_id);
            SurfaceSourceMeta {
                source_mode,
                source_id,
                is_live: false,
                is_valid: asset.is_some(),
                label: asset
                    .map(|a| format!("MEDIA · {}", a.name))
                    .unwrap_or_else(|| "MEDIA · MISSING".to_string()),
                detail: if asset.is_some() {
                    "Independent from live controls".to_string()
                } else {
                    "Assigned source is missing".to_string()
                },
            }
        }
        SurfaceSourceMode::Scene => {
            let scene = ctx.scenes.iter().find(|e| e.id == source_id);
            SurfaceSourceMeta {
                source_mode,
                source_id,
                is_live: false,
                is_valid: scene.is_some(),
                label: scene
                    .map(|s| format!("SCENE · {}", s.name))
                    .unwrap_or_else(|| "SCENE · MISSING".to_string()),
                detail: if scene.is_some() {
                    "Independent from live controls".to_string()
                } else {
                    "Assigned source is missing".to_string()
                },
            }
        }
        SurfaceSourceMode::Builtin => {
            let preset = source_id
                .parse::<usize>()
                .ok()
                .and_then(|idx| ctx.builtin_presets.get(idx));
            let is_valid = preset.is_some();
            SurfaceSourceMeta {
                source_mode,
                source_id,
                is_live: false,
                is_valid,
                label: preset
                    .map(|p| format!("BUILT-IN · {}", p.name))
                    .unwrap_or_else(|| "BUILT-IN · MISSING".to_string()),
                detail: if is_valid {
                    "Independent from live controls".to_string()
                } else {
                    "Assigned source is missing".to_string()
                },
            }
        }
        SurfaceSourceMode::User => {
            let preset = ctx.user_presets.iter().find(|e| e.id == source_id);
            SurfaceSourceMeta {
                source_mode,
                source_id,
                is_live: false,
                is_valid: preset.is_some(),
                label: preset
                    .map(|p| format!("USER · {}", p.name))
                    .unwrap_or_else(|| "USER · MISSING".to_string()),
                detail: if preset.is_some() {
                    "Independent from live controls".to_string()
                } else {
                    "Assigned source is missing".to_string()
                },
            }
        }
    }
}

/// Resolves a surface's source into a renderable `SurfaceSourceDefinition`.
pub fn get_projection_surface_source_definition(
    surface: &ProjectionSurface,
    ctx: &ProjectionSourceContext<'_>,
) -> SurfaceSourceDefinition {
    let key = get_projection_source_key(surface);
    let meta = get_projection_surface_source_meta(surface, ctx);

    if meta.is_live || !meta.is_valid {
        return SurfaceSourceDefinition {
            key,
            meta,
            media_descriptor: None,
            state_override: None,
        };
    }

    match meta.source_mode {
        SurfaceSourceMode::Media => {
            let asset = ctx
                .media_library
                .iter()
                .find(|e| e.id == meta.source_id)
                .cloned();
            let state_override = asset.as_ref().map(|a| {
                let mut state = ctx.live_state.clone().unwrap_or_default();
                state.media = Some(a.clone());
                state.active_media_id = Some(a.id.clone());
                state.generator.generator_type = GeneratorType::None;
                state
            });
            SurfaceSourceDefinition {
                key,
                meta,
                media_descriptor: asset,
                state_override,
            }
        }
        SurfaceSourceMode::Scene => {
            let scene = ctx.scenes.iter().find(|e| e.id == meta.source_id);
            let scene_state = get_draft_aware_scene_state(
                scene,
                ctx.active_scene_id,
                ctx.active_scene_draft_state,
            )
            .cloned();
            let media_descriptor = scene_state.as_ref().and_then(|s| s.media.clone());
            SurfaceSourceDefinition {
                key,
                meta,
                media_descriptor,
                state_override: scene_state,
            }
        }
        SurfaceSourceMode::Builtin => {
            let preset = meta
                .source_id
                .parse::<usize>()
                .ok()
                .and_then(|idx| ctx.builtin_presets.get(idx));
            let state_override = preset.map(|p| p.state.clone());
            let media_descriptor = state_override.as_ref().and_then(|s| s.media.clone());
            SurfaceSourceDefinition {
                key,
                meta,
                media_descriptor,
                state_override,
            }
        }
        SurfaceSourceMode::User => {
            let preset = ctx.user_presets.iter().find(|e| e.id == meta.source_id);
            let state_override = preset.map(|p| p.state.clone());
            let media_descriptor = state_override.as_ref().and_then(|s| {
                s.media.clone().or_else(|| {
                    s.active_media_id
                        .as_deref()
                        .and_then(|mid| ctx.media_library.iter().find(|a| a.id == mid).cloned())
                })
            });
            SurfaceSourceDefinition {
                key,
                meta,
                media_descriptor,
                state_override,
            }
        }
        SurfaceSourceMode::Live => SurfaceSourceDefinition {
            key,
            meta,
            media_descriptor: None,
            state_override: None,
        },
    }
}

/// Collects deduplicated valid non-live source definitions across all visible surfaces.
pub fn collect_projection_source_definitions(
    surfaces: &[ProjectionSurface],
    ctx: &ProjectionSourceContext<'_>,
) -> Vec<SurfaceSourceDefinition> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();

    for surface in surfaces {
        if !surface.visible {
            continue;
        }
        let def = get_projection_surface_source_definition(surface, ctx);
        if def.key == "live" || !def.meta.is_valid || !seen.insert(def.key.clone()) {
            continue;
        }
        result.push(def);
    }

    result
}

/// Returns all visible surfaces in `projection`.
pub fn get_visible_projection_surfaces(projection: &ProjectionState) -> Vec<&ProjectionSurface> {
    projection.surfaces.iter().filter(|s| s.visible).collect()
}

/// Returns `true` if `surface` is visible and resolves to a valid source.
pub fn has_valid_projection_surface_source(
    surface: &ProjectionSurface,
    ctx: &ProjectionSourceContext<'_>,
) -> bool {
    if !surface.visible {
        return false;
    }
    get_projection_surface_source_meta(surface, ctx).is_valid
}

/// Returns all visible surfaces with valid sources.
pub fn get_renderable_projection_surfaces<'a>(
    projection: &'a ProjectionState,
    ctx: &ProjectionSourceContext<'_>,
) -> Vec<&'a ProjectionSurface> {
    get_visible_projection_surfaces(projection)
        .into_iter()
        .filter(|surface| has_valid_projection_surface_source(surface, ctx))
        .collect()
}

/// Returns `true` if any visible valid surface follows the live visual output.
pub fn has_renderable_live_projection_surface(
    projection: &ProjectionState,
    ctx: &ProjectionSourceContext<'_>,
) -> bool {
    get_renderable_projection_surfaces(projection, ctx)
        .into_iter()
        .any(|surface| get_projection_source_key(surface) == "live")
}

/// Returns `true` if projection is enabled and at least one visible surface is renderable.
pub fn has_renderable_projection_surface(
    projection: &ProjectionState,
    ctx: &ProjectionSourceContext<'_>,
) -> bool {
    if !projection.enabled {
        return false;
    }
    !get_renderable_projection_surfaces(projection, ctx).is_empty()
}

/// Resolves a surface's source into a complete `SceneStateSnapshot`.
pub fn get_projection_surface_scene_state(
    surface: &ProjectionSurface,
    ctx: &ProjectionSourceContext<'_>,
) -> Option<SceneStateSnapshot> {
    let def = get_projection_surface_source_definition(surface, ctx);
    if !def.meta.is_valid {
        return None;
    }
    if def.meta.is_live {
        return ctx.live_state.clone();
    }
    def.state_override
}
