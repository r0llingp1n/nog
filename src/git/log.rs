use anyhow::Result;
use chrono::{Local, TimeZone};
use git2::{Repository, Sort};

use super::types::CommitInfo;

/// Which refs to seed the revwalk with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkScope {
    /// Every local and remote branch tip — the full graph.
    AllBranches,
    /// The current branch's main line: HEAD restricted to first-parent
    /// history, so merged-in side branches contribute only their merge
    /// commits rather than their full ancestry.
    HeadFirstParent,
}

pub fn walk_commits(
    repo: &Repository,
    max_count: usize,
    scope: WalkScope,
) -> Result<Vec<CommitInfo>> {
    let mut revwalk = repo.revwalk()?;

    match scope {
        WalkScope::AllBranches => {
            // Push all branch heads so we see the full graph
            for branch in repo.branches(None)? {
                let (branch, _) = branch?;
                if let Some(oid) = branch.get().target() {
                    revwalk.push(oid)?;
                }
            }
        }
        WalkScope::HeadFirstParent => {
            // Also covers a detached HEAD. On an unborn HEAD there is nothing
            // to walk, so return empty rather than failing the reload.
            if revwalk.push_head().is_err() {
                return Ok(Vec::new());
            }
            // Restrict to the branch's main line so merged-in side branches
            // don't leak their ancestry back into the view.
            revwalk.simplify_first_parent()?;
        }
    }

    revwalk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;

    let mut commits = Vec::new();
    for oid_result in revwalk {
        let oid = oid_result?;
        let commit = repo.find_commit(oid)?;

        let short_id = format!("{:.7}", oid);
        let summary = commit.summary().unwrap_or("").to_string();
        let author = commit.author();
        let author_name = author.name().unwrap_or("").to_string();
        let author_date = Local
            .timestamp_opt(author.when().seconds(), 0)
            .single()
            .unwrap_or_else(Local::now);
        let parent_oids: Vec<_> = (0..commit.parent_count())
            .filter_map(|i| commit.parent_id(i).ok())
            .collect();

        commits.push(CommitInfo {
            oid,
            short_id,
            summary,
            author_name,
            author_date,
            parent_oids,
        });

        if commits.len() >= max_count {
            break;
        }
    }

    Ok(commits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn git(args: &[&str], cwd: &Path) {
        let status = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .status()
            .expect("git not found or failed");
        assert!(status.success(), "git {:?} failed", args);
    }

    fn git_stdout(args: &[&str], cwd: &Path) -> String {
        String::from_utf8(
            Command::new("git")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_string()
    }

    /// Regression: the branch filter must show the current branch's *main line*
    /// (first-parent history), not its full ancestry — a side branch merged into
    /// main must contribute only its merge commit, not its own side commits.
    #[test]
    fn head_first_parent_hides_merged_side_branch_commits() {
        let base = std::env::temp_dir().join(format!("nog_firstparent_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let local = base.join("local");
        std::fs::create_dir_all(&local).unwrap();
        git(&["init", "-q"], &local);
        git(&["config", "user.email", "t@example.com"], &local);
        git(&["config", "user.name", "Tester"], &local);

        // main: A <- B
        std::fs::write(local.join("f"), "1").unwrap();
        git(&["add", "."], &local);
        git(&["commit", "-qm", "A"], &local);
        std::fs::write(local.join("f"), "2").unwrap();
        git(&["add", "."], &local);
        git(&["commit", "-qm", "B"], &local);
        let main = git_stdout(&["symbolic-ref", "--short", "HEAD"], &local);

        // side: C-side <- D-side (diverged from B), then merged into main as M
        git(&["checkout", "-q", "-b", "side"], &local);
        std::fs::write(local.join("f"), "3").unwrap();
        git(&["add", "."], &local);
        git(&["commit", "-qm", "C-side"], &local);
        std::fs::write(local.join("f"), "4").unwrap();
        git(&["add", "."], &local);
        git(&["commit", "-qm", "D-side"], &local);
        git(&["checkout", "-q", main.as_str()], &local);
        git(&["merge", "--no-ff", "-m", "M", "side"], &local);

        let repo = git2::Repository::open(&local).unwrap();
        let all = walk_commits(&repo, 100, WalkScope::AllBranches).unwrap();
        let head = walk_commits(&repo, 100, WalkScope::HeadFirstParent).unwrap();
        let head_summaries: Vec<&str> = head.iter().map(|c| c.summary.as_str()).collect();

        // The full graph includes every commit, side and main.
        assert_eq!(all.len(), 5, "AllBranches should see A,B,C-side,D-side,M");
        // The first-parent main line is M <- B <- A; the side commits C-side and
        // D-side are reachable from M but not via first-parent, so they hide.
        assert_eq!(head.len(), 3, "first-parent main line should be only A,B,M");
        assert!(head_summaries.contains(&"A"), "expected A in main line");
        assert!(head_summaries.contains(&"B"), "expected B in main line");
        assert!(
            head_summaries.contains(&"M"),
            "expected merge M in main line"
        );
        assert!(
            !head_summaries.iter().any(|&s| s.contains("side")),
            "merged side-branch commits must be hidden by the first-parent filter"
        );
    }
}
