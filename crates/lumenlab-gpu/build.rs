//! Finds Microsoft's newer shader compiler for builds on this computer. It comes with the Windows SDK,
//! which Rust needs here anyway. The download has a copy of it next to the app, see `release.yml`.

use std::path::Path;
use std::{env, fs};

const COMPILER: &str = r"C:\Program Files (x86)\Windows Kits\10\Redist\D3D\x64\dxcompiler.dll";
/// Older ones need a second file, or Windows refuses their shaders.
const OLDEST: [u32; 3] = [1, 8, 2502];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={COMPILER}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86_64")
    {
        return;
    }
    if version(Path::new(COMPILER)).is_some_and(|version| version >= OLDEST) {
        println!("cargo:rustc-env=LUMENLAB_SHADER_COMPILER={COMPILER}");
    } else {
        println!(
            "cargo:warning=The Windows SDK has no new dxcompiler.dll, so patterns start slowly"
        );
    }
}

/// The file version in the details of a program, which are in UTF-16.
fn version(path: &Path) -> Option<[u32; 3]> {
    let file = fs::read(path).ok()?;
    let name: Vec<u8> = "FileVersion"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let at = file.windows(name.len()).position(|part| part == name)? + name.len();
    let text: String = (file[at..].as_chunks::<2>().0.iter())
        .map(|unit| char::from(unit[0]))
        .skip_while(|c| *c == '\0')
        .take_while(|c| *c != '\0')
        .take(40)
        .collect();
    let mut parts = text.split('.').map(|part| part.trim().parse().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}
