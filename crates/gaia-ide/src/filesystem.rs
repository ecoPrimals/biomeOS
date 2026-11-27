// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Local filesystem handlers for the IDE.
//!
//! Read, write, list and find, held inside the workspace roots. A path is
//! resolved through every symlink before it is compared with the roots, so a
//! link inside a root cannot lead a read or a write outside it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::AppState;

/// Largest file the editor will open.
const MAX_READ: u64 = 8 * 1024 * 1024;
/// Most results a search returns unless asked for fewer.
const MAX_FOUND: usize = 200;
/// Most directory entries a search will look at.
const MAX_WALK: usize = 400_000;
/// Longest a search may run.
const MAX_SEARCH: Duration = Duration::from_secs(3);
/// Directories a search does not enter.
const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "__pycache__", ".cache"];

/// Whether a path must already exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// The path must exist.
    Existing,
    /// The path may be new; its nearest existing parent is what gets checked.
    MayCreate,
}

type Refusal = (StatusCode, String);

/// Resolve a path the browser sent and confirm it lies inside a root.
pub fn resolve(roots: &[PathBuf], raw: &str, want: Want) -> Result<PathBuf, Refusal> {
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err((StatusCode::BAD_REQUEST, "path must be absolute".to_string()));
    }

    let resolved = match path.canonicalize() {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && want == Want::MayCreate => {
            new_path(path)?
        }
        Err(e) => return Err((StatusCode::NOT_FOUND, format!("{raw}: {e}"))),
    };

    if roots.iter().any(|root| resolved.starts_with(root)) {
        Ok(resolved)
    } else {
        warn!("refused path outside the roots: {raw}");
        Err((
            StatusCode::FORBIDDEN,
            "that path is outside the workspace roots".to_string(),
        ))
    }
}

/// Resolve a path that does not exist yet: resolve the nearest parent that
/// does, then add the missing names back.
fn new_path(path: &Path) -> Result<PathBuf, Refusal> {
    let bad = || {
        (
            StatusCode::BAD_REQUEST,
            "path cannot be resolved".to_string(),
        )
    };
    let mut missing: Vec<OsString> = Vec::new();
    let mut cur = path;
    loop {
        // Something is here but it does not resolve: a link pointing nowhere.
        // Writing through it would land wherever it points.
        if cur.symlink_metadata().is_ok() {
            return Err((
                StatusCode::FORBIDDEN,
                "path goes through a broken link".to_string(),
            ));
        }
        missing.push(cur.file_name().ok_or_else(bad)?.to_os_string());
        let parent = cur.parent().ok_or_else(bad)?;
        if let Ok(mut base) = parent.canonicalize() {
            for name in missing.iter().rev() {
                base.push(name);
            }
            return Ok(base);
        }
        cur = parent;
    }
}

fn fail((status, error): Refusal) -> Response {
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}

fn mtime_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// Query parameters for file read
#[derive(Deserialize)]
pub struct ReadParams {
    /// Absolute path to the file
    path: String,
}

/// Read a text file.
pub async fn read_file(
    State(state): State<Arc<AppState>>,
    Query(params): Query<ReadParams>,
) -> Response {
    let path = match resolve(&state.config.roots, &params.path, Want::Existing) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };

    let meta = match tokio::fs::metadata(&path).await {
        Ok(m) => m,
        Err(e) => return fail((StatusCode::NOT_FOUND, format!("{}: {e}", params.path))),
    };
    if !meta.is_file() {
        return fail((StatusCode::BAD_REQUEST, "not a file".to_string()));
    }
    if meta.len() > MAX_READ {
        return fail((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "file is {} bytes; the editor opens up to {MAX_READ}",
                meta.len()
            ),
        ));
    }

    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(e) => {
            return fail((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot read: {e}"),
            ));
        }
    };
    let size = bytes.len();
    let Ok(content) = String::from_utf8(bytes) else {
        return fail((
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not a text file (not valid UTF-8)".to_string(),
        ));
    };

    Json(serde_json::json!({
        "path": path,
        "content": content,
        "size": size,
        "mtime": mtime_ms(&meta),
    }))
    .into_response()
}

/// Request body for file write
#[derive(Deserialize)]
pub struct WriteRequest {
    /// Absolute path to the file
    path: String,
    /// File content to write
    content: String,
    /// The modification time the editor last saw. When given and the file on
    /// disk is newer or older, the write is refused so nothing is overwritten
    /// unseen.
    if_mtime: Option<u64>,
}

/// Write a text file, creating it and its directories when new.
pub async fn write_file(
    State(state): State<Arc<AppState>>,
    Json(req): Json<WriteRequest>,
) -> Response {
    let path = match resolve(&state.config.roots, &req.path, Want::MayCreate) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };

    let existing = tokio::fs::metadata(&path).await.ok();
    if let Some(meta) = &existing {
        if meta.is_dir() {
            return fail((
                StatusCode::BAD_REQUEST,
                "that path is a directory".to_string(),
            ));
        }
        let on_disk = mtime_ms(meta);
        if req.if_mtime.is_some_and(|seen| seen != on_disk) {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "the file changed on disk since it was opened",
                    "mtime": on_disk,
                })),
            )
                .into_response();
        }
    } else if let Some(parent) = path.parent() {
        if let Err(e) = tokio::fs::create_dir_all(parent).await {
            return fail((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot create directory: {e}"),
            ));
        }
    }

    // Written in place so the file keeps its mode, owner and hard links.
    if let Err(e) = tokio::fs::write(&path, &req.content).await {
        return fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("cannot write: {e}"),
        ));
    }
    let mtime = tokio::fs::metadata(&path).await.map_or(0, |m| mtime_ms(&m));

    Json(serde_json::json!({
        "path": path,
        "written": req.content.len(),
        "created": existing.is_none(),
        "mtime": mtime,
        "ok": true,
    }))
    .into_response()
}

/// Query parameters for directory listing
#[derive(Deserialize)]
pub struct ListParams {
    /// Directory path to list
    path: String,
}

/// File entry in a directory listing
#[derive(Serialize)]
struct FileEntry {
    name: String,
    path: String,
    is_dir: bool,
    is_link: bool,
    size: u64,
}

/// List one directory: directories first, then files, by name.
pub async fn list_dir(
    State(state): State<Arc<AppState>>,
    Query(params): Query<ListParams>,
) -> Response {
    let path = match resolve(&state.config.roots, &params.path, Want::Existing) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };

    let mut dir = match tokio::fs::read_dir(&path).await {
        Ok(d) => d,
        Err(e) => return fail((StatusCode::BAD_REQUEST, format!("cannot list: {e}"))),
    };

    let mut entries = Vec::new();
    while let Ok(Some(entry)) = dir.next_entry().await {
        let is_link = entry.file_type().await.is_ok_and(|t| t.is_symlink());
        // Follow links so a linked directory opens as one; a broken link
        // still shows, as an empty file.
        let (is_dir, size) = tokio::fs::metadata(entry.path())
            .await
            .map_or((false, 0), |m| (m.is_dir(), m.len()));
        entries.push(FileEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry.path().display().to_string(),
            is_dir,
            is_link,
            size,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Json(serde_json::json!({
        "path": path,
        "count": entries.len(),
        "entries": entries,
    }))
    .into_response()
}

/// Query parameters for a file-name search
#[derive(Deserialize)]
pub struct FindParams {
    /// Directory to search under
    root: String,
    /// Words that must all appear in the path, in any order
    q: String,
    /// Most results to return
    limit: Option<usize>,
}

/// One search result
#[derive(Serialize)]
pub struct Found {
    /// Absolute path
    pub path: String,
    /// Path relative to the directory searched
    pub rel: String,
}

/// Find files by name under a directory (quick open).
pub async fn find_files(
    State(state): State<Arc<AppState>>,
    Query(params): Query<FindParams>,
) -> Response {
    let root = match resolve(&state.config.roots, &params.root, Want::Existing) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };
    let words: Vec<String> = params.q.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Json(serde_json::json!({ "results": [], "complete": true })).into_response();
    }
    let limit = params.limit.unwrap_or(MAX_FOUND).clamp(1, MAX_FOUND);

    let searched = tokio::task::spawn_blocking(move || walk(&root, &words, limit)).await;
    match searched {
        Ok((results, complete)) => {
            Json(serde_json::json!({ "results": results, "complete": complete })).into_response()
        }
        Err(e) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("search failed: {e}"),
        )),
    }
}

/// Walk a directory tree for paths containing every word. Returns the best
/// matches and whether the whole tree was seen.
pub fn walk(root: &Path, words: &[String], limit: usize) -> (Vec<Found>, bool) {
    let started = Instant::now();
    let mut seen = 0usize;
    let mut complete = true;
    // (name matched, path length) orders the results: a hit in the file name
    // beats one in a directory name, and shorter paths come first.
    let mut hits: Vec<(bool, usize, Found)> = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    'tree: while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            seen += 1;
            if seen > MAX_WALK || started.elapsed() > MAX_SEARCH {
                complete = false;
                break 'tree;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                // Linked directories are not entered, so a loop cannot trap the walk.
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(entry.path());
                }
                continue;
            }
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let rel_lower = rel.to_lowercase();
            if words.iter().all(|w| rel_lower.contains(w)) {
                let name_lower = name.to_lowercase();
                let in_name = words.iter().all(|w| name_lower.contains(w));
                hits.push((
                    in_name,
                    rel.len(),
                    Found {
                        path: path.display().to_string(),
                        rel,
                    },
                ));
            }
        }
    }

    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.truncate(limit);
    (hits.into_iter().map(|(_, _, f)| f).collect(), complete)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch directory that is removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gaia-ide-test-{tag}-{}-{}",
                std::process::id(),
                crate::guard::new_token().get(..8).unwrap_or("x")
            ));
            std::fs::create_dir_all(dir.join("root/sub")).unwrap();
            std::fs::create_dir_all(dir.join("outside")).unwrap();
            std::fs::write(dir.join("root/sub/a.rs"), "fn a() {}").unwrap();
            std::fs::write(dir.join("outside/secret.txt"), "no").unwrap();
            Self(dir.canonicalize().unwrap())
        }
        fn root(&self) -> PathBuf {
            self.0.join("root")
        }
        fn at(&self, rel: &str) -> String {
            self.0.join(rel).display().to_string()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn existing_file_inside_root_resolves() {
        let s = Scratch::new("in");
        let got = resolve(&[s.root()], &s.at("root/sub/a.rs"), Want::Existing).unwrap();
        assert_eq!(got, s.root().join("sub/a.rs"));
    }

    #[test]
    fn outside_and_dotdot_are_refused() {
        let s = Scratch::new("out");
        let roots = [s.root()];
        for raw in [
            s.at("outside/secret.txt"),
            s.at("root/../outside/secret.txt"),
        ] {
            let (status, _) = resolve(&roots, &raw, Want::Existing).unwrap_err();
            assert_eq!(status, StatusCode::FORBIDDEN, "{raw}");
        }
        let (status, _) =
            resolve(&roots, &s.at("root/../outside/new.txt"), Want::MayCreate).unwrap_err();
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = resolve(&roots, "relative/a.rs", Want::Existing).unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn new_file_resolves_only_when_allowed() {
        let s = Scratch::new("new");
        let roots = [s.root()];
        let raw = s.at("root/fresh/deep/new.rs");
        assert_eq!(
            resolve(&roots, &raw, Want::MayCreate).unwrap(),
            s.root().join("fresh/deep/new.rs")
        );
        let (status, _) = resolve(&roots, &raw, Want::Existing).unwrap_err();
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_lead_outside() {
        let s = Scratch::new("link");
        let roots = [s.root()];
        std::os::unix::fs::symlink(s.0.join("outside"), s.root().join("door")).unwrap();
        std::os::unix::fs::symlink(s.0.join("outside/ghost.txt"), s.root().join("ghost")).unwrap();

        // An existing file reached through a link.
        let (status, _) =
            resolve(&roots, &s.at("root/door/secret.txt"), Want::Existing).unwrap_err();
        assert_eq!(status, StatusCode::FORBIDDEN);
        // A new file under a linked directory.
        let (status, _) = resolve(&roots, &s.at("root/door/new.txt"), Want::MayCreate).unwrap_err();
        assert_eq!(status, StatusCode::FORBIDDEN);
        // A link whose target does not exist yet: writing would create it outside.
        let (status, _) = resolve(&roots, &s.at("root/ghost"), Want::MayCreate).unwrap_err();
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[test]
    fn search_matches_all_words_and_ranks_names_first() {
        let s = Scratch::new("find");
        std::fs::create_dir_all(s.root().join("lineage")).unwrap();
        std::fs::write(s.root().join("lineage/notes.md"), "").unwrap();
        std::fs::write(s.root().join("sub/lineage_door.rs"), "").unwrap();
        std::fs::create_dir_all(s.root().join("target")).unwrap();
        std::fs::write(s.root().join("target/lineage.o"), "").unwrap();

        let (found, complete) = walk(&s.root(), &["lineage".to_string()], 10);
        let rels: Vec<&str> = found.iter().map(|f| f.rel.as_str()).collect();
        assert!(complete);
        assert_eq!(rels, ["sub/lineage_door.rs", "lineage/notes.md"]);

        let (found, _) = walk(&s.root(), &["door".to_string(), "sub".to_string()], 10);
        assert_eq!(found.len(), 1);
    }
}
