// SPDX-License-Identifier: GPL-3.0-only
//! Build script:
//! 1. Version guard: `version.txt` is the single source of truth. The build
//!    fails when `Cargo.toml` disagrees, so a mismatched binary cannot exist.
//!    Change the version only with `tools/Set-Version.ps1`.
//! 2. Locales: every `locales/*.toml` is embedded into the binary. Adding a
//!    language = adding one file; no code change needed.

use std::{env, fs, path::Path};

fn main() {
    let root = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let root = Path::new(&root);

    // --- 1. version guard -------------------------------------------------
    let version_file = root.join("version.txt");
    println!("cargo:rerun-if-changed={}", version_file.display());
    let file_version = fs::read_to_string(&version_file)
        .expect("version.txt is missing")
        .trim()
        .to_owned();
    let cargo_version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    if file_version != cargo_version {
        panic!(
            "version mismatch: version.txt = {file_version}, Cargo.toml = {cargo_version}. \
             Use tools/Set-Version.ps1 to change the version."
        );
    }

    // --- 2. embedded locales ----------------------------------------------
    let locales_dir = root.join("locales");
    println!("cargo:rerun-if-changed={}", locales_dir.display());
    let mut entries: Vec<(String, String)> = fs::read_dir(&locales_dir)
        .expect("locales/ is missing")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .map(|p| {
            println!("cargo:rerun-if-changed={}", p.display());
            let code = p.file_stem().unwrap().to_string_lossy().into_owned();
            (code, p.display().to_string())
        })
        .collect();
    entries.sort();
    assert!(
        entries.iter().any(|(c, _)| c == "en"),
        "locales/en.toml is required (fallback language)"
    );

    let mut out = String::from("pub static EMBEDDED: &[(&str, &str)] = &[\n");
    for (code, path) in &entries {
        out.push_str(&format!("    ({code:?}, include_str!({path:?})),\n"));
    }
    out.push_str("];\n");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&out_dir).join("locales.rs"), out).expect("write locales.rs");
}
