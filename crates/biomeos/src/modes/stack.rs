// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Stack mode - release-based ecosystem acquisition.
//!
//! Pulls primal binaries from GitHub Releases into a depot directory so that
//! biomeOS (and the whole stack below it) can be assembled from published
//! releases rather than a working directory - the fresh-machine bootstrap path.

use anyhow::{Context, Result, bail};
use biomeos_core::primal_registry::remote::{
    GitHubAsset, GitHubRelease, asset_matches_platform, download_url_to_path_with_verify,
    github_latest_release, github_release_for_tag, is_skippable_non_binary_asset,
};
use biomeos_types::env_config::vars::PLASMID_BIN;
use clap::Subcommand;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Env var pinning the release org (default: ecoPrimals).
const RELEASE_ORG_ENV: &str = "BIOMEOS_RELEASE_ORG";
/// Env var pinning a release tag (unset = latest published release).
const RELEASE_TAG_ENV: &str = "BIOMEOS_RELEASE_TAG";
/// Default org on GitHub.
const DEFAULT_ORG: &str = "ecoPrimals";
/// Manifest schema version.
const MANIFEST_SCHEMA: u32 = 1;

/// (depot binary name, GitHub repo) for the full stack.
const ROSTER: &[(&str, &str)] = &[
    ("biomeos", "biomeOS"),
    ("barracuda", "barraCuda"),
    ("beardog", "bearDog"),
    ("coralreef", "coralReef"),
    ("loamspine", "loamSpine"),
    ("nestgate", "nestGate"),
    ("petaltongue", "petalTongue"),
    ("rhizocrypt", "rhizoCrypt"),
    ("skunkbat", "skunkBat"),
    ("songbird", "songBird"),
    ("squirrel", "squirrel"),
    ("swarmvine", "swarmVine"),
    ("sweetgrass", "sweetGrass"),
    ("toadstool", "toadStool"),
];

#[derive(Debug, Subcommand)]
pub(crate) enum StackCommand {
    /// Fetch primal binaries from GitHub Releases into a depot directory
    Fetch {
        /// Depot directory to populate (e.g. N:\Development\build\depot-test)
        #[arg(long)]
        depot: PathBuf,

        /// Only fetch these primals (by depot name or repo name; repeatable)
        #[arg(long = "only")]
        only: Vec<String>,

        /// Skip SHA256 verification even when a digest is published
        #[arg(long)]
        skip_verify: bool,
    },

    /// Print the environment needed to boot biomeOS from a depot
    BootstrapInfo {
        /// Depot directory previously populated by `stack fetch`
        #[arg(long)]
        depot: PathBuf,
    },
}

/// One row of fetch-manifest.toml.
#[derive(Debug, serde::Serialize)]
struct ManifestEntry {
    name: String,
    repo: String,
    tag: String,
    asset: String,
    digest: Option<String>,
    bytes: u64,
}

/// Top-level fetch-manifest.toml.
#[derive(Debug, serde::Serialize)]
struct FetchManifest {
    schema: u32,
    org: String,
    platform: String,
    arch: String,
    fetched_unix: u64,
    entries: Vec<ManifestEntry>,
}

/// Pick the best asset for this platform from a release: binary assets only,
/// preferring names that mention the primal, else the first platform match.
fn pick_asset<'a>(primal: &str, release: &'a GitHubRelease) -> Option<&'a GitHubAsset> {
    let matches: Vec<&GitHubAsset> = release
        .assets
        .iter()
        .filter(|a| !is_skippable_non_binary_asset(&a.name) && asset_matches_platform(&a.name))
        .collect();
    let needle = primal.to_lowercase();
    matches
        .iter()
        .find(|a| a.name.to_lowercase().contains(&needle))
        .copied()
        .or_else(|| matches.first().copied())
}

async fn resolve_release(org: &str, repo: &str, tag: Option<&str>) -> Result<GitHubRelease> {
    match tag {
        Some(t) => github_release_for_tag(org, repo, t).await,
        None => github_latest_release(org, repo).await,
    }
}

async fn fetch_one(
    depot: &Path,
    primal: &str,
    repo: &str,
    org: &str,
    tag: Option<&str>,
    skip_verify: bool,
) -> Result<ManifestEntry> {
    let release = resolve_release(org, repo, tag)
        .await
        .with_context(|| format!("resolve release {org}/{repo}"))?;
    let asset = pick_asset(primal, &release)
        .with_context(|| format!("no {platform} binary asset in {org}/{repo}@{}", release.tag_name, platform = host_platform()))?;

    let digest = asset.digest.clone();
    let verify = if skip_verify {
        println!("  warn: --skip_verify set; digest not checked for {primal}");
        None
    } else {
        match digest.as_deref() {
            Some(d) => Some(d),
            None => {
                println!("  warn: no digest published for {}; verification skipped", asset.name);
                None
            }
        }
    };

    // Depot convention: extensionless bare name AND .exe form on Windows
    // (discovery probes bare names; Windows executes bare-name PEs fine).
    let dest = if cfg!(windows) {
        depot.join(format!("{primal}.exe"))
    } else {
        depot.join(primal)
    };
    download_url_to_path_with_verify(&asset.browser_download_url, &dest, verify)
        .await
        .with_context(|| format!("download {} from {}", asset.name, asset.browser_download_url))?;

    if cfg!(windows) {
        let bare = depot.join(primal);
        std::fs::copy(&dest, &bare)
            .with_context(|| format!("copy {} -> {}", dest.display(), bare.display()))?;
    }

    let bytes = std::fs::metadata(&dest)
        .with_context(|| format!("stat {}", dest.display()))?
        .len();

    Ok(ManifestEntry {
        name: primal.to_string(),
        repo: repo.to_string(),
        tag: release.tag_name.clone(),
        asset: asset.name.clone(),
        digest,
        bytes,
    })
}

fn host_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn run_fetch(depot: &Path, only: &[String], skip_verify: bool) -> Result<()> {
    std::fs::create_dir_all(depot)
        .with_context(|| format!("create depot {}", depot.display()))?;

    let org = std::env::var(RELEASE_ORG_ENV).unwrap_or_else(|_| DEFAULT_ORG.to_string());
    let tag = std::env::var(RELEASE_TAG_ENV).ok().filter(|t| !t.is_empty());

    // Roster selection via --only (match depot name or repo name, case-insensitive).
    let roster: Vec<(&str, &str)> = if only.is_empty() {
        ROSTER.to_vec()
    } else {
        let wanted: Vec<String> = only.iter().map(|s| s.to_lowercase()).collect();
        let mut picked: Vec<(&str, &str)> = Vec::new();
        for w in &wanted {
            let hit = ROSTER
                .iter()
                .find(|(n, r)| n.to_lowercase() == *w || r.to_lowercase() == *w);
            match hit {
                Some(pair) => picked.push(*pair),
                None => bail!("--only {w}: not in stack roster"),
            }
        }
        picked
    };

    println!(
        "stack fetch: org={org} tag={} depot={} ({} primals)",
        tag.as_deref().unwrap_or("latest"),
        depot.display(),
        roster.len()
    );

    let mut entries: Vec<ManifestEntry> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for (name, repo) in &roster {
        match fetch_one(depot, name, repo, &org, tag.as_deref(), skip_verify).await {
            Ok(entry) => {
                println!("  OK   {name} <- {org}/{repo}@{} ({})", entry.tag, entry.asset);
                entries.push(entry);
            }
            Err(e) => {
                println!("  ERR  {name}: {e:#}");
                failures.push(format!("{name}: {e}"));
            }
        }
    }

    let fetched_count = entries.len();
    let manifest = FetchManifest {
        schema: MANIFEST_SCHEMA,
        org,
        platform: host_platform(),
        arch: std::env::consts::ARCH.to_string(),
        fetched_unix: now_unix(),
        entries,
    };
    let manifest_path = depot.join("fetch-manifest.toml");
    let rendered = toml::to_string_pretty(&manifest).context("render fetch manifest")?;
    std::fs::write(&manifest_path, rendered)
        .with_context(|| format!("write {}", manifest_path.display()))?;
    println!("manifest: {}", manifest_path.display());

    if !failures.is_empty() {
        bail!(
            "{} of {} primals failed:\n  - {}",
            failures.len(),
            roster.len(),
            failures.join("\n  - ")
        );
    }
    println!(
        "\nAll {} primals fetched. Next: biomeos stack bootstrap-info --depot {}",
        fetched_count,
        depot.display()
    );
    Ok(())
}

fn run_bootstrap_info(depot: &Path) -> Result<()> {
    println!("Boot biomeOS from a release-populated depot with:");
    println!("  PowerShell:  $env:{PLASMID_BIN} = \"{}\"", depot.display());
    println!("  cmd:         set {PLASMID_BIN}={}", depot.display());
    let present = depot.join("biomeos").exists() || depot.join("biomeos.exe").exists();
    if present {
        println!("biomeos binary in depot: yes");
    } else {
        println!("biomeos binary in depot: no (run `stack fetch` or copy it in)");
    }
    Ok(())
}

pub(crate) async fn run(command: StackCommand) -> Result<()> {
    match command {
        StackCommand::Fetch {
            depot,
            only,
            skip_verify,
        } => run_fetch(&depot, &only, skip_verify).await,
        StackCommand::BootstrapInfo { depot } => run_bootstrap_info(&depot),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        unwrap_used,
        expect_used,
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test assertions"
    )]

    use super::*;

    #[test]
    fn roster_unique_and_contains_biomeos() {
        let names: Vec<&str> = ROSTER.iter().map(|(n, _)| *n).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        let deduped_len = {
            let mut d = sorted.clone();
            d.dedup();
            d.len()
        };
        assert_eq!(sorted.len(), deduped_len, "roster names must be unique");
        assert!(names.contains(&"biomeos"), "roster must include biomeos");
        assert_eq!(names.len(), 14, "roster size");
    }

    #[cfg(windows)]
    #[test]
    fn pick_asset_prefers_primal_name_and_skips_sidecars() {
        let release = GitHubRelease {
            tag_name: "t".to_string(),
            assets: vec![
                GitHubAsset {
                    name: "songbird.sha256".to_string(),
                    browser_download_url: "https://a/songbird.sha256".to_string(),
                    digest: None,
                },
                GitHubAsset {
                    name: "tool-x86_64-pc-windows-msvc.exe".to_string(),
                    browser_download_url: "https://a/tool.exe".to_string(),
                    digest: None,
                },
                GitHubAsset {
                    name: "songbird-x86_64-pc-windows-msvc.exe".to_string(),
                    browser_download_url: "https://a/songbird.exe".to_string(),
                    digest: None,
                },
            ],
        };
        let picked = pick_asset("songbird", &release).expect("asset");
        assert_eq!(picked.name, "songbird-x86_64-pc-windows-msvc.exe");
    }

    #[test]
    fn pick_asset_none_when_no_platform_match() {
        let release = GitHubRelease {
            tag_name: "t".to_string(),
            assets: vec![GitHubAsset {
                name: "readme.md".to_string(),
                browser_download_url: "https://a/readme.md".to_string(),
                digest: None,
            }],
        };
        assert!(pick_asset("songbird", &release).is_none());
    }
}
