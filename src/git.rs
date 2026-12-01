use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    process::Output,
};

use serde_json::{Value, json};
use tokio::{fs, process::Command};

use crate::{Error, Result, store::ThreadWorktree};

async fn run(directory: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .current_dir(directory)
        .args(args)
        .output()
        .await
        .map_err(Error::from)
}

async fn checked(directory: &Path, args: &[&str]) -> Result<Output> {
    let output = run(directory, args).await?;
    if !output.status.success() {
        return Err(Error::Upstream(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(output)
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

pub async fn create_worktree(
    data_dir: &Path,
    project_dir: &Path,
    thread_id: &str,
    title: &str,
) -> Result<ThreadWorktree> {
    let project_dir = fs::canonicalize(project_dir)
        .await
        .map_err(|_| Error::Invalid("This folder isn't a git repository.".into()))?;
    let root = text(
        &checked(&project_dir, &["rev-parse", "--show-toplevel"])
            .await
            .map_err(|_| Error::Invalid("This folder isn't a git repository.".into()))?,
    );
    let repo = PathBuf::from(root);
    let base = text(&checked(&repo, &["rev-parse", "HEAD"]).await?);
    let branch = format!("capri/{}-{}", slug(title), &uuid::Uuid::new_v4().simple().to_string()[..6]);
    let path = data_dir.join("worktrees").join(thread_id);
    fs::create_dir_all(path.parent().unwrap_or(data_dir)).await?;
    let path_text = path.to_string_lossy().into_owned();
    checked(
        &repo,
        &["worktree", "add", "-b", &branch, &path_text, "HEAD"],
    )
    .await?;
    Ok(ThreadWorktree {
        repo: repo.to_string_lossy().into_owned(),
        branch,
        path: path_text,
        base,
    })
}

fn slug(title: &str) -> String {
    let mut slug = String::new();
    let mut separator = false;
    for ch in title.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            if slug.len() == 24 {
                break;
            }
            slug.push(ch);
            separator = false;
        } else if !slug.is_empty() && !separator && slug.len() < 24 {
            slug.push('-');
            separator = true;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "thread".into() } else { slug.into() }
}

fn validate_relative(path: &str) -> Result<()> {
    let path = Path::new(path);
    if path.as_os_str().is_empty()
        || path.components().any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(Error::Invalid("Path must stay inside the project folder.".into()));
    }
    Ok(())
}

async fn project_path(project: &Path, path: &str) -> Result<PathBuf> {
    validate_relative(path)?;
    let project = project.to_string_lossy();
    let (root, target) = crate::api::canonical_project_path(&project, path).await?;
    if let Ok(parent) = fs::canonicalize(target.parent().unwrap_or(&root)).await
        && !parent.starts_with(&root)
    {
        return Err(Error::Invalid("Path must stay inside the project folder.".into()));
    }
    Ok(target)
}

async fn status_entries(project: &Path) -> Result<(String, Vec<(String, String)>)> {
    let output = checked(project, &["status", "--porcelain=v1", "-z", "--branch"]).await?;
    let raw = String::from_utf8_lossy(&output.stdout);
    let mut parts = raw.split('\0');
    let header = parts.next().unwrap_or_default();
    let branch = header
        .lines()
        .find_map(|line| line.strip_prefix("# branch.head "))
        .unwrap_or("")
        .to_owned();
    let mut entries = Vec::new();
    for entry in parts {
        if entry.len() < 4 {
            continue;
        }
        let state = entry[..2].to_owned();
        let path = entry[3..].to_owned();
        entries.push((state, path));
    }
    Ok((branch, entries))
}

pub async fn status(project: &Path) -> Result<Value> {
    let (branch, entries) = status_entries(project).await?;
    let output = checked(project, &["status", "--porcelain=v1", "-b"]).await?;
    let header = text(&output);
    let ahead = ahead_count(&header);
    let numstat = checked(project, &["diff", "--numstat", "HEAD"]).await?;
    let mut counts = BTreeMap::<String, (u64, u64)>::new();
    for line in String::from_utf8_lossy(&numstat.stdout).lines() {
        let mut fields = line.splitn(3, '\t');
        let added = fields.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let removed = fields.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if let Some(path) = fields.next() {
            counts.insert(path.into(), (added, removed));
        }
    }
    let mut files = Vec::new();
    for (state, path) in entries {
        let (added, removed) = if state == "??" {
            let file = project.join(&path);
            let data = if fs::symlink_metadata(&file).await.is_ok_and(|meta| meta.file_type().is_symlink()) {
                Vec::new()
            } else {
                fs::read(file).await.unwrap_or_default()
            };
            (line_count(&data), 0)
        } else {
            counts.get(&path).copied().unwrap_or_default()
        };
        files.push(json!({"path":path,"status":state,"added":added,"removed":removed}));
    }
    Ok(json!({"branch":branch,"files":files,"ahead":ahead}))
}

fn ahead_count(status: &str) -> u64 {
    status
        .lines()
        .find_map(|line| line.strip_prefix("## "))
        .and_then(|line| line.split_once("ahead ").map(|(_, count)| count))
        .and_then(|count| count.split(|character: char| !character.is_ascii_digit()).next())
        .and_then(|count| count.parse().ok())
        .unwrap_or(0)
}

fn line_count(data: &[u8]) -> u64 {
    if data.is_empty() { return 0; }
    data.iter().filter(|byte| **byte == b'\n').count() as u64
        + u64::from(data.last() != Some(&b'\n'))
}

pub async fn diff(project: &Path, path: Option<&str>) -> Result<String> {
    if let Some(path) = path {
        project_path(project, path).await?;
    }
    let output = match path {
        Some(path) => checked(project, &["diff", "--no-ext-diff", "--no-textconv", "HEAD", "--", path]).await?,
        None => checked(project, &["diff", "--no-ext-diff", "--no-textconv", "HEAD"]).await?,
    };
    let mut result = text(&output);
    let (_, entries) = status_entries(project).await?;
    for (_, file) in entries.into_iter().filter(|(state, file)| state == "??" && path.is_none_or(|path| path == file)) {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let output = run(project, &["diff", "--no-index", "--no-ext-diff", "--no-textconv", "--", null, &file]).await?;
        if output.status.code().is_some_and(|code| code > 1) {
            return Err(Error::Upstream(String::from_utf8_lossy(&output.stderr).trim().into()));
        }
        let untracked = String::from_utf8_lossy(&output.stdout);
        if !result.is_empty() && !untracked.is_empty() { result.push('\n'); }
        result.push_str(&untracked);
    }
    Ok(result)
}

pub async fn revert(project: &Path, path: &str) -> Result<()> {
    let target = project_path(project, path).await?;
    let listing = run(project, &["ls-files", "--error-unmatch", "--", path]).await?;
    if listing.status.success() {
        checked(project, &["restore", "--source=HEAD", "--staged", "--worktree", "--", path]).await?;
    } else {
        if fs::symlink_metadata(&target).await.is_ok() {
            fs::remove_file(target).await?;
        }
    }
    Ok(())
}

pub async fn commit(project: &Path, message: &str) -> Result<()> {
    if message.trim().is_empty() {
        return Err(Error::Invalid("A commit message is required.".into()));
    }
    checked(project, &["add", "-A"]).await?;
    checked(project, &["commit", "-m", message]).await?;
    Ok(())
}

pub async fn push(project: &Path) -> Result<Option<String>> {
    let branch = text(&checked(project, &["rev-parse", "--abbrev-ref", "HEAD"]).await?);
    checked(project, &["push", "-u", "origin", &branch]).await?;
    let remote = run(project, &["remote", "get-url", "origin"]).await?;
    Ok(remote.status.success().then(|| github_compare_url(&text(&remote), &branch)).flatten())
}

pub async fn remove_worktree(worktree: &ThreadWorktree) -> Result<bool> {
    let path = Path::new(&worktree.path);
    let output = checked(path, &["status", "--porcelain=v1", "-z"]).await?;
    if !output.stdout.is_empty() {
        return Ok(false);
    }
    checked(Path::new(&worktree.repo), &["worktree", "remove", &worktree.path]).await?;
    Ok(true)
}

pub fn github_compare_url(remote: &str, branch: &str) -> Option<String> {
    let normalized = if let Some(rest) = remote.strip_prefix("git@github.com:") {
        rest
    } else if let Some(rest) = remote.strip_prefix("ssh://git@github.com/") {
        rest
    } else {
        remote.strip_prefix("https://github.com/")?
    };
    let repo = normalized.trim_end_matches(".git").trim_end_matches('/');
    let mut parts = repo.split('/');
    let owner = parts.next()?;
    let name = parts.next()?;
    if owner.is_empty() || name.is_empty() || parts.next().is_some() {
        return None;
    }
    let branch = url::form_urlencoded::byte_serialize(branch.as_bytes()).collect::<String>();
    Some(format!("https://github.com/{owner}/{name}/compare/{branch}?expand=1"))
}

#[cfg(test)]
mod tests {
    use std::{path::Path, process::Stdio};

    use tokio::{fs, process::Command};

    use super::{
        create_worktree, diff, github_compare_url, remove_worktree, revert, status, commit,
    };

    async fn git(path: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(path)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .expect("git");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    async fn repo() -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("repo directory");
        git(directory.path(), &["init", "-q"]).await;
        git(directory.path(), &["config", "user.name", "Capri Test"]).await;
        git(directory.path(), &["config", "user.email", "capri-test@example.test"]).await;
        fs::write(directory.path().join("tracked.txt"), "before\n")
            .await
            .expect("tracked file");
        git(directory.path(), &["add", "tracked.txt"]).await;
        git(directory.path(), &["commit", "-qm", "initial"]).await;
        directory
    }

    #[tokio::test]
    async fn worktree_creation_records_branch_path_and_repo_head() {
        let repository = repo().await;
        let data = tempfile::tempdir().expect("data directory");
        let base = git(repository.path(), &["rev-parse", "HEAD"]).await;
        let worktree = create_worktree(data.path(), repository.path(), "thread-id", "Fix the parser!")
            .await
            .expect("worktree");
        assert_eq!(worktree.repo, repository.path().to_string_lossy());
        assert_eq!(worktree.base, base);
        assert!(worktree.path.ends_with("worktrees/thread-id"));
        assert!(worktree.branch.starts_with("capri/fix-the-parser-"));
        assert_eq!(git(Path::new(&worktree.path), &["rev-parse", "HEAD"]).await, base);
    }

    #[tokio::test]
    async fn status_diff_revert_and_path_guard_cover_tracked_and_untracked_files() {
        let repository = repo().await;
        fs::write(repository.path().join("tracked.txt"), "before\nafter\n")
            .await
            .expect("edit");
        fs::write(repository.path().join("new.txt"), "new\n")
            .await
            .expect("new file");
        let listed = status(repository.path()).await.expect("status");
        let new_file = listed["files"].as_array().expect("files").iter().find(|file| file["path"] == "new.txt").expect("untracked file");
        assert_eq!(new_file["added"], 1);
        assert!(diff(repository.path(), None).await.expect("diff").contains("+new"));
        revert(repository.path(), "tracked.txt").await.expect("tracked revert");
        revert(repository.path(), "new.txt").await.expect("untracked revert");
        assert_eq!(fs::read_to_string(repository.path().join("tracked.txt")).await.expect("restored"), "before\n");
        assert!(!repository.path().join("new.txt").exists());
        assert!(revert(repository.path(), "../outside.txt").await.is_err());
    }

    #[tokio::test]
    async fn status_counts_ahead_commits_when_the_branch_is_also_behind() {
        let repository = repo().await;
        let remote = tempfile::tempdir().expect("remote directory");
        git(remote.path(), &["init", "--bare", "-q"]).await;
        let branch = git(repository.path(), &["branch", "--show-current"]).await;
        let remote_path = remote.path().to_string_lossy().into_owned();
        git(repository.path(), &["remote", "add", "origin", &remote_path]).await;
        git(repository.path(), &["push", "-u", "origin", &branch]).await;

        fs::write(repository.path().join("tracked.txt"), "local\n")
            .await
            .expect("local change");
        git(repository.path(), &["add", "tracked.txt"]).await;
        git(repository.path(), &["commit", "-qm", "local"]).await;

        git(repository.path(), &["switch", "--detach", "HEAD~1"]).await;
        fs::write(repository.path().join("tracked.txt"), "remote\n")
            .await
            .expect("remote change");
        git(repository.path(), &["add", "tracked.txt"]).await;
        git(repository.path(), &["commit", "-qm", "remote"]).await;
        let destination = format!("HEAD:refs/heads/{branch}");
        git(repository.path(), &["push", "origin", &destination]).await;
        git(repository.path(), &["switch", &branch]).await;
        git(repository.path(), &["fetch", "origin"]).await;

        let status = status(repository.path()).await.expect("status");
        assert_eq!(status["ahead"], 1);
    }

    #[tokio::test]
    async fn commit_and_worktree_removal_keep_dirty_trees() {
        let repository = repo().await;
        fs::write(repository.path().join("tracked.txt"), "committed\n")
            .await
            .expect("edit");
        commit(repository.path(), "save it").await.expect("commit");
        assert_eq!(git(repository.path(), &["log", "-1", "--format=%s"]).await, "save it");

        let data = tempfile::tempdir().expect("data directory");
        let worktree = create_worktree(data.path(), repository.path(), "thread-id", "Save it")
            .await
            .expect("worktree");
        assert!(remove_worktree(&worktree).await.expect("clean remove"));
        let dirty = create_worktree(data.path(), repository.path(), "thread-dirty", "Dirty")
            .await
            .expect("dirty worktree");
        fs::write(Path::new(&dirty.path).join("untracked.txt"), "keep\n")
            .await
            .expect("dirty file");
        assert!(!remove_worktree(&dirty).await.expect("dirty keep"));
        assert!(Path::new(&dirty.path).exists());
    }

    #[test]
    fn github_compare_url_supports_https_and_ssh_remotes() {
        assert_eq!(
            github_compare_url("https://github.com/owner/repo.git", "capri/topic"),
            Some("https://github.com/owner/repo/compare/capri%2Ftopic?expand=1".into())
        );
        assert_eq!(
            github_compare_url("git@github.com:owner/repo.git", "capri/topic"),
            Some("https://github.com/owner/repo/compare/capri%2Ftopic?expand=1".into())
        );
        assert_eq!(github_compare_url("https://gitlab.com/owner/repo.git", "topic"), None);
    }
}
