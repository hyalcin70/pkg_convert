//! Command line: `pkg_convert [--with-sources] [--no-verify] [-o DIR] FILE...`

use crate::core::convert::{self, Output, Request};
use crate::core::deps::{SystemRepo, Tables};
use crate::core::i18n::Lang;
use crate::core::verify::Status;
use std::path::PathBuf;

pub const USAGE: &str = "pkg_convert - convert .deb/.rpm into Arch packages (no root, no fakeroot)

Usage: pkg_convert [OPTIONS] FILE...
       pkg_convert                  start the GUI

Options:
  -o, --out DIR      output directory (default: current directory)
      --with-sources also write PKGBUILD and src/staging next to the package
      --no-verify    skip the checks after building
      --wayland      GUI only: native Wayland instead of X11/XWayland (no drag and drop)
  -h, --help         show this help
  -V, --version      show the version";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub files: Vec<PathBuf>,
    pub out: Option<PathBuf>,
    pub with_sources: bool,
    pub no_verify: bool,
    pub help: bool,
    pub version: bool,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => parsed.help = true,
            "-V" | "--version" => parsed.version = true,
            "--with-sources" => parsed.with_sources = true,
            "--no-verify" => parsed.no_verify = true,
            "-o" | "--out" => {
                let value = iter.next().ok_or("option -o needs a directory")?;
                parsed.out = Some(PathBuf::from(value));
            }
            other if other.starts_with("--out=") => {
                parsed.out = Some(PathBuf::from(&other[6..]));
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("unknown option: {other}"));
            }
            file => parsed.files.push(PathBuf::from(file)),
        }
    }
    Ok(parsed)
}

pub fn run(args: Args) -> i32 {
    if args.help {
        println!("{USAGE}");
        return 0;
    }
    if args.version {
        println!("pkg_convert {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let _ = Lang::detect();
    for (command, package, why) in convert::missing_tools() {
        eprintln!("warning: '{command}' not found (package {package}): {why}");
    }
    let out_dir = args
        .out
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let tables = Tables::builtin();
    let repo = SystemRepo::default();
    let output = if args.with_sources {
        Output::WithSources
    } else {
        Output::PackageOnly
    };
    let mut failed = 0;
    for file in &args.files {
        println!("==> {}", file.display());
        let request = Request {
            input: file,
            out_dir: &out_dir,
            output,
            verify: !args.no_verify,
        };
        match convert::convert(&request, &tables, &repo, &mut |step| println!("    {step}")) {
            Ok(done) => {
                println!("    package: {}", done.package.display());
                for dep in &done.depends {
                    println!("    depends: {}", dep.label());
                }
                for lib in &done.unresolved_libs {
                    println!("    not resolvable: {lib}");
                }
                for name in &done.extra_packages {
                    println!("    note: also needs the separate package '{name}'");
                }
                if !done.moved_games.is_empty() {
                    println!("    moved to usr/bin: {}", done.moved_games.join(", "));
                }
                if done.no_program {
                    println!("    note: the package contains no program (data or libraries only)");
                }
                if let Some(report) = &done.report {
                    for check in &report.checks {
                        let mark = match check.status {
                            Status::Ok => "ok",
                            Status::Warn => "warn",
                            Status::Fail => "FAIL",
                            Status::Skipped => "skipped",
                        };
                        println!("    check {}: {mark} - {}", check.name, check.detail);
                    }
                    if !report.passed() {
                        failed += 1;
                    }
                }
            }
            Err(error) => {
                eprintln!("    error: {error}");
                failed += 1;
            }
        }
    }
    if args.files.is_empty() {
        eprintln!("{USAGE}");
        return 2;
    }
    i32::from(failed > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_arguments() {
        let a = parse(&v(&["-o", "/tmp/x", "--with-sources", "a.deb", "b.rpm"])).unwrap();
        assert_eq!(a.out, Some(PathBuf::from("/tmp/x")));
        assert!(a.with_sources);
        assert_eq!(a.files.len(), 2);
        assert!(parse(&v(&["--out=/y"])).unwrap().out.is_some());
        assert!(parse(&v(&["--wat"])).is_err());
        assert!(parse(&v(&["-o"])).is_err());
    }
}
