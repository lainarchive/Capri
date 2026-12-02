use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    process::{Output, Stdio},
};

use serde_json::{Value, json};
use tokio::{fs, process::Command};

use crate::{Error, Result, store::ThreadWorktree};

async fn run(directory: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .arg("--literal-pathspecs")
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

async fn empty_tree(directory: &Path) -> Result<String> {
    let mut child = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("mktree")
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    drop(child.stdin.take());
    let output = child.wait_with_output().await?;
    if !output.status.success() {
        return Err(Error::Upstream(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(text(&output))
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

async fn repo_paths(project: &Path) -> Result<(PathBuf, PathBuf)> {
    let project = fs::canonicalize(project).await?;
    let root = text(
        &checked(&project, &["rev-parse", "--show-toplevel"]).await?,
    );
    let root = fs::canonicalize(root).await?;
    if !project.starts_with(&root) {
        return Err(Error::Invalid("Project folder is outside its git repository.".into()));
    }
    Ok((root, project))
}

fn project_scope(root: &Path, project: &Path) -> Result<String> {
    let relative = project
        .strip_prefix(root)
        .map_err(|_| Error::Invalid("Project folder is outside its git repository.".into()))?;
    if relative.as_os_str().is_empty() {
        Ok(".".into())
    } else {
        Ok(relative.to_string_lossy().replace('\\', "/"))
    }
}

async fn project_path(project: &Path, path: &str) -> Result<(PathBuf, PathBuf)> {
    validate_relative(path)?;
    let (root, project) = repo_paths(project).await?;
    let (_, target) = crate::api::canonical_project_path(&root.to_string_lossy(), path).await?;
    if !target.starts_with(&root) || !target.starts_with(&project) {
        return Err(Error::Invalid("Path must stay inside the project folder.".into()));
    }
    if let Ok(parent) = fs::canonicalize(target.parent().unwrap_or(&root)).await
        && (!parent.starts_with(&root) || !parent.starts_with(&project))
    {
        return Err(Error::Invalid("Path must stay inside the project folder.".into()));
    }
    Ok((root, target))
}

async fn status_entries(
    root: &Path,
    scope: &str,
) -> Result<(String, Vec<(String, String, Option<String>)>)> {
    let output = checked(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--untracked-files=all",
            "--",
            scope,
        ],
    )
    .await?;
    let raw = String::from_utf8_lossy(&output.stdout);
    let mut parts = raw.split('\0');
    let header = parts.next().unwrap_or_default();
    let branch = header
        .strip_prefix("## ")
        .map(|line| {
            if line == "HEAD (no branch)" {
                return "";
            }
            let line = line.strip_suffix(" (no branch)").unwrap_or(line);
            line.strip_prefix("No commits yet on ")
                .unwrap_or_else(|| line.split("...").next().unwrap_or(line))
        })
        .unwrap_or("")
        .to_owned();
    let mut entries = Vec::new();
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let state = entry[..2].to_owned();
        let path = entry[3..].to_owned();
        let original = if entry.as_bytes().first().is_some_and(|state| matches!(*state, b'R' | b'C'))
            || entry.as_bytes().get(1).is_some_and(|state| matches!(*state, b'R' | b'C'))
        {
            parts.next().map(str::to_owned)
        } else {
            None
        };
        entries.push((state, path, original));
    }
    Ok((branch, entries))
}

pub async fn status(project: &Path) -> Result<Value> {
    let (root, project) = repo_paths(project).await?;
    let scope = project_scope(&root, &project)?;
    let (branch, entries) = status_entries(&root, &scope).await?;
    let output = checked(&root, &["status", "--porcelain=v1", "-b", "--", &scope]).await?;
    let header = text(&output);
    let ahead = ahead_count(&header);
    let has_head = run(&root, &["rev-parse", "--verify", "HEAD"]).await?.status.success();
    let mut numstats = Vec::new();
    if has_head {
        numstats.push(checked(&root, &["diff", "--numstat", "HEAD", "--", &scope]).await?.stdout);
    } else {
        numstats.push(checked(&root, &["diff", "--cached", "--numstat", "--", &scope]).await?.stdout);
        numstats.push(checked(&root, &["diff", "--numstat", "--", &scope]).await?.stdout);
    }
    let mut counts = BTreeMap::<String, (u64, u64)>::new();
    for numstat in numstats {
        for line in String::from_utf8_lossy(&numstat).lines() {
            let mut fields = line.splitn(3, '\t');
            let added = fields.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let removed = fields.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            if let Some(path) = fields.next() {
                let count = counts.entry(path.into()).or_default();
                count.0 += added;
                count.1 += removed;
            }
        }
    }
    let mut files = Vec::new();
    for (state, path, _) in entries {
        let (added, removed) = if state == "??" {
            let file = root.join(&path);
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
    let (root, project) = repo_paths(project).await?;
    let scope = project_scope(&root, &project)?;
    let requested_path = path;
    if let Some(path) = requested_path {
        project_path(&project, path).await?;
    }
    let path = requested_path.unwrap_or(&scope);
    let mut result = if run(&root, &["rev-parse", "--verify", "HEAD"]).await?.status.success() {
        text(&checked(&root, &["diff", "--no-ext-diff", "--no-textconv", "HEAD", "--", path]).await?)
    } else {
        let empty_tree = empty_tree(&root).await?;
        text(&checked(&root, &["diff", "--no-ext-diff", "--no-textconv", &empty_tree, "--", path]).await?)
    };
    let (_, entries) = status_entries(&root, &scope).await?;
    for (_, file, _) in entries
        .into_iter()
        .filter(|(state, file, _)| state == "??" && requested_path.is_none_or(|path| path == file.as_str()))
    {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let output = run(&root, &["diff", "--no-index", "--no-ext-diff", "--no-textconv", "--", null, &file]).await?;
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
    let (_, target) = project_path(project, path).await?;
    let (root, project) = repo_paths(project).await?;
    let scope = project_scope(&root, &project)?;
    let (_, entries) = status_entries(&root, &scope).await?;
    if let Some(original) = entries.iter().find_map(|(state, file, original)| {
        (file == path && state.contains('R')).then_some(original.as_deref()).flatten()
    }) {
        if fs::symlink_metadata(root.join(original)).await.is_ok() {
            return Err(Error::Invalid(format!(
                "Reverting this rename would overwrite {original}, which has new changes."
            )));
        }
        let revision = format!("HEAD:{original}");
        if run(&root, &["cat-file", "-e", &revision]).await?.status.success() {
            checked(&root, &["restore", "--source=HEAD", "--staged", "--worktree", "--", original]).await?;
        }
    }
    let revision = format!("HEAD:{path}");
    if run(&root, &["cat-file", "-e", &revision]).await?.status.success() {
        checked(&root, &["restore", "--source=HEAD", "--staged", "--worktree", "--", path]).await?;
        return Ok(());
    }
    if run(&root, &["ls-files", "--error-unmatch", "--", path]).await?.status.success() {
        checked(&root, &["rm", "--cached", "--force", "--", path]).await?;
    }
    if let Ok(metadata) = fs::symlink_metadata(&target).await {
        if metadata.is_dir() {
            fs::remove_dir_all(target).await?;
        } else {
            fs::remove_file(target).await?;
        }
    }
    Ok(())
}

pub async fn commit(project: &Path, message: &str) -> Result<()> {
    if message.trim().is_empty() {
        return Err(Error::Invalid("A commit message is required.".into()));
    }
    let (root, project) = repo_paths(project).await?;
    let scope = project_scope(&root, &project)?;
    checked(&root, &["add", "-A", "--", &scope]).await?;
    checked(&root, &["commit", "-m", message, "--", &scope]).await?;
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
    if !fs::try_exists(path).await? {
        checked(Path::new(&worktree.repo), &["worktree", "prune"]).await?;
        return Ok(true);
    }
    let output = checked(path, &["status", "--porcelain=v1", "-z"]).await?;
    if !output.stdout.is_empty() {
        return Ok(false);
    }
    checked(Path::new(&worktree.repo), &["worktree", "remove", &worktree.path]).await?;
    Ok(true)
}

pub async fn remove_worktree_force(worktree: &ThreadWorktree) -> Result<()> {
    let path = Path::new(&worktree.path);
    if !fs::try_exists(path).await? {
        checked(Path::new(&worktree.repo), &["worktree", "prune"]).await?;
    } else {
        checked(
            Path::new(&worktree.repo),
            &["worktree", "remove", "--force", &worktree.path],
        )
        .await?;
    }
    Ok(())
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
    let mut url = url::Url::parse("https://github.com").ok()?;
    {
        let mut segments = url.path_segments_mut().ok()?;
        segments.clear().push(owner).push(name).push("compare");
        for segment in branch.split('/') {
            segments.push(segment);
        }
    }
    url.query_pairs_mut().append_pair("expand", "1");
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use std::{path::Path, process::Stdio};

    use tokio::{fs, process::Command};

    use super::{
        create_worktree, diff, github_compare_url, remove_worktree, remove_worktree_force, revert,
        status, commit,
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
    async fn revert_treats_glob_characters_as_literal_paths() {
        let repository = repo().await;
        fs::write(repository.path().join("a*.js"), "before a\n")
            .await
            .expect("literal file");
        fs::write(repository.path().join("ab.js"), "before ab\n")
            .await
            .expect("matching file");
        git(repository.path(), &["add", "a*.js", "ab.js"]).await;
        git(repository.path(), &["commit", "-qm", "add javascript files"]).await;
        fs::write(repository.path().join("a*.js"), "changed a\n")
            .await
            .expect("edit literal file");
        fs::write(repository.path().join("ab.js"), "changed ab\n")
            .await
            .expect("edit matching file");

        revert(repository.path(), "a*.js").await.expect("literal revert");
        assert_eq!(
            fs::read_to_string(repository.path().join("a*.js"))
                .await
                .expect("restored literal file"),
            "before a\n"
        );
        assert_eq!(
            fs::read_to_string(repository.path().join("ab.js"))
                .await
                .expect("other file remains"),
            "changed ab\n"
        );
    }

    #[tokio::test]
    async fn git_operations_use_repository_relative_paths_for_subfolder_projects() {
        let repository = repo().await;
        let project = repository.path().join("sub");
        fs::create_dir_all(&project).await.expect("subfolder");
        let file = project.join("x.txt");
        fs::write(&file, "before\n").await.expect("initial file");
        git(repository.path(), &["add", "sub/x.txt"]).await;
        git(repository.path(), &["commit", "-qm", "add subfolder file"]).await;
        fs::write(&file, "after\n").await.expect("edit file");

        let listed = status(&project).await.expect("subfolder status");
        assert!(listed["files"].as_array().expect("files").iter().any(|file| file["path"] == "sub/x.txt"));
        assert!(diff(&project, Some("sub/x.txt")).await.expect("subfolder diff").contains("+after"));
        revert(&project, "sub/x.txt").await.expect("subfolder revert");
        assert_eq!(fs::read_to_string(file).await.expect("restored file"), "before\n");
        assert!(revert(&project, "tracked.txt").await.is_err());
    }

    #[tokio::test]
    async fn status_parses_the_v1_branch_header_and_renamed_path_once() {
        let repository = repo().await;
        let branch = git(repository.path(), &["branch", "--show-current"]).await;
        git(repository.path(), &["mv", "tracked.txt", "renamed.txt"]).await;

        let listed = status(repository.path()).await.expect("status");
        assert_eq!(listed["branch"], branch);
        let paths = listed["files"].as_array().expect("files")
            .iter().map(|file| file["path"].as_str().expect("path").to_owned())
            .collect::<Vec<_>>();
        assert_eq!(paths, ["renamed.txt"]);
    }

    #[tokio::test]
    async fn status_returns_no_branch_name_for_detached_head() {
        let repository = repo().await;
        git(repository.path(), &["switch", "--detach", "HEAD"]).await;
        assert_eq!(status(repository.path()).await.expect("status")["branch"], "");
    }

    #[tokio::test]
    async fn status_parses_the_unborn_branch_header() {
        let repository = tempfile::tempdir().expect("repository");
        git(repository.path(), &["init", "-q"]).await;
        let branch = git(repository.path(), &["symbolic-ref", "--short", "HEAD"]).await;
        assert_eq!(status(repository.path()).await.expect("status")["branch"], branch);
    }

    #[tokio::test]
    async fn diff_shows_staged_files_before_the_first_commit() {
        let repository = tempfile::tempdir().expect("repository");
        git(repository.path(), &["init", "-q"]).await;
        fs::write(repository.path().join("new.txt"), "first line\n")
            .await
            .expect("file");
        git(repository.path(), &["add", "new.txt"]).await;

        assert!(diff(repository.path(), None).await.expect("initial diff").contains("+first line"));
    }

    #[tokio::test]
    async fn unborn_repository_diff_uses_the_working_tree_content() {
        let repository = tempfile::tempdir().expect("repository");
        git(repository.path(), &["init", "-q"]).await;
        let file = repository.path().join("new.txt");
        fs::write(&file, "one\n").await.expect("initial file");
        git(repository.path(), &["add", "new.txt"]).await;
        fs::write(&file, "two\n").await.expect("working tree edit");

        let output = diff(repository.path(), None).await.expect("diff before first commit");
        assert!(output.contains("+two"));
        assert!(!output.contains("+one"));
    }

    #[tokio::test]
    async fn untracked_files_in_new_directories_are_listed_and_revertable() {
        let repository = repo().await;
        let path = repository.path().join("new-dir/nested.txt");
        fs::create_dir_all(path.parent().expect("parent")).await.expect("directory");
        fs::write(&path, "one\ntwo\n").await.expect("file");

        let listed = status(repository.path()).await.expect("status");
        let file = listed["files"].as_array().expect("files").iter()
            .find(|file| file["path"] == "new-dir/nested.txt").expect("nested file");
        assert_eq!(file["added"], 2);
        revert(repository.path(), "new-dir/nested.txt").await.expect("revert nested file");
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn revert_removes_a_staged_file_that_is_not_in_head() {
        let repository = repo().await;
        let path = repository.path().join("staged-new.txt");
        fs::write(&path, "new\n").await.expect("file");
        git(repository.path(), &["add", "staged-new.txt"]).await;

        revert(repository.path(), "staged-new.txt").await.expect("revert staged addition");
        assert!(!path.exists());
        assert_eq!(git(repository.path(), &["status", "--porcelain"]).await, "");
    }

    #[tokio::test]
    async fn revert_restores_a_staged_deletion_from_head() {
        let repository = repo().await;
        git(repository.path(), &["rm", "tracked.txt"]).await;

        revert(repository.path(), "tracked.txt").await.expect("restore staged deletion");
        assert_eq!(
            fs::read_to_string(repository.path().join("tracked.txt"))
                .await
                .expect("restored file"),
            "before\n"
        );
        assert_eq!(git(repository.path(), &["status", "--porcelain"]).await, "");
    }

    #[tokio::test]
    async fn revert_restores_the_source_of_a_staged_rename() {
        let repository = repo().await;
        git(repository.path(), &["mv", "tracked.txt", "renamed.txt"]).await;

        revert(repository.path(), "renamed.txt").await.expect("revert staged rename");
        assert_eq!(
            fs::read_to_string(repository.path().join("tracked.txt"))
                .await
                .expect("restored original"),
            "before\n"
        );
        assert!(!repository.path().join("renamed.txt").exists());
        assert_eq!(git(repository.path(), &["status", "--porcelain"]).await, "");
    }

    #[tokio::test]
    async fn revert_does_not_overwrite_a_new_file_at_a_renamed_source() {
        let repository = repo().await;
        let original = repository.path().join("tracked.txt");
        let renamed = repository.path().join("moved.txt");
        git(repository.path(), &["mv", "tracked.txt", "moved.txt"]).await;
        fs::write(&original, "new local work\n").await.expect("new original path");
        let before_status = git(repository.path(), &["status", "--porcelain"]).await;

        let error = revert(repository.path(), "moved.txt").await.expect_err("avoid overwrite");

        assert!(error.to_string().contains(
            "Reverting this rename would overwrite tracked.txt, which has new changes."
        ));
        assert_eq!(fs::read_to_string(&original).await.expect("new file remains"), "new local work\n");
        assert_eq!(fs::read_to_string(&renamed).await.expect("renamed file remains"), "before\n");
        assert_eq!(git(repository.path(), &["status", "--porcelain"]).await, before_status);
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

    #[tokio::test]
    async fn subfolder_commit_leaves_other_project_changes_modified() {
        let repository = repo().await;
        let project = repository.path().join("sub");
        fs::create_dir_all(&project).await.expect("project folder");
        fs::write(project.join("x.txt"), "before\n").await.expect("subfolder file");
        fs::write(repository.path().join("top.txt"), "before\n").await.expect("top-level file");
        git(repository.path(), &["add", "sub/x.txt", "top.txt"]).await;
        git(repository.path(), &["commit", "-m", "add project files"]).await;
        fs::write(project.join("x.txt"), "after\n").await.expect("edit project file");
        fs::write(repository.path().join("top.txt"), "after\n").await.expect("edit top-level file");

        commit(&project, "commit subfolder only").await.expect("scoped commit");

        assert_eq!(git(repository.path(), &["show", "HEAD:sub/x.txt"]).await, "after");
        assert_eq!(git(repository.path(), &["show", "HEAD:top.txt"]).await, "before");
        let repository_status = status(repository.path()).await.expect("repository status");
        assert!(repository_status["files"].as_array().expect("files").iter().any(|file| {
            file["path"] == "top.txt" && file["status"].as_str().is_some_and(|value| value.contains('M'))
        }));
        assert!(status(&project).await.expect("project status")["files"]
            .as_array().expect("project files").is_empty());
    }

    #[tokio::test]
    async fn missing_worktree_is_pruned_and_reported_removed() {
        let repository = repo().await;
        let data = tempfile::tempdir().expect("data directory");
        let worktree = create_worktree(data.path(), repository.path(), "thread-missing", "Missing")
            .await.expect("worktree");
        fs::remove_dir_all(&worktree.path).await.expect("remove worktree directory");

        assert!(remove_worktree(&worktree).await.expect("pruned worktree"));
        let listed = git(repository.path(), &["worktree", "list", "--porcelain"]).await;
        assert!(!listed.contains(&worktree.path));
    }

    #[tokio::test]
    async fn force_remove_discards_a_failed_compare_worktree_without_deleting_branch() {
        let repository = repo().await;
        let data = tempfile::tempdir().expect("data directory");
        let worktree = create_worktree(data.path(), repository.path(), "thread-force", "Force").await.expect("worktree");
        fs::write(Path::new(&worktree.path).join("partial.txt"), "partial").await.expect("dirty file");
        remove_worktree_force(&worktree).await.expect("force remove");
        assert!(!Path::new(&worktree.path).exists());
        assert_eq!(git(repository.path(), &["branch", "--list", &worktree.branch]).await, worktree.branch);
    }

    #[test]
    fn github_compare_url_supports_https_and_ssh_remotes() {
        assert_eq!(
            github_compare_url("https://github.com/owner/repo.git", "capri/topic"),
            Some("https://github.com/owner/repo/compare/capri/topic?expand=1".into())
        );
        assert_eq!(
            github_compare_url("git@github.com:owner/repo.git", "capri/topic"),
            Some("https://github.com/owner/repo/compare/capri/topic?expand=1".into())
        );
        assert_eq!(
            github_compare_url("https://github.com/owner/repo.git", "capri/a branch#1"),
            Some("https://github.com/owner/repo/compare/capri/a%20branch%231?expand=1".into())
        );
        assert_eq!(github_compare_url("https://gitlab.com/owner/repo.git", "topic"), None);
    }
}
