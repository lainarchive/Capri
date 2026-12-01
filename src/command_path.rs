use std::{env, ffi::OsString, path::PathBuf};

#[cfg(windows)]
use std::{collections::HashSet, ffi::OsStr};
#[cfg(windows)]
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

pub fn resolve_executable(name: &str) -> Option<PathBuf> {
    let search_path = search_path();
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    which::which_in(name, Some(search_path), cwd).ok()
}

pub fn expand_env_vars(value: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut expanded = String::new();
    let mut remainder = value;
    while let Some(start) = remainder.find('%') {
        expanded.push_str(&remainder[..start]);
        let tail = &remainder[start + 1..];
        let Some(end) = tail.find('%') else {
            expanded.push_str(&remainder[start..]);
            return expanded;
        };
        let variable = &tail[..end];
        if let Some(value) = lookup(variable) {
            expanded.push_str(&value);
        } else {
            expanded.push('%');
            expanded.push_str(variable);
            expanded.push('%');
        }
        remainder = &tail[end + 1..];
    }
    expanded.push_str(remainder);
    expanded
}

#[cfg(windows)]
pub(crate) fn child_search_path(additional_path: Option<&OsStr>) -> OsString {
    let mut paths = Vec::new();
    if let Some(additional_path) = additional_path {
        paths.extend(env::split_paths(additional_path));
    }
    paths.extend(windows_search_paths());
    join_paths(unique_paths(paths))
}

#[cfg(windows)]
fn search_path() -> OsString {
    child_search_path(None)
}

#[cfg(not(windows))]
fn search_path() -> OsString {
    env::var_os("PATH").unwrap_or_default()
}

#[cfg(windows)]
fn windows_search_paths() -> Vec<PathBuf> {
    let user_environment = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Environment")
        .ok();
    let machine_environment = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .ok();
    let mut paths = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(environment) = user_environment.as_ref() {
        append_registry_path(
            &mut paths,
            environment,
            user_environment.as_ref(),
            machine_environment.as_ref(),
        );
    }
    if let Some(environment) = machine_environment.as_ref() {
        append_registry_path(
            &mut paths,
            environment,
            user_environment.as_ref(),
            machine_environment.as_ref(),
        );
    }
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        paths.push(PathBuf::from(local_app_data).join("devin/cli/bin"));
    }
    if let Some(app_data) = env::var_os("APPDATA") {
        paths.push(PathBuf::from(app_data).join("npm"));
    }
    unique_paths(paths)
}

#[cfg(windows)]
fn append_registry_path(
    paths: &mut Vec<PathBuf>,
    environment: &RegKey,
    user_environment: Option<&RegKey>,
    machine_environment: Option<&RegKey>,
) {
    let Ok(path) = environment.get_value::<String, _>("Path") else {
        return;
    };
    let path = expand_env_vars(&path, |variable| {
        env::var(variable)
            .ok()
            .or_else(|| {
                user_environment
                    .and_then(|environment| environment.get_value::<String, _>(variable).ok())
            })
            .or_else(|| {
                machine_environment
                    .and_then(|environment| environment.get_value::<String, _>(variable).ok())
            })
    });
    paths.extend(env::split_paths(OsStr::new(&path)));
}

#[cfg(windows)]
fn unique_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|path| {
            seen.insert(
                path.to_string_lossy()
                    .replace('/', "\\")
                    .to_ascii_lowercase(),
            )
        })
        .collect()
}

#[cfg(windows)]
fn join_paths(paths: impl IntoIterator<Item = PathBuf>) -> OsString {
    env::join_paths(paths).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::expand_env_vars;

    #[test]
    fn expands_known_variables_and_preserves_unknown_ones() {
        assert_eq!(
            expand_env_vars(r"%USERPROFILE%\devin;%UNKNOWN%;%%", |name| {
                (name == "USERPROFILE").then(|| r"C:\Users\Jaden".into())
            }),
            r"C:\Users\Jaden\devin;%UNKNOWN%;%%"
        );
    }
}
