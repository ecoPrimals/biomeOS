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

/// Resolve a file or folder as an entry of its directory: the directory is
/// resolved and checked against the roots, and the name is put back as it
/// is. A link is then the link itself, not what it points to, which is what
/// rename and delete must act on.
pub fn resolve_entry(roots: &[PathBuf], raw: &str, want: Want) -> Result<PathBuf, Refusal> {
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err((StatusCode::BAD_REQUEST, "path must be absolute".to_string()));
    }
    // `file_name` is `None` for a path ending in `..`.
    let (Some(name), Some(parent)) = (path.file_name(), path.parent()) else {
        return Err((
            StatusCode::BAD_REQUEST,
            "path does not name a file or folder".to_string(),
        ));
    };
    let parent = resolve(roots, &parent.to_string_lossy(), want)?;
    let entry = parent.join(name);
    let exists = entry.symlink_metadata().is_ok();
    if want == Want::Existing && !exists {
        return Err((StatusCode::NOT_FOUND, format!("{raw}: not found")));
    }
    Ok(entry)
}

/// A workspace root, or a folder that holds one, is not to be moved.
fn holds_a_root(roots: &[PathBuf], entry: &Path) -> bool {
    roots.iter().any(|root| root.starts_with(entry))
}

/// Request body for a rename
#[derive(Deserialize)]
pub struct RenameRequest {
    /// The file or folder as it is now
    from: String,
    /// Where it should be; folders on the way are created
    to: String,
}

/// Rename or move a file or folder. Nothing is ever replaced.
pub async fn rename(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RenameRequest>,
) -> Response {
    let roots = &state.config.roots;
    let from = match resolve_entry(roots, &req.from, Want::Existing) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };
    let to = match resolve_entry(roots, &req.to, Want::MayCreate) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };
    if holds_a_root(roots, &from) {
        return fail((
            StatusCode::FORBIDDEN,
            "a workspace root cannot be renamed from here".to_string(),
        ));
    }
    if to.starts_with(&from) && to != from {
        return fail((
            StatusCode::BAD_REQUEST,
            "a folder cannot be moved into itself".to_string(),
        ));
    }
    // Checked, then renamed: something created in between by another
    // program would be replaced. A file is moved by link-then-remove below,
    // which closes that gap; a folder cannot be.
    if to.symlink_metadata().is_ok() {
        return fail((
            StatusCode::CONFLICT,
            format!("{} already exists", to.display()),
        ));
    }
    if let Some(parent) = to.parent() {
        if let Err(e) = tokio::fs::create_dir_all(parent).await {
            return fail((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot create directory: {e}"),
            ));
        }
    }
    if let Err(e) = move_without_replacing(&from, &to).await {
        let status = if e.kind() == std::io::ErrorKind::AlreadyExists {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        return fail((status, format!("cannot rename: {e}")));
    }
    Json(serde_json::json!({ "from": from, "to": to, "ok": true })).into_response()
}

/// Move `from` to `to`. A plain file goes by a hard link and then the
/// removal of the old name, because making a link fails when the new name
/// is taken where a rename would silently replace it.
async fn move_without_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    let is_plain_file = tokio::fs::symlink_metadata(from)
        .await
        .is_ok_and(|m| m.is_file());
    if is_plain_file {
        match tokio::fs::hard_link(from, to).await {
            Ok(()) => return tokio::fs::remove_file(from).await,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(e),
            // No hard links here (some filesystems): rename after all.
            Err(_) => {}
        }
    }
    tokio::fs::rename(from, to).await
}

/// Request body for a delete
#[derive(Deserialize)]
pub struct DeleteRequest {
    /// The file or folder to put in the trash
    path: String,
}

/// Delete a file or folder by moving it to the desktop's trash, where it
/// can be brought back. Nothing is ever destroyed from here.
pub async fn delete(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeleteRequest>,
) -> Response {
    let roots = &state.config.roots;
    let entry = match resolve_entry(roots, &req.path, Want::Existing) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };
    if holds_a_root(roots, &entry) {
        return fail((
            StatusCode::FORBIDDEN,
            "a workspace root cannot be deleted from here".to_string(),
        ));
    }
    let Some(home_trash) = trash::home_trash() else {
        return fail((
            StatusCode::NOT_IMPLEMENTED,
            "this system has no trash folder to move it to; delete it in the terminal".to_string(),
        ));
    };
    let moved = tokio::task::spawn_blocking(move || trash::put(&entry, &home_trash)).await;
    match moved {
        Ok(Ok(kept)) => Json(serde_json::json!({ "ok": true, "trashed": kept })).into_response(),
        Ok(Err(why)) => fail((StatusCode::INTERNAL_SERVER_ERROR, why)),
        Err(e) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("delete failed: {e}"),
        )),
    }
}

/// The desktop trash (the freedesktop.org Trash specification), so that a
/// file deleted here shows up in the file manager's trash and can be
/// restored from it.
mod trash {
    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::path::{Path, PathBuf};

    /// The user's own trash: `$XDG_DATA_HOME/Trash`, by default
    /// `~/.local/share/Trash`.
    pub fn home_trash() -> Option<PathBuf> {
        if !cfg!(unix) {
            return None;
        }
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })?;
        Some(data.join("Trash"))
    }

    /// Move `entry` into a trash and return where it now is.
    ///
    /// The home trash is tried first. It only takes what is on the same
    /// disk; for anything else the specification's per-disk trash is used
    /// (`.Trash-<uid>` at the top of that disk).
    pub fn put(entry: &Path, home_trash: &Path) -> Result<PathBuf, String> {
        match put_in(entry, home_trash) {
            Ok(kept) => Ok(kept),
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
                let other = disk_trash(entry).ok_or_else(|| {
                    "it is on another disk than the trash, and that disk has no place for one; delete it in the terminal".to_string()
                })?;
                put_in(entry, &other).map_err(|e| format!("cannot move it to the trash: {e}"))
            }
            Err(e) => Err(format!("cannot move it to the trash: {e}")),
        }
    }

    /// The per-disk trash for `entry`: `.Trash-<uid>` in the highest folder
    /// that is still on the same disk.
    #[cfg(unix)]
    fn disk_trash(entry: &Path) -> Option<PathBuf> {
        use std::os::unix::fs::MetadataExt;
        let meta = entry.symlink_metadata().ok()?;
        let mut top = entry.parent()?;
        while let Some(up) = top.parent() {
            if up.metadata().ok()?.dev() != meta.dev() {
                break;
            }
            top = up;
        }
        // Whose trash: the owner of this process, read from what it owns.
        let uid = std::fs::metadata("/proc/self").ok()?.uid();
        Some(top.join(format!(".Trash-{uid}")))
    }

    #[cfg(not(unix))]
    fn disk_trash(_entry: &Path) -> Option<PathBuf> {
        None
    }

    /// Move `entry` into this trash: write its record, then move it.
    fn put_in(entry: &Path, trash: &Path) -> std::io::Result<PathBuf> {
        let (files, info) = (trash.join("files"), trash.join("info"));
        make_private(&files)?;
        make_private(&info)?;
        let name = entry
            .file_name()
            .map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned());
        let record = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            escape(&entry.to_string_lossy()),
            chrono::Local::now().format("%Y-%m-%dT%H:%M:%S")
        );

        // The record is made first and must be new: that is what keeps two
        // deletions of the same name from landing on each other.
        for n in 1..10_000 {
            let kept_as = if n == 1 {
                name.clone()
            } else {
                format!("{name}.{n}")
            };
            let record_path = info.join(format!("{kept_as}.trashinfo"));
            let mut made = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&record_path)
            {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            made.write_all(record.as_bytes())?;
            let kept = files.join(&kept_as);
            // A leftover with no record would be replaced by the move.
            let moved = if kept.symlink_metadata().is_ok() {
                Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
            } else {
                std::fs::rename(entry, &kept)
            };
            return match moved {
                Ok(()) => Ok(kept),
                Err(e) => {
                    let _ = std::fs::remove_file(&record_path);
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        continue;
                    }
                    Err(e)
                }
            };
        }
        Err(std::io::Error::other(
            "the trash is full of files with this name",
        ))
    }

    /// Make a trash folder that only its owner can look into.
    fn make_private(dir: &Path) -> std::io::Result<()> {
        if dir.is_dir() {
            return Ok(());
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)
    }

    /// Write a path the way a trash record wants it: every byte that is not
    /// a plain letter, digit or one of `-_.~/` as `%XX`.
    fn escape(path: &str) -> String {
        let mut out = String::with_capacity(path.len());
        for byte in path.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
                out.push(char::from(byte));
            } else {
                let _ = write!(out, "%{byte:02X}");
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_path_is_escaped_for_the_record() {
            assert_eq!(escape("/home/k/a b/é.txt"), "/home/k/a%20b/%C3%A9.txt");
        }
    }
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
    fn an_entry_is_the_link_itself_and_its_folder_must_be_inside() {
        let s = Scratch::new("entry");
        let roots = [s.root()];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(s.0.join("outside/secret.txt"), s.root().join("link"))
                .unwrap();
            // As a file to read, the link leads outside and is refused …
            assert!(resolve(&roots, &s.at("root/link"), Want::Existing).is_err());
            // … as an entry to rename or delete, it is just a name in root.
            assert_eq!(
                resolve_entry(&roots, &s.at("root/link"), Want::Existing).unwrap(),
                s.root().join("link")
            );
        }
        assert!(resolve_entry(&roots, &s.at("outside/secret.txt"), Want::Existing).is_err());
        assert!(resolve_entry(&roots, &s.at("root/sub/.."), Want::Existing).is_err());
        assert!(resolve_entry(&roots, &s.at("root/nope.rs"), Want::Existing).is_err());
        assert!(resolve_entry(&roots, &s.at("root/new/dir/x.rs"), Want::MayCreate).is_ok());
        assert!(resolve_entry(&roots, &s.at("outside/x.rs"), Want::MayCreate).is_err());
        assert!(holds_a_root(&roots, &s.root()));
        assert!(holds_a_root(&roots, &s.0));
        assert!(!holds_a_root(&roots, &s.root().join("sub")));
    }

    #[tokio::test]
    async fn a_move_never_replaces_what_is_there() {
        let s = Scratch::new("move");
        let (a, b) = (s.root().join("sub/a.rs"), s.root().join("sub/b.rs"));
        std::fs::write(&b, "fn b() {}").unwrap();
        let taken = move_without_replacing(&a, &b).await.unwrap_err();
        assert_eq!(taken.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "fn b() {}");
        assert!(a.exists());

        let c = s.root().join("sub/c.rs");
        move_without_replacing(&a, &c).await.unwrap();
        assert!(!a.exists());
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "fn a() {}");

        // A folder moves too, with what is in it.
        let moved = s.root().join("moved");
        move_without_replacing(&s.root().join("sub"), &moved)
            .await
            .unwrap();
        assert!(moved.join("c.rs").exists());
    }

    #[test]
    fn a_deleted_file_goes_to_the_trash_with_its_record() {
        let s = Scratch::new("trash");
        let bin = s.0.join("Trash");
        let file = s.root().join("sub/a.rs");

        let kept = trash::put(&file, &bin).unwrap();
        assert!(!file.exists());
        assert_eq!(kept, bin.join("files/a.rs"));
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "fn a() {}");
        let record = std::fs::read_to_string(bin.join("info/a.rs.trashinfo")).unwrap();
        assert!(record.starts_with("[Trash Info]\nPath="), "{record}");
        assert!(
            record.contains(&format!("Path={}\n", file.display())),
            "{record}"
        );
        assert!(record.contains("\nDeletionDate=20"), "{record}");

        // The same name again does not land on the first one.
        std::fs::write(&file, "second").unwrap();
        let kept = trash::put(&file, &bin).unwrap();
        assert_eq!(kept, bin.join("files/a.rs.2"));
        assert!(bin.join("info/a.rs.2.trashinfo").exists());
        assert_eq!(
            std::fs::read_to_string(bin.join("files/a.rs")).unwrap(),
            "fn a() {}"
        );

        // A folder goes whole.
        std::fs::write(s.root().join("sub/in.txt"), "x").unwrap();
        let kept = trash::put(&s.root().join("sub"), &bin).unwrap();
        assert!(kept.join("in.txt").exists());
        assert!(!s.root().join("sub").exists());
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
