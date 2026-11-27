// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Where the IDE listens and what it may touch. Everything comes from the
//! environment so the same binary runs on any gate without a rebuild.
//!
//! | Variable              | Default                                  |
//! |-----------------------|------------------------------------------|
//! | `GAIA_IDE_BIND`       | `127.0.0.1` (this device only)           |
//! | `GAIA_IDE_PORT`       | `3142`                                   |
//! | `GAIA_IDE_ROOTS`      | `~/Development` and `~/Documents`        |
//! | `GAIA_IDE_VENDOR`     | `~/.local/share/gaia-ide/vendor`         |
//! | `GAIA_IDE_WEB`        | unset (the page built into the binary)   |
//! | `GAIA_IDE_OLLAMA`     | unset (probe this device)                |
//! | `GAIA_IDE_FORGE`      | unset (probe this device)                |
//! | `GAIA_IDE_HOSTS`      | unset (extra names this door answers to) |
//! | `GAIA_IDE_SHELL`      | `$SHELL`, else `/bin/bash`               |
//! | `GAIA_IDE_NO_BROWSER` | unset (open the browser on start)        |

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use tracing::warn;

/// Port the IDE listens on unless told otherwise. 3141 belongs to the gate.
pub const DEFAULT_PORT: u16 = 3142;

/// Runtime settings, read once at start.
#[derive(Debug, Clone)]
pub struct Config {
    /// Address to listen on.
    pub bind: IpAddr,
    /// Port to listen on.
    pub port: u16,
    /// Directories the IDE may read and write, fully resolved.
    pub roots: Vec<PathBuf>,
    /// Directory holding the vendored editor and terminal scripts.
    pub vendor_dir: PathBuf,
    /// Directory holding an `index.html` that replaces the built-in page.
    pub web_dir: Option<PathBuf>,
    /// Ollama address, when given rather than discovered.
    pub ollama: Option<String>,
    /// Forgejo address, when given rather than discovered.
    pub forge: Option<String>,
    /// Extra host names accepted in the `Host` header.
    pub extra_hosts: Vec<String>,
    /// Shell started by the terminal panel.
    pub shell: String,
    /// Whether to open the browser once listening.
    pub open_browser: bool,
    /// Whether the model engine is asked directly even when squirrel could
    /// carry the chat (`GAIA_IDE_BRAIN=engine`).
    pub engine_only: bool,
}

impl Config {
    /// Read the settings from the environment.
    pub fn from_env() -> Self {
        let bind = var("GAIA_IDE_BIND")
            .and_then(|v| {
                v.parse()
                    .map_err(|e| warn!("GAIA_IDE_BIND ignored ({v}): {e}"))
                    .ok()
            })
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

        let port = var("GAIA_IDE_PORT")
            .and_then(|v| {
                v.parse()
                    .map_err(|e| warn!("GAIA_IDE_PORT ignored ({v}): {e}"))
                    .ok()
            })
            .unwrap_or(DEFAULT_PORT);

        let wanted: Vec<PathBuf> = std::env::var_os("GAIA_IDE_ROOTS")
            .filter(|v| !v.is_empty())
            .map_or_else(
                || vec![home().join("Development"), home().join("Documents")],
                |v| std::env::split_paths(&v).collect(),
            );
        let mut roots: Vec<PathBuf> = Vec::new();
        for dir in wanted {
            match dir.canonicalize() {
                Ok(p) if p.is_dir() => {
                    if !roots.contains(&p) {
                        roots.push(p);
                    }
                }
                Ok(p) => warn!("root ignored (not a directory): {}", p.display()),
                Err(e) => warn!("root ignored ({}): {e}", dir.display()),
            }
        }
        if roots.is_empty() {
            if let Ok(here) = std::env::current_dir().and_then(|d| d.canonicalize()) {
                roots.push(here);
            }
        }

        let vendor_dir = var("GAIA_IDE_VENDOR").map_or_else(
            || {
                var("XDG_DATA_HOME")
                    .map_or_else(|| home().join(".local/share"), PathBuf::from)
                    .join("gaia-ide/vendor")
            },
            PathBuf::from,
        );

        Self {
            bind,
            port,
            roots,
            vendor_dir,
            web_dir: var("GAIA_IDE_WEB").map(PathBuf::from),
            ollama: var("GAIA_IDE_OLLAMA").map(|u| u.trim_end_matches('/').to_string()),
            forge: var("GAIA_IDE_FORGE").map(|u| u.trim_end_matches('/').to_string()),
            extra_hosts: var("GAIA_IDE_HOSTS")
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|h| !h.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            shell: var("GAIA_IDE_SHELL")
                .or_else(|| var("SHELL"))
                .unwrap_or_else(|| "/bin/bash".to_string()),
            open_browser: var("GAIA_IDE_NO_BROWSER").is_none(),
            engine_only: match var("GAIA_IDE_BRAIN").as_deref() {
                None | Some("squirrel") => false,
                Some("engine") => true,
                Some(other) => {
                    warn!("GAIA_IDE_BRAIN ignored ({other}): it is `squirrel` or `engine`");
                    false
                }
            },
        }
    }

    /// Every `Host` header value this server answers to.
    pub fn allowed_hosts(&self) -> Vec<String> {
        let mut names = vec![
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "[::1]".to_string(),
        ];
        if !self.bind.is_loopback() && !self.bind.is_unspecified() {
            names.push(match self.bind {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            });
        }
        names.extend(self.extra_hosts.iter().cloned());
        names
            .into_iter()
            .map(|n| {
                // A name given with its own port is taken as written.
                let has_port = n
                    .rsplit_once(':')
                    .is_some_and(|(_, p)| p.parse::<u16>().is_ok());
                if has_port {
                    n
                } else {
                    format!("{n}:{}", self.port)
                }
            })
            .collect()
    }
}

/// The user's home directory.
pub fn home() -> PathBuf {
    var("HOME")
        .or_else(|| var("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The directory for sockets and the token file.
pub fn runtime_dir() -> PathBuf {
    let base = var("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let biomeos = base.join("biomeos");
    if biomeos.is_dir() { biomeos } else { base }
}

fn var(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}
