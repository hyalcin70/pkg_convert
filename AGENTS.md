# AGENTS.md — Working Rules for AI Coding Agents

This file is the authoritative, durable instruction set for any AI coding agent
working on `pkg_convert` (Rust). Read it before changing anything. Keep it
accurate when the structure or the workflow changes. It is written in English
on purpose.

> **Remote.** None is configured. Never add a remote and never push. Commits
> stay local until the maintainer asks explicitly.

---

## 1. Project overview

`pkg_convert` converts a Debian `.deb` or an RPM `.rpm` into a native Arch Linux
package (`.pkg.tar.zst`). It is a Rust port of the Qt/C++ original and has an
`egui`/`eframe` GUI and a headless CLI
(`pkg_convert [--with-sources] [--no-verify] [-o DIR] FILE`).

- **100 % deterministic and local.** No AI APIs, no LLM calls, no network access
  in the program. The same input gives a byte-identical package (a test compares
  two runs).
- **No fake root.** Neither `fakeroot` nor a fake root tree (`pacman -r`,
  `--dbpath`) is used, for building or for checking. The package is assembled
  directly with `bsdtar` from `.PKGINFO`, `.MTREE` and the file tree (no
  `makepkg`). Only installing and removing elevate, through `pkexec` (Polkit); the
  program never sees a password.
- **Verification without root, download or installation** (`src/core/verify.rs`):
  (1) archive readable (`bsdtar -t`, `pacman -Qip`), (2) dry run
  `pacman -U --print` against the real database, (3) every `DT_NEEDED` soname of
  a shipped ELF file is shipped, provided by a declared dependency, or part of
  the base system.
- **No shell.** Programs are started with `util::run` / `run_in` / `pipe` and an
  argument list. File names with `'`, `;` or spaces must never break anything.
- The `.deb` `ar` container and the ELF `DT_NEEDED` entries are read in Rust, not
  through `file`, `readelf` or `find | xargs`.
- Package names that reach `pacman` are validated (`util::valid_package_name`).

## 2. No hardcoding — the central rule

The same rule as in `git2pkg` applies here without exception.

1. **No project, product or repository names in Rust code.** The code must never
   branch on a package name, an application name, a URL or a file name of one
   program, and must not contain fixed lists of one program's files. Detect
   patterns instead (file type, ELF header, directory layout, error class).
2. **Every fix must generalize** to a class of packages (all ELF programs under
   `/usr/games`, all `.desktop` files, all unresolved sonames). A fix that only
   makes one sample package work is wrong.
3. **Tests, fixtures, documentation and examples use neutral names** such as
   `example-app`, `sample-tool`, `example.invalid`. Never name a real
   application, even if a bug was found with it. Real packages are fine for manual
   checks outside the repository, never as fixtures.
4. **Allowed generic metadata:** `assets/dep_names.json` (Debian/RPM package name
   to Arch package name) and the soname mapping in `src/core/deps.rs`. They are
   library metadata that applies to every package. An entry that exists for one
   program's private package is not allowed.
5. **No guessed causes.** A fix needs a measured cause. Write a hypothesis as a
   hypothesis and check it before building on it.
6. **Do not claim more than is tested.** The program converts `.deb` and `.rpm`
   for x86_64 Arch. Never write that it converts "any" or "all" packages.

## 3. Mandatory engineering rules

1. **Never push, never add a remote, never push tags.**
2. **The original is read-only.** The Qt/C++ project (`pkg_convert-dist`) is read
   for behaviour and look. Never write into it.
3. **Texts live in `assets/lang/*.json`** (DE, EN, FR, ES, TR, PT). A test
   requires identical keys in all six files. New GUI text means a new key in all
   six. Logs and diagnostics are English.
4. **Reproducible output.** Fixed mtimes for `.PKGINFO` and `.MTREE`,
   `gzip:!timestamp` for the `.MTREE`, a sorted file list. Nothing may depend on
   the clock, the user name or the host.
5. **The GUI stays responsive.** Slow work (reading, converting, checking,
   installing) runs in a thread and reports through a channel. The UI thread never
   blocks.
6. **The look follows the original.** The GUI mirrors the Qt version: cards with
   rounded corners, indigo section titles, wide blue main buttons, ghost buttons
   with a border, a dependency text box, an always visible list of installed
   packages, a centered logo, the same window size and the same order of
   questions. Colors come from the original's `applyTheme`. Compare against the
   running original by screenshot before saying that the look matches; never claim
   it from reading the code.
7. **Protected assets.** Never modify, regenerate, rename or swap
   `assets/created_by_sattnek.png`, `assets/made_for_linux.png`, `assets/logo_header.svg`,
   `assets/pkg_convert.svg`, `assets/window_icon.png`,
   `assets/NotoSans-Regular.ttf` and `assets/NotoSansMono-Regular.ttf` unless the
   maintainer orders that exact change.
8. **Parser tests use recorded output of the real tool** (`bsdtar -tvf`,
   `rpm -qp`, `pacman -Qip`), never a line written to match the code.
9. **Report what was not tested.** A report separates what was measured from what
   was only read. A GUI action that was not performed (drag and drop, install
   through `pkexec`) is reported as not tested.

## 4. Known platform limits

- **Drag and drop under Wayland.** `winit` 0.30.13 has no file drop in its Wayland
  backend (read in its source: `DroppedFile` exists only for X11). The GUI therefore
  starts through X11/XWayland whenever `DISPLAY` is set, with no flag, because a
  user must be able to start it from the menu or a file manager. `--wayland` or
  `PKG_CONVERT_WAYLAND=1` selects native Wayland (no drop). Verified by the
  maintainer: drop works with X11. A real fix is a newer winit with Wayland drop or
  an own `wl_data_device` implementation and needs the maintainer's decision.
- `pkgfile` needs its database (`pkgfile -u`, root) for the file-to-package
  lookup. The program does not update it.

## 5. Layout

- `src/main.rs` — entry point, GUI/CLI dispatch. `src/cli.rs` — command line.
- `src/core/` — `util` (processes, names, trees), `elf` (`DT_NEEDED`), `meta`
  (`.deb` control, `rpm -qp`), `extract` (`ar`, staging), `deps` (soname to
  package), `build` (`.PKGINFO`/`.MTREE`/archive), `verify` (three checks),
  `convert` (pipeline), `system` (`pkexec`), `settings`
  (`~/.config/pkg_convert/`), `i18n`.
- `src/gui/app.rs` — the GUI. `src/gui/fonts.rs` — embedded fonts. `src/gui/primary.rs` —
  Linux selection: text marked with the mouse goes to the PRIMARY selection
  (middle-click paste); the normal clipboard stays untouched.
- `assets/dep_names.json` — name table. `assets/lang/` — texts.
- `pkg_convert.desktop` — launcher.

## 6. Mandatory QA workflow

After every change all four gates pass with zero warnings and zero errors:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Then:

- Review `git diff` and confirm that no project name, repository URL or special
  case entered the Rust code or the tests.
- For a GUI change: start the release binary, take a screenshot and compare it
  with the running original. Report what you saw and what you did not check
  (other theme, dialogs).
- Restart the GUI with the freshly built `target/release/pkg_convert`.
- Commit locally with a clear message. **Do not push.**

Keep this file current when modules are added or rules change. Bug-fix history
belongs in the Git log, not here.
