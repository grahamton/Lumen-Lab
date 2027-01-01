//! Checks a pattern before it is drawn here, as the app does before it uses a file. A shader that never
//! ends makes Windows restart the graphics card, and that ends every program that draws with it. So a
//! second process of the workbench tries it on the processor first, and can be ended.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio, exit},
    sync::mpsc::{RecvTimeoutError, channel},
    thread,
    time::Duration,
};

use lumenlab_gpu::{
    GpuBackendPreference, GpuPatternMemory, PATTERN_FILE_MEMORY_WGSL, PATTERN_FILE_WGSL,
    check_file_pattern,
};

/// The second process is started with this instead of a shader.
pub const FLAG: &str = "--check";
/// The longest that one part of the check may take.
const MOST: Duration = Duration::from_secs(30);

/// Ends the workbench if the pattern does not pass. One that passed is not checked again until it, or
/// what the app puts behind it, is changed.
pub fn check(path: &str, source: &str, memory: Option<GpuPatternMemory>) {
    let passed = note_of(source, memory);
    if passed.exists() {
        return println!("passed the safety check before");
    }
    println!("safety check, about 15 seconds");
    let problem = match check_apart(path) {
        Ok(result) => match result.strip_prefix("passed: ") {
            Some(how) => {
                println!("passed the safety check: {how}");
                let folder = passed.parent().unwrap();
                let _ = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&passed, how));
                return;
            }
            None => result,
        },
        Err(problem) => problem,
    };
    eprintln!("problem: {problem}\nNothing was drawn.");
    exit(1);
}

/// The file that says that exactly this pattern passed.
fn note_of(source: &str, memory: Option<GpuPatternMemory>) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    (source, PATTERN_FILE_WGSL, PATTERN_FILE_MEMORY_WGSL).hash(&mut hasher);
    include_str!("../../src/check_file.rs").hash(&mut hasher);
    memory
        .map(|m| (m.cells, m.steps, m.settle))
        .hash(&mut hasher);
    std::env::var("GPU").ok().hash(&mut hasher);
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/workbench-checked"
    );
    PathBuf::from(folder).join(format!("{:016x}.txt", hasher.finish()))
}

/// The last line of the second process.
fn check_apart(path: &str) -> Result<String, String> {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([FLAG, path])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|err| format!("the check could not start: {err}"))?;
    let (send, lines) = channel();
    let out = child.stdout.take().unwrap();
    thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = send.send(line);
        }
    });
    let mut last = String::new();
    let result = loop {
        match lines.recv_timeout(MOST) {
            Ok(line) => last = line,
            Err(RecvTimeoutError::Timeout) => {
                break Err(format!(
                    "it takes too long or never ends, in the part \"{last}\""
                ));
            }
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    result?;
    match last.strip_prefix("problem: ") {
        Some(problem) => Err(problem.into()),
        None if last.starts_with("passed: ") => Ok(last),
        None => Err(format!(
            "the check stopped in the part \"{last}\". A loop may never end"
        )),
    }
}

/// All that the second process does.
pub fn check_and_tell(source: &str, memory: Option<GpuPatternMemory>) {
    let backend = match std::env::var("GPU").as_deref() {
        Ok("vulkan") => GpuBackendPreference::Vulkan,
        _ => GpuBackendPreference::Dx12,
    };
    match check_file_pattern(backend, source, memory, &mut |part| println!("{part}")) {
        Ok(report) => {
            let black = if report.is_black {
                ", STAYED BLACK"
            } else {
                ""
            };
            println!(
                "passed: slowest {:.1} ms at 1080p (the app warns over 12), {:.1}% flashes (over 25){black}",
                report.slowest, report.flashes
            );
        }
        Err(problem) => println!("problem: {}", problem.replace('\n', " ")),
    }
}
