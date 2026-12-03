use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::json;

pub const LINE_MAX: usize = 200;
pub const TITLE_MAX: usize = 120;
pub const FROM_MAX: usize = 64;
pub const REQUEST_MAX: usize = 16 * 1024;
pub const REQUEST_ID_MAX: usize = 64;
pub const STATUS_MAX: usize = 16 * 1024;
pub const READ_LINES_MAX: usize = 200;
pub const PROMPT_MAX: usize = 4_000;
pub const WHY_MAX: usize = 500;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[derive(Debug, Deserialize)]
struct StatusFile {
    link: String,
    title: String,
    agent: String,
    folder: String,
    state: String,
    last_line: String,
    #[serde(default)]
    last_lines: Vec<String>,
    updated_at: u64,
}

#[derive(Debug, Serialize)]
pub struct TerminalSummary {
    pub id: String,
    pub title: String,
    pub agent: String,
    pub cwd: String,
    pub busy: bool,
    pub last_activity: u64,
}

#[derive(Debug, Serialize)]
pub struct TerminalOutput {
    pub id: String,
    pub title: String,
    pub agent: String,
    pub cwd: String,
    pub state: String,
    pub last_activity: u64,
    pub lines: Vec<String>,
}

pub fn data_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| "no per-user app-data folder".to_string())?;
        if !appdata.is_absolute() {
            return Err("the per-user app-data folder is not absolute".into());
        }
        Ok(appdata.join("Capri"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| "no home folder".to_string())
    }
}

pub fn root(data_dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        data_dir.join("terminals")
    }
    #[cfg(not(windows))]
    {
        data_dir.join(".omher").join("terminals")
    }
}

pub fn validate_paths(data_dir: &Path, more: &[&Path]) -> Result<(), String> {
    let root = root(data_dir);
    #[cfg(windows)]
    {
        for path in [data_dir, root.as_path()]
            .into_iter()
            .chain(more.iter().copied())
        {
            validate_windows_path(data_dir, path)?;
        }
    }
    #[cfg(not(windows))]
    {
        if !data_dir.is_absolute() {
            return Err("terminal share data directory must be absolute".into());
        }
        let omher = data_dir.join(".omher");
        for path in [omher.as_path(), root.as_path()]
            .into_iter()
            .chain(more.iter().copied())
        {
            if path.is_symlink() {
                return Err(
                    "terminal share path is outside its data directory or a symlink".into(),
                );
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn validate_windows_path(data_dir: &Path, path: &Path) -> Result<(), String> {
    use std::path::Component;

    if !data_dir.is_absolute()
        || !path.is_absolute()
        || path.strip_prefix(data_dir).is_err()
        || data_dir
            .components()
            .chain(path.components())
            .any(|c| c == Component::ParentDir)
    {
        return Err("terminal share path is outside its data directory".into());
    }
    let mut current = data_dir.to_path_buf();
    for component in path
        .strip_prefix(data_dir)
        .map_err(|e| e.to_string())?
        .components()
    {
        if !matches!(component, Component::Normal(_)) {
            return Err("terminal share path is outside its data directory".into());
        }
        current.push(component);
        check_windows_component(&current)?;
    }
    check_windows_component(data_dir)?;
    let base = canonicalize_missing(data_dir)?;
    let resolved = canonicalize_missing(path)?;
    if !resolved.starts_with(&base) {
        return Err("terminal share path resolves outside its data directory".into());
    }
    Ok(())
}

#[cfg(windows)]
fn check_windows_component(path: &Path) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;

    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
            Err("terminal share path contains a reparse point".into())
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(windows)]
fn canonicalize_missing(path: &Path) -> Result<PathBuf, String> {
    let mut current = path;
    let mut missing = Vec::new();
    loop {
        match fs::canonicalize(current) {
            Ok(mut resolved) => {
                for component in missing.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(
                    current
                        .file_name()
                        .ok_or_else(|| error.to_string())?
                        .to_os_string(),
                );
                current = current.parent().ok_or_else(|| error.to_string())?;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 10
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
}

fn status_path(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("Invalid terminal id.".into());
    }
    Ok(root(data_dir).join(format!("{id}.json")))
}

fn inbox_path(data_dir: &Path, id: &str) -> PathBuf {
    root(data_dir).join(format!("{id}.inbox"))
}

fn is_reparse_point(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

#[cfg(unix)]
fn effective_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

fn open_checked(data_dir: &Path, path: &Path, max: usize) -> Result<Vec<u8>, String> {
    validate_paths(data_dir, &[path])?;
    let meta = fs::symlink_metadata(path).map_err(|_| "Terminal is not shared.")?;
    if is_reparse_point(&meta) || !meta.is_file() {
        return Err("Terminal share file is not a plain file.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != effective_uid() || meta.mode() & 0o7777 != 0o600 {
            return Err("Terminal share file permissions are not private.".into());
        }
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, FILE_FLAG_OPEN_REPARSE_POINT);
    let file = options
        .open(path)
        .map_err(|_| "Terminal share file could not be opened.")?;
    let meta = file
        .metadata()
        .map_err(|_| "Terminal share file could not be checked.")?;
    if is_reparse_point(&meta) || !meta.is_file() {
        return Err("Terminal share file is not a plain file.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o7777 != 0o600 {
            return Err("Terminal share file permissions are not private.".into());
        }
    }
    if meta.len() > max as u64 {
        return Err("Terminal share file exceeds the size limit.".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Terminal share file could not be read.")?;
    if bytes.len() > max {
        return Err("Terminal share file exceeds the size limit.".into());
    }
    Ok(bytes)
}

fn read_status(data_dir: &Path, id: &str) -> Result<StatusFile, String> {
    check_private_dir(data_dir, &root(data_dir))?;
    let path = status_path(data_dir, id)?;
    let bytes = open_checked(data_dir, &path, STATUS_MAX)?;
    let status: StatusFile =
        serde_json::from_slice(&bytes).map_err(|_| "Terminal status is invalid.")?;
    if status.link != format!("omher://terminal/{id}")
        || !["working", "news", "waiting", "done", "ended"].contains(&status.state.as_str())
    {
        return Err("Terminal is not shared.".into());
    }
    Ok(status)
}

fn check_private_dir(data_dir: &Path, path: &Path) -> Result<(), String> {
    validate_paths(data_dir, &[path])?;
    let meta =
        fs::symlink_metadata(path).map_err(|_| "Terminal share directory could not be opened.")?;
    if is_reparse_point(&meta) || !meta.is_dir() {
        return Err("Terminal share directory is not a plain directory.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != effective_uid() || meta.mode() & 0o777 != 0o700 {
            return Err("Terminal share directory permissions are not private.".into());
        }
    }
    Ok(())
}

fn summary(id: &str, status: &StatusFile) -> TerminalSummary {
    TerminalSummary {
        id: id.to_owned(),
        title: one_line(&clean_text(&status.title), TITLE_MAX),
        agent: one_line(&clean_text(&status.agent), FROM_MAX),
        cwd: one_line(&clean_text(&status.folder), 400),
        busy: status.state == "working",
        last_activity: status.updated_at,
    }
}

pub fn list(data_dir: &Path) -> Result<Vec<TerminalSummary>, String> {
    let root = root(data_dir);
    validate_paths(data_dir, &[])?;
    if !root.exists() {
        return Ok(Vec::new());
    }
    check_private_dir(data_dir, &root)?;
    let mut terminals = Vec::new();
    for entry in fs::read_dir(root).map_err(|_| "Terminal share directory could not be read.")? {
        let entry = entry.map_err(|_| "Terminal share directory could not be read.")?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        if !valid_id(id) {
            continue;
        }
        if let Ok(status) = read_status(data_dir, id) {
            terminals.push(summary(id, &status));
        }
    }
    terminals.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(terminals)
}

pub fn read(data_dir: &Path, id: &str, line_count: usize) -> Result<TerminalOutput, String> {
    if line_count == 0 || line_count > READ_LINES_MAX {
        return Err(format!("lines must be at most {READ_LINES_MAX}."));
    }
    let status = read_status(data_dir, id)?;
    let mut lines = status
        .last_lines
        .iter()
        .rev()
        .take(READ_LINES_MAX)
        .map(|line| one_line(&clean_text(line), LINE_MAX))
        .collect::<Vec<_>>();
    lines.reverse();
    if lines.is_empty() {
        let line = one_line(&clean_text(&status.last_line), LINE_MAX);
        if !line.is_empty() {
            lines.push(line);
        }
    }
    let start = lines.len().saturating_sub(line_count);
    let lines = lines.split_off(start);
    Ok(TerminalOutput {
        id: id.to_owned(),
        title: one_line(&clean_text(&status.title), TITLE_MAX),
        agent: one_line(&clean_text(&status.agent), FROM_MAX),
        cwd: one_line(&clean_text(&status.folder), 400),
        state: status.state,
        last_activity: status.updated_at,
        lines,
    })
}

pub fn send(
    data_dir: &Path,
    id: &str,
    text: &str,
    why: &str,
    session: &str,
) -> Result<String, String> {
    read_status(data_dir, id)?;
    if text.chars().count() > PROMPT_MAX || why.chars().count() > WHY_MAX {
        return Err("Terminal request exceeds the character limit.".into());
    }
    let prompt = clean_text(text);
    let why = one_line(&clean_text(why), WHY_MAX);
    if prompt.trim().is_empty() || prompt.chars().count() > PROMPT_MAX {
        return Err(format!("text must contain 1 to {PROMPT_MAX} characters."));
    }
    if why.is_empty() {
        return Err("why is required.".into());
    }
    let request_id = format!(
        "{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
        uuid::Uuid::new_v4().simple()
    );
    if request_id.len() > REQUEST_ID_MAX {
        return Err("Could not create a terminal request id.".into());
    }
    let inbox = inbox_path(data_dir, id);
    validate_paths(data_dir, &[&inbox])?;
    if !inbox.exists() {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&inbox)
            .map_err(|_| "Terminal inbox could not be created.")?;
    }
    check_private_dir(data_dir, &inbox)?;
    let path = inbox.join(format!("{request_id}.json"));
    validate_paths(data_dir, &[&path])?;
    let request = json!({
        "prompt": prompt,
        "from": "Capri bot",
        "session": session.chars().take(120).collect::<String>(),
        "why": why
    });
    let bytes =
        serde_json::to_vec(&request).map_err(|_| "Terminal request could not be encoded.")?;
    if bytes.len() > REQUEST_MAX {
        return Err("Terminal request exceeds the size limit.".into());
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(&path)
        .map_err(|_| "Terminal request could not be queued.")?;
    file.write_all(&bytes)
        .map_err(|_| "Terminal request could not be queued.")?;
    drop(file);
    validate_paths(data_dir, &[&path])?;
    if read_status(data_dir, id).is_err() {
        let _ = fs::remove_file(&path);
        return Err("Terminal sharing was revoked.".into());
    }
    Ok(request_id)
}

fn one_line(text: &str, max: usize) -> String {
    let flat = text
        .chars()
        .map(|c| {
            if c.is_control() || c.is_whitespace() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut clipped = flat.chars().take(max.saturating_sub(1)).collect::<String>();
    clipped.push('…');
    clipped
}

fn clean_text(text: &str) -> String {
    text.chars()
        .filter(|c| *c == '\n' || !(c.is_control() || format_char(*c)))
        .collect()
}

fn format_char(c: char) -> bool {
    matches!(c as u32,
        0x00ad | 0x0600..=0x0605 | 0x061c | 0x06dd | 0x070f | 0x0890..=0x0891 | 0x08e2 | 0x180e | 0x200b..=0x200f | 0x202a..=0x202e
        | 0x2060..=0x2064 | 0x2066..=0x206f | 0xfeff | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3
        | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture(data_dir: &Path, id: &str, last_line: &str) {
        let root = root(data_dir);
        fs::create_dir_all(&root).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let status = json!({
            "link": format!("omher://terminal/{id}"),
            "title": "Shell",
            "agent": "shell",
            "folder": "~/project",
            "state": "working",
            "started": 1,
            "last_line": last_line,
            "last_lines": [],
            "updated_at": 2
        });
        let path = root.join(format!("{id}.json"));
        fs::write(&path, serde_json::to_vec(&status).unwrap()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    #[test]
    fn unshared_terminal_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        assert!(read(temp.path(), "abcdefgh23", 10).is_err());
        assert!(send(temp.path(), "abcdefgh23", "echo hi", "test", "thread").is_err());
    }

    #[test]
    fn read_returns_only_bounded_shared_output() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path(), "abcdefgh23", &"x".repeat(1000));
        let output = read(temp.path(), "abcdefgh23", READ_LINES_MAX).unwrap();
        assert_eq!(output.lines.len(), 1);
        assert_eq!(output.lines[0].chars().count(), LINE_MAX);
        assert!(read(temp.path(), "abcdefgh23", READ_LINES_MAX + 1).is_err());
        let listed = list(temp.path()).unwrap();
        assert_eq!(listed[0].id, "abcdefgh23");
        assert_eq!(listed[0].title, "Shell");
        assert_eq!(listed[0].agent, "shell");
        assert_eq!(listed[0].cwd, "~/project");
        assert!(listed[0].busy);
        assert_eq!(listed[0].last_activity, 2);
    }

    #[test]
    fn read_returns_only_the_requested_recent_lines() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path(), "abcdefgh23", "latest");
        let path = status_path(temp.path(), "abcdefgh23").unwrap();
        let mut status: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        status["last_lines"] = json!((0..250).map(|i| format!("line-{i}")).collect::<Vec<_>>());
        fs::write(&path, serde_json::to_vec(&status).unwrap()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let output = read(temp.path(), "abcdefgh23", READ_LINES_MAX).unwrap();
        assert_eq!(output.lines.len(), READ_LINES_MAX);
        assert_eq!(output.lines.first().map(String::as_str), Some("line-50"));
        assert_eq!(output.lines.last().map(String::as_str), Some("line-249"));
        assert_eq!(
            read(temp.path(), "abcdefgh23", 2).unwrap().lines,
            vec!["line-248".to_owned(), "line-249".to_owned()]
        );
    }

    #[test]
    fn send_only_queues_and_revoke_blocks_it() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path(), "abcdefgh23", "ready");
        let request_id = send(
            temp.path(),
            "abcdefgh23",
            "run tests",
            "verify the change",
            "thread",
        )
        .unwrap();
        let file = inbox_path(temp.path(), "abcdefgh23").join(format!("{request_id}.json"));
        let request: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        assert_eq!(request["prompt"], "run tests");
        assert_eq!(request["why"], "verify the change");
        assert_eq!(request["from"], "Capri bot");
        assert_eq!(
            read(temp.path(), "abcdefgh23", 1).unwrap().lines[0],
            "ready"
        );
        fs::remove_file(status_path(temp.path(), "abcdefgh23").unwrap()).unwrap();
        assert!(send(temp.path(), "abcdefgh23", "run again", "check", "thread").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn status_symlinks_are_not_read() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path(), "abcdefgh23", "ready");
        let status = status_path(temp.path(), "abcdefgh23").unwrap();
        let original = temp.path().join("status");
        fs::rename(&status, &original).unwrap();
        std::os::unix::fs::symlink(&original, &status).unwrap();
        assert!(read(temp.path(), "abcdefgh23", 1).is_err());
    }
}
