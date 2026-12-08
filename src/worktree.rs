//! Isolated `git worktree` execution + unified diff extraction, apply, and discard.
//!
//! Lets subagent workers edit files in a detached temporary worktree so the
//! user's primary working copy is never touched until they inspect and approve
//! the resulting diff.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow};
use serde::Serialize;
use uuid::Uuid;

const MAX_DIFF_BYTES: usize = 256 * 1024;

/// Active temporary git worktree created for an isolated subagent run.
#[derive(Debug, Clone)]
pub struct WorktreeHandle {
    pub repo_root: PathBuf,
    pub worktree_dir: PathBuf,
    /// Relative subpath of the original `cwd` inside `repo_root` (empty when `cwd == repo_root`).
    pub relative_subdir: PathBuf,
}

/// Extracted diff summary & unified patch from an isolated worktree run.
#[derive(Debug, Clone, Serialize)]
pub struct WorktreeDiff {
    pub repo_root: String,
    pub worktree_path: String,
    pub stat: String,
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
    pub diff: String,
    pub truncated: bool,
}

impl WorktreeHandle {
    /// Working directory inside the temporary worktree corresponding to the caller's `cwd`.
    pub fn effective_cwd(&self) -> PathBuf {
        if self.relative_subdir.as_os_str().is_empty() {
            self.worktree_dir.clone()
        } else {
            let sub = self.worktree_dir.join(&self.relative_subdir);
            if sub.is_dir() {
                sub
            } else {
                self.worktree_dir.clone()
            }
        }
    }
}

/// Create a detached temporary `git worktree` rooted at `HEAD` for `cwd`.
pub fn create_worktree(cwd: &Path) -> Result<WorktreeHandle> {
    let top = git_stdout(cwd, &["rev-parse", "--show-toplevel"]).with_context(|| {
        format!(
            "Worktree isolation requires a git repository (not a git repo: {})",
            cwd.display()
        )
    })?;
    let repo_root = PathBuf::from(top.trim());
    let canonical_repo = std::fs::canonicalize(&repo_root).unwrap_or_else(|_| repo_root.clone());
    let canonical_cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let relative_subdir = canonical_cwd
        .strip_prefix(&canonical_repo)
        .map(Path::to_path_buf)
        .unwrap_or_default();

    let id = &Uuid::new_v4().simple().to_string()[..10];
    let worktree_dir = std::env::temp_dir().join(format!("agentmux-wt-{id}"));
    let wt_str = worktree_dir.to_string_lossy().into_owned();

    run_git(
        &repo_root,
        &["worktree", "add", "--detach", &wt_str, "HEAD"],
    )
    .with_context(|| format!("Failed to create temporary git worktree at {wt_str}"))?;

    Ok(WorktreeHandle {
        repo_root,
        worktree_dir,
        relative_subdir,
    })
}

/// Inspect changes made inside `handle.worktree_dir` compared to `HEAD`.
/// Returns `Ok(None)` when the subagent made no file modifications or additions.
pub fn collect_worktree_diff(handle: &WorktreeHandle) -> Result<Option<WorktreeDiff>> {
    // Stage intent-to-add (`-N`) for untracked files (respecting `.gitignore`) so
    // `git diff HEAD` captures newly created files alongside modifications.
    let _ = run_git(&handle.worktree_dir, &["add", "-N", "--all"]);

    let raw_diff = git_stdout(&handle.worktree_dir, &["diff", "--binary", "HEAD"])?;
    if raw_diff.trim().is_empty() {
        return Ok(None);
    }

    let stat = git_stdout(&handle.worktree_dir, &["diff", "--stat", "HEAD"]).unwrap_or_default();
    let numstat =
        git_stdout(&handle.worktree_dir, &["diff", "--numstat", "HEAD"]).unwrap_or_default();
    let (files_changed, insertions, deletions) = parse_numstat(&numstat);

    let (diff, truncated) = if raw_diff.len() > MAX_DIFF_BYTES {
        let mut end = MAX_DIFF_BYTES;
        while end > 0 && !raw_diff.is_char_boundary(end) {
            end -= 1;
        }
        (
            format!(
                "{}\n\n... [diff truncated at {} KB — full changes remain in {}]",
                &raw_diff[..end],
                MAX_DIFF_BYTES / 1024,
                handle.worktree_dir.display()
            ),
            true,
        )
    } else {
        (raw_diff, false)
    };

    Ok(Some(WorktreeDiff {
        repo_root: handle.repo_root.to_string_lossy().into_owned(),
        worktree_path: handle.worktree_dir.to_string_lossy().into_owned(),
        stat: stat.trim().to_string(),
        files_changed,
        insertions,
        deletions,
        diff,
        truncated,
    }))
}

/// Apply all changes from `worktree_path` into `repo_root` via `git apply --3way`,
/// then remove the temporary worktree.
pub fn apply_worktree_changes(repo_root: &Path, worktree_path: &Path) -> Result<String> {
    let _ = run_git(worktree_path, &["add", "-N", "--all"]);
    let patch = git_stdout(worktree_path, &["diff", "--binary", "HEAD"])?;
    if patch.trim().is_empty() {
        let _ = remove_worktree(repo_root, worktree_path);
        return Ok("No changes to apply.".to_string());
    }

    let stat = git_stdout(worktree_path, &["diff", "--stat", "HEAD"]).unwrap_or_default();
    let (files, ins, del) =
        parse_numstat(&git_stdout(worktree_path, &["diff", "--numstat", "HEAD"]).unwrap_or_default());

    let patch_file = std::env::temp_dir().join(format!("agentmux-patch-{}.diff", Uuid::new_v4()));
    std::fs::write(&patch_file, patch.as_bytes())?;
    let patch_str = patch_file.to_string_lossy().into_owned();

    let apply_res = run_git(repo_root, &["apply", "--3way", &patch_str])
        .or_else(|_| run_git(repo_root, &["apply", &patch_str]));
    let _ = std::fs::remove_file(&patch_file);

    apply_res.with_context(|| {
        format!(
            "git apply failed (worktree preserved at {})",
            worktree_path.display()
        )
    })?;

    let _ = remove_worktree(repo_root, worktree_path);
    let summary = if files > 0 {
        format!("Applied {files} file(s) (+{ins} -{del}).")
    } else if !stat.trim().is_empty() {
        format!("Applied worktree patch ({}).", stat.lines().last().unwrap_or(""))
    } else {
        "Applied worktree patch.".to_string()
    };
    Ok(summary)
}

/// Remove a temporary worktree cleanly (both git registration and directory).
pub fn remove_worktree(repo_root: &Path, worktree_path: &Path) -> Result<()> {
    let wt_str = worktree_path.to_string_lossy().into_owned();
    let res = run_git(repo_root, &["worktree", "remove", "--force", &wt_str]);
    if worktree_path.exists() {
        let _ = std::fs::remove_dir_all(worktree_path);
    }
    let _ = run_git(repo_root, &["worktree", "prune"]);
    res
}

fn parse_numstat(numstat: &str) -> (usize, usize, usize) {
    let mut files = 0usize;
    let mut ins = 0usize;
    let mut del = 0usize;
    for line in numstat.lines() {
        let mut parts = line.split('\t');
        let Some(a) = parts.next() else { continue };
        let Some(b) = parts.next() else { continue };
        if parts.next().is_none() {
            continue;
        }
        files += 1;
        ins += a.parse::<usize>().unwrap_or(0);
        del += b.parse::<usize>().unwrap_or(0);
    }
    (files, ins, del)
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<()> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("Failed to execute git {:?}", args))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(anyhow!(
            "git {} failed: {}",
            args.join(" "),
            if stderr.is_empty() {
                format!("exit {:?}", out.status.code())
            } else {
                stderr
            }
        ));
    }
    Ok(())
}

fn git_stdout(cwd: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("Failed to execute git {:?}", args))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(anyhow!(
            "git {} failed: {}",
            args.join(" "),
            if stderr.is_empty() {
                format!("exit {:?}", out.status.code())
            } else {
                stderr
            }
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_numstat_totals() {
        let raw = "12\t3\tsrc/main.rs\n5\t0\tsrc/new.rs\n-\t-\tlogo.png\n";
        assert_eq!(parse_numstat(raw), (3, 17, 3));
    }

    #[test]
    fn worktree_lifecycle_collects_and_applies_modified_and_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();

        run_git(repo, &["init"]).unwrap();
        run_git(repo, &["config", "user.email", "test@agentmux.dev"]).unwrap();
        run_git(repo, &["config", "user.name", "agentmux-test"]).unwrap();
        std::fs::write(repo.join("hello.txt"), "line1\n").unwrap();
        run_git(repo, &["add", "."]).unwrap();
        run_git(repo, &["commit", "-m", "init"]).unwrap();

        let handle = create_worktree(repo).unwrap();
        assert!(handle.worktree_dir.is_dir());

        // Modify an existing file and add a brand-new file inside the isolated worktree.
        std::fs::write(handle.worktree_dir.join("hello.txt"), "line1\nline2\n").unwrap();
        std::fs::write(handle.worktree_dir.join("added.txt"), "brand new\n").unwrap();

        // Main repo is still completely untouched!
        assert_eq!(std::fs::read_to_string(repo.join("hello.txt")).unwrap(), "line1\n");
        assert!(!repo.join("added.txt").exists());

        let diff = collect_worktree_diff(&handle).unwrap().expect("expected diff");
        assert_eq!(diff.files_changed, 2);
        assert_eq!(diff.insertions, 2);
        assert_eq!(diff.deletions, 0);
        assert!(diff.diff.contains("+line2"));
        assert!(diff.diff.contains("+brand new"));

        let msg = apply_worktree_changes(&handle.repo_root, &handle.worktree_dir).unwrap();
        assert!(msg.contains("2 file(s)"));
        assert_eq!(
            std::fs::read_to_string(repo.join("hello.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "line1\nline2\n"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("added.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "brand new\n"
        );
        assert!(!handle.worktree_dir.exists());
    }
}
