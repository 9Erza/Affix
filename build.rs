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

    // --- 3. Windows resources ---------------------------------------------
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        resources(root, Path::new(&out_dir), &file_version);
        if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
            link();
        }
    }
}

/// How `affix.exe` finds code (SECURITY.md 8).
fn link() {
    // DLLs the program imports come from System32 only
    // (LOAD_LIBRARY_SEARCH_SYSTEM32), never from the folder of the `.exe`: the
    // UAC helper runs from a folder any program of the user can write to.
    let mut args = vec!["/DEPENDENTLOADFLAG:0x800".to_owned()];
    // The VC runtime is linked in; the Universal CRT stays the one of Windows.
    // So no Visual C++ redistributable is needed.
    for lib in ["msvcrt", "vcruntime", "libucrt"] {
        args.push(format!("/NODEFAULTLIB:{lib}.lib"));
    }
    for lib in ["libcmt", "libvcruntime", "ucrt"] {
        args.push(format!("/DEFAULTLIB:{lib}.lib"));
    }
    // `secur32` is not a "known DLL" and has dependencies that are not either:
    // loaded on first use, after `main` has restricted the search path.
    args.push("/DELAYLOAD:secur32.dll".to_owned());
    // The same, and only the update check ever needs it.
    args.push("/DELAYLOAD:winhttp.dll".to_owned());
    args.push("delayimp.lib".to_owned());
    for arg in args {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}

/// Icon, manifest and version resource.
fn resources(root: &Path, out_dir: &Path, version: &str) {
    // Forward slashes: a backslash starts an escape in a resource script.
    let asset = |name: &str| {
        let path = root.join("assets").join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        path.display().to_string().replace('\\', "/")
    };
    // "1.2.3-beta.1" -> 1,2,3,0: the numeric fields have no pre-release part.
    let core = version.split('-').next().unwrap_or(version);
    let numbers = format!("{},0", core.replace('.', ","));
    let script = format!(
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Erza"
      VALUE "FileDescription", "Affix"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "affix"
      VALUE "LegalCopyright", "GPL-3.0-only, see NOTICE.md"
      VALUE "OriginalFilename", "affix.exe"
      VALUE "ProductName", "Affix"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = asset("affix.ico"),
        manifest = asset("affix.manifest"),
    );
    let file = out_dir.join("affix.rc");
    fs::write(&file, script).expect("write affix.rc");
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_required()
        .expect("compile Windows resources");
}
