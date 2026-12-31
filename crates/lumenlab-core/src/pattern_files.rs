//! Patterns that come from a file, so that one can be added without a new version of the app.
//!
//! A `.lumenpattern` file is one text file: a comment at the top with what the pattern is called
//! and which faders it has, as JSON, and below it the shader. This file reads the comment and keeps
//! the list of patterns that the app knows. `file_pattern.rs` in `lumenlab-gpu` draws them.
//!
//! The list is one for the whole process, because a [`GeneratorType`](crate::GeneratorType) is
//! asked for its name and faders in many places that have nothing else at hand. A pattern in it is
//! never freed, which costs a few kilobytes for every file that is added or changed.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::help_text::HelpEntry;
use crate::state::{GeneratorState, GeneratorType, SceneStateSnapshot};

/// What the name of a pattern file ends with.
pub const PATTERN_FILE_ENDING: &str = "lumenpattern";
/// The newest kind of pattern file that this version reads.
pub const PATTERN_FILE_FORMAT: u32 = 1;
/// Most faders of its own that a pattern can have.
pub const OWN_FADERS: usize = 16;
/// The largest pattern file. The longest pattern of the app is a third of it.
pub const PATTERN_FILE_MOST_BYTES: usize = 256 * 1024;

const MOST_CELLS: u32 = 1080;
const MOST_STEPS_PER_SEC: u32 = 120;
const MOST_SETTLE: u32 = 2000;
const MOST_LOOKS: usize = 16;
const NAME_LENGTH: usize = 30;
const HELP_LENGTH: usize = 240;

/// The settings that hold the faders of a file, in order.
pub const OWN_PARAMS: [&str; OWN_FADERS] = [
    "own1", "own2", "own3", "own4", "own5", "own6", "own7", "own8", "own9", "own10", "own11",
    "own12", "own13", "own14", "own15", "own16",
];

const OWN_PATHS: [&str; OWN_FADERS] = [
    "generator.own1",
    "generator.own2",
    "generator.own3",
    "generator.own4",
    "generator.own5",
    "generator.own6",
    "generator.own7",
    "generator.own8",
    "generator.own9",
    "generator.own10",
    "generator.own11",
    "generator.own12",
    "generator.own13",
    "generator.own14",
    "generator.own15",
    "generator.own16",
];

/// Which of the faders of a file `generator.param` is, from 0.
pub fn own_fader(param: &str) -> Option<usize> {
    OWN_PARAMS.iter().position(|own| *own == param)
}

/// What tells a pattern apart from all others. It stays the same when the pattern gets a new name
/// or version, so that looks find it again. Written as 16 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PatternId(pub u64);

impl fmt::Display for PatternId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl fmt::Debug for PatternId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PatternId({self})")
    }
}

impl FromStr for PatternId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        (text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u64::from_str_radix(text, 16).ok())
            .flatten()
            .filter(|id| *id != 0)
            .map(Self)
            .ok_or_else(|| "The id has to be 16 random digits from 0 to 9 and a to f".into())
    }
}

impl Serialize for PatternId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PatternId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A picture that the pattern keeps from step to step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct PatternMemory {
    /// How many cells it is high. It is 16:9.
    pub cells: u32,
    /// Steps in a second of the pattern clock.
    pub steps: u32,
    /// Steps before it is shown for the first time.
    pub settle: u32,
}

impl Default for PatternMemory {
    fn default() -> Self {
        Self {
            cells: 270,
            steps: 60,
            settle: 600,
        }
    }
}

/// A look that comes with the pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternLook {
    pub name: &'static str,
    pub state: SceneStateSnapshot,
}

/// A pattern from a file, or what is known of one whose file is missing.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePattern {
    pub id: PatternId,
    pub name: &'static str,
    /// Of the pattern, for whoever made it.
    pub version: u32,
    pub author: String,
    /// The whole text of the file, which is also its shader. `None` if the file is missing.
    pub source: Option<&'static str>,
    pub memory: Option<PatternMemory>,
    pub hears_music: bool,
    /// Where its faders are when the pattern is picked.
    pub defaults: [f64; OWN_FADERS],
    pub looks: Vec<PatternLook>,
    /// The names and hover help of its own faders, in order.
    faders: Vec<HelpEntry>,
    /// The same for Detail, if the file says what that does.
    detail: Option<HelpEntry>,
}

/// The comment at the top of the file.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Header {
    lumen_pattern: u32,
    id: PatternId,
    name: String,
    #[serde(default = "first")]
    version: u32,
    #[serde(default)]
    author: String,
    /// For whoever reads the file.
    #[serde(default, rename = "license")]
    _license: String,
    detail: Option<Fader>,
    #[serde(default)]
    faders: Vec<Fader>,
    memory: Option<PatternMemory>,
    #[serde(default)]
    looks: Vec<HeaderLook>,
}

fn first() -> u32 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fader {
    name: String,
    #[serde(default)]
    help: String,
    #[serde(default = "middle")]
    default: f64,
}

fn middle() -> f64 {
    50.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeaderLook {
    name: String,
    #[serde(default)]
    state: serde_json::Value,
}

impl HeaderLook {
    /// Faders that the look leaves out are where the file puts them.
    fn settings(mut self, defaults: &[f64; OWN_FADERS]) -> Result<SceneStateSnapshot, String> {
        if self.state.is_null() {
            self.state = serde_json::json!({});
        }
        let given = (self.state.pointer("/generator/own"))
            .and_then(|own| own.as_array())
            .map_or(0, Vec::len);
        let mut state: SceneStateSnapshot = serde_json::from_value(self.state)
            .map_err(|err| format!("The look {} is wrong: {err}", self.name.trim()))?;
        for (own, default) in (state.generator.own.iter_mut().zip(defaults)).skip(given) {
            *own = *default;
        }
        Ok(state)
    }
}

/// Checks a text of the file and keeps it for good.
fn kept(what: &str, text: &str, most: usize) -> Result<&'static str, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if text.chars().count() > most {
        return Err(format!("{what} is longer than {most} letters"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("{what} has to be one line"));
    }
    Ok(Box::leak(text.to_string().into_boxed_str()))
}

fn help(id: &'static str, fader: &Fader) -> Result<HelpEntry, String> {
    let name = kept("The name of a fader", &fader.name, NAME_LENGTH)?;
    let tip = if fader.help.trim().is_empty() {
        "A fader of this pattern."
    } else {
        kept(
            &format!("The help of the fader {name}"),
            &fader.help,
            HELP_LENGTH,
        )?
    };
    Ok(HelpEntry { id, name, tip })
}

impl FilePattern {
    /// Reads a pattern file. What is wrong with it comes back in plain words. Whether its shader
    /// works is not known yet, as only the graphics card can tell.
    pub fn read(text: &str) -> Result<Self, String> {
        if text.len() > PATTERN_FILE_MOST_BYTES {
            return Err(format!(
                "The file is larger than {} KB",
                PATTERN_FILE_MOST_BYTES / 1024
            ));
        }
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let (header, code) = split(text)?;
        // Told first, as a newer file can have fields that this version does not know.
        let format = header.get("lumenPattern").and_then(|v| v.as_u64());
        if format.is_some_and(|format| format > u64::from(PATTERN_FILE_FORMAT)) {
            return Err("The file is made for a newer version of Lumen Lab".into());
        }
        let header: Header = serde_json::from_value(header)
            .map_err(|err| format!("The comment at the top of the file is wrong: {err}"))?;
        if header.lumen_pattern != PATTERN_FILE_FORMAT {
            return Err("lumenPattern has to be 1".into());
        }

        let words = check_code(code, header.memory.is_some())?;
        if header.faders.len() > OWN_FADERS {
            return Err(format!("A pattern can have {OWN_FADERS} faders at most"));
        }
        if let Some(memory) = header.memory {
            let within = |name: &str, value: u32, least: u32, most: u32| {
                ((least..=most).contains(&value))
                    .then_some(())
                    .ok_or_else(|| format!("memory: {name} has to be from {least} to {most}"))
            };
            within("cells", memory.cells, 9, MOST_CELLS)?;
            within("steps", memory.steps, 1, MOST_STEPS_PER_SEC)?;
            within("settle", memory.settle, 0, MOST_SETTLE)?;
        }
        let mut defaults = [50.0; OWN_FADERS];
        for (default, fader) in defaults.iter_mut().zip(&header.faders) {
            if !(0.0..=100.0).contains(&fader.default) {
                return Err(format!(
                    "The default of the fader {} has to be from 0 to 100",
                    fader.name.trim()
                ));
            }
            *default = fader.default;
        }
        if header.looks.len() > MOST_LOOKS {
            return Err(format!("A file can have {MOST_LOOKS} looks at most"));
        }
        let looks = (header.looks.into_iter())
            .map(|look| {
                let name = kept("The name of a look", &look.name, crate::LOOK_NAME_LENGTH)?;
                let mut state = look.settings(&defaults)?;
                state.generator.generator_type = GeneratorType::File(header.id);
                state.media = None;
                state.active_media_id = None;
                Ok(PatternLook { name, state })
            })
            .collect::<Result<_, String>>()?;
        let hears = ["kick", "lows", "mids", "highs", "music"];
        Ok(Self {
            id: header.id,
            name: kept("The name", &header.name, NAME_LENGTH)?,
            version: header.version,
            author: header.author.trim().chars().take(80).collect(),
            memory: header.memory,
            hears_music: words.iter().any(|word| hears.contains(word)),
            defaults,
            looks,
            faders: (OWN_PATHS.into_iter().zip(&header.faders))
                .map(|(id, fader)| help(id, fader))
                .collect::<Result<_, _>>()?,
            detail: (header.detail.as_ref())
                .map(|detail| help("generator.param2", detail))
                .transpose()?,
            source: Some(Box::leak(text.to_string().into_boxed_str())),
        })
    }

    /// Stands in for a pattern whose file is not here, so that a look still knows its name.
    fn missing(id: PatternId, name: &'static str) -> Self {
        Self {
            id,
            name,
            version: 0,
            author: String::new(),
            source: None,
            memory: None,
            hears_music: false,
            defaults: [50.0; OWN_FADERS],
            looks: Vec::new(),
            faders: Vec::new(),
            detail: None,
        }
    }

    pub fn is_missing(&self) -> bool {
        self.source.is_none()
    }

    /// How many faders of its own it has.
    pub fn fader_count(&self) -> usize {
        self.faders.len()
    }

    /// The name and hover help of a setting that the file names itself.
    pub(crate) fn help_for(&'static self, path: &str) -> Option<&'static HelpEntry> {
        (self.detail.iter().chain(&self.faders)).find(|entry| entry.id == path)
    }

    /// Changes with every change of the file.
    pub fn content_key(&self) -> u64 {
        content_key(self.source.unwrap_or_default())
    }
}

/// FNV-1a, as the hash of the standard library may change.
pub fn content_key(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The JSON at the top, and the shader below it.
fn split(text: &str) -> Result<(serde_json::Value, &str), String> {
    let no_header = "This is not a pattern file. It has to begin with /*{ and what the pattern is";
    let json = (text.trim_start().strip_prefix("/*")).ok_or(no_header)?;
    if !json.trim_start().starts_with('{') {
        return Err(no_header.into());
    }
    // A comment in a shader ends at the first of these, and one inside another counts too.
    let (json, code) = (json.split_once("*/")).ok_or("The comment at the top has no end")?;
    if json.contains("/*") {
        return Err("The comment at the top can't have /* in it".into());
    }
    let json = serde_json::from_str(json)
        .map_err(|err| format!("The comment at the top of the file is wrong: {err}"))?;
    Ok((json, code))
}

/// The words of a shader without its comments.
fn words(code: &str) -> Vec<&str> {
    let (mut words, mut rest, mut depth) = (Vec::new(), code, 0_u32);
    while let Some(first) = rest.chars().next() {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut length = first.len_utf8();
        if rest.starts_with("/*") {
            depth += 1;
            length = 2;
        } else if depth > 0 {
            if rest.starts_with("*/") {
                depth -= 1;
                length = 2;
            }
        } else if rest.starts_with("//") {
            length = rest.find('\n').unwrap_or(rest.len());
        } else if is_word(first) {
            length = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            words.push(&rest[..length]);
        } else if !first.is_whitespace() {
            words.push(&rest[..length]);
        }
        rest = &rest[length..];
    }
    words
}

/// Whether the shader keeps to what a file may do. It gets a place and gives back a color: all that
/// connects a shader to the graphics card is written with an @, and that part is ours.
fn check_code(code: &str, remembers: bool) -> Result<Vec<&str>, String> {
    let words = words(code);
    if words.contains(&"@") {
        return Err("The shader can't use @. It only needs the function pattern".into());
    }
    let has = |name: &str| words.windows(2).any(|pair| pair == ["fn", name]);
    if !has("pattern") {
        return Err("The shader has no function pattern(p: vec2<f32>) -> vec3<f32>".into());
    }
    if remembers && !(has("seed") && has("grow")) {
        return Err("A pattern with memory needs the functions seed and grow".into());
    }
    if !remembers && has("grow") {
        return Err("The shader has a function grow, but the top does not mention memory".into());
    }
    Ok(words)
}

/// Counts the changes of the list.
static CHANGES: AtomicU64 = AtomicU64::new(0);
static PATTERNS: RwLock<BTreeMap<PatternId, &'static FilePattern>> = RwLock::new(BTreeMap::new());

/// Adds a pattern to the list, or takes the place of an older one with the same id.
pub fn add_file_pattern(pattern: FilePattern) -> &'static FilePattern {
    let pattern: &'static FilePattern = Box::leak(Box::new(pattern));
    let mut patterns = PATTERNS.write().unwrap_or_else(PoisonError::into_inner);
    patterns.insert(pattern.id, pattern);
    CHANGES.fetch_add(1, Ordering::Release);
    pattern
}

/// Takes a pattern off the list. Looks that use it still know its name.
pub fn remove_file_pattern(id: PatternId) {
    if let Some(pattern) = file_pattern(id) {
        add_file_pattern(FilePattern::missing(id, pattern.name));
    }
}

/// Remembers the name of a pattern that a look uses, if its file is not here.
fn name_missing(id: PatternId, name: &str) {
    if file_pattern(id).is_some() {
        return;
    }
    let name: String = (name.chars().filter(|c| !c.is_control()))
        .take(NAME_LENGTH)
        .collect();
    let name = if name.trim().is_empty() {
        "Unknown pattern"
    } else {
        Box::leak(name.into_boxed_str())
    };
    let mut patterns = PATTERNS.write().unwrap_or_else(PoisonError::into_inner);
    // Another thread may have added the file just now.
    (patterns.entry(id)).or_insert_with(|| Box::leak(Box::new(FilePattern::missing(id, name))));
}

pub fn file_pattern(id: PatternId) -> Option<&'static FilePattern> {
    let patterns = PATTERNS.read().unwrap_or_else(PoisonError::into_inner);
    patterns.get(&id).copied()
}

/// Another number whenever a pattern was added, changed or removed.
pub fn file_patterns_version() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

/// All patterns from files that are here, by name.
pub fn file_patterns() -> Vec<&'static FilePattern> {
    let patterns = PATTERNS.read().unwrap_or_else(PoisonError::into_inner);
    let mut here: Vec<_> = (patterns.values().copied())
        .filter(|pattern| !pattern.is_missing())
        .collect();
    here.sort_by_key(|pattern| (pattern.name.to_lowercase(), pattern.id));
    here
}

impl GeneratorType {
    /// The pattern from a file, also if that file is missing.
    pub fn file(self) -> Option<&'static FilePattern> {
        match self {
            Self::File(id) => file_pattern(id),
            _ => None,
        }
    }

    /// Whether the pattern comes from a file that is not here.
    pub fn is_missing(self) -> bool {
        matches!(self, Self::File(_)) && self.file().is_none_or(FilePattern::is_missing)
    }
}

impl GeneratorState {
    /// Changes to `pattern`. The faders of a pattern from a file go to where its maker put them, as
    /// the same places held something else before.
    pub fn choose(&mut self, pattern: GeneratorType) {
        if self.generator_type == pattern {
            return;
        }
        self.generator_type = pattern;
        if let Some(file) = pattern.file() {
            self.own = file.defaults;
        }
    }

    /// The setting `param` as it is when nothing was changed.
    pub fn default_param(&self, param: &str) -> Option<f64> {
        let at = own_fader(param)?;
        Some(self.generator_type.file().map_or(50.0, |f| f.defaults[at]))
    }
}

/// How the pattern of a look is saved. A pattern from a file is `none` with the file beside it, so
/// that versions before 2.4, which would refuse the whole project, open it without the pattern.
pub(crate) mod saved {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct Saved {
        #[serde(rename = "type", default)]
        pattern: GeneratorType,
        #[serde(
            rename = "patternFile",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        file: Option<SavedFile>,
    }

    #[derive(Serialize, Deserialize)]
    struct SavedFile {
        id: PatternId,
        #[serde(default)]
        name: String,
    }

    pub fn serialize<S: Serializer>(
        pattern: &GeneratorType,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let saved = match *pattern {
            GeneratorType::File(id) => Saved {
                pattern: GeneratorType::None,
                file: Some(SavedFile {
                    id,
                    name: pattern.name().to_string(),
                }),
            },
            pattern => Saved {
                pattern,
                file: None,
            },
        };
        saved.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<GeneratorType, D::Error> {
        let Saved { pattern, file } = Saved::deserialize(deserializer)?;
        Ok(match file {
            Some(file) if pattern == GeneratorType::None => {
                name_missing(file.id, &file.name);
                GeneratorType::File(file.id)
            }
            _ => pattern,
        })
    }
}

/// Saves the own faders. A newer version may have more of them, and older looks have none.
pub(crate) mod saved_faders {
    use super::*;

    pub fn is_default(own: &[f64; OWN_FADERS]) -> bool {
        *own == [50.0; OWN_FADERS]
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[f64; OWN_FADERS], D::Error> {
        let mut own = [50.0; OWN_FADERS];
        for (own, saved) in (own.iter_mut()).zip(Vec::<f64>::deserialize(deserializer)?) {
            *own = saved.clamp(0.0, 100.0);
        }
        Ok(own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PanelId, get_help_for, still_key};

    const CODE: &str = "fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(p, kick()); }";

    fn file(id: &str, more: &str) -> String {
        format!(
            "/*{{\"lumenPattern\": 1, \"id\": \"{id}\", \"name\": \"Test Rings\"{more}}}*/\n{CODE}"
        )
    }

    fn read(id: &str, more: &str) -> Result<FilePattern, String> {
        FilePattern::read(&file(id, more))
    }

    #[test]
    fn a_file_brings_its_own_faders_help_and_looks() {
        let pattern = read(
            "00000000000000a1",
            r#", "detail": {"name": "Sparkle", "help": "More of it."},
               "faders": [{"name": "Rings", "help": "How many.", "default": 20},
                          {"name": "Tilt", "default": 30}],
               "looks": [{"name": "Calm Rings", "state": {"generator": {"param1": 10, "own": [70]},
               "activeMediaId": "x"}}, {"name": "Plain Rings"}]"#,
        )
        .unwrap();
        let pattern = add_file_pattern(pattern);
        let kind = GeneratorType::File(pattern.id);
        assert_eq!((kind.name(), kind.hears_music()), ("Test Rings", true));
        let named = |path| get_help_for(path, kind).unwrap().name;
        assert_eq!(named("generator.own1"), "Rings");
        assert_eq!(named("generator.own2"), "Tilt");
        assert_eq!(named("generator.param2"), "Sparkle");
        assert_eq!(named("generator.param1"), "Complexity");
        let shown: Vec<_> = PanelId::Pattern.params_for(kind).map(|(_, p)| p).collect();
        assert_eq!(shown, ["param1", "param2", "param3", "own1", "own2"]);

        let mut generator = GeneratorState::default();
        generator.choose(kind);
        assert_eq!(generator.own[..3], [20.0, 30.0, 50.0]);
        assert_eq!(generator.default_param("own1"), Some(20.0));

        let look = &pattern.looks[0];
        assert_eq!(look.state.generator.generator_type, kind);
        assert_eq!(look.state.generator.own[..2], [70.0, 30.0]);
        assert_eq!(pattern.looks[1].state.generator.own, generator.own);
        assert!(!look.state.has_media());
    }

    #[test]
    fn a_look_remembers_its_pattern_and_older_versions_read_none() {
        let id = PatternId(0xb1);
        let mut look = SceneStateSnapshot::default();
        look.generator.generator_type = GeneratorType::File(id);
        look.generator.own[2] = 12.0;
        // Another process has the file, this one does not.
        let mut saved = serde_json::to_value(&look).unwrap();
        saved["generator"]["patternFile"]["name"] = "Lost Rings".into();
        assert_eq!(saved["generator"]["type"], "none");

        let opened: SceneStateSnapshot = serde_json::from_value(saved).unwrap();
        assert_eq!(opened, look);
        let kind = opened.generator.generator_type;
        assert!(kind.is_missing());
        assert_eq!(kind.name(), "Lost Rings");
        let before = still_key(&opened);

        add_file_pattern(read("00000000000000b1", "").unwrap());
        assert!(!kind.is_missing());
        assert_eq!(kind.name(), "Test Rings");
        assert_ne!(
            still_key(&opened),
            before,
            "its picture has to be made anew"
        );

        remove_file_pattern(id);
        assert!(kind.is_missing());
        assert_eq!(kind.name(), "Test Rings");
    }

    #[test]
    fn looks_without_a_file_are_saved_as_before() {
        let saved = serde_json::to_value(GeneratorState::default()).unwrap();
        let saved = saved.as_object().unwrap();
        assert!(!saved.contains_key("own") && !saved.contains_key("patternFile"));
        assert_eq!(saved["type"], "none");
        // A pattern of the app wins over a file that is still written there.
        let both = r#"{"type": "plasma", "patternFile": {"id": "00000000000000c1"}, "own": [1]}"#;
        let opened: GeneratorState = serde_json::from_str(both).unwrap();
        assert_eq!(opened.generator_type, GeneratorType::Plasma);
    }

    #[test]
    fn a_wrong_file_says_what_is_wrong() {
        let wrong = |text: &str| FilePattern::read(text).unwrap_err();
        assert!(wrong(CODE).contains("not a pattern file"));
        assert!(wrong("/*{").contains("no end"));
        let id = "00000000000000d1";
        assert!(read("123", "").unwrap_err().contains("16 random digits"));
        assert!(read(id, r#", "fader": []"#).unwrap_err().contains("fader"));
        let newer =
            file(id, r#", "sound": 1"#).replace("\"lumenPattern\": 1", "\"lumenPattern\": 2");
        assert!(wrong(&newer).contains("newer version"));
        assert!(wrong(&"x".repeat(PATTERN_FILE_MOST_BYTES + 1)).contains("256 KB"));
        let own = r#", "faders": [{"name": "A", "default": 101}]"#;
        assert!(read(id, own).unwrap_err().contains("from 0 to 100"));
        let huge = r#", "memory": {"cells": 100000}"#;
        let huge = file(id, huge) + "fn seed() {} fn grow() {}";
        assert!(wrong(&huge).contains("cells has to be"));
        let memory = r#", "memory": {}"#;
        assert!(read(id, memory).unwrap_err().contains("seed and grow"));
    }

    #[test]
    fn a_shader_only_gets_a_place_and_gives_a_color() {
        let id = "00000000000000e1";
        let bound = file(id, "") + "\n@group(0) @binding(9) var<storage> all: array<u32>;";
        assert!(FilePattern::read(&bound).unwrap_err().contains('@'));
        // In a comment it does nothing, also in one inside another.
        let told = file(id, "") + "\n// @fragment\n/* a /* b */ @compute */";
        assert!(FilePattern::read(&told).is_ok());
        let hidden = file(id, "") + "\n/* a */ @compute fn x() {}";
        assert!(FilePattern::read(&hidden).is_err());
        let gone = file(id, "").replace("fn pattern", "// fn pattern");
        assert!(
            FilePattern::read(&gone)
                .unwrap_err()
                .contains("no function")
        );
    }
}
