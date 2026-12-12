# 0005: winresource embeds the `.exe` icon

- Status: accepted
- Date: 2026-12-12
- Issue: #22

## Context

The window icon comes from raw pixels the app passes to the engine (ARCHITECTURE §11), but the
icon Explorer, the Start menu and shortcuts show for `achart.exe` is a resource inside the file.
Putting one there takes a resource script, a resource compiler (`rc.exe` from the Windows SDK,
or `windres` with MinGW) and a link argument, all from a build script. Finding `rc.exe` means
reading the SDK's location from the registry. The app adds no dependency without asking
(CLAUDE.md), and ADR 0002 asks a dependency to be recorded here.

## Options

1. **`winresource`.** A build-time crate that writes the resource script, finds and runs the
   compiler and links the result. MIT, one dependency (`version_check`, already in the lock
   file) once its `toml` feature is off. A maintained fork of `winres`.
2. **`embed-resource`.** Compiles a resource script the app writes by hand. More dependencies:
   `cc`, `toml`, `vswhom` and `winreg` among them.
3. **`tauri-winres`.** Another fork of `winres`, which builds on `embed-resource` and so brings
   its dependencies too.
4. **No crate.** Commit a compiled `.res` and link it, or find and run `rc.exe` from the build
   script. The first is a second generated file to keep in step and works only with the MSVC
   toolchain; the second copies the SDK lookup `winresource` already does.

## Decision

Option 1. It does the whole job, adds one package to the lock file, and sets the version info
from Cargo.toml without the app writing a resource script. It is a build dependency of the
`achart` crate on Windows hosts only, so it never ships in the binary, and `build.rs` also checks
the target, so other systems build exactly as before.

## Consequences

- Building on Windows needs `rc.exe`, which comes with the C++ build tools Rust's MSVC toolchain
  needs, or `windres` for the GNU toolchain. The build fails if the compiler does, so a Windows
  build without the icon can't pass CI.
- `assets/brand/achart.ico` is a generated file like the window icons: `rasterise-icon.py` writes
  it, and it changes only when the mark does.
- The installers (#4) can reuse the same `.ico`.
