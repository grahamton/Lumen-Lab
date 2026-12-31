//! Complete application state schema, draft-first scene authoring, MIDI mapping/quantization,
//! projection surface management, randomization, and undo-aware mutations
//! (ported from `src/store/useStore.js`).

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::panels::OpenPanels;
use crate::pattern_files::{OWN_FADERS, PatternId, own_fader};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::history::{SceneChange, ShapesSnapshot, UndoHistory, UndoSnapshot, UndoStep};
use crate::homography::{
    OutputRect, Point2D, get_output_rect, get_projection_target_points, point_in_rect,
};
use crate::mask::{PixelMask, deserialize_mask};
use crate::movers::{Mover, Movers};
use crate::persistence::{SCHEMA_VERSION, create_starter_state};
use crate::presets::{builtin_preset_at, builtin_presets};
use crate::projection_sources::{
    ProjectionSourceContext, get_draft_aware_scene_state, get_projection_surface_scene_state,
    get_projection_surface_source_meta,
};
use crate::tempo::{Tempo, TempoAction};
use crate::ui_config::get_control_spec;

static ID_SEQ: AtomicU64 = AtomicU64::new(1);
static TOAST_SEQ: AtomicU64 = AtomicU64::new(0);

const NEW_SURFACE_INSET: f64 = 0.15;
const DUPLICATE_OFFSET: f64 = 0.03;

pub(crate) fn next_unique_suffix() -> u64 {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = UndoHistory::now_ms();
    ts.wrapping_mul(1000).wrapping_add(seq % 1000)
}

pub(crate) fn default_true() -> bool {
    true
}

pub(crate) fn default_one() -> f64 {
    1.0
}

pub(crate) fn default_slices() -> u32 {
    6
}

pub(crate) fn default_freq() -> f64 {
    10.0
}

pub(crate) fn default_param50() -> f64 {
    50.0
}

pub(crate) fn default_posterize() -> f64 {
    256.0
}

pub(crate) fn default_canvas_width() -> u32 {
    1920
}

pub(crate) fn default_canvas_height() -> u32 {
    1080
}

pub(crate) fn default_aspect() -> String {
    "video".to_string()
}

pub(crate) fn default_fit() -> String {
    "contain".to_string()
}

pub(crate) fn default_nudge_step() -> u32 {
    1
}

pub(crate) fn default_bpm() -> f64 {
    120.0
}

pub(crate) fn default_transition_time() -> f64 {
    2000.0
}

pub(crate) fn default_layout() -> String {
    "sidebar".to_string()
}

pub(crate) fn default_last_section() -> String {
    "geometry".to_string()
}

pub(crate) fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

pub(crate) fn default_live_id() -> String {
    "live".to_string()
}

pub(crate) fn default_unit_quad() -> [Point2D; 4] {
    [
        Point2D::new(0.0, 0.0),
        Point2D::new(1.0, 0.0),
        Point2D::new(1.0, 1.0),
        Point2D::new(0.0, 1.0),
    ]
}

pub(crate) fn default_unit_mask() -> Vec<Point2D> {
    default_unit_quad().to_vec()
}

/// Deserializes a JSON string or integer/float ID into a `String`.
pub(crate) fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::String(s) => Ok(s),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        serde_json::Value::Null => Ok(String::new()),
        other => Ok(other.to_string()),
    }
}

/// Deserializes an optional JSON string or integer/float ID into `Option<String>`.
pub(crate) fn deserialize_opt_string_or_number<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) => Some(s),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        Some(other) => Some(other.to_string()),
    })
}

/// Deserializes optional `[Point2D; 4]`, returning `None` if null or not length 4.
fn deserialize_opt_quad<'de, D>(deserializer: D) -> Result<Option<[Point2D; 4]>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Vec<Point2D>>::deserialize(deserializer)?;
    Ok(value.and_then(|v| v.try_into().ok()))
}

// ============================================================================
// Enums (matching JS string values & WGSL u32 indices)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SymmetryType {
    #[default]
    #[serde(rename = "radial")]
    Radial,
    #[serde(rename = "mirrorX")]
    MirrorX,
    #[serde(rename = "mirrorY")]
    MirrorY,
}

impl SymmetryType {
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Radial => 0,
            Self::MirrorX => 1,
            Self::MirrorY => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WarpType {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "polar")]
    Polar,
    #[serde(rename = "log-polar")]
    LogPolar,
}

impl WarpType {
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Polar => 1,
            Self::LogPolar => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TilingType {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "p1")]
    P1,
    #[serde(rename = "p2")]
    P2,
    #[serde(rename = "p4m")]
    P4m,
}

impl TilingType {
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::None => 0,
            Self::P1 => 1,
            Self::P2 => 2,
            Self::P4m => 3,
        }
    }
}

/// All procedural generators plus `None` (image/video mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GeneratorType {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "fibonacci")]
    Fibonacci,
    #[serde(rename = "voronoi")]
    Voronoi,
    #[serde(rename = "grid")]
    Grid,
    #[serde(rename = "liquid")]
    Liquid,
    #[serde(rename = "plasma")]
    Plasma,
    #[serde(rename = "fractal")]
    Fractal,
    #[serde(rename = "gates")]
    Gates,
    /// Shown as Liquid Light. [`Self::Liquid`] is Lava.
    #[serde(rename = "lightshow")]
    LightShow,
    #[serde(rename = "ferrofluid")]
    Ferrofluid,
    #[serde(rename = "ferroink")]
    FerroInk,
    #[serde(rename = "filament")]
    Filament,
    #[serde(rename = "icedye")]
    IceDye,
    /// Shown as Under the Bark.
    #[serde(rename = "bark")]
    Bark,
    /// Shown as Poi Flowers.
    #[serde(rename = "poi")]
    Poi,
    /// Shown as Whip Dance.
    #[serde(rename = "whip")]
    Whip,
    /// One from a `.lumenpattern` file, see `pattern_files.rs`. Looks save it in another way.
    #[serde(rename = "file")]
    File(PatternId),
}

impl GeneratorType {
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Fibonacci => 1,
            Self::Voronoi => 2,
            Self::Grid => 3,
            Self::Liquid => 4,
            Self::Plasma => 5,
            Self::Fractal => 6,
            Self::Gates => 7,
            Self::LightShow => 8,
            Self::Ferrofluid => 9,
            Self::FerroInk => 10,
            Self::Filament => 11,
            Self::IceDye => 12,
            Self::Bark => 13,
            Self::Poi => 14,
            Self::Whip => 15,
            Self::File(_) => 16,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fibonacci => "fibonacci",
            Self::Voronoi => "voronoi",
            Self::Grid => "grid",
            Self::Liquid => "liquid",
            Self::Plasma => "plasma",
            Self::Fractal => "fractal",
            Self::Gates => "gates",
            Self::LightShow => "lightshow",
            Self::Ferrofluid => "ferrofluid",
            Self::FerroInk => "ferroink",
            Self::Filament => "filament",
            Self::IceDye => "icedye",
            Self::Bark => "bark",
            Self::Poi => "poi",
            Self::Whip => "whip",
            Self::File(_) => "file",
        }
    }

    /// Whether the pattern itself reacts to the music.
    pub fn hears_music(self) -> bool {
        self.file().is_some_and(|file| file.hears_music)
            || matches!(
                self,
                Self::Gates
                    | Self::LightShow
                    | Self::Ferrofluid
                    | Self::FerroInk
                    | Self::Filament
                    | Self::IceDye
                    | Self::Bark
                    | Self::Poi
                    | Self::Whip
            )
    }

    /// Whether the setting `generator.param` does something in the pattern.
    pub fn uses(self, param: &str) -> bool {
        match param {
            "texture" => matches!(self, Self::Gates | Self::IceDye),
            "spikes" | "center" | "shine" => self == Self::Ferrofluid,
            "palette" => matches!(self, Self::FerroInk | Self::IceDye),
            "orbit" | "light" => self == Self::Poi,
            "walls" | "room" => self == Self::Whip,
            "param1" | "param2" | "param3" => self != Self::None,
            _ => own_fader(param)
                .is_some_and(|at| self.file().is_some_and(|file| at < file.fader_count())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CanvasShape {
    #[default]
    Rectangle,
    Circle,
}

impl CanvasShape {
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Rectangle => 0,
            Self::Circle => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceEditMode {
    #[default]
    Warp,
    /// Cutting the outline with points.
    Mask,
    /// Picking and brushing single pixels.
    Paint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PatternMode {
    #[default]
    Off,
    Overlay,
    Replace,
}

impl PatternMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::Overlay,
            Self::Overlay => Self::Replace,
            Self::Replace => Self::Off,
        }
    }

    pub const fn status_label(self) -> &'static str {
        match self {
            Self::Off => "Alignment grid off",
            Self::Overlay => "Alignment grid: on top",
            Self::Replace => "Alignment grid only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PatternType {
    #[default]
    Grid,
    Crosshair,
    Checker,
}

impl PatternType {
    pub const fn next(self) -> Self {
        match self {
            Self::Grid => Self::Crosshair,
            Self::Crosshair => Self::Checker,
            Self::Checker => Self::Grid,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::Crosshair => "crosshair",
            Self::Checker => "checker",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlendMode {
    #[default]
    Screen,
    Normal,
    Add,
    Multiply,
}

/// The part of the music a shape's brightness follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfacePulse {
    #[default]
    Off,
    Bass,
    Mid,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceSourceMode {
    #[default]
    Live,
    Scene,
    Media,
    Builtin,
    User,
}

impl SurfaceSourceMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Scene => "scene",
            Self::Media => "media",
            Self::Builtin => "builtin",
            Self::User => "user",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    #[default]
    Image,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SceneEditorMode {
    Library,
    Surface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioSource {
    #[default]
    Mic,
    /// Whatever this computer is playing.
    System,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnimationMode {
    #[default]
    Loop,
    #[serde(rename = "pingpong")]
    PingPong,
    Once,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EasingKind {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Bounce,
    Elastic,
}

/// How long the Looks panel waits before reaching a selected look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LookTransitionLength {
    #[default]
    Instant,
    FourBeats,
    EightBeats,
    SixteenBeats,
}

impl LookTransitionLength {
    pub const fn beats(self) -> Option<u8> {
        match self {
            Self::Instant => None,
            Self::FourBeats => Some(4),
            Self::EightBeats => Some(8),
            Self::SixteenBeats => Some(16),
        }
    }
}

// ============================================================================
// Scene State Sections
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TransformsState {
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_one")]
    pub scale: f64,
    pub rotation: f64,
}

impl Default for TransformsState {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SymmetryState {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(rename = "type", default)]
    pub symmetry_type: SymmetryType,
    #[serde(default = "default_slices")]
    pub slices: u32,
    pub offset: f64,
}

impl Default for SymmetryState {
    fn default() -> Self {
        Self {
            enabled: false,
            symmetry_type: SymmetryType::Radial,
            slices: 6,
            offset: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WarpState {
    #[serde(rename = "type", default)]
    pub warp_type: WarpType,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DisplacementState {
    pub amp: f64,
    #[serde(default = "default_freq")]
    pub freq: f64,
}

impl Default for DisplacementState {
    fn default() -> Self {
        Self {
            amp: 0.0,
            freq: 10.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TilingState {
    #[serde(rename = "type", default)]
    pub tiling_type: TilingType,
    #[serde(default = "default_one")]
    pub scale: f64,
}

impl Default for TilingState {
    fn default() -> Self {
        Self {
            tiling_type: TilingType::None,
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneratorState {
    #[serde(flatten, with = "crate::pattern_files::saved")]
    pub generator_type: GeneratorType,
    #[serde(default = "default_param50")]
    pub param1: f64,
    #[serde(default = "default_param50")]
    pub param2: f64,
    #[serde(default = "default_param50")]
    pub param3: f64,
    /// Grain inside the layers of the pattern, `0.0..=100.0`. Only on Gates.
    pub texture: f64,
    /// Size of the black spikes in Ferrofluid. 0 has none, and 50 is as designed.
    pub spikes: f64,
    /// Size of the mound in the middle of Ferrofluid, like `spikes`.
    pub center: f64,
    /// How strongly Ferrofluid catches the light, like `spikes`.
    pub shine: f64,
    /// Which inks Ink Channels has: a place in `INK_PALETTES`, and between two while one glides into the other.
    pub palette: f64,
    /// How much the people in Poi Flowers circle each other. 0 keeps them in place.
    pub orbit: f64,
    /// How the lights in Poi Flowers shine: a place in `POI_LIGHTS`.
    pub light: f64,
    /// The box that holds the strands of Whip Dance: a place in `WHIP_BOXES`.
    pub walls: f64,
    /// How large that box is. 100 is as large as the picture.
    pub room: f64,
    /// The faders of a pattern from a file, 0 to 100. The file says what they do.
    #[serde(
        deserialize_with = "crate::pattern_files::saved_faders::deserialize",
        skip_serializing_if = "crate::pattern_files::saved_faders::is_default"
    )]
    pub own: [f64; OWN_FADERS],
    #[serde(default = "default_true")]
    pub is_animated: bool,
}

impl Default for GeneratorState {
    fn default() -> Self {
        Self {
            generator_type: GeneratorType::None,
            param1: 50.0,
            param2: 50.0,
            param3: 50.0,
            texture: 0.0,
            spikes: 50.0,
            center: 50.0,
            shine: 50.0,
            palette: 0.0,
            orbit: 0.0,
            light: 0.0,
            walls: 0.0,
            room: 100.0,
            own: [50.0; OWN_FADERS],
            is_animated: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ColorState {
    #[serde(default = "default_posterize")]
    pub posterize: f64,
    pub hue: f64,
    #[serde(default = "default_one")]
    pub sat: f64,
    #[serde(default = "default_one")]
    pub light: f64,
}

impl Default for ColorState {
    fn default() -> Self {
        Self {
            posterize: 256.0,
            hue: 0.0,
            sat: 1.0,
            light: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EffectsState {
    pub edge_detect: f64,
    pub invert: f64,
    pub solarize: f64,
    pub bloom: f64,
    pub chromatic_aberration: f64,
    pub noise: f64,
}

/// Where "Color split" goes from a thin fringe to whole copies of the picture sliding apart.
const WIDE_SPLIT: f64 = 0.6;
/// How far apart they are at most.
const MAX_SHIFT: f64 = 60.0;

impl EffectsState {
    /// How far the colors of the pattern itself slide apart.
    pub fn wide_split(&self) -> f64 {
        let part = (self.chromatic_aberration - WIDE_SPLIT) / (1.0 - WIDE_SPLIT);
        part.clamp(0.0, 1.0) * MAX_SHIFT
    }

    /// The "Color split" that slides them `shift` apart.
    pub fn split_for_shift(shift: f64) -> f64 {
        WIDE_SPLIT + (1.0 - WIDE_SPLIT) * (shift / MAX_SHIFT).clamp(0.0, 1.0)
    }
}

/// Media asset descriptor stored in `mediaLibrary` or referenced in a look/scene.
///
/// When dehydrated for storage (`library_ref == true`), serializes strictly as
/// `{"id": "...", "libraryRef": true}` so inline data URLs are never duplicated.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaAsset {
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub id: String,
    #[serde(rename = "type", default)]
    pub media_type: MediaKind,
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub persist_mode: Option<String>,
    #[serde(default)]
    pub library_ref: bool,
    /// An AI app chose this file. It may only see it if the user allows pictures of the room, as
    /// it could be any picture on the computer, such as a saved scan.
    #[serde(default)]
    pub added_by_ai: bool,
}

impl MediaAsset {
    pub fn new(
        id: impl Into<String>,
        media_type: MediaKind,
        src: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            media_type,
            src: src.into(),
            name: name.into(),
            persist_mode: None,
            library_ref: false,
            added_by_ai: false,
        }
    }

    pub fn as_library_ref(&self) -> Self {
        Self {
            id: self.id.clone(),
            media_type: MediaKind::Image,
            src: String::new(),
            name: String::new(),
            persist_mode: None,
            library_ref: true,
            added_by_ai: false,
        }
    }
}

impl Serialize for MediaAsset {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if self.library_ref {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("id", &self.id)?;
            map.serialize_entry("libraryRef", &true)?;
            return map.end();
        }
        let len = 4 + usize::from(self.persist_mode.is_some()) + usize::from(self.added_by_ai);
        let mut map = serializer.serialize_map(Some(len))?;
        map.serialize_entry("id", &self.id)?;
        map.serialize_entry("type", &self.media_type)?;
        map.serialize_entry("src", &self.src)?;
        map.serialize_entry("name", &self.name)?;
        if let Some(ref mode) = self.persist_mode {
            map.serialize_entry("persistMode", mode)?;
        }
        if self.added_by_ai {
            map.serialize_entry("addedByAi", &true)?;
        }
        map.end()
    }
}

/// Complete scene look slice (`SCENE_STATE_KEYS` in `useStore.js`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SceneStateSnapshot {
    pub transforms: TransformsState,
    pub symmetry: SymmetryState,
    pub warp: WarpState,
    pub displacement: DisplacementState,
    pub tiling: TilingState,
    pub color: ColorState,
    pub effects: EffectsState,
    pub generator: GeneratorState,
    pub movers: Movers,
    pub media: Option<MediaAsset>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub active_media_id: Option<String>,
}

// ============================================================================
// Canvas, Projection, Scenes, Presets, Snapshots
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CanvasState {
    #[serde(default = "default_canvas_width")]
    pub width: u32,
    #[serde(default = "default_canvas_height")]
    pub height: u32,
    #[serde(default = "default_aspect")]
    pub aspect: String,
    #[serde(default = "default_fit")]
    pub fit: String,
    #[serde(default)]
    pub shape: CanvasShape,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            aspect: "video".to_string(),
            fit: "contain".to_string(),
            shape: CanvasShape::Rectangle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionProfile {
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub id: String,
    pub name: String,
    /// Relative to the picture, like `ProjectionState::corners`.
    pub corners: [Point2D; 4],
    #[serde(default)]
    pub pattern_mode: PatternMode,
    #[serde(default)]
    pub pattern_type: PatternType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectionSurface {
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_one")]
    pub opacity: f64,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub pulse: SurfacePulse,
    #[serde(default)]
    pub source_mode: SurfaceSourceMode,
    #[serde(
        default = "default_live_id",
        deserialize_with = "deserialize_string_or_number"
    )]
    pub source_id: String,
    #[serde(default = "default_unit_quad")]
    pub points: [Point2D; 4],
    #[serde(default = "default_unit_mask")]
    pub mask_points: Vec<Point2D>,
    /// Lights only some pixels of what the cut points leave. `None` lights all of them.
    #[serde(
        default,
        deserialize_with = "deserialize_mask",
        skip_serializing_if = "Option::is_none"
    )]
    pub mask: Option<PixelMask>,
}

impl Default for ProjectionSurface {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Shape 1".to_string(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Screen,
            pulse: SurfacePulse::Off,
            source_mode: SurfaceSourceMode::Live,
            source_id: "live".to_string(),
            points: default_unit_quad(),
            mask_points: default_unit_mask(),
            mask: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectionState {
    pub calibrating: bool,
    pub editing_surfaces: bool,
    pub surface_edit_mode: SurfaceEditMode,
    #[serde(default, deserialize_with = "deserialize_opt_quad")]
    /// Where line up puts the corners of the picture, relative to where they are without it:
    /// 0 to 1 is the picture, beyond that are the black bars around it. Files from before this
    /// have `points`, relative to the whole output.
    pub corners: Option<[Point2D; 4]>,
    pub selected_corner: usize,
    pub selected_mask_point: usize,
    #[serde(default = "default_true")]
    pub show_test_pattern: bool,
    #[serde(default = "default_nudge_step")]
    pub nudge_step: u32,
    /// Never saved, so that the app does not start with a black picture.
    #[serde(skip)]
    pub blackout: bool,
    pub pattern_mode: PatternMode,
    pub pattern_type: PatternType,
    pub profiles: Vec<ProjectionProfile>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub display_id: Option<String>,
    pub output_window_open: bool,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub selected_surface_id: Option<String>,
    pub surfaces: Vec<ProjectionSurface>,
}

impl ProjectionState {
    /// Whether the picture goes through the shapes and the line up, instead of straight on screen.
    pub fn is_on(&self) -> bool {
        self.output_window_open || self.calibrating || !self.surfaces.is_empty()
    }
}

impl Default for ProjectionState {
    fn default() -> Self {
        Self {
            calibrating: false,
            editing_surfaces: false,
            surface_edit_mode: SurfaceEditMode::Warp,
            corners: None,
            selected_corner: 0,
            selected_mask_point: 0,
            show_test_pattern: true,
            nudge_step: 1,
            blackout: false,
            pattern_mode: PatternMode::Off,
            pattern_type: PatternType::Grid,
            profiles: Vec::new(),
            display_id: None,
            output_window_open: false,
            selected_surface_id: None,
            surfaces: Vec::new(),
        }
    }
}

/// Provenance metadata on a reusable `SceneRecord`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SceneOrigin {
    #[serde(rename = "type", default)]
    pub origin_type: SurfaceSourceMode,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_scene_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_from_surface_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_from_surface_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_for_surface_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_for_surface_name: Option<String>,
}

/// Reusable saved look ("scene") assignable to projection surfaces.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SceneRecord {
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub id: String,
    pub name: String,
    pub state: SceneStateSnapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<SceneOrigin>,
}

/// User-saved preset entry.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UserPreset {
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub id: String,
    pub name: String,
    pub state: SceneStateSnapshot,
}

/// Flat snapshot entry matching JS `snapshots[]` (`{ id, transforms, symmetry, ... }`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SnapshotRecord {
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub id: String,
    pub name: String,
    pub transforms: TransformsState,
    pub symmetry: SymmetryState,
    pub warp: WarpState,
    pub displacement: DisplacementState,
    pub tiling: TilingState,
    pub color: ColorState,
    pub effects: EffectsState,
    pub generator: GeneratorState,
    pub movers: Movers,
    pub media: Option<MediaAsset>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub active_media_id: Option<String>,
}

impl SnapshotRecord {
    pub fn from_scene_snapshot(
        id: impl Into<String>,
        name: impl Into<String>,
        snap: SceneStateSnapshot,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            transforms: snap.transforms,
            symmetry: snap.symmetry,
            warp: snap.warp,
            displacement: snap.displacement,
            tiling: snap.tiling,
            color: snap.color,
            effects: snap.effects,
            generator: snap.generator,
            movers: snap.movers,
            media: snap.media,
            active_media_id: snap.active_media_id,
        }
    }

    pub fn to_scene_snapshot(&self) -> SceneStateSnapshot {
        SceneStateSnapshot {
            transforms: self.transforms,
            symmetry: self.symmetry,
            warp: self.warp,
            displacement: self.displacement,
            tiling: self.tiling,
            color: self.color,
            effects: self.effects,
            generator: self.generator,
            movers: self.movers.clone(),
            media: self.media.clone(),
            active_media_id: self.active_media_id.clone(),
        }
    }
}

/// Active draft-authoring session when editing a saved scene in the panels.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SceneEditorState {
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub active_scene_id: Option<String>,
    pub original_live_state: Option<SceneStateSnapshot>,
    pub mode: Option<SceneEditorMode>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub source_surface_id: Option<String>,
    pub source_surface_name: Option<String>,
    pub has_local_edits: bool,
    pub draft_state: Option<SceneStateSnapshot>,
}

// ============================================================================
// Motion, Audio, MIDI, UI, Recording, Toast
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnimationState {
    pub is_playing: bool,
    #[serde(default = "default_bpm")]
    pub bpm: f64,
    #[serde(default = "default_true")]
    pub strobe_safety: bool,
    #[serde(default = "default_transition_time")]
    pub transition_time: f64,
    pub mode: AnimationMode,
    pub easing: EasingKind,
    pub active_step: usize,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self {
            is_playing: false,
            bpm: 120.0,
            strobe_safety: true,
            transition_time: 2000.0,
            mode: AnimationMode::Loop,
            easing: EasingKind::Linear,
            active_step: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioReactivity {
    #[serde(default = "default_one")]
    pub bass: f64,
    #[serde(default = "default_one")]
    pub mid: f64,
    #[serde(default = "default_one")]
    pub high: f64,
}

impl Default for AudioReactivity {
    fn default() -> Self {
        Self {
            bass: 1.0,
            mid: 1.0,
            high: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioMeters {
    /// Non-overlapping musical bands: Kick (~35–120 Hz), Bass (~120–300 Hz),
    /// Mids (~300–3,000 Hz), and Highs (~3,000–14,000 Hz).
    pub kick: f64,
    pub bass: f64,
    pub mid: f64,
    pub high: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioState {
    pub enabled: bool,
    pub source: AudioSource,
    pub file_url: Option<String>,
    pub file_name: Option<String>,
    #[serde(default = "default_one")]
    pub sensitivity: f64,
    pub reactivity: AudioReactivity,
    pub meters: AudioMeters,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            enabled: false,
            source: AudioSource::Mic,
            file_url: None,
            file_name: None,
            sensitivity: 1.0,
            reactivity: AudioReactivity::default(),
            meters: AudioMeters::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub channel: u8,
    pub note: u8,
    pub value: f64,
}

impl MidiMessage {
    pub fn mapping_key(&self) -> String {
        format!("{}-{}-{}", self.channel, self.msg_type, self.note)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiInputInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub manufacturer: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MidiState {
    pub is_enabled: bool,
    pub inputs: Vec<MidiInputInfo>,
    pub last_msg: Option<MidiMessage>,
    /// Map of `"${channel}-${type}-${note}"` -> `"${section}.${param}"`.
    pub mappings: BTreeMap<String, String>,
}

/// Formats a short MIDI control label (`"CC20"`, `"N60"`, `"CC7/2"`) for `param_path`,
/// matching `getMidiMappingLabel` in `src/store/useStore.js`.
pub fn get_midi_mapping_label(
    mappings: &BTreeMap<String, String>,
    param_path: &str,
) -> Option<String> {
    let key = mappings
        .iter()
        .find(|(_, path)| path.as_str() == param_path)
        .map(|(k, _)| k)?;
    let mut parts = key.splitn(3, '-');
    let channel = parts.next()?;
    let msg_type = parts.next()?;
    let note = parts.next()?;
    let prefix = if msg_type == "cc" { "CC" } else { "N" };
    let label = format!("{prefix}{note}");
    if channel == "1" {
        Some(label)
    } else {
        Some(format!("{label}/{channel}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub long_edge: u32,
    pub filename: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiState {
    pub active_tab: usize,
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default = "default_true")]
    pub help_open: bool,
    #[serde(default = "default_true")]
    pub controls_open: bool,
    pub open_panels: OpenPanels,
    pub export_request: Option<ExportRequest>,
    pub gamepad_connected: bool,
    pub global_pause: bool,
    #[serde(default = "default_true")]
    pub resume_on_startup: bool,
    pub midi_learn_active: bool,
    pub midi_learn_id: Option<String>,
    pub reset_notice: Option<String>,
    pub storage_notice: Option<String>,
    pub low_res_preview: bool,
    pub perf_cap_fx: bool,
    pub lock_geometry: bool,
    /// Length of transitions between looks selected in Looks.
    #[serde(default)]
    pub look_transition_length: LookTransitionLength,
    /// Shows the handles on the live picture.
    pub show_handles: bool,
    /// Lets AI apps on this computer control Lumen Lab.
    pub assistant_enabled: bool,
    #[serde(default = "default_last_section")]
    pub last_active_section: String,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            active_tab: 0,
            layout: "sidebar".to_string(),
            help_open: true,
            controls_open: true,
            open_panels: OpenPanels::default(),
            export_request: None,
            gamepad_connected: false,
            global_pause: false,
            resume_on_startup: true,
            midi_learn_active: false,
            midi_learn_id: None,
            reset_notice: None,
            storage_notice: None,
            low_res_preview: false,
            perf_cap_fx: false,
            lock_geometry: false,
            look_transition_length: LookTransitionLength::default(),
            show_handles: true,
            assistant_enabled: false,
            last_active_section: "geometry".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecordingState {
    pub is_active: bool,
    pub progress: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastMessage {
    pub message: String,
    pub id: u64,
}

// ============================================================================
// Root Application State
// ============================================================================

/// Complete in-memory state of Lumen Lab, mirroring `useStore` in `src/store/useStore.js`.
#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub schema_version: u32,
    pub media: Option<MediaAsset>,
    pub media_library: Vec<MediaAsset>,
    pub active_media_id: Option<String>,
    pub transforms: TransformsState,
    pub symmetry: SymmetryState,
    pub warp: WarpState,
    pub displacement: DisplacementState,
    pub tiling: TilingState,
    pub generator: GeneratorState,
    pub color: ColorState,
    pub effects: EffectsState,
    pub movers: Movers,
    pub canvas: CanvasState,
    pub projection: ProjectionState,
    pub snapshots: Vec<SnapshotRecord>,
    pub scenes: Vec<SceneRecord>,
    pub scene_editor: SceneEditorState,
    pub user_presets: Vec<UserPreset>,
    pub animation: AnimationState,
    pub audio: AudioState,
    pub midi: MidiState,
    /// The shared beat. Not saved, and not a part of Undo.
    pub tempo: Tempo,
    pub ui: UiState,
    pub recording: RecordingState,
    pub history: UndoHistory,
    pub toast: Option<ToastMessage>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            media: None,
            media_library: Vec::new(),
            active_media_id: None,
            transforms: TransformsState::default(),
            symmetry: SymmetryState::default(),
            warp: WarpState::default(),
            displacement: DisplacementState::default(),
            tiling: TilingState::default(),
            generator: GeneratorState::default(),
            color: ColorState::default(),
            effects: EffectsState::default(),
            movers: Movers::default(),
            canvas: CanvasState::default(),
            projection: ProjectionState::default(),
            snapshots: Vec::new(),
            scenes: Vec::new(),
            scene_editor: SceneEditorState::default(),
            user_presets: Vec::new(),
            animation: AnimationState::default(),
            audio: AudioState::default(),
            midi: MidiState::default(),
            tempo: Tempo::default(),
            ui: UiState::default(),
            recording: RecordingState::default(),
            history: UndoHistory::new(),
            toast: None,
        }
    }
}

/// Minimal XorShift64 PRNG (zero extra crate dependencies).
struct XorShift64(u64);

impl XorShift64 {
    fn from_entropy() -> Self {
        let seed = UndoHistory::now_ms()
            ^ uuid::Uuid::new_v4().as_u128() as u64
            ^ next_unique_suffix().rotate_left(17);
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn from_seed(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform float in `[0.0, 1.0)`.
    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64)
    }

    fn range(&mut self, min: f64, max: f64) -> f64 {
        self.next_f64() * (max - min) + min
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        let idx = (self.next_f64() * items.len() as f64).floor() as usize;
        items[idx.min(items.len() - 1)]
    }
}

const OPEN_SHAPE_LOOK: &str = "The user is editing this shape look. Ask them to close it first";

impl AppState {
    // ------------------------------------------------------------------------
    // Live vs Draft-Aware Scene Readers & Writers
    // ------------------------------------------------------------------------

    /// Captures the root live scene state (ignoring any open `scene_editor` draft).
    pub fn live_scene_snapshot(&self) -> SceneStateSnapshot {
        SceneStateSnapshot {
            transforms: self.transforms,
            symmetry: self.symmetry,
            warp: self.warp,
            displacement: self.displacement,
            tiling: self.tiling,
            color: self.color,
            effects: self.effects,
            generator: self.generator,
            movers: self.movers.clone(),
            media: self.media.clone(),
            active_media_id: self.active_media_id.clone(),
        }
    }

    pub fn active_authored_scene_id(&self) -> Option<&str> {
        self.scene_editor.active_scene_id.as_deref()
    }

    pub fn active_authored_scene_draft_state(&self) -> Option<&SceneStateSnapshot> {
        self.scene_editor.draft_state.as_ref()
    }

    pub fn active_scene_editor_mode(&self) -> Option<SceneEditorMode> {
        self.scene_editor.mode
    }

    pub fn active_scene_editor_source_surface_name(&self) -> Option<&str> {
        self.scene_editor.source_surface_name.as_deref()
    }

    pub fn active_scene_editor_has_local_edits(&self) -> bool {
        self.scene_editor.has_local_edits
    }

    /// Returns the effective scene look currently targeted by the panels:
    /// the authored `scene_editor.draft_state` when editing a scene, else root live state.
    pub fn effective_authored_scene_state(&self) -> SceneStateSnapshot {
        if let Some(ref draft) = self.scene_editor.draft_state {
            return draft.clone();
        }
        self.live_scene_snapshot()
    }

    /// Redirects scene-state mutations to `scene_editor.draft_state` and updates the
    /// matching `scenes` entry in place when a scene authoring session is active,
    /// mirroring `withActiveSceneSnapshot` in `src/store/useStore.js`.
    pub fn with_active_scene_snapshot<F>(&mut self, mutate: F)
    where
        F: FnOnce(&mut SceneStateSnapshot),
    {
        if let Some(active_id) = self.scene_editor.active_scene_id.clone() {
            let mut next_draft = self.effective_authored_scene_state();
            mutate(&mut next_draft);
            for scene in &mut self.scenes {
                if scene.id == active_id {
                    scene.state = next_draft.clone();
                }
            }
            self.scene_editor.has_local_edits = true;
            self.scene_editor.draft_state = Some(next_draft);
        } else {
            let mut live = self.live_scene_snapshot();
            mutate(&mut live);
            self.write_live_scene_snapshot(live);
        }
    }

    fn write_live_scene_snapshot(&mut self, snap: SceneStateSnapshot) {
        self.transforms = snap.transforms;
        self.symmetry = snap.symmetry;
        self.warp = snap.warp;
        self.displacement = snap.displacement;
        self.tiling = snap.tiling;
        self.color = snap.color;
        self.effects = snap.effects;
        self.generator = snap.generator;
        self.movers = snap.movers;
        self.media = snap.media;
        self.active_media_id = snap.active_media_id;
    }

    /// Applies `snap` into either the active scene draft or live state, honoring `ui.lock_geometry`.
    pub fn apply_scene_state_snapshot(
        &mut self,
        snap: &SceneStateSnapshot,
        apply_media: bool,
        record_undo: bool,
    ) {
        self.apply_scene_state_snapshot_at(snap, apply_media, record_undo, UndoHistory::now_ms());
    }

    pub fn apply_scene_state_snapshot_at(
        &mut self,
        snap: &SceneStateSnapshot,
        apply_media: bool,
        record_undo: bool,
        now_ms: u64,
    ) {
        if record_undo {
            let undo_snap = self.capture_undo_state();
            self.history.record_coalesced(undo_snap, now_ms);
        }
        let lock = self.ui.lock_geometry;
        self.with_active_scene_snapshot(|target| snap.put_on(target, apply_media, lock));
    }

    // ------------------------------------------------------------------------
    // Undo / Redo (Draft-Aware)
    // ------------------------------------------------------------------------

    /// Captures the tracked undo slice (canvas + 8 effective scene sections).
    pub fn capture_undo_state(&self) -> UndoSnapshot {
        self.capture_look(self.scene_editor.active_scene_id.clone())
    }

    /// The settings of a shape look, or of the main visual for `None`.
    fn capture_look(&self, scene_id: Option<String>) -> UndoSnapshot {
        let look = if scene_id == self.scene_editor.active_scene_id {
            self.effective_authored_scene_state()
        } else {
            (self.scenes.iter())
                .find(|scene| Some(&scene.id) == scene_id.as_ref())
                .map_or_else(|| self.live_scene_snapshot(), |scene| scene.state.clone())
        };
        UndoSnapshot {
            scene_id,
            canvas: self.canvas.clone(),
            transforms: look.transforms,
            symmetry: look.symmetry,
            warp: look.warp,
            displacement: look.displacement,
            tiling: look.tiling,
            generator: look.generator,
            color: look.color,
            effects: look.effects,
            movers: look.movers,
            bpm: self.animation.bpm,
            sensitivity: self.audio.sensitivity,
            reactivity: self.audio.reactivity,
        }
    }

    /// Puts settings back on the look they came from, also if another one is open by now.
    fn restore_look(&mut self, snapshot: UndoSnapshot) {
        self.canvas = snapshot.canvas.clone();
        self.animation.bpm = snapshot.bpm;
        self.audio.sensitivity = snapshot.sensitivity;
        self.audio.reactivity = snapshot.reactivity;
        let put = |target: &mut SceneStateSnapshot| {
            target.transforms = snapshot.transforms;
            target.symmetry = snapshot.symmetry;
            target.warp = snapshot.warp;
            target.displacement = snapshot.displacement;
            target.tiling = snapshot.tiling;
            target.generator = snapshot.generator;
            target.color = snapshot.color;
            target.effects = snapshot.effects;
            target.movers = snapshot.movers.clone();
        };
        if snapshot.scene_id == self.scene_editor.active_scene_id {
            self.with_active_scene_snapshot(put);
        } else if let Some(id) = &snapshot.scene_id {
            if let Some(scene) = self.scenes.iter_mut().find(|scene| scene.id == *id) {
                put(&mut scene.state);
            }
        } else {
            let mut live = self.live_scene_snapshot();
            put(&mut live);
            self.write_live_scene_snapshot(live);
            // This comes back when the open shape look closes.
            if let Some(kept) = &mut self.scene_editor.original_live_state {
                put(kept);
            }
        }
    }

    pub fn push_undo(&mut self) {
        self.push_undo_at(UndoHistory::now_ms());
    }

    pub fn push_undo_at(&mut self, now_ms: u64) {
        let snap = self.capture_undo_state();
        self.history
            .push_explicit(UndoStep::Look(Box::new(snap)), now_ms);
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.history.pop_undo() else {
            return false;
        };
        let opposite = self.take_step(step);
        self.history.push_redo(opposite);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.history.pop_redo() else {
            return false;
        };
        let opposite = self.take_step(step);
        self.history.push_undone(opposite);
        true
    }

    /// Does what `step` says and returns the step that takes it back.
    pub(crate) fn take_step(&mut self, step: UndoStep) -> UndoStep {
        match step {
            UndoStep::Look(look) => {
                let now = self.capture_look(look.scene_id.clone());
                self.restore_look(*look);
                UndoStep::Look(Box::new(now))
            }
            UndoStep::Shapes(shapes) => UndoStep::Shapes(self.restore_shapes(shapes)),
            UndoStep::ShapeEdit {
                mut surface,
                mut selection,
                scene,
            } => {
                if let Some(current) = self
                    .projection
                    .surfaces
                    .iter_mut()
                    .find(|s| s.id == surface.id)
                {
                    surface.mask = current.mask.take();
                    std::mem::swap(current, &mut *surface);
                }
                std::mem::swap(&mut self.projection.selected_surface_id, &mut selection);
                UndoStep::ShapeEdit {
                    surface,
                    selection,
                    scene: scene.and_then(|change| self.restore_shape_scene(change)),
                }
            }
            UndoStep::MainLook(look) => {
                let now = self.live_scene_snapshot();
                // This comes back when an open shape look closes.
                if let Some(kept) = &mut self.scene_editor.original_live_state {
                    *kept = (*look).clone();
                }
                self.write_live_scene_snapshot(*look);
                UndoStep::MainLook(Box::new(now))
            }
            UndoStep::RestoreSavedLook { index, look } => {
                let id = look.id.clone();
                let index = index.min(self.snapshots.len());
                self.snapshots.insert(index, *look);
                UndoStep::DeleteSavedLook { id }
            }
            UndoStep::DeleteSavedLook { id } => {
                let index = self.snapshots.iter().position(|look| look.id == id);
                (index.and_then(|index| self.take_saved_look(index)))
                    .unwrap_or(UndoStep::DeleteSavedLook { id })
            }
            UndoStep::RenameSavedLook { id, name } => {
                let look = self.snapshots.iter_mut().find(|look| look.id == id);
                let before = look.map(|look| std::mem::replace(&mut look.name, name.clone()));
                UndoStep::RenameSavedLook {
                    id,
                    name: before.unwrap_or(name),
                }
            }
            UndoStep::RestoreShapeLook {
                index,
                look,
                shapes,
            } => {
                let id = look.id.clone();
                self.scenes.insert(index.min(self.scenes.len()), *look);
                for surface in &mut self.projection.surfaces {
                    if shapes.contains(&surface.id) {
                        surface.source_mode = SurfaceSourceMode::Scene;
                        surface.source_id = id.clone();
                    }
                }
                UndoStep::DeleteShapeLook { id }
            }
            UndoStep::DeleteShapeLook { id } => self
                .take_shape_look(&id)
                .unwrap_or(UndoStep::DeleteShapeLook { id }),
        }
    }

    // ------------------------------------------------------------------------
    // Changes of the Main Visual by an AI App
    // ------------------------------------------------------------------------

    /// Puts `look` on the main visual as a step of undo of its own, which the next edit does not
    /// join. Returns the look before and after, or `None` if nothing changed.
    pub fn change_main_look(
        &mut self,
        look: &SceneStateSnapshot,
        apply_media: bool,
    ) -> Option<(SceneStateSnapshot, SceneStateSnapshot)> {
        let before = self.live_scene_snapshot();
        let mut after = before.clone();
        look.put_on(&mut after, apply_media, self.ui.lock_geometry);
        if after == before {
            return None;
        }
        self.write_live_scene_snapshot(after.clone());
        self.history.push_explicit(
            UndoStep::MainLook(Box::new(before.clone())),
            UndoHistory::now_ms(),
        );
        self.history.reset_coalesce_timer();
        Some((before, after))
    }

    /// Takes back a change of [`Self::change_main_look`], if the main visual is still as that
    /// change left it. Anything the user did to it since stays, and this returns `false`.
    pub fn take_back_main_look(
        &mut self,
        before: &SceneStateSnapshot,
        after: &SceneStateSnapshot,
    ) -> bool {
        if self.live_scene_snapshot() != *after {
            return false;
        }
        let step = UndoStep::MainLook(Box::new(before.clone()));
        // As Undo does, if nothing else was done since. Or else as a new step.
        if self.history.undo_stack.front() == Some(&step) {
            return self.undo();
        }
        let opposite = self.take_step(step);
        self.history.push_explicit(opposite, UndoHistory::now_ms());
        self.history.reset_coalesce_timer();
        true
    }

    // ------------------------------------------------------------------------
    // Undo of Shapes and Line Up
    // ------------------------------------------------------------------------

    fn restore_shape_scene(&mut self, change: SceneChange) -> Option<SceneChange> {
        match change {
            SceneChange::Remove(id) => {
                let index = self.scenes.iter().position(|scene| scene.id == id)?;
                if self.active_authored_scene_id() == Some(&id) {
                    self.scene_editor = SceneEditorState::default();
                }
                Some(SceneChange::Insert(
                    index,
                    Box::new(self.scenes.remove(index)),
                ))
            }
            SceneChange::Insert(index, scene) => {
                let id = scene.id.clone();
                self.scenes.insert(index.min(self.scenes.len()), *scene);
                Some(SceneChange::Remove(id))
            }
            SceneChange::Restore(id, mut state) => {
                let scene = self.scenes.iter_mut().find(|scene| scene.id == id)?;
                if self.scene_editor.active_scene_id.as_ref() == Some(&id) {
                    self.scene_editor.draft_state = Some((*state).clone());
                }
                std::mem::swap(&mut scene.state, &mut *state);
                Some(SceneChange::Restore(id, state))
            }
        }
    }

    /// Assign a source, apply a validated look and update one shape in one history step.
    /// Source assignment may append a scene, but must leave existing scenes untouched.
    pub fn edit_shape_look(
        &mut self,
        id: &str,
        assign: impl FnOnce(&mut Self) -> bool,
        edited: Option<SceneStateSnapshot>,
        update: impl FnOnce(&mut ProjectionSurface),
    ) -> Result<(), String> {
        let index = self
            .projection
            .surfaces
            .iter()
            .position(|s| s.id == id)
            .ok_or("That shape is gone")?;
        let mut surface = self.projection.surfaces[index].clone();
        let selection = self.projection.selected_surface_id.clone();
        let count = self.scenes.len();
        let assigned = assign(self);
        let editing = self.active_authored_scene_id().is_some_and(|active| {
            surface.source_mode == SurfaceSourceMode::Scene && surface.source_id == active
        });
        let result = if !assigned {
            Err("That look cannot be loaded".to_string())
        } else if editing && (edited.is_some() || self.projection.surfaces[index] != surface) {
            Err(OPEN_SHAPE_LOOK.to_string())
        } else {
            self.apply_shape_look(index, &surface.source_id, edited, count)
        };
        let scene = match result {
            Ok(scene) => scene,
            Err(error) => {
                self.scenes.truncate(count);
                self.projection.surfaces[index] = surface;
                self.projection.selected_surface_id = selection;
                return Err(error);
            }
        };
        let current = &mut self.projection.surfaces[index];
        update(current);
        if scene.is_none() && *current == surface {
            self.projection.selected_surface_id = selection;
        } else {
            surface.mask = None;
            self.history.push_explicit(
                UndoStep::ShapeEdit {
                    surface: Box::new(surface),
                    selection,
                    scene,
                },
                UndoHistory::now_ms(),
            );
        }
        Ok(())
    }

    /// `shown` is the source of the shape before the edit.
    fn apply_shape_look(
        &mut self,
        index: usize,
        shown: &str,
        edited: Option<SceneStateSnapshot>,
        count: usize,
    ) -> Result<Option<SceneChange>, String> {
        let surface = &self.projection.surfaces[index];
        let id = surface.id.clone();
        let source = surface.source_id.clone();
        let mut change = self
            .scenes
            .get(count)
            .map(|scene| SceneChange::Remove(scene.id.clone()));
        let Some(look) = edited else {
            return Ok(change);
        };
        let target = if surface.source_mode != SurfaceSourceMode::Scene {
            self.capture_projection_surface_as_scene(Some(&id), None)
        } else if self.active_authored_scene_id() == Some(&source) {
            return Err(OPEN_SHAPE_LOOK.to_string());
        } else if self
            .scenes
            .iter()
            .any(|scene| scene.id == source && scene.state == look)
        {
            return Ok(change);
        } else if (change.is_none() && source != shown)
            || self.projection.surfaces.iter().any(|s| {
                s.id != id && s.source_mode == SurfaceSourceMode::Scene && s.source_id == source
            })
        {
            // Another shape shows it, or it was in the library before this edit.
            self.duplicate_scene(&source, Some(&id), true, None)
        } else {
            Some(source)
        };
        let target = target.ok_or("This shape cannot get its own look")?;
        let scene = self
            .scenes
            .iter_mut()
            .find(|scene| scene.id == target)
            .ok_or("That look cannot be loaded")?;
        let previous = std::mem::replace(&mut scene.state, look);
        if self.scenes.len() > count {
            change = Some(SceneChange::Remove(target));
        } else {
            change = Some(SceneChange::Restore(target, Box::new(previous)));
        }
        Ok(change)
    }

    fn capture_shapes(&self) -> ShapesSnapshot {
        ShapesSnapshot {
            surfaces: self.projection.surfaces.clone(),
            corners: self.projection.corners,
            selected_surface_id: self.projection.selected_surface_id.clone(),
        }
    }

    /// Leaves out the masks that are not needed to go back. They are large, and changing them
    /// has its own undo.
    fn without_kept_masks(&self, mut shapes: ShapesSnapshot) -> ShapesSnapshot {
        for surface in &mut shapes.surfaces {
            if self.projection.surfaces.iter().any(|s| s.id == surface.id) {
                surface.mask = None;
            }
        }
        shapes
    }

    fn restore_shapes(&mut self, mut shapes: ShapesSnapshot) -> ShapesSnapshot {
        let before = self.capture_shapes();
        for surface in &mut shapes.surfaces {
            if let Some(now) = before.surfaces.iter().find(|s| s.id == surface.id) {
                surface.mask = now.mask.clone();
            }
        }
        self.projection.surfaces = shapes.surfaces;
        self.projection.corners = shapes.corners;
        self.projection.selected_surface_id = shapes.selected_surface_id;

        // Going back to before "Edit this look" also closes that look.
        let editor = &self.scene_editor;
        let shows_open_look = |surfaces: &[ProjectionSurface]| {
            surfaces.iter().any(|s| {
                Some(&s.id) == editor.source_surface_id.as_ref()
                    && s.source_mode == SurfaceSourceMode::Scene
                    && Some(&s.source_id) == editor.active_scene_id.as_ref()
            })
        };
        if shows_open_look(&before.surfaces) && !shows_open_look(&self.projection.surfaces) {
            self.scene_editor = SceneEditorState::default();
        }
        self.without_kept_masks(before)
    }

    /// Starts a step of undo for shapes and line up corners, for a drag that is about to begin.
    pub fn push_shapes_undo(&mut self) {
        let before = self.without_kept_masks(self.capture_shapes());
        self.history
            .push_explicit(UndoStep::Shapes(before), UndoHistory::now_ms());
    }

    /// Changes shapes or line up corners as one step of undo, or as none if nothing changed.
    /// A step puts the whole list back, so everything that changes shapes has to go through
    /// here, [`Self::push_shapes_undo`] or a nudge. Only masks do not.
    pub fn edit_shapes<T>(&mut self, edit: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.capture_shapes();
        let result = edit(self);
        if self.has_other_shapes(&before) {
            let before = self.without_kept_masks(before);
            self.history
                .push_explicit(UndoStep::Shapes(before), UndoHistory::now_ms());
        }
        result
    }

    fn has_other_shapes(&self, before: &ShapesSnapshot) -> bool {
        self.projection.surfaces != before.surfaces || self.projection.corners != before.corners
    }

    fn record_nudge(&mut self, before: ShapesSnapshot, corner: String) {
        if self.has_other_shapes(&before) {
            let before = self.without_kept_masks(before);
            self.history
                .record_nudge(before, corner, UndoHistory::now_ms());
        }
    }

    fn mutate_undoable_scene_at<F>(&mut self, now_ms: u64, mutate: F)
    where
        F: FnOnce(&mut SceneStateSnapshot),
    {
        let before = self.capture_undo_state();
        self.history.record_coalesced(before, now_ms);
        self.with_active_scene_snapshot(mutate);
    }

    // ------------------------------------------------------------------------
    // Scene Parameter Setters (Undo-Tracked & Draft-Aware)
    // ------------------------------------------------------------------------

    /// Changes several settings of the scene as one undo step.
    pub fn edit_scene(&mut self, update: impl FnOnce(&mut SceneStateSnapshot)) {
        self.mutate_undoable_scene_at(UndoHistory::now_ms(), update);
    }

    /// Makes the setting `path` move, or stops it, as one undo step.
    pub fn set_mover(&mut self, path: &str, mover: Option<Mover>) {
        self.push_undo();
        self.with_active_scene_snapshot(|s| s.movers.set(path, mover));
    }

    /// Starts or stops the slow spins that keep the picture from ever standing still.
    pub fn toggle_drift(&mut self) {
        self.push_undo();
        self.with_active_scene_snapshot(|s| s.movers.set_drift(!s.movers.drifts()));
    }

    pub fn set_transforms(&mut self, update: impl FnOnce(&mut TransformsState)) {
        self.set_transforms_at(UndoHistory::now_ms(), update);
    }

    pub fn set_transforms_at(&mut self, now_ms: u64, update: impl FnOnce(&mut TransformsState)) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.transforms));
    }

    pub fn set_symmetry(&mut self, update: impl FnOnce(&mut SymmetryState)) {
        self.set_symmetry_at(UndoHistory::now_ms(), update);
    }

    pub fn set_symmetry_at(&mut self, now_ms: u64, update: impl FnOnce(&mut SymmetryState)) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.symmetry));
    }

    pub fn set_warp(&mut self, warp_type: WarpType) {
        self.set_warp_at(UndoHistory::now_ms(), warp_type);
    }

    pub fn set_warp_at(&mut self, now_ms: u64, warp_type: WarpType) {
        self.mutate_undoable_scene_at(now_ms, |s| s.warp.warp_type = warp_type);
    }

    pub fn set_displacement(&mut self, update: impl FnOnce(&mut DisplacementState)) {
        self.set_displacement_at(UndoHistory::now_ms(), update);
    }

    pub fn set_displacement_at(
        &mut self,
        now_ms: u64,
        update: impl FnOnce(&mut DisplacementState),
    ) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.displacement));
    }

    pub fn set_tiling(&mut self, update: impl FnOnce(&mut TilingState)) {
        self.set_tiling_at(UndoHistory::now_ms(), update);
    }

    pub fn set_tiling_at(&mut self, now_ms: u64, update: impl FnOnce(&mut TilingState)) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.tiling));
    }

    pub fn set_color(&mut self, update: impl FnOnce(&mut ColorState)) {
        self.set_color_at(UndoHistory::now_ms(), update);
    }

    pub fn set_color_at(&mut self, now_ms: u64, update: impl FnOnce(&mut ColorState)) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.color));
    }

    pub fn set_effects(&mut self, update: impl FnOnce(&mut EffectsState)) {
        self.set_effects_at(UndoHistory::now_ms(), update);
    }

    pub fn set_effects_at(&mut self, now_ms: u64, update: impl FnOnce(&mut EffectsState)) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.effects));
    }

    pub fn set_generator(&mut self, update: impl FnOnce(&mut GeneratorState)) {
        self.set_generator_at(UndoHistory::now_ms(), update);
    }

    pub fn set_generator_at(&mut self, now_ms: u64, update: impl FnOnce(&mut GeneratorState)) {
        self.mutate_undoable_scene_at(now_ms, |s| update(&mut s.generator));
    }

    /// Reads any numeric slider/knob parameter by `section` & `param` (draft-aware for scene sections).
    pub fn get_numeric_param(&self, section: &str, param: &str) -> Option<f64> {
        match (section, param) {
            ("animation", "bpm") => Some(self.animation.bpm),
            ("audio", "sensitivity") => Some(self.audio.sensitivity),
            ("audio", "bass") => Some(self.audio.reactivity.bass),
            ("audio", "mid") => Some(self.audio.reactivity.mid),
            ("audio", "high") => Some(self.audio.reactivity.high),
            _ => self
                .effective_authored_scene_state()
                .numeric_param(section, param),
        }
    }

    /// Returns the default numeric value for a slider/knob parameter.
    pub fn default_numeric_param(section: &str, param: &str) -> Option<f64> {
        let d = AppState::default();
        d.get_numeric_param(section, param)
    }

    /// The same for the look of now (for double-click reset). A pattern from a file has its own.
    pub fn default_param_now(&self, section: &str, param: &str) -> Option<f64> {
        let now = self.effective_authored_scene_state().generator;
        (section == "generator")
            .then(|| now.default_param(param))
            .flatten()
            .or_else(|| Self::default_numeric_param(section, param))
    }

    /// Sets any numeric slider/knob parameter by `section` & `param`, optionally recording undo.
    pub fn set_numeric_param(
        &mut self,
        section: &str,
        param: &str,
        val: f64,
        record_undo: bool,
    ) -> bool {
        let now_ms = UndoHistory::now_ms();
        match (section, param) {
            (
                "transforms" | "symmetry" | "displacement" | "tiling" | "generator" | "color"
                | "effects",
                _,
            ) => {
                if record_undo {
                    let before = self.capture_undo_state();
                    self.history.record_coalesced(before, now_ms);
                }
                let mut matched = false;
                self.with_active_scene_snapshot(|s| {
                    matched = s.set_numeric_param(section, param, val);
                });
                matched
            }
            ("animation", "bpm") => {
                self.animation.bpm = val;
                true
            }
            ("audio", "sensitivity") => {
                self.audio.sensitivity = val;
                true
            }
            ("audio", "bass") => {
                self.audio.reactivity.bass = val;
                true
            }
            ("audio", "mid") => {
                self.audio.reactivity.mid = val;
                true
            }
            ("audio", "high") => {
                self.audio.reactivity.high = val;
                true
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------------------
    // Media Library Actions
    // ------------------------------------------------------------------------

    pub fn set_media(&mut self, media: Option<MediaAsset>) {
        self.with_active_scene_snapshot(|s| {
            let next_id = media.as_ref().map(|m| m.id.clone()).or_else(|| {
                if media.is_some() {
                    s.active_media_id.clone()
                } else {
                    None
                }
            });
            s.media = media;
            s.active_media_id = next_id;
        });
    }

    pub fn add_media_asset(&mut self, asset: MediaAsset, activate: bool) {
        self.media_library.retain(|entry| entry.id != asset.id);
        self.media_library.push(asset.clone());
        if activate {
            self.with_active_scene_snapshot(|s| {
                s.active_media_id = Some(asset.id.clone());
                s.media = Some(asset);
            });
        }
    }

    pub fn set_active_media_asset(&mut self, id: &str) -> bool {
        let Some(asset) = self.media_library.iter().find(|e| e.id == id).cloned() else {
            return false;
        };
        self.with_active_scene_snapshot(|s| {
            s.active_media_id = Some(asset.id.clone());
            s.media = Some(asset);
        });
        true
    }

    pub fn rename_media_asset(&mut self, id: &str, name: impl Into<String>) {
        let new_name = name.into();
        for asset in &mut self.media_library {
            if asset.id == id {
                asset.name = new_name.clone();
            }
        }
        if let Some(ref mut active) = self.media
            && active.id == id
        {
            active.name = new_name;
        }
    }

    pub fn remove_media_asset(&mut self, id: &str) {
        self.media_library.retain(|asset| asset.id != id);
        let fallback = self.media_library.first().cloned();
        let remove_active = self.active_media_id.as_deref() == Some(id)
            || self.media.as_ref().map(|m| m.id.as_str()) == Some(id);
        if remove_active {
            self.active_media_id = fallback.as_ref().map(|a| a.id.clone());
            self.media = fallback;
        }
        for surface in &mut self.projection.surfaces {
            if surface.source_mode == SurfaceSourceMode::Media && surface.source_id == id {
                surface.source_mode = SurfaceSourceMode::Live;
                surface.source_id = "live".to_string();
            }
        }
    }

    // ------------------------------------------------------------------------
    // MIDI Learn & Parameter Normalization
    // ------------------------------------------------------------------------

    pub fn set_midi_mapping(&mut self, midi_id: impl Into<String>, param_path: impl Into<String>) {
        self.midi.mappings.insert(midi_id.into(), param_path.into());
    }

    pub fn clear_midi_mapping(&mut self, midi_id: &str) {
        self.midi.mappings.remove(midi_id);
    }

    pub fn clear_midi_mappings_for(&mut self, param_path: &str) {
        self.midi.mappings.retain(|_, path| path != param_path);
    }

    pub fn set_midi_learn(&mut self, active: bool) {
        self.ui.midi_learn_active = active;
        if !active {
            self.ui.midi_learn_id = None;
        }
    }

    /// Updates a parameter from a normalized `0.0..=1.0` MIDI value, quantizing integer
    /// step controls while keeping fractional controls smooth.
    pub fn update_param_normalized(
        &mut self,
        section: &str,
        param: &str,
        normal_value: f64,
    ) -> bool {
        let val = if let Some(spec) = get_control_spec(section, param) {
            spec.denormalize(normal_value)
        } else {
            normal_value
        };
        // MIDI messages drive params directly without polluting the undo stack.
        self.set_numeric_param(section, param, val, false)
    }

    /// Processes an incoming MIDI message: handles MIDI Learn binding and drives any mapped param.
    /// Returns what a pad asks of the beat, which the caller does at the time of the press.
    pub fn handle_midi_message(&mut self, msg: MidiMessage) -> Option<TempoAction> {
        let map_key = msg.mapping_key();
        let existing_target = self.midi.mappings.get(&map_key).cloned();

        // A pad sends a message when it is let go too, which is no press.
        let is_press = match msg.msg_type.as_str() {
            "noteOn" => true,
            "cc" => msg.value >= 0.5,
            _ => false,
        };
        let learn_id = self.ui.midi_learn_id.as_deref();
        let needs_press = learn_id.is_some_and(|id| TempoAction::from_midi_target(id).is_some());

        // Learn logic: re-learning a param replaces its previous mapping.
        if self.ui.midi_learn_active
            && (is_press || !needs_press)
            && let Some(learn_id) = self.ui.midi_learn_id.take()
        {
            self.midi.mappings.retain(|_, path| path != &learn_id);
            self.midi.mappings.insert(map_key, learn_id);
        }

        // Drive logic: update mapped parameter if previously mapped (matching useStore.js L920).
        let action = existing_target
            .as_deref()
            .and_then(TempoAction::from_midi_target);
        if action.is_none()
            && let Some(target_path) = existing_target
            && let Some((section, param)) = target_path.split_once('.')
        {
            self.update_param_normalized(section, param, msg.value);
        }

        self.midi.last_msg = Some(msg);
        action.filter(|_| is_press)
    }

    // ------------------------------------------------------------------------
    // UI / Toast / Motion Actions
    // ------------------------------------------------------------------------

    pub fn notify(&mut self, message: Option<impl Into<String>>) {
        self.toast = message.map(|m| ToastMessage {
            message: m.into(),
            id: TOAST_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
        });
    }

    pub fn stop_all_motion(&mut self) {
        self.with_active_scene_snapshot(|s| {
            s.generator.is_animated = false;
            s.movers.0.retain(|_, mover| !mover.is_spin());
        });
        self.animation.is_playing = false;
        self.audio.enabled = false;
    }

    // ------------------------------------------------------------------------
    // Randomize, Snapshots, User Presets, Resets
    // ------------------------------------------------------------------------

    pub fn randomize(&mut self) {
        let mut rng = XorShift64::from_entropy();
        self.randomize_with_rng(&mut rng);
    }

    pub fn randomize_with_seed(&mut self, seed: u64) {
        let mut rng = XorShift64::from_seed(seed);
        self.randomize_with_rng(&mut rng);
    }

    fn randomize_with_rng(&mut self, rng: &mut XorShift64) {
        self.push_undo();
        let slices = rng.pick(&[4_u32, 6, 8, 12, 16]);
        let tiling_type = if rng.next_f64() > 0.3 {
            rng.pick(&[TilingType::P1, TilingType::P2, TilingType::P4m])
        } else {
            TilingType::None
        };
        let warp_type = if rng.next_f64() > 0.4 {
            rng.pick(&[WarpType::Polar, WarpType::LogPolar])
        } else {
            WarpType::None
        };

        let tx = rng.range(-100.0, 100.0);
        let ty = rng.range(-100.0, 100.0);
        let scale = rng.range(0.5, 1.5);
        let rotation = rng.range(0.0, PI * 2.0);
        let sym_enabled = rng.next_f64() > 0.3;
        let disp_amp = if rng.next_f64() > 0.5 {
            rng.range(0.0, 150.0)
        } else {
            0.0
        };
        let disp_freq = rng.range(5.0, 50.0);
        let tiling_scale = rng.range(1.5, 4.0);
        let posterize = if rng.next_f64() > 0.6 {
            rng.range(4.0, 16.0).floor()
        } else {
            256.0
        };
        let edge_detect = if rng.next_f64() > 0.7 {
            rng.range(20.0, 100.0)
        } else {
            0.0
        };
        let invert = if rng.next_f64() > 0.8 { 100.0 } else { 0.0 };
        let solarize = if rng.next_f64() > 0.8 {
            rng.range(20.0, 100.0)
        } else {
            0.0
        };
        let bloom = if rng.next_f64() > 0.7 {
            rng.range(0.0, 0.5)
        } else {
            0.0
        };
        let chromatic_aberration = if rng.next_f64() > 0.7 {
            rng.range(0.0, 0.5)
        } else {
            0.0
        };
        let noise = if rng.next_f64() > 0.8 {
            rng.range(0.0, 0.2)
        } else {
            0.0
        };
        let param1 = rng.range(10.0, 90.0);
        let param2 = rng.range(10.0, 90.0);

        self.with_active_scene_snapshot(|s| {
            s.transforms = TransformsState {
                x: tx,
                y: ty,
                scale,
                rotation,
            };
            s.symmetry.enabled = sym_enabled;
            s.symmetry.slices = slices;
            s.warp.warp_type = warp_type;
            s.displacement = DisplacementState {
                amp: disp_amp,
                freq: disp_freq,
            };
            s.tiling = TilingState {
                tiling_type,
                scale: tiling_scale,
            };
            s.color.posterize = posterize;
            s.effects = EffectsState {
                edge_detect,
                invert,
                solarize,
                bloom,
                chromatic_aberration,
                noise,
            };
            s.generator.param1 = param1;
            s.generator.param2 = param2;
        });
    }

    /// Saves the look of now, with a name made from its settings.
    pub fn add_snapshot(&mut self) -> String {
        let id = next_unique_suffix().to_string();
        let look = self.effective_authored_scene_state();
        let name = self.free_look_name(&look);
        self.snapshots
            .push(SnapshotRecord::from_scene_snapshot(id.clone(), name, look));
        id
    }

    /// Deletes a saved look as one step of undo.
    pub fn delete_snapshot(&mut self, index: usize) {
        if let Some(step) = self.take_saved_look(index) {
            self.history.push_explicit(step, UndoHistory::now_ms());
        }
    }

    /// Deletes a saved look and returns the step that brings it back.
    fn take_saved_look(&mut self, index: usize) -> Option<UndoStep> {
        (index < self.snapshots.len()).then(|| UndoStep::RestoreSavedLook {
            index,
            look: Box::new(self.snapshots.remove(index)),
        })
    }

    /// Loads a `SceneStateSnapshot` (e.g. from a preset or snapshot) into the effective look.
    pub fn load_snapshot(&mut self, snap: &SceneStateSnapshot, record_undo: bool) {
        self.apply_scene_state_snapshot(snap, snap.has_media(), record_undo);
    }

    pub fn save_user_preset(&mut self, name: impl Into<String>) -> String {
        let id = next_unique_suffix().to_string();
        let preset = UserPreset {
            id: id.clone(),
            name: name.into(),
            state: self.effective_authored_scene_state(),
        };
        self.user_presets.push(preset);
        id
    }

    pub fn delete_user_preset(&mut self, id: &str) {
        self.user_presets.retain(|p| p.id != id);
        for surface in &mut self.projection.surfaces {
            if surface.source_mode == SurfaceSourceMode::User && surface.source_id == id {
                surface.source_mode = SurfaceSourceMode::Live;
                surface.source_id = "live".to_string();
            }
        }
    }

    /// Soft reset: resets scene params (keeping generator type & global audio/library/timeline).
    pub fn reset_params(&mut self) {
        self.push_undo();
        self.with_active_scene_snapshot(|s| {
            let gen_type = s.generator.generator_type;
            s.transforms = TransformsState::default();
            s.symmetry = SymmetryState::default();
            s.warp = WarpState::default();
            s.displacement = DisplacementState::default();
            s.tiling = TilingState::default();
            s.generator = GeneratorState::default();
            s.generator.choose(gen_type);
            s.color = ColorState::default();
            s.effects = EffectsState::default();
            s.movers = Movers::default();
        });
        self.canvas.shape = CanvasShape::default();
        self.animation.bpm = AnimationState::default().bpm;
        self.ui.global_pause = false;
        self.animation.is_playing = false;
    }

    /// Resets scene params before loading a freshly uploaded image/video.
    pub fn reset_for_upload(&mut self) {
        self.with_active_scene_snapshot(|s| {
            s.generator = GeneratorState {
                generator_type: GeneratorType::None,
                ..GeneratorState::default()
            };
            s.tiling = TilingState::default();
            s.warp = WarpState::default();
            s.displacement = DisplacementState::default();
            s.symmetry = SymmetryState::default();
            s.effects = EffectsState::default();
            s.movers = Movers::default();
            s.transforms = TransformsState::default();
        });
    }

    /// Factory reset: replaces state with the starter moving look (`"Paintbox Masks"` with a slow drift).
    pub fn reset_all(&mut self) {
        // The song plays on.
        let tempo = std::mem::take(&mut self.tempo);
        *self = create_starter_state();
        self.tempo = tempo;
    }

    // ------------------------------------------------------------------------
    // Reusable Scenes & Draft-First Scene Authoring
    // ------------------------------------------------------------------------

    pub fn source_context(&self) -> ProjectionSourceContext<'_> {
        ProjectionSourceContext {
            live_state: Some(self.live_scene_snapshot()),
            media_library: &self.media_library,
            scenes: &self.scenes,
            user_presets: &self.user_presets,
            builtin_presets: builtin_presets(),
            active_scene_id: self.active_authored_scene_id(),
            active_scene_draft_state: self.active_authored_scene_draft_state(),
        }
    }

    fn count_scene_surface_usage(&self, scene_id: &str) -> usize {
        self.projection
            .surfaces
            .iter()
            .filter(|s| s.source_mode == SurfaceSourceMode::Scene && s.source_id == scene_id)
            .count()
    }

    pub fn save_scene(&mut self, name: impl Into<String>, assign_selected_surface: bool) -> String {
        let scene_id = format!("scene-{}", next_unique_suffix());
        let selected_surface = self
            .projection
            .selected_surface_id
            .as_ref()
            .and_then(|sid| {
                self.projection
                    .surfaces
                    .iter()
                    .find(|s| &s.id == sid)
                    .map(|s| (s.id.clone(), s.name.clone()))
            });
        let new_scene = SceneRecord {
            id: scene_id.clone(),
            name: name.into(),
            state: self.effective_authored_scene_state(),
            origin: Some(SceneOrigin {
                origin_type: SurfaceSourceMode::Live,
                source_id: Some("live".to_string()),
                label: Some("LIVE OUTPUT".to_string()),
                detail: Some("Captured from the live controls.".to_string()),
                captured_from_surface_id: selected_surface.as_ref().map(|(id, _)| id.clone()),
                captured_from_surface_name: selected_surface.as_ref().map(|(_, n)| n.clone()),
                ..SceneOrigin::default()
            }),
        };
        self.scenes.push(new_scene);

        if assign_selected_surface
            && let Some(selected_id) = self.projection.selected_surface_id.clone()
        {
            for surface in &mut self.projection.surfaces {
                if surface.id == selected_id {
                    surface.source_mode = SurfaceSourceMode::Scene;
                    surface.source_id = scene_id.clone();
                }
            }
        }
        scene_id
    }

    pub(crate) fn create_scene_record_from_source(
        &self,
        source_mode: SurfaceSourceMode,
        source_id: &str,
        name: Option<String>,
        captured_from_surface: Option<(String, String)>,
    ) -> Option<SceneRecord> {
        let temp_surface = ProjectionSurface {
            source_mode,
            source_id: source_id.to_string(),
            ..ProjectionSurface::default()
        };
        let ctx = self.source_context();
        let meta = get_projection_surface_source_meta(&temp_surface, &ctx);
        let scene_state = get_projection_surface_scene_state(&temp_surface, &ctx)?;
        let scene_id = format!("scene-{}", next_unique_suffix());

        let (default_name, mut origin) = match source_mode {
            SurfaceSourceMode::Media => {
                let asset = self.media_library.iter().find(|e| e.id == source_id);
                let dname = asset
                    .map(|a| format!("{} Scene", a.name))
                    .unwrap_or_else(|| "Media Scene".to_string());
                let origin = SceneOrigin {
                    origin_type: source_mode,
                    source_id: Some(source_id.to_string()),
                    label: Some(
                        asset
                            .map(|a| format!("MEDIA · {}", a.name))
                            .unwrap_or(meta.label),
                    ),
                    detail: Some("Created from a media assignment shortcut.".to_string()),
                    media_name: asset.map(|a| a.name.clone()),
                    ..SceneOrigin::default()
                };
                (dname, origin)
            }
            SurfaceSourceMode::Builtin => {
                let preset = source_id.parse::<usize>().ok().and_then(builtin_preset_at);
                let dname = preset
                    .as_ref()
                    .map(|p| format!("{} Scene", p.name))
                    .unwrap_or_else(|| "Built-In Scene".to_string());
                let origin = SceneOrigin {
                    origin_type: source_mode,
                    source_id: Some(source_id.to_string()),
                    label: Some(
                        preset
                            .as_ref()
                            .map(|p| format!("BUILT-IN · {}", p.name))
                            .unwrap_or(meta.label),
                    ),
                    detail: Some("Created from a built-in preset shortcut.".to_string()),
                    preset_name: preset.map(|p| p.name.to_string()),
                    ..SceneOrigin::default()
                };
                (dname, origin)
            }
            SurfaceSourceMode::User => {
                let preset = self.user_presets.iter().find(|e| e.id == source_id);
                let dname = preset
                    .map(|p| format!("{} Scene", p.name))
                    .unwrap_or_else(|| "Preset Scene".to_string());
                let origin = SceneOrigin {
                    origin_type: source_mode,
                    source_id: Some(source_id.to_string()),
                    label: Some(
                        preset
                            .map(|p| format!("USER · {}", p.name))
                            .unwrap_or(meta.label),
                    ),
                    detail: Some("Created from a user preset shortcut.".to_string()),
                    preset_name: preset.map(|p| p.name.clone()),
                    ..SceneOrigin::default()
                };
                (dname, origin)
            }
            _ => (
                "Scene".to_string(),
                SceneOrigin {
                    origin_type: source_mode,
                    source_id: Some(source_id.to_string()),
                    ..SceneOrigin::default()
                },
            ),
        };

        if let Some((sid, sname)) = captured_from_surface {
            origin.captured_from_surface_id = Some(sid);
            origin.captured_from_surface_name = Some(sname);
        }

        Some(SceneRecord {
            id: scene_id,
            name: name.unwrap_or(default_name),
            state: scene_state,
            origin: Some(origin),
        })
    }

    pub fn capture_projection_surface_as_scene(
        &mut self,
        surface_id: Option<&str>,
        name: Option<String>,
    ) -> Option<String> {
        let target_id = surface_id
            .map(|s| s.to_string())
            .or_else(|| self.projection.selected_surface_id.clone())?;
        let target = self
            .projection
            .surfaces
            .iter()
            .find(|s| s.id == target_id)?
            .clone();
        let scene_name = name.unwrap_or_else(|| format!("{} Scene", target.name));
        let record = self.create_scene_record_from_source(
            target.source_mode,
            &target.source_id,
            Some(scene_name),
            Some((target.id.clone(), target.name.clone())),
        )?;
        let scene_id = record.id.clone();
        self.scenes.push(record);
        self.projection.selected_surface_id = Some(target_id.clone());
        for s in &mut self.projection.surfaces {
            if s.id == target_id {
                s.source_mode = SurfaceSourceMode::Scene;
                s.source_id = scene_id.clone();
            }
        }
        Some(scene_id)
    }

    pub fn start_projection_surface_scene_edit(
        &mut self,
        surface_id: Option<&str>,
        name: Option<String>,
    ) -> Option<String> {
        let target_id = surface_id
            .map(|s| s.to_string())
            .or_else(|| self.projection.selected_surface_id.clone())?;
        let target = self
            .projection
            .surfaces
            .iter()
            .find(|s| s.id == target_id)?
            .clone();
        let scene_name = name.unwrap_or_else(|| format!("{} Scene", target.name));
        let record = self.create_scene_record_from_source(
            target.source_mode,
            &target.source_id,
            Some(scene_name),
            Some((target.id.clone(), target.name.clone())),
        )?;
        let scene_id = record.id.clone();
        let draft_state = record.state.clone();
        let original_live = self
            .scene_editor
            .original_live_state
            .clone()
            .unwrap_or_else(|| self.live_scene_snapshot());

        self.scenes.push(record);
        self.projection.selected_surface_id = Some(target_id.clone());
        for s in &mut self.projection.surfaces {
            if s.id == target_id {
                s.source_mode = SurfaceSourceMode::Scene;
                s.source_id = scene_id.clone();
            }
        }
        self.scene_editor = SceneEditorState {
            active_scene_id: Some(scene_id.clone()),
            original_live_state: Some(original_live),
            mode: Some(SceneEditorMode::Surface),
            source_surface_id: Some(target_id),
            source_surface_name: Some(target.name),
            has_local_edits: false,
            draft_state: Some(draft_state),
        };
        Some(scene_id)
    }

    /// Starts authoring a surface's scene; if the scene is shared across multiple surfaces
    /// (or `fork_shared == true`), forks a private copy first so other surfaces stay untouched.
    pub fn author_projection_surface_scene(
        &mut self,
        surface_id: Option<&str>,
        fork_shared: bool,
        name: Option<String>,
    ) -> Option<String> {
        let target_id = surface_id
            .map(|s| s.to_string())
            .or_else(|| self.projection.selected_surface_id.clone())?;
        let target = self
            .projection
            .surfaces
            .iter()
            .find(|s| s.id == target_id)?
            .clone();
        let original_live = self
            .scene_editor
            .original_live_state
            .clone()
            .unwrap_or_else(|| self.live_scene_snapshot());

        if target.source_mode == SurfaceSourceMode::Scene && !target.source_id.is_empty() {
            let source_scene = self
                .scenes
                .iter()
                .find(|s| s.id == target.source_id)?
                .clone();
            let usage = self.count_scene_surface_usage(&source_scene.id);
            if usage <= 1 && !fork_shared {
                self.scene_editor = SceneEditorState {
                    active_scene_id: Some(source_scene.id.clone()),
                    original_live_state: Some(original_live),
                    mode: Some(SceneEditorMode::Surface),
                    source_surface_id: Some(target_id),
                    source_surface_name: Some(target.name),
                    has_local_edits: false,
                    draft_state: Some(source_scene.state),
                };
                return Some(source_scene.id);
            }

            let next_id = format!("scene-{}", next_unique_suffix());
            let forked = SceneRecord {
                id: next_id.clone(),
                name: name.unwrap_or_else(|| format!("{} {}", source_scene.name, target.name)),
                state: source_scene.state.clone(),
                origin: Some(SceneOrigin {
                    origin_type: SurfaceSourceMode::Scene,
                    source_id: Some(source_scene.id.clone()),
                    label: Some(format!("SCENE · {}", source_scene.name)),
                    detail: Some("Forked for surface-specific authoring.".to_string()),
                    source_scene_name: Some(source_scene.name),
                    forked_for_surface_id: Some(target.id.clone()),
                    forked_for_surface_name: Some(target.name.clone()),
                    ..SceneOrigin::default()
                }),
            };
            self.scenes.push(forked);
            self.projection.selected_surface_id = Some(target_id.clone());
            for s in &mut self.projection.surfaces {
                if s.id == target_id {
                    s.source_mode = SurfaceSourceMode::Scene;
                    s.source_id = next_id.clone();
                }
            }
            self.scene_editor = SceneEditorState {
                active_scene_id: Some(next_id.clone()),
                original_live_state: Some(original_live),
                mode: Some(SceneEditorMode::Surface),
                source_surface_id: Some(target_id),
                source_surface_name: Some(target.name),
                has_local_edits: false,
                draft_state: Some(source_scene.state),
            };
            return Some(next_id);
        }

        self.start_projection_surface_scene_edit(Some(&target_id), name)
    }

    /// Convenience alias for `author_projection_surface_scene(..., true, ...)`.
    pub fn fork_scene_for_surface(
        &mut self,
        surface_id: Option<&str>,
        name: Option<String>,
    ) -> Option<String> {
        self.author_projection_surface_scene(surface_id, true, name)
    }

    pub fn duplicate_scene(
        &mut self,
        scene_id: &str,
        surface_id: Option<&str>,
        assign_surface: bool,
        name: Option<String>,
    ) -> Option<String> {
        let source_scene = self.scenes.iter().find(|s| s.id == scene_id)?.clone();
        let next_id = format!("scene-{}", next_unique_suffix());
        let target_surface_id = surface_id
            .map(|s| s.to_string())
            .or_else(|| self.projection.selected_surface_id.clone());

        let next_scene = SceneRecord {
            id: next_id.clone(),
            name: name.unwrap_or_else(|| format!("{} Copy", source_scene.name)),
            state: source_scene.state,
            origin: Some(SceneOrigin {
                origin_type: SurfaceSourceMode::Scene,
                source_id: Some(source_scene.id),
                label: Some(format!("SCENE · {}", source_scene.name)),
                detail: Some("Forked from another reusable scene.".to_string()),
                source_scene_name: Some(source_scene.name),
                ..SceneOrigin::default()
            }),
        };
        self.scenes.push(next_scene);

        if assign_surface && let Some(sid) = target_surface_id {
            self.projection.selected_surface_id = Some(sid.clone());
            for s in &mut self.projection.surfaces {
                if s.id == sid {
                    s.source_mode = SurfaceSourceMode::Scene;
                    s.source_id = next_id.clone();
                }
            }
        }
        Some(next_id)
    }

    pub fn update_scene_name(&mut self, id: &str, name: impl Into<String>) {
        let new_name = name.into();
        for scene in &mut self.scenes {
            if scene.id == id {
                scene.name = new_name.clone();
            }
        }
    }

    pub fn capture_scene_state(&mut self, id: &str) {
        let effective = self.effective_authored_scene_state();
        for scene in &mut self.scenes {
            if scene.id == id {
                scene.state = effective.clone();
            }
        }
        if self.scene_editor.active_scene_id.as_deref() == Some(id) {
            self.scene_editor.has_local_edits = false;
            self.scene_editor.draft_state = Some(effective);
        }
    }

    pub fn load_scene_to_live(&mut self, id: &str) -> bool {
        let scene = self.scenes.iter().find(|s| s.id == id);
        let Some(scene_state) = get_draft_aware_scene_state(
            scene,
            self.active_authored_scene_id(),
            self.active_authored_scene_draft_state(),
        )
        .cloned() else {
            return false;
        };
        let lock = self.ui.lock_geometry;
        if !lock {
            self.transforms = scene_state.transforms;
            self.symmetry = scene_state.symmetry;
            self.warp = scene_state.warp;
            self.tiling = scene_state.tiling;
        }
        self.movers = if lock {
            self.movers.with_locked_geometry(&scene_state.movers)
        } else {
            scene_state.movers
        };
        self.displacement = scene_state.displacement;
        self.color = scene_state.color;
        self.effects = scene_state.effects;
        self.generator = scene_state.generator;
        self.media = scene_state.media;
        self.active_media_id = scene_state
            .active_media_id
            .or_else(|| self.media.as_ref().map(|m| m.id.clone()));
        true
    }

    pub fn start_scene_edit(&mut self, id: &str) -> bool {
        let scene = self.scenes.iter().find(|s| s.id == id);
        let Some(scene_state) = get_draft_aware_scene_state(
            scene,
            self.active_authored_scene_id(),
            self.active_authored_scene_draft_state(),
        )
        .cloned() else {
            return false;
        };
        let original_live = self
            .scene_editor
            .original_live_state
            .clone()
            .unwrap_or_else(|| self.live_scene_snapshot());
        self.scene_editor = SceneEditorState {
            active_scene_id: Some(id.to_string()),
            original_live_state: Some(original_live),
            mode: Some(SceneEditorMode::Library),
            source_surface_id: None,
            source_surface_name: None,
            has_local_edits: false,
            draft_state: Some(scene_state),
        };
        true
    }

    /// Exits scene authoring mode.
    /// - `restore_live == true` ("DONE EDITING"): restores `original_live_state` to live (draft edits stay saved in `scenes`).
    /// - `restore_live == false` ("USE ON MAIN"): applies the authored draft to live state.
    pub fn stop_scene_edit(&mut self, restore_live: bool) -> bool {
        if self.scene_editor.active_scene_id.is_none() {
            return false;
        }
        let target_state = if restore_live {
            self.scene_editor
                .original_live_state
                .clone()
                .unwrap_or_else(|| self.effective_authored_scene_state())
        } else {
            self.effective_authored_scene_state()
        };
        let lock = self.ui.lock_geometry;
        if !lock {
            self.transforms = target_state.transforms;
            self.symmetry = target_state.symmetry;
            self.warp = target_state.warp;
            self.tiling = target_state.tiling;
        }
        self.movers = if lock {
            self.movers.with_locked_geometry(&target_state.movers)
        } else {
            target_state.movers
        };
        self.displacement = target_state.displacement;
        self.color = target_state.color;
        self.effects = target_state.effects;
        self.generator = target_state.generator;
        self.media = target_state.media;
        self.active_media_id = target_state
            .active_media_id
            .or_else(|| self.media.as_ref().map(|m| m.id.clone()));
        self.scene_editor = SceneEditorState::default();
        true
    }

    /// Deletes a shape look as one step of undo.
    pub fn delete_scene(&mut self, id: &str) {
        if let Some(step) = self.take_shape_look(id) {
            self.history.push_explicit(step, UndoHistory::now_ms());
        }
    }

    /// Deletes a shape look and returns the step that brings it back.
    fn take_shape_look(&mut self, id: &str) -> Option<UndoStep> {
        let index = self.scenes.iter().position(|s| s.id == id)?;
        let look = Box::new(self.scenes.remove(index));
        let mut shapes = Vec::new();
        if self.scene_editor.active_scene_id.as_deref() == Some(id) {
            self.scene_editor = SceneEditorState::default();
        }
        for surface in &mut self.projection.surfaces {
            if surface.source_mode == SurfaceSourceMode::Scene && surface.source_id == id {
                surface.source_mode = SurfaceSourceMode::Live;
                surface.source_id = "live".to_string();
                shapes.push(surface.id.clone());
            }
        }
        Some(UndoStep::RestoreShapeLook {
            index,
            look,
            shapes,
        })
    }

    /// Puts a saved look on a shape, as a shape look with the same name. Shapes that show the same
    /// saved look share it.
    pub fn put_saved_look_on_shape(&mut self, look_id: &str, surface_id: &str) -> bool {
        let Some(look) = self.snapshots.iter().find(|look| look.id == look_id) else {
            return false;
        };
        let state = look.to_scene_snapshot();
        let is_same = |scene: &&SceneRecord| {
            let from = scene.origin.as_ref().and_then(|o| o.source_id.as_deref());
            from == Some(look_id) && scene.state == state
        };
        let scene_id = if let Some(scene) = self.scenes.iter().find(is_same) {
            scene.id.clone()
        } else {
            let id = format!("scene-{}", next_unique_suffix());
            self.scenes.push(SceneRecord {
                id: id.clone(),
                name: look.name.clone(),
                state,
                origin: Some(SceneOrigin {
                    origin_type: SurfaceSourceMode::Scene,
                    source_id: Some(look_id.to_string()),
                    label: Some(look.name.clone()),
                    detail: Some("Created from a saved look.".to_string()),
                    ..SceneOrigin::default()
                }),
            });
            id
        };
        self.assign_scene_to_surface(&scene_id, Some(surface_id))
    }

    pub fn assign_scene_to_surface(&mut self, scene_id: &str, surface_id: Option<&str>) -> bool {
        if !self.scenes.iter().any(|s| s.id == scene_id) {
            return false;
        }
        let Some(target_id) = surface_id
            .map(|s| s.to_string())
            .or_else(|| self.projection.selected_surface_id.clone())
        else {
            return false;
        };
        self.projection.selected_surface_id = Some(target_id.clone());
        for s in &mut self.projection.surfaces {
            if s.id == target_id {
                s.source_mode = SurfaceSourceMode::Scene;
                s.source_id = scene_id.to_string();
            }
        }
        true
    }

    /// Assigns a source to a surface; `Media`, `Builtin`, and `User` act as scene-creation
    /// shortcuts (creating a reusable `SceneRecord` and binding the surface to it).
    pub fn assign_projection_surface_source(
        &mut self,
        surface_id: Option<&str>,
        source_mode: SurfaceSourceMode,
        source_id: &str,
        scene_name: Option<String>,
    ) -> bool {
        let Some(target_id) = surface_id
            .map(|s| s.to_string())
            .or_else(|| self.projection.selected_surface_id.clone())
        else {
            return false;
        };

        match source_mode {
            SurfaceSourceMode::Live => {
                self.projection.selected_surface_id = Some(target_id.clone());
                for s in &mut self.projection.surfaces {
                    if s.id == target_id {
                        s.source_mode = SurfaceSourceMode::Live;
                        s.source_id = "live".to_string();
                    }
                }
                true
            }
            SurfaceSourceMode::Scene => self.assign_scene_to_surface(source_id, Some(&target_id)),
            SurfaceSourceMode::Media | SurfaceSourceMode::Builtin | SurfaceSourceMode::User => {
                let Some(record) =
                    self.create_scene_record_from_source(source_mode, source_id, scene_name, None)
                else {
                    return false;
                };
                // Choosing the same look again uses the copy that is there, if nobody changed it.
                // A look that is open for editing is about to change.
                let from = |scene: &SceneRecord| {
                    (scene.origin.as_ref()).map(|o| (o.origin_type, o.source_id.clone()))
                };
                let same = (self.scenes.iter()).find(|scene| {
                    from(scene) == from(&record)
                        && scene.name == record.name
                        && scene.state == record.state
                        && self.active_authored_scene_id() != Some(&scene.id)
                });
                let new_scene_id = if let Some(scene) = same {
                    scene.id.clone()
                } else {
                    let id = record.id.clone();
                    self.scenes.push(record);
                    id
                };
                self.projection.selected_surface_id = Some(target_id.clone());
                for s in &mut self.projection.surfaces {
                    if s.id == target_id {
                        s.source_mode = SurfaceSourceMode::Scene;
                        s.source_id = new_scene_id.clone();
                    }
                }
                true
            }
        }
    }

    // ------------------------------------------------------------------------
    // Projection Calibration, Surfaces & Profiles
    // ------------------------------------------------------------------------

    pub fn set_projection_calibrating(&mut self, calibrating: bool) {
        self.projection.calibrating = calibrating;
    }

    /// Where the picture sits in a viewport before line up.
    pub fn output_rect(&self, viewport_width: f64, viewport_height: f64) -> OutputRect {
        get_output_rect(
            viewport_width,
            viewport_height,
            f64::from(self.canvas.width),
            f64::from(self.canvas.height),
            &self.canvas.aspect,
        )
    }

    /// Where the corners of the picture are on an output of `size` after line up, from 0 to 1
    /// across the whole output.
    pub fn corners_on_output(&self, size: [u32; 2]) -> [Point2D; 4] {
        let [w, h] = size.map(|v| f64::from(v.max(1)));
        get_projection_target_points(self.projection.corners.as_ref(), self.output_rect(w, h))
            .map(|p| Point2D::new(p.x / w, p.y / h))
    }

    /// Puts one line up corner at a pixel of the viewport and leaves the others alone.
    pub fn drag_projection_corner(&mut self, index: usize, to: Point2D, viewport: [f64; 2]) {
        let [w, h] = viewport;
        let to = Point2D::new(to.x.clamp(0.0, w), to.y.clamp(0.0, h));
        let corner = point_in_rect(to, self.output_rect(w, h));
        self.projection
            .corners
            .get_or_insert_with(default_unit_quad)[index.min(3)] = corner;
    }

    /// Moves the selected line up corner by pixels of the viewport. It stops at the edge, but one
    /// that is already out of view stays where it is until it is moved back.
    /// Nudges that follow each other are one step of undo.
    pub fn nudge_projection_corner(&mut self, dx: f64, dy: f64, viewport: [f64; 2]) {
        let [w, h] = viewport;
        let rect = self.output_rect(w, h);
        let before = self.capture_shapes();
        let index = self.projection.selected_corner.min(3);
        let corner = &mut self
            .projection
            .corners
            .get_or_insert_with(default_unit_quad)[index];
        let nudge = |at: &mut f64, by: f64, start: f64, size: f64, end: f64| {
            let size = size.max(1.0);
            let (low, high) = (-start / size, (end - start) / size);
            *at = (*at + by / size).clamp(low.min(*at), high.max(*at));
        };
        nudge(&mut corner.x, dx, rect.left, rect.width, w);
        nudge(&mut corner.y, dy, rect.top, rect.height, h);
        self.record_nudge(before, format!("line up {index}"));
    }

    /// Moves the selected corner of the selected shape by pixels of the viewport. Nudges that
    /// follow each other are one step of undo.
    pub fn nudge_projection_surface(&mut self, dx: f64, dy: f64, viewport: [f64; 2]) -> bool {
        let rect = self.output_rect(viewport[0], viewport[1]);
        let before = self.capture_shapes();
        let index = self.projection.selected_corner.min(3);
        let surfaces = &mut self.projection.surfaces;
        let surface = match &self.projection.selected_surface_id {
            Some(id) => surfaces.iter_mut().find(|s| s.id == *id),
            None => surfaces.first_mut(),
        };
        let Some(surface) = surface else {
            return false;
        };
        surface.points[index].x += dx / rect.width.max(1.0);
        surface.points[index].y += dy / rect.height.max(1.0);
        let corner = format!("{} {index}", surface.id);
        self.record_nudge(before, corner);
        true
    }

    pub fn set_projection_corners(&mut self, corners: Option<[Point2D; 4]>) {
        self.projection.corners = corners;
    }

    pub fn add_projection_surface(&mut self, name: Option<String>) -> String {
        let next_id = format!("surface-{}", next_unique_suffix());
        let next_index = self.projection.surfaces.len() + 1;
        let inset = NEW_SURFACE_INSET + ((next_index - 1) % 5) as f64 * 0.04;
        let far = inset + (1.0 - 2.0 * NEW_SURFACE_INSET);

        let surface = ProjectionSurface {
            id: next_id.clone(),
            name: name.unwrap_or_else(|| format!("Shape {next_index}")),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Screen,
            pulse: SurfacePulse::Off,
            source_mode: SurfaceSourceMode::Live,
            source_id: "live".to_string(),
            points: [
                Point2D::new(inset, inset),
                Point2D::new(far, inset),
                Point2D::new(far, far),
                Point2D::new(inset, far),
            ],
            mask_points: default_unit_mask(),
            mask: None,
        };

        self.projection.calibrating = false;
        self.projection.editing_surfaces = true;
        self.projection.surface_edit_mode = SurfaceEditMode::Warp;
        self.projection.selected_mask_point = 0;
        self.projection.selected_surface_id = Some(next_id.clone());
        self.projection.surfaces.push(surface);
        next_id
    }

    pub fn update_projection_surface(
        &mut self,
        id: &str,
        update: impl FnOnce(&mut ProjectionSurface),
    ) -> bool {
        if let Some(surface) = self.projection.surfaces.iter_mut().find(|s| s.id == id) {
            update(surface);
            true
        } else {
            false
        }
    }

    pub fn set_projection_surface_points(&mut self, id: &str, points: [Point2D; 4]) -> bool {
        self.update_projection_surface(id, |s| s.points = points)
    }

    pub fn duplicate_projection_surface(&mut self, id: &str) -> Option<String> {
        let source = self
            .projection
            .surfaces
            .iter()
            .find(|s| s.id == id)?
            .clone();
        let next_id = format!("surface-{}", next_unique_suffix());
        let max_x = source
            .points
            .iter()
            .map(|p| p.x)
            .fold(f64::NEG_INFINITY, f64::max);
        let max_y = source
            .points
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let dx = if max_x + DUPLICATE_OFFSET <= 1.0 {
            DUPLICATE_OFFSET
        } else {
            -DUPLICATE_OFFSET
        };
        let dy = if max_y + DUPLICATE_OFFSET <= 1.0 {
            DUPLICATE_OFFSET
        } else {
            -DUPLICATE_OFFSET
        };

        let mut duplicated = source;
        duplicated.id = next_id.clone();
        duplicated.name = format!("{} Copy", duplicated.name);
        for p in &mut duplicated.points {
            p.x += dx;
            p.y += dy;
        }

        self.projection.selected_surface_id = Some(next_id.clone());
        self.projection.surfaces.push(duplicated);
        Some(next_id)
    }

    pub fn remove_projection_surface(&mut self, id: &str) {
        self.projection.surfaces.retain(|s| s.id != id);
        self.projection.selected_surface_id =
            self.projection.surfaces.first().map(|s| s.id.clone());
    }

    pub fn set_projection_surface_mask_points(
        &mut self,
        id: &str,
        mask_points: Vec<Point2D>,
    ) -> bool {
        self.update_projection_surface(id, |s| s.mask_points = mask_points)
    }

    pub fn add_projection_surface_mask_point(
        &mut self,
        id: &str,
        insert_after_index: usize,
    ) -> bool {
        let Some(surface) = self.projection.surfaces.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        let len = surface.mask_points.len();
        if len < 2 {
            return false;
        }
        // The point may have been chosen on a shape with more of them.
        let insert_after_index = insert_after_index.min(len - 1);
        let next_index = (insert_after_index + 1) % len;
        let p0 = surface.mask_points[insert_after_index];
        let p1 = surface.mask_points[next_index];
        let midpoint = Point2D::new((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);
        surface.mask_points.insert(insert_after_index + 1, midpoint);
        self.projection.selected_mask_point = insert_after_index + 1;
        true
    }

    pub fn remove_projection_surface_mask_point(&mut self, id: &str, point_index: usize) -> bool {
        let Some(surface) = self.projection.surfaces.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        if surface.mask_points.len() <= 3 {
            return false;
        }
        let point_index = point_index.min(surface.mask_points.len() - 1);
        surface.mask_points.remove(point_index);
        let max_idx = surface.mask_points.len().saturating_sub(1);
        self.projection.selected_mask_point = self.projection.selected_mask_point.min(max_idx);
        true
    }

    pub fn reset_projection_surface_mask(&mut self, id: &str) -> bool {
        self.projection.selected_mask_point = 0;
        self.update_projection_surface(id, |s| s.mask_points = default_unit_mask())
    }

    pub fn reset_projection(&mut self) {
        self.projection.corners = None;
        self.projection.selected_corner = 0;
        self.projection.selected_mask_point = 0;
        self.projection.selected_surface_id =
            self.projection.surfaces.first().map(|s| s.id.clone());
    }

    pub fn save_projection_profile(&mut self, name: impl Into<String>) -> Option<String> {
        let corners = self.projection.corners?;
        let id = next_unique_suffix().to_string();
        let profile = ProjectionProfile {
            id: id.clone(),
            name: name.into(),
            corners,
            pattern_mode: self.projection.pattern_mode,
            pattern_type: self.projection.pattern_type,
        };
        self.projection.profiles.push(profile);
        Some(id)
    }

    pub fn apply_projection_profile(&mut self, id: &str) -> bool {
        let Some(profile) = self
            .projection
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
        else {
            return false;
        };
        self.projection.corners = Some(profile.corners);
        self.projection.pattern_mode = profile.pattern_mode;
        self.projection.pattern_type = profile.pattern_type;
        self.projection.selected_corner = 0;
        true
    }

    pub fn delete_projection_profile(&mut self, id: &str) {
        self.projection.profiles.retain(|p| p.id != id);
    }

    /// Sends every shape that shows back to the main visual, and also hidden ones whose look is gone.
    pub fn set_projection_surfaces_live(&mut self) {
        for surface in &mut self.projection.surfaces {
            if surface.visible {
                surface.source_mode = SurfaceSourceMode::Live;
                surface.source_id = "live".to_string();
            }
        }
        self.reset_invalid_projection_surface_sources(None);
    }

    pub fn reset_invalid_projection_surface_sources(&mut self, surface_ids: Option<&[String]>) {
        let invalid_ids: Vec<String> = {
            let ctx = self.source_context();
            self.projection
                .surfaces
                .iter()
                .filter(|surface| {
                    let in_scope = match surface_ids {
                        Some(ids) if !ids.is_empty() => ids.iter().any(|id| id == &surface.id),
                        _ => true,
                    };
                    in_scope && !get_projection_surface_source_meta(surface, &ctx).is_valid
                })
                .map(|s| s.id.clone())
                .collect()
        };

        for surface in &mut self.projection.surfaces {
            if invalid_ids.iter().any(|id| id == &surface.id) {
                surface.source_mode = SurfaceSourceMode::Live;
                surface.source_id = "live".to_string();
            }
        }
    }
}
