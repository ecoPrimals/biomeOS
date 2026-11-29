// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Build-time asset embedding so one ecoBin is the whole IDE + HUD:
//! - `embed-vendor`: embeds Monaco and xterm from `GAIA_IDE_VENDOR` (or `~/.local/share/gaia-ide/vendor`).
//! - `embed-hud`: embeds the full HUD, NestGate tube, redox JS/CSS, and gate mesh from
//!   `GAIA_IDE_HUD_STATIC` (or `/opt/Gaia/static`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=GAIA_IDE_VENDOR");
    println!("cargo:rerun-if-env-changed=GAIA_IDE_HUD_STATIC");

    if std::env::var_os("CARGO_FEATURE_EMBED_VENDOR").is_some() {
        if let Err(why) = embed_vendor() {
            eprintln!("error: embed-vendor: {why}");
            std::process::exit(1);
        }
    }

    if std::env::var_os("CARGO_FEATURE_EMBED_HUD").is_some() {
        if let Err(why) = embed_hud() {
            eprintln!("error: embed-hud: {why}");
            std::process::exit(1);
        }
    }
}

fn embed_vendor() -> Result<(), String> {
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
    write_table("vendor_files.rs", &mut files)
}

fn embed_hud() -> Result<(), String> {
    let dir = std::env::var_os("GAIA_IDE_HUD_STATIC")
        .map_or_else(|| PathBuf::from("/opt/Gaia/static"), PathBuf::from);
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;

    let singles = [
        "senses.html",
        "nestgate.html",
        "chipmunk.html",
        "gonzales.html",
        "resume.html",
        "resume-short.html",
        "signal.html",
        "atlas.html",
        "tube.html",
        "primals.html",
        "outer-face.html",
        "neural-api.html",
        "polaris.html",
        "gate-mesh.json",
        "css/senses-redox.css",
        "js/nestgate-hud-bridge.js",
        "js/stereo-chiasm.js",
        "js/ouroboros-orthogonal-hud.js",
    ];

    let mut files = Vec::new();
    for rel in singles {
        let p = dir.join(rel);
        if p.is_file() {
            println!("cargo:rerun-if-changed={}", p.display());
            let full = p.to_str().ok_or("a HUD path is not UTF-8")?.to_string();
            files.push((rel.to_string(), full));
        }
    }

    let redox_dir = dir.join("js/redox");
    if redox_dir.is_dir() {
        println!("cargo:rerun-if-changed={}", redox_dir.display());
        collect(&dir, &redox_dir, &mut files)?;
    }

    if files.is_empty() {
        return Err(format!(
            "no HUD assets found in {} (set GAIA_IDE_HUD_STATIC)",
            dir.display()
        ));
    }
    write_table("hud_files.rs", &mut files)
}

fn write_table(out_name: &str, files: &mut [(String, String)]) -> Result<(), String> {
    // Sorted, so a file is found by binary search.
    files.sort();
    let mut table = String::from("&[\n");
    for (name, path) in files.iter() {
        let _ = writeln!(table, "    ({name:?}, include_bytes!({path:?})),");
    }
    table.push_str("]\n");
    let out = std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    std::fs::write(Path::new(&out).join(out_name), table).map_err(|e| e.to_string())
}

/// Every file under `dir`, as (path from `top` with `/` between names, full path).
fn collect(top: &Path, dir: &Path, files: &mut Vec<(String, String)>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            collect(top, &path, files)?;
        } else if path.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
            let rel = path.strip_prefix(top).map_err(|e| e.to_string())?;
            let name = rel
                .iter()
                .map(|part| part.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let full = path.to_str().ok_or("an embedded asset path is not UTF-8")?;
            files.push((name, full.to_string()));
        }
    }
    Ok(())
}
