use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use similar::TextDiff;
use tokio::fs;
use uuid::Uuid;

use crate::{
    Error, Result,
    store::{ChatMessage, Store},
};

const DIFF_LINES_MAX: usize = 1200;

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CheckpointIndex {
    #[serde(default)]
    files: BTreeMap<String, CheckpointEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CheckpointEntry {
    path: String,
    sha256_before: Option<String>,
    sha256_after: Option<String>,
}

pub struct Snapshot {
    root: PathBuf,
    directory: PathBuf,
    pending: PathBuf,
    files: BTreeMap<String, Vec<u8>>,
    indexed: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UndoResult {
    pub files: Vec<String>,
}

pub async fn begin(
    store: &Store,
    thread: &str,
    turn: &str,
    project_dir: Option<&str>,
) -> Result<Option<Snapshot>> {
    let Some(project_dir) = project_dir else {
        return Ok(None);
    };
    let root = fs::canonicalize(project_dir)
        .await
        .map_err(|_| Error::Invalid("Project folder is unavailable for checkpoints.".into()))?;
    if !root.is_dir() {
        return Err(Error::Invalid(
            "Project folder is unavailable for checkpoints.".into(),
        ));
    }
    let checkpoints = store.data_dir().join("checkpoints");
    fs::create_dir_all(&checkpoints).await?;
    #[cfg(unix)]
    fs::set_permissions(
        &checkpoints,
        std::fs::Permissions::from_mode(0o700),
    )
    .await?;
    let directory = checkpoints.join(thread).join(turn);
    let index = read_index(&directory).await?;
    let files = snapshot_project(&root).await?;
    let pending = directory.join("pending").join(Uuid::new_v4().to_string());
    for (path, bytes) in &files {
        if index.files.contains_key(path) {
            continue;
        }
        let destination = safe_join(&pending, path)?;
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).await?;
        }
        fs::write(destination, bytes).await?;
    }
    Ok(Some(Snapshot {
        root,
        directory,
        pending,
        files,
        indexed: index.files.keys().cloned().collect(),
    }))
}

pub async fn finish(snapshot: Snapshot) -> Result<Vec<serde_json::Value>> {
    let after = snapshot_project(&snapshot.root).await?;
    let paths: BTreeSet<_> = snapshot
        .files
        .keys()
        .chain(after.keys())
        .cloned()
        .collect();
    let mut index = read_index(&snapshot.directory).await?;
    let mut diffs = Vec::new();
    for path in paths {
        let before = snapshot.files.get(&path);
        let current = after.get(&path);
        if before.map(|bytes| sha256(bytes)) == current.map(|bytes| sha256(bytes)) {
            continue;
        }
        if !snapshot.indexed.contains(&path) && !index.files.contains_key(&path) {
            if before.is_some() {
                let staged = safe_join(&snapshot.pending, &path)?;
                let original = safe_join(&snapshot.directory.join("originals"), &path)?;
                if let Some(parent) = original.parent() {
                    fs::create_dir_all(parent).await?;
                }
                fs::rename(staged, original).await?;
            }
            index.files.insert(
                path.clone(),
                CheckpointEntry {
                    path: path.clone(),
                    sha256_before: before.map(|bytes| sha256(bytes)),
                    sha256_after: current.map(|bytes| sha256(bytes)),
                },
            );
        } else if let Some(entry) = index.files.get_mut(&path) {
            entry.sha256_after = current.map(|bytes| sha256(bytes));
        }
        let after_path = safe_join(&snapshot.directory.join("after"), &path)?;
        if let Some(bytes) = current {
            if let Some(parent) = after_path.parent() {
                fs::create_dir_all(parent).await?;
            }
            fs::write(&after_path, bytes).await?;
        } else if fs::symlink_metadata(&after_path).await.is_ok() {
            fs::remove_file(&after_path).await?;
        }
        if let Some(entry) = index.files.get(&path) {
            diffs.push(diff_file(
                entry,
                before.map(Vec::as_slice).unwrap_or_default(),
                current.map(Vec::as_slice).unwrap_or_default(),
            ));
        }
    }
    write_index(&snapshot.directory, &index).await?;
    let _ = fs::remove_dir_all(&snapshot.pending).await;
    Ok(diffs)
}

pub async fn turn_diff(data_dir: &Path, thread: &str, turn: &str) -> Result<Vec<serde_json::Value>> {
    let directory = data_dir.join("checkpoints").join(thread).join(turn);
    let index = read_index(&directory).await?;
    let mut files = Vec::new();
    for entry in index.files.values() {
        if entry.sha256_before == entry.sha256_after {
            continue;
        }
        let before = match entry.sha256_before.as_ref() {
            Some(_) => fs::read(safe_join(&directory.join("originals"), &entry.path)?).await?,
            None => Vec::new(),
        };
        let after = match entry.sha256_after.as_ref() {
            Some(_) => fs::read(safe_join(&directory.join("after"), &entry.path)?).await?,
            None => Vec::new(),
        };
        files.push(diff_file(entry, &before, &after));
    }
    Ok(files)
}

pub async fn transcript_diffs(
    data_dir: &Path,
    thread: &str,
    messages: &[ChatMessage],
) -> Result<Vec<Vec<serde_json::Value>>> {
    let mut turns = Vec::new();
    let mut user = None;
    let mut assistant = None;
    for (index, message) in messages.iter().enumerate() {
        if message.kind.is_some() {
            continue;
        }
        match message.role.as_str() {
            "user" => {
                if let (Some(turn), Some(answer)) = (user.take(), assistant.take()) {
                    turns.push((answer, turn));
                }
                user = Some(message.id.clone());
            }
            "assistant" => assistant = Some(index),
            _ => {}
        }
    }
    if let (Some(turn), Some(answer)) = (user, assistant) {
        turns.push((answer, turn));
    }

    let mut diffs = vec![Vec::new(); messages.len()];
    for (answer, turn) in turns {
        diffs[answer] = turn_diff(data_dir, thread, &turn).await?;
    }
    Ok(diffs)
}

pub async fn undo_turn(
    data_dir: &Path,
    thread: &str,
    turn: &str,
    project_dir: &str,
    force: bool,
) -> Result<UndoResult> {
    let directory = data_dir.join("checkpoints").join(thread).join(turn);
    let index = read_index(&directory).await?;
    if index.files.is_empty() {
        return Ok(UndoResult::default());
    }
    let root = fs::canonicalize(project_dir)
        .await
        .map_err(|_| Error::Invalid("Project folder is unavailable for undo.".into()))?;
    for entry in index.files.values() {
        let target = safe_join(&root, &entry.path)?;
        let current = read_current_file(&root, &target).await?;
        if current.as_deref().map(sha256) != entry.sha256_after && !force {
            return Err(Error::Busy(format!(
                "{} changed after this turn; confirm a forced undo.",
                entry.path
            )));
        }
    }
    let mut restored = Vec::new();
    for entry in index.files.values() {
        let target = safe_join(&root, &entry.path)?;
        match entry.sha256_before.as_ref() {
            Some(_) => {
                let original =
                    fs::read(safe_join(&directory.join("originals"), &entry.path)?).await?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).await?;
                }
                let parent = target
                    .parent()
                    .ok_or_else(|| Error::Invalid("Invalid checkpoint path.".into()))?;
                let canonical_parent = fs::canonicalize(parent).await?;
                if !canonical_parent.starts_with(&root) {
                    return Err(Error::Invalid(
                        "Checkpoint path escapes the project folder.".into(),
                    ));
                }
                let temporary = target.with_extension(format!("capri-undo-{}", Uuid::new_v4()));
                fs::write(&temporary, original).await?;
                fs::rename(temporary, &target).await?;
            }
            None => match fs::symlink_metadata(&target).await {
                Ok(metadata) if metadata.file_type().is_file() => fs::remove_file(&target).await?,
                Ok(_) => {
                    return Err(Error::Invalid(format!(
                        "Refusing to remove non-file checkpoint path {}.",
                        entry.path
                    )));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            },
        }
        restored.push(entry.path.clone());
    }
    let _ = fs::remove_dir_all(directory).await;
    Ok(UndoResult { files: restored })
}

async fn read_current_file(root: &Path, target: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(target).await {
        Ok(metadata) if metadata.file_type().is_file() => {
            let resolved = fs::canonicalize(target).await?;
            if !resolved.starts_with(root) {
                return Err(Error::Invalid(
                    "Checkpoint path escapes the project folder.".into(),
                ));
            }
            Ok(Some(fs::read(resolved).await?))
        }
        Ok(_) => Err(Error::Invalid(
            "Refusing to undo through a non-file checkpoint path.".into(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn snapshot_project(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let mut entries = fs::read_dir(&directory).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).await?;
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                pending.push(path);
            } else if metadata.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .map_err(|_| Error::Invalid("Checkpoint path escaped the project.".into()))?;
                let relative = relative
                    .to_str()
                    .ok_or_else(|| Error::Invalid("Checkpoint paths must be valid UTF-8.".into()))?;
                validate_relative(relative)?;
                files.insert(relative.to_owned(), fs::read(path).await?);
            }
        }
    }
    Ok(files)
}

fn safe_join(root: &Path, relative: &str) -> Result<PathBuf> {
    validate_relative(relative)?;
    Ok(root.join(relative))
}

fn validate_relative(relative: &str) -> Result<()> {
    let path = Path::new(relative);
    if path.is_absolute()
        || path.components().any(|component| {
            !matches!(component, Component::Normal(_))
        })
    {
        return Err(Error::Invalid("Invalid checkpoint path.".into()));
    }
    Ok(())
}

async fn read_index(directory: &Path) -> Result<CheckpointIndex> {
    match fs::read(directory.join("index.json")).await {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(CheckpointIndex {
                files: BTreeMap::new(),
            })
        }
        Err(error) => Err(error.into()),
    }
}

async fn write_index(directory: &Path, index: &CheckpointIndex) -> Result<()> {
    fs::create_dir_all(directory).await?;
    let bytes = serde_json::to_vec_pretty(index)?;
    let temporary = directory.join(format!("index-{}.tmp", Uuid::new_v4()));
    fs::write(&temporary, bytes).await?;
    fs::rename(temporary, directory.join("index.json")).await?;
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn diff_file(entry: &CheckpointEntry, before: &[u8], after: &[u8]) -> serde_json::Value {
    let kind = match (entry.sha256_before.is_some(), entry.sha256_after.is_some()) {
        (false, true) => "add",
        (true, false) => "delete",
        _ => "update",
    };
    let (lines, added, removed, more) =
        match (std::str::from_utf8(before), std::str::from_utf8(after)) {
            (Ok(before), Ok(after)) => {
                let diff = TextDiff::from_lines(before, after)
                    .unified_diff()
                    .context_radius(3)
                    .to_string();
                let mut all = diff.lines().map(str::to_owned).collect::<Vec<_>>();
                if all.first().is_some_and(|line| line.starts_with("--- "))
                    && all.get(1).is_some_and(|line| line.starts_with("+++ "))
                {
                    all.drain(..2);
                }
                let added = all.iter().filter(|line| line.starts_with('+')).count();
                let removed = all.iter().filter(|line| line.starts_with('-')).count();
                let more = all.len().saturating_sub(DIFF_LINES_MAX);
                (
                    all.into_iter().take(DIFF_LINES_MAX).collect::<Vec<_>>(),
                    added,
                    removed,
                    more,
                )
            }
            _ => (
                vec!["Binary file changed; contents are not shown.".into()],
                0,
                0,
                0,
            ),
        };
    let mut value = serde_json::json!({
        "path":entry.path,
        "kind":kind,
        "lines":lines,
        "added":added,
        "removed":removed
    });
    if more > 0 {
        value["more"] = serde_json::json!(more);
    }
    value
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn checkpoints_directory_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let store = Store::open(data.path()).await.expect("store");
        let _snapshot = begin(
            &store,
            "thread",
            "turn",
            Some(&project.path().to_string_lossy()),
        )
        .await
        .expect("checkpoint begins");

        let mode = fs::metadata(data.path().join("checkpoints"))
            .await
            .expect("checkpoints directory")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn new_file_diff_includes_added_content() {
        let entry = CheckpointEntry {
            path: "phase6-scratch.txt".into(),
            sha256_before: None,
            sha256_after: Some("after".into()),
        };
        let diff = diff_file(&entry, b"", b"edited contents");

        assert!(diff["lines"].as_array().is_some_and(|lines| {
            lines
                .iter()
                .any(|line| line.as_str() == Some("+edited contents"))
        }));
        assert_eq!(diff["added"], 1);
    }

    #[tokio::test]
    async fn undo_restores_existing_and_deletes_new_files() {
        let data = tempdir().expect("data directory");
        let project = tempdir().expect("project directory");
        fs::write(project.path().join("existing.txt"), b"before")
            .await
            .expect("initial file");
        let store = Store::open(data.path()).await.expect("store");
        let snapshot = begin(&store, "thread", "turn", project.path().to_str()).await
            .expect("checkpoint before")
            .expect("project checkpoint");
        fs::write(project.path().join("existing.txt"), b"after")
            .await
            .expect("edit file");
        fs::write(project.path().join("created.txt"), b"new")
            .await
            .expect("create file");
        finish(snapshot).await.expect("checkpoint after");
        let result = undo_turn(
            data.path(),
            "thread",
            "turn",
            project.path().to_str().expect("project path"),
            false,
        )
        .await
        .expect("undo");
        assert_eq!(result.files.len(), 2);
        assert_eq!(fs::read(project.path().join("existing.txt")).await.expect("restored"), b"before");
        assert!(!project.path().join("created.txt").exists());
    }

    #[tokio::test]
    async fn undo_refuses_changed_files_unless_forced() {
        let data = tempdir().expect("data directory");
        let project = tempdir().expect("project directory");
        fs::write(project.path().join("file.txt"), b"before")
            .await
            .expect("initial file");
        let store = Store::open(data.path()).await.expect("store");
        let snapshot = begin(&store, "thread", "turn", project.path().to_str()).await
            .expect("checkpoint before")
            .expect("project checkpoint");
        fs::write(project.path().join("file.txt"), b"after")
            .await
            .expect("edit file");
        finish(snapshot).await.expect("checkpoint after");
        fs::write(project.path().join("file.txt"), b"later")
            .await
            .expect("external edit");
        assert!(undo_turn(
            data.path(),
            "thread",
            "turn",
            project.path().to_str().expect("project path"),
            false,
        )
        .await
        .is_err());
        undo_turn(
            data.path(),
            "thread",
            "turn",
            project.path().to_str().expect("project path"),
            true,
        )
        .await
        .expect("forced undo");
        assert_eq!(fs::read(project.path().join("file.txt")).await.expect("restored"), b"before");
    }

    #[tokio::test]
    async fn transcript_diffs_restore_the_checkpoint_on_the_final_assistant_row() {
        use crate::store::{ChatMessage, ToolRun};

        let data = tempdir().expect("data directory");
        let project = tempdir().expect("project directory");
        let file = project.path().join("menu.js");
        fs::write(&file, "before\n").await.expect("initial file");
        let store = Store::open(data.path()).await.expect("store");
        let snapshot = begin(
            &store,
            "thread",
            "user-turn",
            Some(&project.path().to_string_lossy()),
        )
        .await
        .expect("checkpoint")
        .expect("snapshot");
        fs::write(&file, "after\n").await.expect("changed file");
        finish(snapshot).await.expect("finish checkpoint");

        let message = |id: &str, role: &str, tools: Vec<ToolRun>| ChatMessage {
            id: id.into(),
            role: role.into(),
            content: String::new(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools,
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: 0,
        };
        let messages = vec![
            message("user-turn", "user", Vec::new()),
            message(
                "intermediate",
                "assistant",
                vec![ToolRun {
                    id: "read".into(),
                    name: "read_file".into(),
                    args: serde_json::json!({"path":"menu.js"}),
                    ok: true,
                    output: String::new(),
                }],
            ),
            message("answer", "assistant", Vec::new()),
        ];

        let diffs = transcript_diffs(data.path(), "thread", &messages)
            .await
            .expect("transcript diffs");
        assert!(diffs[1].is_empty());
        assert_eq!(diffs[2].len(), 1);
        assert_eq!(diffs[2][0]["path"], "menu.js");
        assert_eq!(diffs[2][0]["added"], 1);
        assert_eq!(diffs[2][0]["removed"], 1);
    }
}
