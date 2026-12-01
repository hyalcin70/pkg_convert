//! Small helper functions: processes, pipes, names, directory trees.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Result of an external process.
pub struct Out {
    pub ok: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Starts a program without a shell. Paths with spaces, quotes or colons
/// are therefore harmless (the Qt version built
/// `bash -c "... '%1' ..."` lines, which broke on a `'` in the path).
pub fn run(program: &str, args: &[&str]) -> Out {
    run_in(program, args, None)
}

pub fn run_in(program: &str, args: &[&str], dir: Option<&Path>) -> Out {
    let mut cmd = Command::new(program);
    // Fixed locale: the output is parsed (pacman, rpm) and must not
    // depend on the user's language.
    cmd.args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    match cmd.output() {
        Ok(output) => Out {
            ok: output.status.success(),
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        },
        Err(error) => Out {
            ok: false,
            code: -1,
            stdout: String::new(),
            stderr: format!("{program}: {error}"),
        },
    }
}

/// `producer | consumer` without a shell. Returns the error output of both
/// sides if either of them fails.
pub fn pipe(
    producer: (&str, &[&str]),
    consumer: (&str, &[&str]),
    consumer_dir: Option<&Path>,
) -> Result<(), String> {
    let mut first = Command::new(producer.0)
        .args(producer.1)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", producer.0))?;
    let upstream = first.stdout.take().ok_or("no pipe")?;
    let mut second_cmd = Command::new(consumer.0);
    second_cmd
        .args(consumer.1)
        .stdin(Stdio::from(upstream))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(dir) = consumer_dir {
        second_cmd.current_dir(dir);
    }
    let second = second_cmd
        .spawn()
        .map_err(|e| format!("{}: {e}", consumer.0))?;
    let second_out = second
        .wait_with_output()
        .map_err(|e| format!("{}: {e}", consumer.0))?;
    let mut first_err = String::new();
    if let Some(mut err) = first.stderr.take() {
        let _ = err.read_to_string(&mut first_err);
    }
    let first_status = first.wait().map_err(|e| format!("{}: {e}", producer.0))?;
    if !first_status.success() {
        return Err(format!("{} failed: {}", producer.0, first_err.trim()));
    }
    if !second_out.status.success() {
        return Err(format!(
            "{} failed: {}",
            consumer.0,
            String::from_utf8_lossy(&second_out.stderr).trim()
        ));
    }
    Ok(())
}

/// Is `name` in the `PATH`?
pub fn have_tool(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(name);
                candidate.is_file()
                    && fs::metadata(&candidate)
                        .map(|m| m.permissions().mode() & 0o111 != 0)
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

/// A package name may contain only letters, digits, `-`, `_`, `+` and `.`
/// and must never start with `-`. (Taken from git2pkg: everything else is
/// rejected before it reaches pacman.)
pub fn valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_+.@".contains(c))
}

/// Metadata line without characters that would disturb a shell, a heredoc or a
/// `.PKGINFO` line. (Idea from git2pkg `metadata_line`.)
pub fn metadata_line(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !matches!(c, '\'' | '"' | '`' | '$' | '\\'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Value for a PKGBUILD in single quotes.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Runs `action` while `dir` is writable for the owner, and afterwards
/// restores the old mode. Packages ship directories with mode 0555; that
/// mode must be preserved in the finished package.
pub fn with_writable<T>(dir: &Path, action: impl FnOnce() -> T) -> T {
    let old = fs::metadata(dir).map(|m| m.permissions().mode()).ok();
    if let Some(mode) = old {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode | 0o700));
    }
    let result = action();
    if let Some(mode) = old {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode));
    }
    result
}

/// Makes a whole tree readable/writable for the owner so that it can be
/// deleted (packages often ship directories with mode 0555).
/// Symlinks are not followed.
pub fn make_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    let mode = meta.permissions().mode();
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o700));
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                make_writable(&entry.path());
            }
        }
    }
}

/// Deletes a tree, even if it contains write-protected parts.
pub fn remove_tree(path: &Path) {
    if fs::symlink_metadata(path).is_err() {
        return;
    }
    make_writable(path);
    let _ = fs::remove_dir_all(path);
}

/// A unique working directory under `~/.cache/pkg_convert/`.
pub fn work_dir(tag: &str) -> Result<PathBuf, String> {
    let base = cache_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = base.join(format!("{tag}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

pub fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(dir).join("pkg_convert");
    }
    home_dir().join(".cache/pkg_convert")
}

pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(dir).join("pkg_convert");
    }
    home_dir().join(".config/pkg_convert")
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Free space in bytes for the file system of `path` (`df`).
pub fn free_bytes(path: &Path) -> Option<u64> {
    let target = path.to_string_lossy().into_owned();
    let out = run("df", &["-B1", "--output=avail", &target]);
    if !out.ok {
        return None;
    }
    out.stdout.lines().nth(1)?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names_are_validated() {
        assert!(valid_package_name("lib32-foo_bar+1.0"));
        assert!(!valid_package_name("-rf"));
        assert!(!valid_package_name("a b"));
        assert!(!valid_package_name("a;b"));
        assert!(!valid_package_name(""));
    }

    #[test]
    fn metadata_line_is_single_line_and_without_shell_characters() {
        assert_eq!(metadata_line("a 'b'\n \"c\" `d` $e \\f"), "a b c d e f");
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn pipe_reports_errors_of_both_sides() {
        assert!(pipe(("echo", &["x"]), ("cat", &[]), None).is_ok());
        assert!(pipe(("false", &[]), ("cat", &[]), None).is_err());
        assert!(pipe(("echo", &["x"]), ("false", &[]), None).is_err());
    }

    #[test]
    fn with_writable_restores_the_mode() {
        let dir = std::env::temp_dir().join(format!("pkgconv-ww-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let wrote = with_writable(&dir, || fs::write(dir.join("f"), "x").is_ok());
        assert!(wrote);
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o555);
        remove_tree(&dir);
    }

    #[test]
    fn write_protected_tree_can_be_deleted() {
        let dir = std::env::temp_dir().join(format!("pkgconv-rm-{}", std::process::id()));
        let sub = dir.join("a/b");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("f"), "x").unwrap();
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o555)).unwrap();
        fs::set_permissions(dir.join("a"), fs::Permissions::from_mode(0o555)).unwrap();
        remove_tree(&dir);
        assert!(!dir.exists());
    }
}
