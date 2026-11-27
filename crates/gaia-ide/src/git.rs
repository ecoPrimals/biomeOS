// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The changes panel: what git says about the workspace.
//!
//! Status, the committed text of a file (for the diff view), stage, unstage
//! and commit. Everything runs the `git` on this device, in a repository
//! that lies inside the workspace roots.
//!
//! Looking must not act. A repository can name a program for git to run
//! while it reads status (`core.fsmonitor`), so reading is done with that
//! switched off, without taking locks, and through commands that run no
//! filters. Commit is different: it is the user's own click, and it runs the
//! repository's hooks exactly as a commit from the terminal would.
//!
//! There is no push and no discard here. Both are a line in the terminal,
//! and neither can be taken back.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::AppState;
use crate::filesystem::{self, Want};

/// Longest a read (status, show) may take.
const LOOK_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest a change (stage, commit) may take; a commit runs hooks.
const ACT_TIMEOUT: Duration = Duration::from_secs(120);
/// Most changed files listed.
const MAX_FILES: usize = 2000;
/// Largest committed file shown in the diff view.
const MAX_SHOWN: usize = 8 * 1024 * 1024;

type Refusal = (StatusCode, String);

fn fail((status, error): Refusal) -> Response {
    (status, Json(json!({ "error": error }))).into_response()
}

/// What a git run gave back.
struct Ran {
    ok: bool,
    stdout: Vec<u8>,
    stderr: String,
}

/// Run git in `dir`. `looking` runs are the guarded kind described at the
/// top of this file.
async fn git(dir: &Path, looking: bool, args: &[&str]) -> Result<Ran, Refusal> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("-C").arg(dir);
    if looking {
        cmd.args(["-c", "core.fsmonitor=false", "--no-optional-locks"]);
    }
    cmd.args(["-c", "core.quotepath=false", "--no-pager"])
        .args(args)
        // Never wait at a prompt nobody can see.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            (
                StatusCode::NOT_IMPLEMENTED,
                "git is not installed on this device".to_string(),
            )
        } else {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot run git: {e}"),
            )
        }
    })?;
    let patience = if looking { LOOK_TIMEOUT } else { ACT_TIMEOUT };
    let out = tokio::time::timeout(patience, child.wait_with_output())
        .await
        .map_err(|_| {
            (
                StatusCode::GATEWAY_TIMEOUT,
                format!("git did not finish in {} seconds", patience.as_secs()),
            )
        })?
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("git failed: {e}"),
            )
        })?;
    Ok(Ran {
        ok: out.status.success(),
        stdout: out.stdout,
        stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
    })
}

/// The repository that holds `path`, when it lies inside the roots.
///
/// `Ok(None)` when the path is in no repository at all.
async fn repo_of(roots: &[PathBuf], path: &Path) -> Result<Option<PathBuf>, Refusal> {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let ran = git(dir, true, &["rev-parse", "--show-toplevel"]).await?;
    if !ran.ok {
        return Ok(None);
    }
    let top = PathBuf::from(String::from_utf8_lossy(&ran.stdout).trim());
    let top = top.canonicalize().unwrap_or(top);
    if roots.iter().any(|root| top.starts_with(root)) {
        Ok(Some(top))
    } else {
        // Its other files are not this IDE's to list or to stage.
        Err((
            StatusCode::FORBIDDEN,
            format!(
                "this folder belongs to a repository that starts outside the workspace roots ({})",
                top.display()
            ),
        ))
    }
}

/// A repository the page named: inside the roots, and the top of a
/// repository, not just any folder.
async fn named_repo(roots: &[PathBuf], raw: &str) -> Result<PathBuf, Refusal> {
    let path = filesystem::resolve(roots, raw, Want::Existing)?;
    match repo_of(roots, &path).await? {
        Some(top) if top == path => Ok(top),
        _ => Err((
            StatusCode::BAD_REQUEST,
            "that folder is not the top of a git repository".to_string(),
        )),
    }
}

/// One changed file.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct Change {
    /// Path inside the repository.
    path: String,
    /// What is staged: a letter (`M`, `A`, `D`, `R`, …) or `.` for nothing.
    staged: char,
    /// What is changed and not staged, the same way; `?` for a new file git
    /// does not track yet.
    unstaged: char,
    /// Both sides changed it and git could not join them.
    conflict: bool,
    /// The name it had before, when it was renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
}

/// What `git status` said.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
struct Status {
    /// Branch name; `None` when no branch is checked out.
    branch: Option<String>,
    /// The branch it follows, when it follows one.
    upstream: Option<String>,
    /// Commits here that the followed branch does not have.
    ahead: u64,
    /// Commits there that are not here.
    behind: u64,
    files: Vec<Change>,
    /// More files changed than are listed.
    clipped: bool,
}

/// Read `git status --porcelain=v2 --branch -z`.
fn parse_status(raw: &[u8]) -> Status {
    let text = String::from_utf8_lossy(raw);
    let mut status = Status::default();
    let mut records = text.split('\0');
    while let Some(record) = records.next() {
        let (kind, rest) = record.split_once(' ').unwrap_or((record, ""));
        let change = match kind {
            "#" => {
                header(&mut status, rest);
                continue;
            }
            // 1 XY sub mH mI mW hH hI path
            "1" => tracked(rest, 7, false),
            // 2 XY sub mH mI mW hH hI Xscore path, then the old path
            "2" => tracked(rest, 8, false).map(|mut change| {
                change.from = records.next().map(str::to_string);
                change
            }),
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => tracked(rest, 9, true),
            "?" => Some(Change {
                path: rest.to_string(),
                staged: '.',
                unstaged: '?',
                conflict: false,
                from: None,
            }),
            _ => None,
        };
        if let Some(change) = change {
            if status.files.len() < MAX_FILES {
                status.files.push(change);
            } else {
                status.clipped = true;
            }
        }
    }
    status
}

fn header(status: &mut Status, rest: &str) {
    if let Some(head) = rest.strip_prefix("branch.head ") {
        status.branch = (head != "(detached)").then(|| head.to_string());
    } else if let Some(upstream) = rest.strip_prefix("branch.upstream ") {
        status.upstream = Some(upstream.to_string());
    } else if let Some(counts) = rest.strip_prefix("branch.ab ") {
        let mut parts = counts.split(' ');
        let count = |part: Option<&str>| {
            part.and_then(|p| p.get(1..))
                .and_then(|n| n.parse().ok())
                .unwrap_or(0)
        };
        status.ahead = count(parts.next());
        status.behind = count(parts.next());
    }
}

/// A tracked file's record: the two status letters, then `skip` fields in
/// all before the path (which may hold spaces).
fn tracked(rest: &str, skip: usize, conflict: bool) -> Option<Change> {
    let mut letters = rest.chars();
    let staged = letters.next()?;
    let unstaged = letters.next()?;
    let path = rest.splitn(skip + 1, ' ').nth(skip)?;
    Some(Change {
        path: path.to_string(),
        staged,
        unstaged,
        conflict,
        from: None,
    })
}

/// Query for status and for the committed text of a file.
#[derive(Deserialize)]
pub struct PathParams {
    /// A folder or file inside the repository.
    path: String,
}

/// What has changed in the repository that holds this folder.
pub async fn status(
    State(state): State<Arc<AppState>>,
    Query(params): Query<PathParams>,
) -> Response {
    let roots = &state.config.roots;
    let path = match filesystem::resolve(roots, &params.path, Want::Existing) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };
    let repo = match repo_of(roots, &path).await {
        Ok(Some(repo)) => repo,
        Ok(None) => return Json(json!({ "repo": null })).into_response(),
        Err(r) => return fail(r),
    };
    let ran = match git(&repo, true, &["status", "--porcelain=v2", "--branch", "-z"]).await {
        Ok(ran) => ran,
        Err(r) => return fail(r),
    };
    if !ran.ok {
        return fail((StatusCode::INTERNAL_SERVER_ERROR, ran.stderr));
    }
    let status = parse_status(&ran.stdout);
    Json(json!({ "repo": repo, "status": status })).into_response()
}

/// The text of a file as it was last committed, for the diff view.
///
/// `content` is `null` when the file is not in the last commit (it is new).
pub async fn committed(
    State(state): State<Arc<AppState>>,
    Query(params): Query<PathParams>,
) -> Response {
    let roots = &state.config.roots;
    // The file itself may be gone (deleted, not yet committed); its place
    // must still be inside the roots.
    let path = match filesystem::resolve(roots, &params.path, Want::MayCreate) {
        Ok(p) => p,
        Err(r) => return fail(r),
    };
    let Some(parent) = path.parent().filter(|p| p.is_dir()) else {
        return Json(json!({ "repo": null, "content": null })).into_response();
    };
    let repo = match repo_of(roots, parent).await {
        Ok(Some(repo)) => repo,
        Ok(None) => return Json(json!({ "repo": null, "content": null })).into_response(),
        Err(r) => return fail(r),
    };
    let Some(rel) = path.strip_prefix(&repo).ok().and_then(Path::to_str) else {
        return fail((
            StatusCode::BAD_REQUEST,
            "path is not inside the repository".to_string(),
        ));
    };
    // `cat-file` gives the stored bytes and runs no filter or converter.
    let spec = format!("HEAD:{rel}");
    let ran = match git(&repo, true, &["cat-file", "blob", &spec]).await {
        Ok(ran) => ran,
        Err(r) => return fail(r),
    };
    if !ran.ok {
        return Json(json!({ "repo": repo, "rel": rel, "content": null })).into_response();
    }
    if ran.stdout.len() > MAX_SHOWN {
        return fail((
            StatusCode::PAYLOAD_TOO_LARGE,
            "the committed file is too large to show".to_string(),
        ));
    }
    match String::from_utf8(ran.stdout) {
        Ok(content) => {
            Json(json!({ "repo": repo, "rel": rel, "content": content })).into_response()
        }
        Err(_) => fail((
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "the committed file is not text".to_string(),
        )),
    }
}

/// Files to stage or unstage.
#[derive(Deserialize)]
pub struct PathsRequest {
    /// The top of the repository.
    repo: String,
    /// Paths inside it.
    paths: Vec<String>,
}

/// Run a git command over paths the page named. They go after `--`, so none
/// can be read as an option, and git refuses any that leave the repository.
async fn over_paths(state: &AppState, req: &PathsRequest, before: &[&str]) -> Response {
    let repo = match named_repo(&state.config.roots, &req.repo).await {
        Ok(repo) => repo,
        Err(r) => return fail(r),
    };
    if req.paths.is_empty() {
        return fail((StatusCode::BAD_REQUEST, "no paths given".to_string()));
    }
    let mut args: Vec<&str> = before.to_vec();
    args.push("--");
    args.extend(req.paths.iter().map(String::as_str));
    match git(&repo, false, &args).await {
        Ok(ran) if ran.ok => Json(json!({ "ok": true })).into_response(),
        Ok(ran) => fail((StatusCode::BAD_REQUEST, ran.stderr)),
        Err(r) => fail(r),
    }
}

/// Stage files: they go into the next commit as they are now.
pub async fn stage(State(state): State<Arc<AppState>>, Json(req): Json<PathsRequest>) -> Response {
    over_paths(&state, &req, &["add", "-A"]).await
}

/// Unstage files: they stay changed on disk, out of the next commit.
pub async fn unstage(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PathsRequest>,
) -> Response {
    // `reset` also works in a repository that has no commit yet.
    over_paths(&state, &req, &["reset", "-q"]).await
}

/// A commit to make.
#[derive(Deserialize)]
pub struct CommitRequest {
    /// The top of the repository.
    repo: String,
    /// The message.
    message: String,
}

/// Commit what is staged, and only that.
pub async fn commit(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CommitRequest>,
) -> Response {
    let repo = match named_repo(&state.config.roots, &req.repo).await {
        Ok(repo) => repo,
        Err(r) => return fail(r),
    };
    let message = req.message.trim();
    if message.is_empty() {
        return fail((
            StatusCode::BAD_REQUEST,
            "write a message for the commit".to_string(),
        ));
    }
    match git(&repo, false, &["commit", "-m", message]).await {
        Ok(ran) if ran.ok => {
            let said = String::from_utf8_lossy(&ran.stdout);
            let first = said.lines().next().unwrap_or("").to_string();
            Json(json!({ "ok": true, "summary": first })).into_response()
        }
        Ok(ran) => {
            // "nothing to commit" comes on stdout, hook failures on stderr.
            let said = String::from_utf8_lossy(&ran.stdout);
            let why = if ran.stderr.is_empty() {
                said.trim().to_string()
            } else {
                ran.stderr
            };
            fail((StatusCode::BAD_REQUEST, why))
        }
        Err(r) => fail(r),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_read_field_by_field() {
        let raw = concat!(
            "# branch.oid 5cb11290aa\0",
            "# branch.head main\0",
            "# branch.upstream forgejo/main\0",
            "# branch.ab +3 -1\0",
            "1 .M N... 100644 100644 100644 aaa bbb src/agent.rs\0",
            "1 A. N... 000000 100644 100644 000 ccc notes with spaces.md\0",
            "2 R. N... 100644 100644 100644 ddd ddd R100 src/new name.rs\0src/old.rs\0",
            "u UU N... 100644 100644 100644 100644 e1 e2 e3 both.txt\0",
            "? scratch/\0",
        );
        let status = parse_status(raw.as_bytes());
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("forgejo/main"));
        assert_eq!((status.ahead, status.behind), (3, 1));
        let seen: Vec<(&str, char, char, bool)> = status
            .files
            .iter()
            .map(|c| (c.path.as_str(), c.staged, c.unstaged, c.conflict))
            .collect();
        assert_eq!(
            seen,
            [
                ("src/agent.rs", '.', 'M', false),
                ("notes with spaces.md", 'A', '.', false),
                ("src/new name.rs", 'R', '.', false),
                ("both.txt", 'U', 'U', true),
                ("scratch/", '.', '?', false),
            ]
        );
        assert_eq!(status.files[2].from.as_deref(), Some("src/old.rs"));
        assert!(!status.clipped);
    }

    #[test]
    fn a_detached_head_and_no_upstream_are_said_plainly() {
        let status = parse_status(b"# branch.oid abc\0# branch.head (detached)\0");
        assert_eq!(status, Status::default());
    }

    /// A scratch repository under a scratch root.
    struct Scratch(PathBuf);

    impl Scratch {
        async fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gaia-ide-git-{name}-{}-{:x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(dir.join("repo/src")).unwrap();
            let dir = dir.canonicalize().unwrap();
            let scratch = Self(dir);
            let repo = scratch.repo();
            for args in [
                &["init", "-q", "-b", "main"][..],
                &["config", "user.name", "Test"],
                &["config", "user.email", "test@example.invalid"],
                &["config", "commit.gpgsign", "false"],
            ] {
                assert!(git(&repo, false, args).await.unwrap().ok);
            }
            scratch
        }
        fn repo(&self) -> PathBuf {
            self.0.join("repo")
        }
        fn roots(&self) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn status_of(repo: &Path) -> Status {
        let ran = git(repo, true, &["status", "--porcelain=v2", "--branch", "-z"])
            .await
            .unwrap();
        assert!(ran.ok, "{}", ran.stderr);
        parse_status(&ran.stdout)
    }

    #[tokio::test]
    async fn a_file_goes_from_new_to_staged_to_committed() {
        let s = Scratch::new("flow").await;
        let repo = s.repo();
        std::fs::write(repo.join("src/a file.txt"), "one\n").unwrap();

        assert_eq!(
            repo_of(&s.roots(), &repo.join("src")).await.unwrap(),
            Some(repo.clone())
        );
        let status = status_of(&repo).await;
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.files.len(), 1);
        assert_eq!(status.files[0].unstaged, '?');

        assert!(
            git(&repo, false, &["add", "-A", "--", "src/a file.txt"])
                .await
                .unwrap()
                .ok
        );
        let status = status_of(&repo).await;
        assert_eq!(
            (status.files[0].path.as_str(), status.files[0].staged),
            ("src/a file.txt", 'A')
        );

        // Unstaging works before there is any commit.
        assert!(
            git(&repo, false, &["reset", "-q", "--", "src/a file.txt"])
                .await
                .unwrap()
                .ok
        );
        assert_eq!(status_of(&repo).await.files[0].unstaged, '?');

        assert!(
            git(&repo, false, &["add", "-A", "--", "src/a file.txt"])
                .await
                .unwrap()
                .ok
        );
        assert!(
            git(&repo, false, &["commit", "-m", "first"])
                .await
                .unwrap()
                .ok
        );
        assert!(status_of(&repo).await.files.is_empty());

        std::fs::write(repo.join("src/a file.txt"), "two\n").unwrap();
        let status = status_of(&repo).await;
        assert_eq!(
            (status.files[0].staged, status.files[0].unstaged),
            ('.', 'M')
        );
        let was = git(&repo, true, &["cat-file", "blob", "HEAD:src/a file.txt"])
            .await
            .unwrap();
        assert_eq!(was.stdout, b"one\n");
    }

    #[tokio::test]
    async fn looking_does_not_run_what_the_repository_names() {
        let s = Scratch::new("fsmonitor").await;
        let repo = s.repo();
        let proof = s.0.join("ran");
        let hook = s.0.join("hook.sh");
        std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", proof.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let hook_text = hook.display().to_string();
        assert!(
            git(&repo, false, &["config", "core.fsmonitor", &hook_text])
                .await
                .unwrap()
                .ok
        );
        std::fs::write(repo.join("src/x.txt"), "x\n").unwrap();

        let status = status_of(&repo).await;
        assert_eq!(status.files.len(), 1);
        assert!(
            !proof.exists(),
            "status ran the repository's fsmonitor program"
        );
    }

    #[tokio::test]
    async fn a_repository_that_starts_outside_the_roots_is_refused() {
        let s = Scratch::new("outside").await;
        let repo = s.repo();
        // Only a subfolder of the repository is a root.
        let roots = vec![repo.join("src")];
        let refused = repo_of(&roots, &repo.join("src")).await.unwrap_err();
        assert_eq!(refused.0, StatusCode::FORBIDDEN);
        // A folder in no repository is simply "none".
        assert_eq!(repo_of(&s.roots(), &s.0).await.unwrap(), None);
        // And a subfolder is not accepted where the top is asked for.
        let not_top = named_repo(&s.roots(), &repo.join("src").display().to_string()).await;
        assert_eq!(not_top.unwrap_err().0, StatusCode::BAD_REQUEST);
    }
}
