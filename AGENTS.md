# AGENTS.md — Working Rules for AI Coding Agents

This file is the authoritative, durable instruction set for any AI coding agent
working on `pkg_convert` (Rust). Read it before changing anything. Keep it
accurate when the structure or the workflow changes. It is written in English
on purpose.

> **Think first, then answer.** Every reply must be grounded in the repository,
> a file or an observed command output. If a statement cannot be verified, mark
> it as unverified instead of guessing. Details: rule 13 in section 4.

> User-facing documentation is maintained in the six languages of the program:
> `README.md` (EN), `README.de.md` (DE), `README.fr.md` (FR), `README.es.md` (ES),
> `README.tr.md` (TR) and `README.pt.md` (PT). They must stay consistent with each
> other (rule 10 in section 4). This agent guide is intentionally written in English.

> **Repository.** `pkg_convert` is maintained at
> [`hyalcin70/pkg_convert`](https://github.com/hyalcin70/pkg_convert); `origin`
> is the canonical remote. Never push without an explicit request from the
> maintainer. Commits stay local until then.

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

## 2. Strict scope and non-goals

`pkg_convert` converts **`.deb` and `.rpm` files for x86_64 into Arch Linux
packages**, nothing else.

Strictly out of scope — never add support or special cases for:

- other target distributions or package formats than `.pkg.tar.zst`
- building software from source (that is `git2pkg`)
- other architectures, mobile apps, web apps, embedded toolchains

Do not add package-specific or product-specific hacks to make one file convert.
Generalize every change to file types, directory layouts and error classes.

Positioning stays narrow: never claim that `pkg_convert` converts "any" or "all"
packages. Speak of supported packages. Do not add feature promises to release
notes, the README or the repository description. A converted package is a
best-effort result; whether it runs is not guaranteed and must not be promised.

## 3. No hardcoding — the central rule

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

## 4. Mandatory engineering rules

1. **Never push, never push tags, without an explicit request from the maintainer.**
2. **The original is read-only.** The Qt/C++ project (`pkg_convert-dist`) is read
   for behaviour and look. Never write into it.
3. **Texts live in `assets/lang/*.json`** (DE, EN, FR, ES, TR, PT). A
   test requires identical keys in all six files. New GUI text means a new key
   in all six. Logs and diagnostics are English; do not add German log strings.
   Texts that come from a tool (`bsdtar`, `pacman`) stay as the tool prints them.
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
10. **Multilingual documentation.** Whenever a user-facing feature, scope or
    support statement changes, update every existing README consistently. A
    README must not claim more than the program does.
11. **Mandatory `AGENTS.md` maintenance.** Every AI coding agent working here
    MUST keep `AGENTS.md` (and therefore the `CLAUDE.md` symlink) up to date
    whenever files or modules are added under `src/`, rules or workflows
    change, or a milestone is reached. Do not fill it with bug-fix history; that
    belongs in Git commits.
12. **Feature-freeze guard.** While the version carries `alpha` or `beta`, stop
    the maintainer before implementing a request that adds a new feature, option,
    integration or support scope. Say clearly that it is a new feature and ask
    for explicit confirmation. Refuse even an explicit request if the agent
    judges that it would endanger the stability or reliability of the program;
    explain the risk and offer a safer alternative. Bug fixes, robustness, tests,
    documentation corrections and packaging fixes are not new features.
13. **Verify before answering.** Before answering any question, check the
    statement instead of reciting it from memory. Read the code or file, or run
    the read-only command that settles the question, and name the evidence
    (`file:line`, command output, documentation). Never present a guess as a
    fact; if something cannot be verified, say so and mark it as unverified.
    This also applies to the agent's own earlier statements: correct them as soon
    as evidence contradicts them. Separate the finding from the cause; name a
    cause only after a counter-test, and ask before "A caused B" whether A was
    ever seen without B.

Additional practical rules:

- The main GUI is `src/gui/app.rs`; never create a second primary GUI module.
- After each completed code change: run QA, restart the GUI with the current
  release binary and commit locally. Do not push unless the maintainer asks
  explicitly.
- Create physical backups under `/home/hakan/Privat/projects/` when a backup
  folder is requested; never delete old backups. Delete only files that the
  agent created itself.
- Before measuring or changing something, secure the subject first (copy or
  backup); never work on the only copy.
- Zstd level 15 matches the original (`--ultra -15`, 4 MiB window). A higher
  level makes the package smaller but differs from the original; change it only
  on the maintainer's order.
- The Linux selection (mouse-marked text, middle-click paste) goes through the
  PRIMARY selection (`src/gui/primary.rs`); the normal clipboard stays untouched.
- The window id is `pkg_convert_rust`, not `pkg_convert`. The Qt original
  installs a launcher and an icon named `pkg_convert`; sharing the id makes the
  desktop show the original's icon for this window.
- A launcher or icon is never installed by the program or by an agent without
  the maintainer's order. `pkg_convert.desktop` in the repository is a template.
- Packages in the maintainer's `Downloads/` and home directory are read and
  measured only.

## 5. Known platform limits

- **Drag and drop under Wayland.** `winit` 0.30.13 has no file drop in its Wayland
  backend (read in its source: `DroppedFile` exists only for X11). The GUI therefore
  starts through X11/XWayland whenever `DISPLAY` is set, with no flag, because a
  user must be able to start it from the menu or a file manager. `--wayland` or
  `PKG_CONVERT_WAYLAND=1` selects native Wayland (no drop). Verified by the
  maintainer: drop works with X11. A real fix is a newer winit with Wayland drop or
  an own `wl_data_device` implementation and needs the maintainer's decision.
- `pkgfile` needs its database (`pkgfile -u`, root) for the file-to-package
  lookup. The program does not update it.

## 6. Layout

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

## 7. Mandatory QA and release workflow

Before changes:

1. Clean your own temporary files without touching Git data.
2. Create a safety tag for larger changes, e.g.
   `git tag backup-before-<short-description>`.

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

Version bumps happen **only when cutting a release**: update `Cargo.toml` and
`Cargo.lock` (via `cargo check`) and create an annotated tag
`git tag -a v<VERSION> -m "Release v<VERSION>"`. Do not push tags unless the
maintainer asks explicitly. Documentation-only commits need no version bump.

---

## 8. Current milestone

Current version: `2.0.0-alpha.1` (Rust port of the Qt original `1.0.0-13`).

- **alpha:** hardening and look-and-feel parity with the original. Fix real
  failures generically; never hardcode package or application names.
- **Open, not yet decided:** an install path for the
  launcher and icon, native Wayland file drop.
- **beta → 2.0.0:** feature freeze, then a fresh round of conversion tests.

When updating this section, keep the current version at the top accurate.
