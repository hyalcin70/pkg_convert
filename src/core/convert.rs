//! Conversion flow: unpack -> metadata -> dependencies ->
//! build package -> verify. GUI-independent, shared by GUI and CLI.

use super::build::{self, PkgSpec};
use super::deps::{self, Repo, Tables};
use super::extract;
use super::meta::{self, Format, Meta};
use super::util::{remove_tree, work_dir};
use super::verify::{self, Report};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Only the `.pkg.tar.zst`.
    PackageOnly,
    /// Package plus subfolder `<name>-<version>` containing PKGBUILD and `src/staging`.
    WithSources,
}

#[derive(Debug, Clone)]
pub struct Preview {
    pub format: Format,
    pub name: String,
    pub version: String,
    pub arch: String,
}

#[derive(Debug)]
pub struct Converted {
    pub spec: PkgSpec,
    pub package: PathBuf,
    pub dir: PathBuf,
    pub depends: Vec<deps::Dep>,
    pub unresolved_libs: Vec<String>,
    pub extra_packages: Vec<String>,
    pub moved_games: Vec<String>,
    pub no_program: bool,
    pub icons_rewritten: usize,
    pub report: Option<Report>,
}

/// Metadata for display after a file is selected. Does not unpack the
/// payload.
pub fn preview(path: &Path) -> Result<Preview, String> {
    let format = Format::from_path(path).ok_or("not a .deb or .rpm file")?;
    let work = work_dir("preview")?;
    let result = (|| -> Result<Meta, String> {
        match format {
            Format::Deb => Ok(meta::from_control(&extract::read_deb_control(path, &work)?)),
            Format::Rpm => meta::read_rpm(path, &work),
        }
    })();
    remove_tree(&work);
    let meta = result?;
    Ok(Preview {
        format,
        name: meta::sanitize_name(&meta.package),
        version: meta::sanitize_version(&meta.version),
        arch: meta.architecture.clone(),
    })
}

/// Builds the package description from `meta`.
pub fn spec_from(meta: &Meta, backup: Vec<String>, depends: Vec<String>) -> PkgSpec {
    let version = if meta.version.trim().is_empty() {
        "1.0".to_string()
    } else {
        meta::sanitize_version(&meta.version)
    };
    PkgSpec {
        name: meta::sanitize_name(&meta.package),
        version,
        release: meta::sanitize_release(&meta.release),
        arch: meta::map_arch(&meta.architecture),
        description: meta::description(meta),
        url: meta.url.clone(),
        license: if meta.license.trim().is_empty() {
            "custom".to_string()
        } else {
            meta.license.clone()
        },
        depends,
        backup,
    }
}

pub struct Request<'a> {
    pub input: &'a Path,
    pub out_dir: &'a Path,
    pub output: Output,
    pub verify: bool,
}

/// Runs the complete conversion. The working directory is always removed.
pub fn convert(
    request: &Request<'_>,
    tables: &Tables,
    repo: &dyn Repo,
    log: &mut dyn FnMut(&str),
) -> Result<Converted, String> {
    let format = Format::from_path(request.input).ok_or("not a .deb or .rpm file")?;
    // Subprocesses run in other directories: relative paths would point
    // to nothing there.
    let absolute = |p: &Path| std::path::absolute(p).map_err(|e| format!("{}: {e}", p.display()));
    let input = absolute(request.input)?;
    let out_dir = absolute(request.out_dir)?;
    let request = &Request {
        input: &input,
        out_dir: &out_dir,
        output: request.output,
        verify: request.verify,
    };
    let work = work_dir("convert")?;
    let staging = work.join("staging");
    let outcome = run_convert(request, tables, repo, log, format, &work, &staging);
    remove_tree(&work);
    outcome
}

fn run_convert(
    request: &Request<'_>,
    tables: &Tables,
    repo: &dyn Repo,
    log: &mut dyn FnMut(&str),
    format: Format,
    work: &Path,
    staging: &Path,
) -> Result<Converted, String> {
    log("unpack");
    let unpacked = match format {
        Format::Deb => extract::unpack_deb(request.input, work, staging)?,
        Format::Rpm => extract::unpack_rpm(request.input, staging)?,
    };
    let meta = match (&unpacked.control, format) {
        (Some(control), Format::Deb) => meta::from_control(control),
        _ => meta::read_rpm(request.input, work)?,
    };
    let moved_games = build::move_games_binaries(staging);
    let no_program = !build::has_program(staging);
    let icons_rewritten = build::resolve_desktop_icons(staging);

    log("dependencies");
    let base_name = meta::sanitize_name(&meta.package);
    let resolution = deps::analyse(staging, &meta, &base_name, format, tables, repo);
    let depends: Vec<String> = resolution.depends.iter().map(|d| d.spec.clone()).collect();
    // Only files that are really in the package may be listed as `backup`.
    let backup: Vec<String> = unpacked
        .conffiles
        .iter()
        .filter(|f| fs::symlink_metadata(staging.join(f)).is_ok_and(|m| m.is_file()))
        .cloned()
        .collect();
    let spec = spec_from(&meta, backup, depends.clone());

    let dir_name = format!("{}-{}", spec.name, spec.version);
    let dir = match request.output {
        Output::PackageOnly => request.out_dir.to_path_buf(),
        Output::WithSources => request.out_dir.join(&dir_name),
    };
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let package = dir.join(spec.file_name());

    log("build");
    build::write_package(staging, &spec, &package)?;

    if request.output == Output::WithSources {
        let note = format!(
            "{} ({})",
            request
                .input
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
            format.label()
        );
        fs::write(
            dir.join("PKGBUILD"),
            build::pkgbuild_text(&spec, &note, &resolution.unresolved_libs),
        )
        .map_err(|e| format!("PKGBUILD: {e}"))?;
        let target = dir.join("src/staging");
        remove_tree(&target);
        fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
        // Move instead of copy: working directory and target are often on
        // the same filesystem (no double space requirement).
        if fs::rename(staging, &target).is_err() {
            copy_tree(staging, &target)?;
        }
    }

    let report = if request.verify {
        log("verify");
        let tree = if request.output == Output::WithSources {
            dir.join("src/staging")
        } else {
            staging.to_path_buf()
        };
        Some(verify::verify(&package, &spec.name, &tree, &depends, repo))
    } else {
        None
    };

    Ok(Converted {
        spec,
        package,
        dir,
        depends: resolution.depends,
        unresolved_libs: resolution.unresolved_libs,
        extra_packages: resolution.extra_packages,
        moved_games,
        no_program,
        icons_rewritten,
        report,
    })
}

/// Copies a tree and preserves symlinks with their raw text.
pub fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in fs::read_dir(from)
        .map_err(|e| format!("{}: {e}", from.display()))?
        .flatten()
    {
        let source = entry.path();
        let dest = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            let target = fs::read_link(&source).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(target, &dest)
                .map_err(|e| format!("{}: {e}", dest.display()))?;
        } else if kind.is_dir() {
            copy_tree(&source, &dest)?;
        } else {
            fs::copy(&source, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
    }
    Ok(())
}

/// Helper programs without which a conversion cannot run.
pub struct ToolNeed {
    pub command: &'static str,
    pub package: &'static str,
    pub for_what: &'static str,
    pub needed_for: Option<Format>,
}

pub const TOOLS: &[ToolNeed] = &[
    ToolNeed {
        command: "bsdtar",
        package: "libarchive",
        for_what: "unpack, .MTREE, package archive",
        needed_for: None,
    },
    ToolNeed {
        command: "rpm",
        package: "rpm-tools",
        for_what: "read .rpm metadata",
        needed_for: Some(Format::Rpm),
    },
    ToolNeed {
        command: "rpm2cpio",
        package: "rpm-tools",
        for_what: "unpack .rpm",
        needed_for: Some(Format::Rpm),
    },
    ToolNeed {
        command: "cpio",
        package: "cpio",
        for_what: "unpack .rpm",
        needed_for: Some(Format::Rpm),
    },
    ToolNeed {
        command: "pkgfile",
        package: "pkgfile",
        for_what: "map libraries to packages (database: sudo pkgfile -u)",
        needed_for: None,
    },
    ToolNeed {
        command: "pacman",
        package: "pacman",
        for_what: "dependency check",
        needed_for: None,
    },
];

/// Missing tools (`command`, `package`, `for_what`).
pub fn missing_tools() -> Vec<(&'static str, &'static str, &'static str)> {
    TOOLS
        .iter()
        .filter(|t| !super::util::have_tool(t.command))
        .map(|t| (t.command, t.package, t.for_what))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_from_metadata() {
        let meta = Meta {
            package: "Example_App".into(),
            version: "1:2.0~rc1".into(),
            release: "3.fc43".into(),
            architecture: "amd64".into(),
            summary: "Short\nLong".into(),
            license: String::new(),
            ..Meta::default()
        };
        let spec = spec_from(&meta, vec![], vec![]);
        assert_eq!(spec.name, "example_app");
        assert_eq!(spec.version, "2.0rc1");
        assert_eq!(spec.release, "3");
        assert_eq!(spec.arch, "x86_64");
        assert_eq!(spec.license, "custom");
        assert_eq!(spec.description, "Short");
        assert_eq!(spec.file_name(), "example_app-2.0rc1-3-x86_64.pkg.tar.zst");
    }

    #[test]
    fn relative_output_path_works() {
        let base = std::env::temp_dir().join(format!("pkgconv-rel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        // Minimal .deb: only ar + control + data.
        let deb = base.join("mini.deb");
        let ok = super::super::extract::tests_support::write_mini_deb(&deb);
        if !ok {
            return;
        }
        let tables = Tables::builtin();
        let repo = deps::SystemRepo::default();
        let cwd = std::env::current_dir().unwrap();
        let rel_name = format!("target/rel-test-out-{}", std::process::id());
        let rel_out = Path::new(&rel_name);
        let _ = fs::remove_dir_all(cwd.join(rel_out));
        let request = Request {
            input: &deb,
            out_dir: rel_out,
            output: Output::PackageOnly,
            verify: false,
        };
        let done = convert(&request, &tables, &repo, &mut |_| {}).unwrap();
        assert!(done.package.is_absolute());
        assert!(done.package.exists(), "{}", done.package.display());
        let _ = fs::remove_dir_all(cwd.join(rel_out));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn copy_tree_preserves_symlinks() {
        let base = std::env::temp_dir().join(format!("pkgconv-cp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("a/b")).unwrap();
        fs::write(base.join("a/b/f"), "x").unwrap();
        std::os::unix::fs::symlink("/does/not/exist", base.join("a/dead")).unwrap();
        copy_tree(&base.join("a"), &base.join("z")).unwrap();
        assert_eq!(
            fs::read_link(base.join("z/dead")).unwrap(),
            Path::new("/does/not/exist")
        );
        assert_eq!(fs::read_to_string(base.join("z/b/f")).unwrap(), "x");
        let _ = fs::remove_dir_all(base);
    }
}
