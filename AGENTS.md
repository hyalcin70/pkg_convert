# AGENTS.md — pkg_convert (Rust)

Working rules for AI coding agents. Keep this file accurate.

- **Never push.** Commits stay local until the maintainer asks.
- **No fake root, no fakeroot, no root for checks.** Verification is the three checks in
  `src/core/verify.rs`. Only `pkexec` (install/uninstall) may elevate, through Polkit.
- **No shell.** Start programs with `util::run`/`run_in`/`pipe` and an argument list.
- Package names reaching `pacman` are validated with `util::valid_package_name`.
- Package output must be reproducible (`gzip:!timestamp` for `.MTREE`, fixed mtimes for
  `.PKGINFO`/`.MTREE`, sorted file list). A test compares two runs byte for byte.
- Texts live in `assets/lang/*.json`; a test requires identical keys in all six languages.
- Before finishing: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`, `cargo build --release`.

## Layout

- `src/core/` — `extract` (deb/rpm), `meta`, `deps` (soname → package), `elf`, `build`
  (`.PKGINFO`/`.MTREE`/archive), `verify`, `convert` (pipeline), `system` (pkexec),
  `settings`, `i18n`, `util`.
- `src/gui/` — egui app, fonts. `src/cli.rs` — command line.
- `assets/dep_names.json` — Debian/RPM name → Arch name table.
