use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: Option<u16>,
}

pub fn parse_target(input: &str) -> Result<Target, String> {
    if input.is_empty()
        || input.len() > 255
        || !input.bytes().all(|b| b.is_ascii_alphanumeric() || b"._@:-".contains(&b))
    {
        return Err("SSH host contains unsupported characters".into());
    }
    let (host, port) = match input.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => {
            let port = port.parse::<u16>().map_err(|_| "SSH port must be between 1 and 65535")?;
            if port == 0 {
                return Err("SSH port must be between 1 and 65535".into());
            }
            (host, Some(port))
        }
        Some(_) if input.contains(':') => return Err("SSH host must be [user@]host[:port]".into()),
        _ => (input, None),
    };
    let (user, hostname) = host.split_once('@').map_or((None, host), |(user, hostname)| (Some(user), hostname));
    if hostname.is_empty()
        || hostname.starts_with('-')
        || hostname.contains(':')
        || user.is_some_and(|user| user.is_empty() || user.starts_with('-'))
        || hostname.contains('@')
    {
        return Err("SSH host must be [user@]host[:port]".into());
    }
    Ok(Target { host: host.to_string(), port })
}

pub fn ssh_args(target: &Target) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-t"),
        OsString::from("-o"),
        OsString::from("BatchMode=yes"),
        OsString::from("-o"),
        OsString::from("PreferredAuthentications=publickey"),
        OsString::from("-o"),
        OsString::from("PasswordAuthentication=no"),
        OsString::from("-o"),
        OsString::from("KbdInteractiveAuthentication=no"),
    ];
    if let Some(port) = target.port {
        args.extend([OsString::from("-p"), OsString::from(port.to_string())]);
    }
    args.extend([OsString::from("--"), OsString::from(&target.host)]);
    args
}

pub fn configured_hosts(contents: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    let mut in_host = false;
    for raw in contents.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let mut words = line.split_whitespace();
        let Some(directive) = words.next() else { continue };
        if directive.eq_ignore_ascii_case("host") {
            in_host = true;
            for host in words {
                if host.contains(['*', '?', '!']) || parse_target(host).is_err() {
                    continue;
                }
                if !hosts.iter().any(|h| h == host) {
                    hosts.push(host.to_string());
                }
            }
        } else if directive.eq_ignore_ascii_case("match") {
            in_host = false;
        } else if !in_host {
            continue;
        }
    }
    hosts
}

pub fn hosts(home: &Path) -> Result<Vec<String>, String> {
    let path = home.join(".ssh").join("config");
    match fs::read_to_string(path) {
        Ok(contents) => Ok(configured_hosts(&contents)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
}

pub fn executable() -> Result<PathBuf, String> {
    let name = if cfg!(windows) { "ssh.exe" } else { "ssh" };
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Ok(candidate);
        }
    }
    #[cfg(windows)]
    if let Some(windir) = std::env::var_os("WINDIR") {
        let candidate = PathBuf::from(windir).join("System32").join("OpenSSH").join(name);
        if is_executable(&candidate) {
            return Ok(candidate);
        }
    }
    Err("The system ssh program is not installed or is not on PATH".into())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_hosts_skip_patterns_and_duplicates() {
        assert_eq!(
            configured_hosts(
                "Host dev prod\n  HostName internal.example\nHost *.example !bad\nHost work capri-live\n"
            ),
            ["dev", "prod", "work", "capri-live"]
        );
    }

    #[test]
    fn validates_free_form_targets() {
        assert_eq!(parse_target("build"), Ok(Target { host: "build".into(), port: None }));
        assert_eq!(
            parse_target("alice@build.example:2222"),
            Ok(Target { host: "alice@build.example".into(), port: Some(2222) })
        );
        for input in ["", "-oProxyCommand=touch", "host:0", "host:65536", "host:abc", "host:22:3", "user@@host", "user@", "user@-host"] {
            assert!(parse_target(input).is_err(), "accepted {input:?}");
        }
    }

    #[test]
    fn argv_contains_only_fixed_options_and_parsed_port() {
        let parsed = parse_target("alice@build:2222").expect("valid target");
        assert_eq!(
            ssh_args(&parsed),
            [
                "-t",
                "-o",
                "BatchMode=yes",
                "-o",
                "PreferredAuthentications=publickey",
                "-o",
                "PasswordAuthentication=no",
                "-o",
                "KbdInteractiveAuthentication=no",
                "-p",
                "2222",
                "--",
                "alice@build",
            ]
            .map(OsString::from)
        );
        let plain = parse_target("build").expect("valid target without a port");
        assert_eq!(
            ssh_args(&plain),
            [
                "-t",
                "-o",
                "BatchMode=yes",
                "-o",
                "PreferredAuthentications=publickey",
                "-o",
                "PasswordAuthentication=no",
                "-o",
                "KbdInteractiveAuthentication=no",
                "--",
                "build",
            ]
            .map(OsString::from)
        );
    }
}
