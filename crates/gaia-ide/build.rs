// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! With the `embed-vendor` feature, put the editor and terminal scripts
//! (Monaco, xterm) inside the binary, so that one file is the whole IDE.
//!
//! The scripts are taken from `GAIA_IDE_VENDOR`, or from where
//! `scripts/fetch-vendor.sh` puts them (`~/.local/share/gaia-ide/vendor`).
//! Their licence files are in that folder and go into the binary with them.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=GAIA_IDE_VENDOR");
    if std::env::var_os("CARGO_FEATURE_EMBED_VENDOR").is_none() {
        return;
    }
    if let Err(why) = embed() {
        eprintln!("error: embed-vendor: {why}");
        std::process::exit(1);
    }
}

fn embed() -> Result<(), String> {
    let dir = std::env::var_os("GAIA_IDE_VENDOR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/share/gaia-ide/vendor"))
        })
        .ok_or("set GAIA_IDE_VENDOR to the folder holding the editor scripts")?;
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.join("monaco/vs/loader.js").is_file() {
        return Err(format!(
            "no editor scripts in {} — run crates/gaia-ide/scripts/fetch-vendor.sh first",
            dir.display()
        ));
    }
    println!("cargo:rerun-if-changed={}", dir.join("VERSIONS").display());

    let mut files = Vec::new();
    collect(&dir, &dir, &mut files)?;
    // Sorted, so a file is found by binary search.
    files.sort();

    let mut table = String::from("&[\n");
    for (name, path) in &files {
        let _ = writeln!(table, "    ({name:?}, include_bytes!({path:?})),");
    }
    table.push_str("]\n");

    let out = std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    std::fs::write(Path::new(&out).join("vendor_files.rs"), table).map_err(|e| e.to_string())
}

/// Every file under `dir`, as (path from `top` with `/` between names, full path).
fn collect(top: &Path, dir: &Path, files: &mut Vec<(String, String)>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            collect(top, &path, files)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(top).map_err(|e| e.to_string())?;
            let name = rel
                .iter()
                .map(|part| part.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let full = path.to_str().ok_or("a vendor path is not UTF-8")?;
            files.push((name, full.to_string()));
        }
    }
    Ok(())
}
