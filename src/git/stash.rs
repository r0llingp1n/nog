use anyhow::Result;
use git2::{DiffOptions, Oid, Repository};

use super::diff::{DiffData, DiffFile, DiffHunk, DiffLine};
use super::status::{FileStatus, FileStatusCode};

#[derive(Debug, Clone)]
pub struct StashEntry {
    pub index: usize,
    pub message: String,
    pub oid: Oid,
}

/// List all stash entries.
pub fn list_stashes(repo: &mut Repository) -> Result<Vec<StashEntry>> {
    let mut entries = Vec::new();
    repo.stash_foreach(|index, message, oid| {
        entries.push(StashEntry {
            index,
            message: message.to_string(),
            oid: *oid,
        });
        true
    })?;
    Ok(entries)
}

/// Get the list of files changed in a stash entry.
pub fn stash_files(repo: &Repository, oid: Oid) -> Result<Vec<FileStatus>> {
    let commit = repo.find_commit(oid)?;
    let tree = commit.tree()?;

    let parent_tree = if commit.parent_count() > 0 {
        Some(commit.parent(0)?.tree()?)
    } else {
        None
    };

    let mut opts = DiffOptions::new();
    let diff = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), Some(&mut opts))?;

    let mut files = Vec::new();
    for delta in diff.deltas() {
        let path = delta
            .new_file()
            .path()
            .or_else(|| delta.old_file().path())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        let status_code = match delta.status() {
            git2::Delta::Added => FileStatusCode::Added,
            git2::Delta::Deleted => FileStatusCode::Deleted,
            git2::Delta::Modified => FileStatusCode::Modified,
            git2::Delta::Renamed => FileStatusCode::Renamed,
            git2::Delta::Typechange => FileStatusCode::Typechange,
            _ => FileStatusCode::Modified,
        };

        files.push(FileStatus { path, status_code });
    }

    Ok(files)
}

/// Get the diff for a single file within a stash entry.
pub fn stash_file_diff(repo: &Repository, oid: Oid, path: &str) -> Result<DiffData> {
    let commit = repo.find_commit(oid)?;
    let tree = commit.tree()?;

    let parent_tree = if commit.parent_count() > 0 {
        Some(commit.parent(0)?.tree()?)
    } else {
        None
    };

    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    opts.pathspec(path);

    let diff = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), Some(&mut opts))?;

    let mut files: Vec<DiffFile> = Vec::new();
    for delta_idx in 0..diff.deltas().len() {
        let patch = git2::Patch::from_diff(&diff, delta_idx)?;
        if let Some(patch) = patch {
            let delta = diff.get_delta(delta_idx).unwrap();
            let file_path = delta
                .new_file()
                .path()
                .or_else(|| delta.old_file().path())
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();

            let mut hunks = Vec::new();
            for hunk_idx in 0..patch.num_hunks() {
                let (hunk, _) = patch.hunk(hunk_idx)?;
                let header = String::from_utf8_lossy(hunk.header()).trim().to_string();
                let mut lines = Vec::new();

                for line_idx in 0..patch.num_lines_in_hunk(hunk_idx)? {
                    let line = patch.line_in_hunk(hunk_idx, line_idx)?;
                    lines.push(DiffLine {
                        origin: line.origin(),
                        content: String::from_utf8_lossy(line.content()).to_string(),
                    });
                }

                hunks.push(DiffHunk { header, lines });
            }

            files.push(DiffFile {
                path: file_path,
                hunks,
            });
        }
    }

    Ok(DiffData { files })
}

pub fn apply_stash(repo: &mut Repository, index: usize) -> Result<()> {
    repo.stash_apply(index, None)?;
    Ok(())
}

pub fn pop_stash(repo: &mut Repository, index: usize) -> Result<()> {
    repo.stash_pop(index, None)?;
    Ok(())
}

pub fn drop_stash(repo: &mut Repository, index: usize) -> Result<()> {
    repo.stash_drop(index)?;
    Ok(())
}

/// Stash local tracked changes under `message`, returning `true` when a stash
/// was created.
///
/// On a clean tree (no tracked changes) this is a no-op returning `false`, so a
/// caller never triggers `git stash`'s "No local changes to save" error. This
/// mirrors the guard `sync` (p/P) applies before stashing.
pub fn stash_tracked_changes(repo: &mut Repository, message: &str) -> Result<bool> {
    if !super::status::has_tracked_changes(repo)? {
        return Ok(false);
    }
    let sig = repo.signature()?;
    repo.stash_save(&sig, message, None)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{list_stashes, stash_tracked_changes};
    use crate::git::status;
    use git2::Repository;
    use std::path::Path;
    use std::process::Command;

    fn git(args: &[&str], cwd: &Path) {
        let status = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .status()
            .expect("git not found or failed");
        assert!(status.success(), "git {:?} failed in {:?}", args, cwd);
    }

    fn set_user(cwd: &Path) {
        git(&["config", "user.email", "t@example.com"], cwd);
        git(&["config", "user.name", "Tester"], cwd);
    }

    /// A repo with one tracked file committed and a clean tree.
    fn clean_repo(tag: &str) -> std::path::PathBuf {
        let base = std::env::temp_dir().join(format!(
            "nog_stash_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        git(&["init"], &base);
        set_user(&base);
        std::fs::write(base.join("file.txt"), "base\n").unwrap();
        git(&["add", "file.txt"], &base);
        git(&["commit", "-m", "base"], &base);
        base
    }

    #[test]
    fn clean_tree_is_a_noop_without_error() {
        let base = clean_repo("clean");
        let mut repo = Repository::open(&base).expect("open repo");

        assert!(
            !status::has_tracked_changes(&repo).unwrap(),
            "clean tree reports no tracked changes"
        );
        // Regression: an unguarded `stash_save` errored here with
        // "No local changes to save".
        let stashed = stash_tracked_changes(&mut repo, "nog: test")
            .expect("stashing a clean tree must not error");
        assert!(!stashed, "no stash is created on a clean tree");
        assert!(
            list_stashes(&mut repo).unwrap().is_empty(),
            "no stash entries exist after a clean-tree call"
        );
    }

    #[test]
    fn dirty_tree_creates_a_stash() {
        let base = clean_repo("dirty");
        let mut repo = Repository::open(&base).expect("open repo");

        // Dirty the tracked file.
        std::fs::write(base.join("file.txt"), "changed\n").unwrap();
        assert!(
            status::has_tracked_changes(&repo).unwrap(),
            "modified tracked file reports tracked changes"
        );
        let stashed =
            stash_tracked_changes(&mut repo, "nog: test").expect("stashing a dirty tree succeeds");
        assert!(stashed, "a stash is created when tracked changes exist");
        assert_eq!(
            list_stashes(&mut repo).unwrap().len(),
            1,
            "exactly one stash entry is created"
        );
    }
}
