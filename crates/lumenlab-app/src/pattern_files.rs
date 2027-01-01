//! The folder of pattern files next to the saved settings: adds, checks, loads and removes them.
//!
//! The app keeps its own copy of a file that is added, so that it does not matter what happens to the
//! first one. Before a file is used it is checked in a second process of this app (`--check-pattern`),
//! which can be ended when a shader never does. What passed is written down with the
//! content of the file, so that a file is checked once, and again when somebody has changed it.
//!
//! While a pattern from a file is on screen, a marker with its id lies in the folder. If the app finds
//! it when it starts, it did not close by itself the last time, and that pattern stays off.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use lumenlab_core::{
    FilePattern, PATTERN_FILE_ENDING, PatternId, add_file_pattern, content_key, file_pattern,
    remove_file_pattern,
};
use lumenlab_gpu::{
    GpuBackendPreference, GpuEngine, GpuPatternMemory, PATTERN_FILE_MEMORY_WGSL, PATTERN_FILE_WGSL,
    check_file_pattern,
};
use lumenlab_ui::{PatternFileRow, PatternFileState, PatternFilesView};
use serde::{Deserialize, Serialize};

pub const CHECK_FLAG: &str = "--check-pattern";
/// For getting the shader ready, before anything is drawn. Dew took 26 seconds on a fast laptop
/// with the compiler in Windows, which is still used where the newer one is missing.
const READ_TIME: Duration = Duration::from_secs(120);
/// For each part that draws. Much longer than a good pattern needs.
const CHECK_TIME: Duration = Duration::from_secs(30);
/// For the part on the processor, where a shader that never ends gets stuck.
const PROCESSOR_TIME: Duration = Duration::from_secs(15);
/// Of 1080p pictures. A look and all else in a frame have to fit in 16 milliseconds.
const SLOW_MILLIS: f64 = 12.0;
/// Of the picture, in parts of 100, by the web guidelines.
const MOST_FLASHES: f64 = 25.0;

const MARKER: &str = "on.txt";
const PASSED: &str = "checked.json";
const CHECKING: &str = "checking.tmp";
const REMOVED: &str = "removed";

/// How a pattern did that passed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Passed {
    slowest: f64,
    flashes: f64,
    is_black: bool,
}

impl Passed {
    /// What to tell about a pattern that works, but not in every way.
    fn note(&self) -> Option<String> {
        if self.flashes > MOST_FLASHES {
            Some("Flashes fast over much of the picture. That can cause seizures.".into())
        } else if self.is_black {
            Some("Stayed black in the check.".into())
        } else if self.slowest > SLOW_MILLIS {
            Some("Slow. The picture may stutter.".into())
        } else {
            None
        }
    }
}

/// One line that the checking process writes.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Line {
    Step(String),
    Passed(Passed),
    Problem(String),
}

type Check = Arc<dyn Fn(&Path) -> Result<Passed, String> + Send + Sync>;

fn memory_of(pattern: &FilePattern) -> Option<GpuPatternMemory> {
    pattern.memory.map(|memory| GpuPatternMemory {
        cells: memory.cells,
        steps: memory.steps,
        settle: memory.settle,
    })
}

/// The file to check, if this process was started for that.
pub fn file_to_check() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    args.find(|arg| arg == CHECK_FLAG)?;
    args.next().map(PathBuf::from)
}

/// All that the checking process does.
pub fn check_and_tell(path: &Path, backend: GpuBackendPreference) {
    let tell = |line: Line| {
        if let Ok(line) = serde_json::to_string(&line) {
            println!("{line}");
        }
    };
    let result = read(path).and_then(|pattern| {
        let source = pattern.source.unwrap_or_default();
        check_file_pattern(backend, source, memory_of(&pattern), &mut |step| {
            tell(Line::Step(step.into()));
        })
    });
    tell(match result {
        Ok(report) => Line::Passed(Passed {
            slowest: report.slowest,
            flashes: report.flashes,
            is_black: report.is_black,
        }),
        Err(problem) => Line::Problem(problem),
    });
}

/// Checks a file in a second process, and ends that if it takes too long.
fn check_apart(path: &Path, backend: GpuBackendPreference) -> Result<Passed, String> {
    let could_not = |err: std::io::Error| format!("The pattern could not be checked: {err}");
    let exe = std::env::current_exe().map_err(could_not)?;
    let mut command = Command::new(exe);
    command.arg(CHECK_FLAG).arg(path);
    match backend {
        GpuBackendPreference::Auto => {}
        GpuBackendPreference::Dx12 => _ = command.arg("--force-dx12"),
        GpuBackendPreference::Vulkan => _ = command.arg("--force-vulkan"),
        GpuBackendPreference::Gl => _ = command.arg("--force-gl"),
        GpuBackendPreference::Metal => _ = command.arg("--force-metal"),
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // The picture on the wall comes first.
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    let mut child = (command.stdin(Stdio::null()).stderr(Stdio::null()))
        .stdout(Stdio::piped())
        .spawn()
        .map_err(could_not)?;
    let (send, lines) = channel();
    if let Some(out) = child.stdout.take() {
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Ok(line) = serde_json::from_str::<Line>(&line) {
                    let _ = send.send(line);
                }
            }
        });
    }
    let mut end = Instant::now() + READ_TIME;
    let mut is_drawing = false;
    let result = loop {
        match lines.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Line::Step(step)) => {
                is_drawing = step != "start";
                let time = match step.as_str() {
                    "processor" => PROCESSOR_TIME,
                    "start" => READ_TIME,
                    _ => CHECK_TIME,
                };
                end = Instant::now() + time;
            }
            Ok(Line::Passed(passed)) => break Ok(passed),
            Ok(Line::Problem(problem)) => break Err(problem),
            Err(RecvTimeoutError::Timeout) if is_drawing => {
                break Err("The pattern takes too long to draw, or never ends".into());
            }
            Err(RecvTimeoutError::Timeout) => {
                break Err("The graphics card took too long to read the shader".into());
            }
            Err(RecvTimeoutError::Disconnected) if is_drawing => {
                break Err("The pattern stops the graphics card. A loop may never end".into());
            }
            Err(RecvTimeoutError::Disconnected) => {
                break Err("The check ended without a result".into());
            }
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// Whether a file that is dropped or opened is a pattern.
pub fn is_pattern_file(path: &Path) -> bool {
    (path.extension()).is_some_and(|ending| ending.eq_ignore_ascii_case(PATTERN_FILE_ENDING))
}

fn read(path: &Path) -> Result<FilePattern, String> {
    let could_not = |err: std::io::Error| format!("The file could not be read: {err}");
    let size = fs::metadata(path).map_err(could_not)?.len();
    if size > lumenlab_core::PATTERN_FILE_MOST_BYTES as u64 {
        return Err("The file is too large for a pattern".into());
    }
    let bytes = fs::read(path).map_err(could_not)?;
    let text = String::from_utf8(bytes).map_err(|_| "The file is not text in UTF-8".to_string())?;
    FilePattern::read(&text)
}

/// Changes with the file, and with what the app puts behind its shader.
fn check_key(pattern: &FilePattern) -> String {
    let source = pattern.source.unwrap_or_default();
    let whole = [source, PATTERN_FILE_WGSL, PATTERN_FILE_MEMORY_WGSL].concat();
    format!("{:016x}", content_key(&whole))
}

/// The name of our copy, such as `Paint Rings 3fa941c0`, without its ending.
fn file_stem(pattern: &FilePattern) -> String {
    let name: String = (pattern.name.chars())
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let id = pattern.id.to_string();
    format!("{name} {}", &id[..8])
}

/// Where a file called `stem` can go without taking the place of another one.
fn free_path(folder: &Path, stem: &str) -> PathBuf {
    let mut path = folder.join(format!("{stem}.{PATTERN_FILE_ENDING}"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}).{PATTERN_FILE_ENDING}"));
        n += 1;
    }
    path
}

/// The panel puts the full stop behind it.
const SAME_ID: &str = "Another file here has the same id";

/// One file of the folder.
struct Entry {
    path: PathBuf,
    /// `None` if the file can't be read.
    pattern: Option<FilePattern>,
    state: PatternFileState,
    note: Option<String>,
}

struct Work {
    pattern: FilePattern,
    /// Our copy, or `None` for a file that is being added.
    entry: Option<PathBuf>,
}

pub struct PatternFiles {
    folder: PathBuf,
    entries: Vec<Entry>,
    queue: VecDeque<Work>,
    running: Option<(Work, Receiver<Result<Passed, String>>)>,
    passed: BTreeMap<String, Passed>,
    check: Check,
    /// What is wrong with the file that was added last.
    problem: Option<String>,
    /// The patterns that the marker names.
    marked: Vec<u64>,
    /// The window is closing, so nothing is marked anymore.
    is_closed: bool,
    is_changed: bool,
}

impl PatternFiles {
    /// Reads the folder next to the settings. Call it before the saved state is opened, so that the
    /// looks in it find their patterns.
    pub fn open(storage_path: &Path, backend: GpuBackendPreference, gpu: &mut GpuEngine) -> Self {
        let check = Arc::new(move |path: &Path| check_apart(path, backend));
        Self::open_with(storage_path, check, gpu)
    }

    fn open_with(storage_path: &Path, check: Check, gpu: &mut GpuEngine) -> Self {
        let folder = storage_path.with_file_name("patterns");
        let passed = (fs::read_to_string(folder.join(PASSED)).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let marker = fs::read_to_string(folder.join(MARKER)).unwrap_or_default();
        let was_on: Vec<PatternId> = (marker.lines()).filter_map(|id| id.parse().ok()).collect();
        let _ = fs::remove_file(folder.join(MARKER));
        let mut paths: Vec<_> = (fs::read_dir(&folder).into_iter().flatten())
            .filter_map(|file| Some(file.ok()?.path()))
            .filter(|path| is_pattern_file(path) && path.is_file())
            .collect();
        paths.sort();
        let mut files = Self {
            folder,
            entries: Vec::new(),
            queue: VecDeque::new(),
            running: None,
            passed,
            check,
            problem: None,
            marked: Vec::new(),
            is_closed: false,
            is_changed: true,
        };
        for path in paths {
            files.open_file(path, &was_on, gpu);
        }
        files
    }

    fn open_file(&mut self, path: PathBuf, was_on: &[PatternId], gpu: &mut GpuEngine) {
        let pattern = match read(&path) {
            Ok(pattern) => pattern,
            Err(problem) => {
                log::warn!("Pattern file {path:?}: {problem}");
                self.entries.push(Entry {
                    path,
                    pattern: None,
                    state: PatternFileState::Failed(problem),
                    note: None,
                });
                return;
            }
        };
        let is_double = (self.entries.iter())
            .any(|entry| entry.pattern.as_ref().is_some_and(|p| p.id == pattern.id));
        let mut entry = Entry {
            path,
            state: PatternFileState::Ready,
            note: None,
            pattern: Some(pattern.clone()),
        };
        if is_double {
            entry.state = PatternFileState::Failed(SAME_ID.into());
        } else if was_on.contains(&pattern.id) {
            log::warn!("{} was on when the app stopped, so it is off", pattern.name);
            entry.state = PatternFileState::Off;
        } else if let Some(passed) = self.passed.get(&check_key(&pattern)) {
            entry.note = passed.note();
            use_pattern(pattern, gpu);
        } else {
            entry.state = PatternFileState::Checking;
            self.queue.push_back(Work {
                pattern,
                entry: Some(entry.path.clone()),
            });
        }
        self.entries.push(entry);
    }

    /// The patterns that are off because the app stopped while they were on.
    pub fn off_notice(&self) -> Option<String> {
        let names: Vec<_> = (self.entries.iter())
            .filter(|entry| entry.state == PatternFileState::Off)
            .filter_map(|entry| Some(entry.pattern.as_ref()?.name))
            .collect();
        (!names.is_empty()).then(|| {
            format!(
                "Lumen Lab stopped while {} was on, so that pattern is off now. You can turn it \
                 on again in Pattern files.",
                names.join(" and ")
            )
        })
    }

    /// Adds a copy of a file once it is checked. What is wrong at once comes back.
    pub fn add_all<'a>(&mut self, paths: impl IntoIterator<Item = &'a PathBuf>) {
        // Those of one go keep their problems side by side.
        self.close_problem();
        for path in paths {
            self.add(path);
        }
    }

    fn add(&mut self, path: &Path) {
        self.is_changed = true;
        let pattern = match read(path) {
            Ok(pattern) => pattern,
            Err(problem) => return self.fail(&path.to_string_lossy(), &problem),
        };
        self.queue.push_back(Work {
            pattern,
            entry: None,
        });
    }

    fn fail(&mut self, file: &str, problem: &str) {
        let name = Path::new(file).file_name().map(|n| n.to_string_lossy());
        let name = name.unwrap_or_else(|| file.into());
        log::warn!("Pattern file {name}: {problem}");
        let told = format!("{name} was not added. {problem}.");
        self.problem = Some(match self.problem.take() {
            Some(before) => format!("{before} {told}"),
            None => told,
        });
        self.is_changed = true;
    }

    pub fn close_problem(&mut self) {
        self.is_changed |= self.problem.take().is_some();
    }

    /// Reads and checks a file again that is off or did not work, and uses it if it passes. Somebody
    /// may have changed it since.
    pub fn turn_on(&mut self, path: &Path) {
        let Some(at) = self.entries.iter().position(|entry| entry.path == path) else {
            return;
        };
        self.is_changed = true;
        let pattern = match read(path) {
            Ok(pattern) => pattern,
            Err(problem) => {
                self.entries[at].state = PatternFileState::Failed(problem);
                return;
            }
        };
        let is_double = (self.entries.iter().enumerate())
            .any(|(i, e)| i != at && e.pattern.as_ref().is_some_and(|p| p.id == pattern.id));
        let entry = &mut self.entries[at];
        entry.pattern = Some(pattern.clone());
        if is_double {
            entry.state = PatternFileState::Failed(SAME_ID.into());
            return;
        }
        entry.state = PatternFileState::Checking;
        self.queue.push_back(Work {
            pattern,
            entry: Some(path.to_path_buf()),
        });
    }

    /// Moves a file to the folder of removed ones. Looks that use it keep its name.
    pub fn remove(&mut self, path: &Path, gpu: &mut GpuEngine) -> Result<String, String> {
        let at = (self.entries.iter().position(|entry| entry.path == path))
            .ok_or("That file is gone already")?;
        self.put_away(path)
            .map_err(|err| format!("The file could not be removed: {err}"))?;
        let entry = self.entries.remove(at);
        self.is_changed = true;
        self.queue
            .retain(|work| work.entry.as_deref() != Some(path));
        let Some(pattern) = entry.pattern else {
            return Ok("Removed the file".into());
        };
        // Not if this was the second file with the same id.
        if !matches!(entry.state, PatternFileState::Failed(_)) {
            remove_file_pattern(pattern.id);
            gpu.remove_file_pattern(pattern.id.0);
        }
        Ok(format!("Removed {}", pattern.name))
    }

    fn put_away(&self, path: &Path) -> std::io::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let folder = self.folder.join(REMOVED);
        fs::create_dir_all(&folder)?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        fs::rename(path, free_path(&folder, &stem))
    }

    /// Goes on with the checks. Call it in every frame. Returns what to tell.
    pub fn poll(&mut self, gpu: &mut GpuEngine) -> Option<String> {
        let result = (self.running.as_ref()).and_then(|(_, result)| match result.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("The check ended without a result".into())),
        });
        let told = result.and_then(|result| {
            let (work, _) = self.running.take()?;
            self.is_changed = true;
            self.finish(work, result, gpu)
        });
        if self.running.is_none()
            && let Some(work) = self.queue.pop_front()
        {
            self.is_changed = true;
            self.start(work);
        }
        told
    }

    fn start(&mut self, work: Work) {
        let (send, result) = channel();
        // Exactly what was read, as the file itself may change in the meantime.
        let path = self.folder.join(CHECKING);
        let written = fs::create_dir_all(&self.folder)
            .and_then(|()| fs::write(&path, work.pattern.source.unwrap_or_default()));
        let check = Arc::clone(&self.check);
        thread::spawn(move || {
            let checked = match written {
                Ok(()) => check(&path),
                Err(err) => Err(format!("The pattern could not be checked: {err}")),
            };
            let _ = fs::remove_file(&path);
            let _ = send.send(checked);
        });
        self.running = Some((work, result));
    }

    fn finish(
        &mut self,
        Work { pattern, entry }: Work,
        result: Result<Passed, String>,
        gpu: &mut GpuEngine,
    ) -> Option<String> {
        let name = pattern.name;
        let passed = match result {
            Ok(passed) => passed,
            Err(problem) => {
                match entry {
                    // A file that is here already says so in its row.
                    Some(path) => {
                        log::warn!("Pattern file {path:?}: {problem}");
                        if let Some(entry) = self.entries.iter_mut().find(|e| e.path == path) {
                            entry.state = PatternFileState::Failed(problem);
                        }
                    }
                    None => self.fail(name, &problem),
                }
                return Some(format!("{name} does not work here"));
            }
        };
        self.passed.insert(check_key(&pattern), passed);
        self.write_passed();
        let note = passed.note();
        if let Some(path) = entry {
            let entry = self.entries.iter_mut().find(|entry| entry.path == path)?;
            entry.state = PatternFileState::Ready;
            entry.note = note;
            use_pattern(pattern, gpu);
            return None;
        }

        // The older version makes room, and stays in the folder of removed ones.
        let old = (self.entries.iter())
            .position(|entry| entry.pattern.as_ref().is_some_and(|p| p.id == pattern.id));
        let kept =
            (old.map_or(Ok(()), |old| self.put_away(&self.entries[old].path))).and_then(|()| {
                let path = free_path(&self.folder, &file_stem(&pattern));
                fs::write(&path, pattern.source.unwrap_or_default()).map(|()| path)
            });
        let path = match kept {
            Ok(path) => path,
            Err(err) => {
                self.fail(name, &format!("The file could not be copied: {err}"));
                return Some(format!("{name} was not added"));
            }
        };
        let old = old.map(|old| self.entries.remove(old));
        self.entries.push(Entry {
            path,
            state: PatternFileState::Ready,
            note,
            pattern: Some(pattern.clone()),
        });
        use_pattern(pattern, gpu);
        Some(match old.and_then(|old| old.pattern) {
            Some(old) if old.name != name => format!("{name} took the place of {}", old.name),
            Some(_) => format!("Updated {name}"),
            None => format!("Added {name} to My patterns"),
        })
    }

    fn write_passed(&self) {
        let written = serde_json::to_string_pretty(&self.passed)
            .map_err(std::io::Error::other)
            .and_then(|text| fs::write(self.folder.join(PASSED), text));
        if let Err(err) = written {
            log::warn!("Could not write down which patterns were checked: {err}");
        }
    }

    /// Writes down which patterns from files are on screen now, for the next start.
    pub fn mark(&mut self, on: Vec<u64>) {
        if self.is_closed || on == self.marked {
            return;
        }
        let marker = self.folder.join(MARKER);
        let written = if on.is_empty() {
            fs::remove_file(marker)
        } else {
            let ids: Vec<_> = on.iter().map(|id| PatternId(*id).to_string()).collect();
            fs::write(marker, ids.join("\n"))
        };
        if let Err(err) = written {
            log::warn!("Could not mark the pattern on screen: {err}");
        }
        self.marked = on;
    }

    /// Closed as it should be, so no pattern is to blame. The render loop can still draw a frame after
    /// this, which must not mark its patterns again.
    pub fn close(&mut self) {
        self.mark(Vec::new());
        self.is_closed = true;
    }

    /// What the panel shows, if that has changed.
    pub fn changed_view(&mut self) -> Option<PatternFilesView> {
        if !std::mem::take(&mut self.is_changed) {
            return None;
        }
        let mut rows: Vec<_> = (self.entries.iter())
            .map(|entry| PatternFileRow {
                path: entry.path.clone(),
                name: match &entry.pattern {
                    Some(pattern) => pattern.name.to_string(),
                    None => (entry.path.file_name().unwrap_or_default())
                        .to_string_lossy()
                        .into_owned(),
                },
                author: (entry.pattern.as_ref())
                    .map(|pattern| pattern.author.clone())
                    .unwrap_or_default(),
                state: entry.state.clone(),
                note: entry.note.clone(),
            })
            .collect();
        // Those that wait for somebody come first.
        let is_fine = |row: &PatternFileRow| {
            matches!(
                row.state,
                PatternFileState::Ready | PatternFileState::Checking
            )
        };
        rows.sort_by_key(|row| (is_fine(row), row.name.to_lowercase()));
        let adding: Vec<_> = (self.running.iter().map(|(work, _)| work))
            .chain(&self.queue)
            .filter(|work| work.entry.is_none())
            .map(|work| work.pattern.name)
            .collect();
        Some(PatternFilesView {
            rows,
            adding: (!adding.is_empty()).then(|| adding.join(", ")),
            problem: self.problem.clone(),
        })
    }
}

fn use_pattern(pattern: FilePattern, gpu: &mut GpuEngine) {
    let pattern = add_file_pattern(pattern);
    let source = pattern.source.unwrap_or_default();
    gpu.set_file_pattern(pattern.id.0, source, memory_of(pattern));
    debug_assert!(file_pattern(pattern.id).is_some());
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenlab_core::GeneratorType;

    const GOOD: Passed = Passed {
        slowest: 1.0,
        flashes: 0.0,
        is_black: false,
    };

    /// A folder of its own, that is deleted at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("lumen-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// A file as somebody would send it.
        fn file(&self, name: &str, id: &str, red: &str) -> PathBuf {
            let path = self.0.join(format!("{name}.lumenpattern"));
            let text = format!(
                "/*{{\"lumenPattern\": 1, \"id\": \"{id}\", \"name\": \"{name}\"}}*/\n\
                 fn pattern(p: vec2<f32>) -> vec3<f32> {{ return vec3<f32>({red}, 0.0, 0.0); }}"
            );
            fs::write(&path, text).unwrap();
            path
        }

        fn open(
            &self,
            gpu: &mut GpuEngine,
            check: fn(&Path) -> Result<Passed, String>,
        ) -> PatternFiles {
            PatternFiles::open_with(&self.0.join("lumen-storage.json"), Arc::new(check), gpu)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn settle(files: &mut PatternFiles, gpu: &mut GpuEngine) -> Vec<String> {
        let mut told = Vec::new();
        let end = Instant::now() + Duration::from_secs(20);
        while files.running.is_some() || !files.queue.is_empty() {
            told.extend(files.poll(gpu));
            thread::sleep(Duration::from_millis(2));
            assert!(Instant::now() < end, "the check never ended");
        }
        told
    }

    fn states(files: &mut PatternFiles) -> Vec<(String, PatternFileState)> {
        files.is_changed = true;
        let rows = files.changed_view().unwrap().rows;
        rows.into_iter().map(|row| (row.name, row.state)).collect()
    }

    fn never(_: &Path) -> Result<Passed, String> {
        panic!("it was checked before")
    }

    #[test]
    fn a_file_is_copied_checked_once_updated_and_removed() {
        let folder = Folder::new("pattern-add");
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let mut files = folder.open(&mut gpu, |_| Ok(GOOD));
        let id = "00000000000a0001";
        let kind = GeneratorType::File(id.parse().unwrap());
        let sent = folder.file("Red", id, "1.0");
        files.add(&sent);
        assert_eq!(settle(&mut files, &mut gpu), ["Added Red to My patterns"]);
        assert!(!kind.is_missing());
        fs::remove_file(&sent).unwrap();

        // The next start finds it, and knows that it passed.
        remove_file_pattern(id.parse().unwrap());
        let mut files = folder.open(&mut gpu, never);
        assert_eq!(settle(&mut files, &mut gpu), [""; 0]);
        assert!(!kind.is_missing());

        let mut files = folder.open(&mut gpu, |_| Ok(GOOD));
        files.add(&folder.file("Red", id, "0.5"));
        assert_eq!(settle(&mut files, &mut gpu), ["Updated Red"]);
        assert!(kind.file().unwrap().source.unwrap().contains("0.5"));
        let rows = states(&mut files);
        assert_eq!(rows, [("Red".to_string(), PatternFileState::Ready)]);

        let copy = files.entries[0].path.clone();
        assert_eq!(files.remove(&copy, &mut gpu).unwrap(), "Removed Red");
        assert!(kind.is_missing() && !copy.exists());
        let away = fs::read_dir(folder.0.join("patterns/removed")).unwrap();
        assert_eq!(away.count(), 2, "both versions can be brought back by hand");
    }

    #[test]
    fn a_file_that_fails_is_not_added_and_a_changed_one_is_checked_again() {
        let folder = Folder::new("pattern-fail");
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let id = "00000000000a0002";
        let kind = GeneratorType::File(id.parse().unwrap());
        let mut files = folder.open(&mut gpu, |_| Err("Line 2: what".into()));
        files.add(&folder.file("Bad", id, "1.0"));
        settle(&mut files, &mut gpu);
        let view = files.changed_view().unwrap();
        assert!(view.rows.is_empty() && kind.file().is_none());
        assert_eq!(view.problem.unwrap(), "Bad was not added. Line 2: what.");
        files.add_all(&[
            folder.file("Bad", id, "1.0"),
            folder.0.join("nothing.lumenpattern"),
        ]);
        let view = files.changed_view().unwrap();
        assert_eq!(view.adding.as_deref(), Some("Bad"));
        assert!(view.problem.unwrap().starts_with("nothing.lumenpattern"));
        settle(&mut files, &mut gpu);
        let problem = files.changed_view().unwrap().problem.unwrap();
        assert!(
            problem.contains("nothing.lumenpattern was not") && problem.contains(" Bad was not")
        );
        files.add_all(&[folder.0.join("nothing.lumenpattern")]);
        let problem = files.changed_view().unwrap().problem.unwrap();
        assert!(problem.starts_with("nothing.lumenpattern was not added"));

        let mut files = folder.open(&mut gpu, |_| Ok(GOOD));
        files.add(&folder.file("Bad", id, "1.0"));
        settle(&mut files, &mut gpu);
        let copy = files.entries[0].path.clone();
        let changed = fs::read_to_string(&copy).unwrap() + "\n// changed";
        fs::write(&copy, changed).unwrap();
        remove_file_pattern(id.parse().unwrap());
        let mut files = folder.open(&mut gpu, |_| Err("too slow".into()));
        assert!(kind.is_missing(), "not before it is checked");
        settle(&mut files, &mut gpu);
        let failed = PatternFileState::Failed("too slow".into());
        assert_eq!(states(&mut files), [("Bad".to_string(), failed)]);
        assert!(kind.is_missing());
    }

    #[test]
    fn a_file_that_was_fixed_is_read_again() {
        let folder = Folder::new("pattern-fixed");
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let id = "00000000000a0004";
        let kind = GeneratorType::File(id.parse().unwrap());
        let copies = folder.0.join("patterns");
        fs::create_dir_all(&copies).unwrap();
        let copy = copies.join("mine.lumenpattern");
        let check = |path: &Path| {
            let text = fs::read_to_string(path).unwrap();
            (!text.contains("wrong"))
                .then_some(GOOD)
                .ok_or("wrong".into())
        };

        // The app can't even read it, then its shader does not work, then it is fine.
        fs::write(&copy, "nothing").unwrap();
        let mut files = folder.open(&mut gpu, check);
        assert!(files.entries[0].pattern.is_none());
        files.turn_on(&copy);
        assert!(matches!(
            files.entries[0].state,
            PatternFileState::Failed(_)
        ));
        for (red, works) in [("wrong", false), ("1.0", true)] {
            fs::copy(folder.file("Mended", id, red), &copy).unwrap();
            files.turn_on(&copy);
            settle(&mut files, &mut gpu);
            assert_eq!(files.entries[0].state == PatternFileState::Ready, works);
            assert_eq!(!kind.is_missing() && kind.file().is_some(), works);
        }

        // A second file with the same id does not take its place.
        let second = copies.join("second.lumenpattern");
        fs::copy(&copy, &second).unwrap();
        let mut files = folder.open(&mut gpu, check);
        files.turn_on(&second);
        assert!(files.queue.is_empty());
        assert_eq!(
            files.entries[1].state,
            PatternFileState::Failed(SAME_ID.into())
        );
    }

    #[test]
    fn files_with_alike_names_and_ids_keep_their_own_copies() {
        let folder = Folder::new("pattern-alike");
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let mut files = folder.open(&mut gpu, |_| Ok(GOOD));
        for id in ["00000000000a0005", "00000000000a0006"] {
            files.add(&folder.file("Twin", id, "1.0"));
            settle(&mut files, &mut gpu);
        }
        for entry in &files.entries {
            let id = entry.pattern.as_ref().unwrap().id;
            assert_eq!(read(&entry.path).unwrap().id, id);
        }
        assert_ne!(files.entries[0].path, files.entries[1].path);
    }

    #[test]
    fn a_pattern_that_was_on_when_the_app_stopped_stays_off() {
        let folder = Folder::new("pattern-off");
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let id = "00000000000a0003";
        let kind = GeneratorType::File(id.parse().unwrap());
        let mut files = folder.open(&mut gpu, |_| Ok(GOOD));
        files.add(&folder.file("Wild", id, "1.0"));
        settle(&mut files, &mut gpu);
        files.mark(vec![0xa0003]);
        remove_file_pattern(id.parse().unwrap());

        let mut files = folder.open(&mut gpu, |_| Ok(GOOD));
        assert!(files.off_notice().unwrap().contains("Wild"));
        assert!(kind.is_missing());
        let copy = files.entries[0].path.clone();
        files.turn_on(&copy);
        settle(&mut files, &mut gpu);
        assert!(!kind.is_missing());
        // Closed as it should be.
        files.mark(vec![0xa0003]);
        files.close();
        // The render loop draws one more frame.
        files.mark(vec![0xa0003]);
        assert!(!files.folder.join(MARKER).exists());
        assert!(folder.open(&mut gpu, never).off_notice().is_none());
    }
}
