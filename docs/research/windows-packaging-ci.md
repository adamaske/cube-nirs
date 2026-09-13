# Research: Windows packaging, WebView2, native DLL bundling, and CI from a Linux dev box

Resolves [#7](https://github.com/adamaske/cube-nirs/issues/7) (part of [#2](https://github.com/adamaske/cube-nirs/issues/2), blocking [#15](https://github.com/adamaske/cube-nirs/issues/15)).
Date: 2026-09-13. Every claim carries a URL or a local file path; local paths are absolute on the dev box.

## Question

How is the Rust + Tauri v2 + Svelte app built, bundled and installed on the Windows 11
acquisition PC (Aurora + LSL, no Python/Node at runtime), given the dev machine is Linux
(CachyOS/Arch)?

## 1. Windows bundle targets: NSIS vs MSI

- Tauri v2 ships two Windows bundle types: "Tauri applications for Windows are either
  distributed as Microsoft Installers (`.msi` files) using the WiX Toolset v3 or as setup
  executables (`-setup.exe` files) using NSIS."
  — https://v2.tauri.app/distribute/windows-installer/
- The config `BundleType` enum lists `"msi"` and `"nsis"` as the Windows values (alongside
  `deb`, `rpm`, `appimage`, `app`, `dmg`). `bundle.targets` is `"all"` or an array of these.
  — https://v2.tauri.app/reference/config/
- MSI is Windows-only: "`.msi` installers can **only** be created on Windows as WiX can only run
  on Windows systems." Building MSI also "requires the VBSCRIPT optional feature to be enabled
  on Windows" (errors like `failed to run light.exe` otherwise).
  — https://v2.tauri.app/distribute/windows-installer/ (source:
  https://github.com/tauri-apps/tauri-docs/blob/v2/src/content/docs/distribute/windows-installer.mdx
  lines 32-34)
- NSIS is the one Tauri can produce anywhere: "Cross compiling Windows apps on Linux and macOS
  hosts is possible with caveats when using NSIS." (same page, line 40)
- NSIS `installMode` options: `"currentUser"` (default, no admin), `"perMachine"` (Program
  Files, requires admin), `"both"`. — https://v2.tauri.app/reference/config/ (NsisConfig)
- The Tauri bundler downloads NSIS itself on Windows if it is not on the machine
  (`NSIS_URL = ".../binary-releases/releases/download/nsis-3.11/nsis-3.11.zip"`, fetched into the
  Tauri tools cache when `!nsis_toolset_path.exists()`); on Linux it expects `makensis` under
  `/usr/share/nsis` or `NSIS_PATH`.
  — https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/nsis/mod.rs
  This matters because the Windows Server 2025 runner image dropped NSIS (see §5); the Tauri
  build still works there because it self-downloads.

NIRwizard reference: `bundle.targets` is `"all"` in
`/home/adama/dev/nirwizard/src-tauri/tauri.conf.json` — so on Windows it produces both MSI and
NSIS. Nothing in NIRwizard prefers one over the other.

## 2. WebView2 runtime handling

Modes (`bundle.windows.webviewInstallMode.type`), per
https://v2.tauri.app/distribute/windows-installer/ and https://v2.tauri.app/reference/config/
(`WebviewInstallMode`):

| Mode | Internet needed | Installer size delta | Notes |
|---|---|---|---|
| `downloadBootstrapper` (default) | yes | 0 MB | downloads and runs the Evergreen bootstrapper; has a `silent` flag |
| `embedBootstrapper` | yes | ~1.8 MB | bootstrapper embedded (better Windows 7 support for MSI) |
| `offlineInstaller` | no | ~127 MB | embeds the Evergreen Standalone Installer |
| `fixedRuntime` | no | ~180 MB | ships a pinned runtime; needs `path` to it |
| `skip` | no | 0 MB | "Not recommended" |

Two facts make the choice trivial for a Windows 11 lab PC:

- Tauri: "On Windows 10 (April 2018 release or later) and Windows 11, the WebView2 runtime is
  distributed as part of the operating system." — https://v2.tauri.app/distribute/windows-installer/
  (windows-installer.mdx line 226); and the prerequisites page: WebView2 "is already installed on
  Windows 10 (from version 1803 onward) and later versions of Windows".
  — https://v2.tauri.app/start/prerequisites/
- Microsoft: "The Evergreen WebView2 Runtime will be included as part of the Windows 11 operating
  system." and the bootstrapper is "a tiny (approximately 2 MB) installer" that "downloads and
  installs the Evergreen Runtime from Microsoft servers".
  — https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution

So the default `downloadBootstrapper` is a no-op on the lab PC (runtime already present) and a
safety net if it were ever reimaged. `offlineInstaller`/`fixedRuntime` add 127-180 MB for nothing.

## 3. Native DLLs: what cube-nirs actually has to bundle

### 3.1 liblsl is linked statically — there is no DLL

The `lsl` crate depends on `lsl-sys 0.1.1`, which vendors the liblsl C++ source
(`liblsl/CMakeLists.txt`, `liblsl/src/…`; 3212 files, 2.7 MB in the `.crate`) and builds it in
`build.rs` with the `cmake` crate:

```rust
let mut cfg = cmake::Config::new("liblsl");
cfg.define("LSL_NO_FANCY_LIBNAME", "ON")
   .define("LSL_BUILD_STATIC", "ON");
if target.contains("msvc") {
    // /EHsc exception handling, /GR RTTI, /MD links the msvcrt as a DLL
    let cxx_args = " /nologo /EHsc /MD /GR";
    cfg.define("WIN32", "1").define("_WINDOWS", "1")
       .define("CMAKE_C_FLAGS", cxx_args).define("CMAKE_CXX_FLAGS", cxx_args) /* …DEBUG/RELEASE too */;
}
let install_dir = cfg.build();
println!("cargo:rustc-link-lib=static=lsl-static");
if target.contains("linux") { println!("cargo:rustc-link-lib=dylib=stdc++"); }
else if target.contains("windows") { println!("cargo:rustc-link-lib=dylib=bcrypt"); }
else { println!("cargo:rustc-link-lib=dylib=c++"); }
```
— https://docs.rs/crate/lsl-sys/0.1.1/source/build.rs (verified against the extracted
`lsl-sys-0.1.1.crate` from https://static.crates.io/crates/lsl-sys/lsl-sys-0.1.1.crate);
`build-dependencies: cmake = "0.1.44"`, `links = "lsl"` —
https://docs.rs/crate/lsl-sys/0.1.1/source/Cargo.toml.

The liblsl-rust README confirms: "This crate currently links against the `liblsl` library
statically (dynamic linking against the system library, if present, is planned for a future
release)." Build requirements: "CMake 3.12 or higher" and "A system compiler; on Windows MS
Visual Studio 2019 (older versions might work too), on Linux `build-essentials`, and on MacOS
XCode CLI." — https://github.com/labstreaminglayer/liblsl-rust/blob/main/README.md

Consequence: **cube-nirs has no `lsl.dll` to ship.** The only Windows system libraries the
static liblsl pulls in are `bcrypt.dll` (part of Windows) and, because of `/MD`, the Visual C++
runtime DLLs (`vcruntime140.dll`, `msvcp140.dll`). Rust's own MSVC target also links the CRT
dynamically by default ("Typically targets are linked dynamically by default" —
https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes), so the Tauri app
would need the VC++ Redistributable regardless of liblsl. This is the same situation NIRwizard
is in with the identical crate, and its build has run on the lab laptop
(`/home/adama/dev/nirwizard/CLAUDE.md`: Montage export "accepted by Aurora 2025.2 on the
laptop", Conductor drives LSL with `lsl` 0.1.1). Do not try `-C target-feature=+crt-static`:
lsl-sys hard-codes `/MD` so the two would disagree. If a fresh machine ever lacks the
redistributable, install `vc_redist.x64.exe` once; the lab PC runs Aurora (a native app) so it
almost certainly already has it.

### 3.2 If a DLL ever *is* needed: NIRwizard's `resources` pattern

NIRwizard bundles the HDF5 runtime DLLs next to the executable through a platform-specific
config that Tauri merges on Windows only:

```json
// /home/adama/dev/nirwizard/src-tauri/tauri.windows.conf.json
{ "bundle": { "resources": { "dlls/hdf5.dll": ".", "dlls/hdf5_hl.dll": ".", "dlls/hdf5_cpp.dll": "." } } }
```

and documents it: "HDF5 on Windows: DLLs (`hdf5.dll`, `hdf5_hl.dll`, `hdf5_cpp.dll`) must be in
`src-tauri/dlls/`. They are bundled via `src-tauri/tauri.windows.conf.json` (platform-specific
Tauri config), which is automatically merged by `tauri build` on Windows only."
— `/home/adama/dev/nirwizard/CLAUDE.md` §"Cross-Platform Notes (Windows + Arch Linux)".

Tauri's rules for this: "Tauri can read a platform-specific configuration from …
`tauri.windows.conf.json` … for Windows"; it "gets merged with the main configuration object
following the JSON Merge Patch (RFC 7396) specification"; "Objects are merged key by key, but
arrays are replaced as a whole". — https://v2.tauri.app/develop/configuration-files/

The map form `{ "src": "dest" }` targets a path relative to the resource directory; on Windows
the NSIS/MSI installers put `$RESOURCES/` = the install directory, i.e. beside the `.exe`, which
is exactly where the Windows loader searches for implicitly-linked DLLs — so NIRwizard's `"."`
destination needs no runtime path code at all. Data files (not DLLs) are located from Rust with
`app.path().resolve("lang/de.json", BaseDirectory::Resource)` — "The path specified must follow
the same syntax as defined in `tauri.conf.json > bundle > resources`".
— https://v2.tauri.app/develop/resources/

For cube-nirs the only likely `resources` entry is `protocol/triggers.json` (per the #10
decision it is embedded by Rust via `include_str!`, so probably not even that).

## 4. Cross-compiling Linux → Windows: supported, but explicitly last-resort

Tauri v2 documents a Linux-host path (NSIS only, MSVC target via `cargo-xwin`):

> "Cross compiling Windows apps on Linux and macOS hosts is possible with caveats when using
> NSIS. It is not as straight forward as compiling on Windows directly and is not tested as much.
> Therefore it should only be used as a last resort if local VMs or CI solutions like GitHub
> Actions don't work for you."
> — https://v2.tauri.app/distribute/windows-installer/ (windows-installer.mdx lines 40-42)

Steps as documented there: `apt install nsis` (Arch: `nsis` from the repos or AUR), `apt install
lld llvm`, `rustup target add x86_64-pc-windows-msvc`, `cargo install --locked cargo-xwin`, then
`npm run tauri build -- --runner cargo-xwin --target x86_64-pc-windows-msvc`; output lands in
`target/x86_64-pc-windows-msvc/release/bundle/nsis/`. Signing needs an external tool (irrelevant:
#2 puts code signing out of scope).

Would the C++ liblsl build survive `cargo-xwin`? Partially answered by cargo-xwin's README: it
"will generate a CMake toolchain file automatically to make cross compilation work out of the
box", "ninja is required to enable CMake support", the cross compiler is `clang-cl` with
`lld-link`. — https://github.com/rust-cross/cargo-xwin
So it is *plausible*, not confirmed: lsl-sys hard-codes MSVC `cl.exe` flags (`/EHsc /MD /GR`,
which clang-cl accepts) and the `cmake` crate would be steered by xwin's toolchain file. Nobody
has documented lsl-sys under xwin, Tauri itself calls the whole route "not tested as much", and
a failure would cost hours of Linux-side toolchain debugging for a build the CI runner does
natively for free. **Not worth it for a one-lab app.** Keep it as a documented fallback only.

## 5. Recommended path: GitHub Actions `windows-latest` runner

### 5.1 What the runner has

`windows-latest` migrated to Windows Server 2025 between 2025-09-02 and 2025-09-30
(https://github.blog/changelog/2025-07-31-github-actions-new-apis-and-windows-latest-migration-notice/,
https://github.com/actions/runner-images/issues/12677) and — since June 2026 — to the Visual
Studio 2026 image ("Visual Studio 2022 (version 17.14.*)" replaced with "Visual Studio 2026
(version 18.5*)"; MSVC 14.44 component kept for compatibility; CMake 3.31.6 → 4.3.2; pin
`windows-2022` to keep VS 2022) — https://github.com/actions/runner-images/issues/14017.
The published Windows Server 2025 image README lists Rust 1.98.1 + Cargo (rustup 1.29.1), CMake
3.31.6, Visual Studio Enterprise with the Native Desktop (C++) workload and Windows 11 SDK, Node
22.23.2 default, WiX 3.14 — and **no NSIS** (removed from the 2025 image; Tauri self-downloads
it, §1). — https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md
Label list: `windows-latest, windows-2025, windows-2025-vs2026, windows-2022` —
https://docs.github.com/en/actions/reference/runners/github-hosted-runners

Everything lsl-sys needs (CMake ≥ 3.12, MSVC C++ compiler, Windows SDK) and everything Tauri needs
(MSVC toolchain, WebView2 SDK is a crate) is preinstalled. Rust is preinstalled but the Tauri docs
and tauri-action both add `dtolnay/rust-toolchain@stable` anyway so the version is pinned by the
workflow, not the image.

### 5.2 `tauri-apps/tauri-action`

The action "builds your Tauri application as a native binary for macOS, Linux and Windows and
optionally upload it to a GitHub Release"; Node and Rust must be installed by you first.
Relevant README facts (https://github.com/tauri-apps/tauri-action/blob/dev/README.md):

- "If you only want to build the app without having the action upload any assets, for example
  if you want to only use `actions/upload-artifact`, simply omit `tagName`, `releaseName` and
  `releaseId`."
- "the action will install and use a global `@tauri-apps/cli` installation instead of your
  project's CLI" if the project has no CLI dependency — a reason to keep `@tauri-apps/cli` in
  `devDependencies` (§7).
- `tauriScript` "can also be an absolute file path pointing to a `tauri-cli` binary" (for the
  `cargo install tauri-cli` route).
- `args` passes extra CLI flags, e.g. `--target …` or `--bundles nsis`.
- Asset-name placeholders: "`[setup]`: `-setup` for the NSIS installer or an empty string for
  all other types"; `[bundle]` is one of `app, dmg, msi, nsis, appimage, deb, rpm, apk, aab,
  ipa, bin`.
- Job needs `permissions: contents: write` to create a release; `GITHUB_TOKEN` must have write
  permission (repo Settings → Actions → Workflow permissions).
  — https://v2.tauri.app/distribute/pipelines/github/

The official example workflow (https://v2.tauri.app/distribute/pipelines/github/) is a 5-platform
matrix; the Windows leg is `platform: 'windows-latest'`, `args: ''` with the steps
`actions/checkout` → `actions/setup-node` (`node-version: lts/*`, `cache: npm`) →
`dtolnay/rust-toolchain@stable` → `swatinem/rust-cache@v2` (`workspaces: './src-tauri -> target'`)
→ `npm install` → `tauri-apps/tauri-action@v1` with `tagName: app-v__VERSION__`,
`releaseDraft: true`.

### 5.3 NIRwizard's actual CI and release flow (the thing to copy)

- `/home/adama/dev/nirwizard/.github/workflows/ci.yml` is **ubuntu-only** (`on: push main,
  pull_request, workflow_dispatch`): job `rust` installs `cmake build-essential libhdf5-dev
  libgtk-3-dev libwebkit2gtk-4.1-dev librsvg2-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev`,
  `dtolnay/rust-toolchain@stable` with `rustfmt, clippy`, `Swatinem/rust-cache@v2`
  (`workspaces: src-tauri`), then `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings
  -A dead_code`, `cargo test`; job `frontend` runs `npm ci`, prettier, eslint, `svelte-check`,
  vitest, `npm run build` on Node 22. It never runs `tauri build`.
- There is **no release workflow** (`ls /home/adama/dev/nirwizard/.github/workflows/` →
  `ci.yml` only). Windows installers are built by hand on the Windows laptop with `npx tauri
  build` (`/home/adama/dev/nirwizard/CLAUDE.md` §Commands: `npx tauri build`; §Cross-Platform
  Notes: the DLL merge happens "on Windows only").
- `/home/adama/dev/nirwizard/scripts/release.mjs` (`npm run release -- X.Y.Z`) bumps
  `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` and the app block of
  `src-tauri/Cargo.lock`, commits "Bump version to X.Y.Z" and creates annotated tag `vX.Y.Z`; it
  "does NOT push and does NOT create a GitHub release", printing instead:
  `git push origin HEAD`, `git push origin vX.Y.Z`, `npx tauri build`,
  `gh release create vX.Y.Z … <built artifacts>`.

cube-nirs should copy `ci.yml` (minus the HDF5 packages; liblsl needs only `cmake` +
`build-essential`, both already in that list) and `release.mjs`, and *add* the release
workflow NIRwizard never needed because its author had a Windows laptop at hand.

### 5.4 Minimal `release.yml` for cube-nirs

Tag-triggered (the tag `release.mjs` creates), one Windows job, NSIS only, draft release:

```yaml
name: release
on:
  push:
    tags: ['v*']
  workflow_dispatch:

jobs:
  windows:
    runs-on: windows-latest
    permissions:
      contents: write
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: 22
          cache: npm
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
        with:
          workspaces: './src-tauri -> target'
      - run: npm ci
      - uses: tauri-apps/tauri-action@v1
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
        with:
          tagName: ${{ github.ref_name }}     # the vX.Y.Z tag that triggered us
          releaseName: 'cube-nirs ${{ github.ref_name }}'
          releaseDraft: true
          args: --bundles nsis
```

Notes:
- `args: --bundles nsis` overrides `bundle.targets` so the job does not also spend time on WiX/MSI
  (`tauri build -b, --bundles` — https://v2.tauri.app/reference/cli/). Equivalent: set
  `"targets": ["nsis"]` in `tauri.conf.json` and drop `args`.
- Output asset name: `cube-nirs_X.Y.Z_x64-setup.exe` (Tauri CLI naming, `[setup]` = `-setup`).
- No secrets beyond `GITHUB_TOKEN`; code signing is out of scope (#2). Windows SmartScreen will
  warn on first run of an unsigned installer — click "More info → Run anyway" once.
- Plain-artifact variant (no GitHub release): drop `tagName`/`releaseName`/`releaseDraft` and add
  `- uses: actions/upload-artifact@v4` with `path: src-tauri/target/release/bundle/nsis/*.exe`.
  Equivalent without tauri-action: `- run: npx tauri build --bundles nsis` then upload-artifact.
- Rust cache: the first run compiles liblsl via CMake (~1-2 min); `Swatinem/rust-cache` keeps the
  `lsl-sys` build output across runs.
- Pin `runs-on: windows-2022` only if the VS 2026 image ever breaks the CMake/MSVC build; the
  older image is "maintained for the next 3 years" per the migration notice.

## 6. Portable / no-installer option

Tauri's plain `tauri build` produces `src-tauri/target/release/cube-nirs.exe` before bundling
(`tauri build --no-bundle` skips the bundler — https://v2.tauri.app/reference/cli/). Running that
exe directly works only if the machine already has WebView2 and the VC++ runtime, and some
features do not work: per Tauri maintainer FabianLars, "you would have to make sure yourself
that users have WebView2 and vcredist installed … some stuff won't work, like the
sidecar/resource feature or the updater … or iirc the notification dialogs will show a PowerShell
icon instead of your app icon" — https://github.com/tauri-apps/tauri/discussions/3048. The v2
docs do not describe a portable bundle target at all; the only Windows targets are `msi` and
`nsis` (https://v2.tauri.app/reference/config/).

For cube-nirs the exe is self-contained (no DLLs, §3.1) and WebView2 ships with Windows 11
(§2), so a zipped `cube-nirs.exe` **would** run on the lab PC. But an NSIS `-setup.exe` with
`installMode: currentUser` needs no admin either, is a double-click, registers an uninstaller
and Start-menu entry, and — importantly — makes `resource_dir()` valid if `bundle.resources`
is ever used. The portable zip buys nothing except one fewer click, so it is not recommended as
the primary path. It remains a free fallback: `actions/upload-artifact` of
`src-tauri/target/release/cube-nirs.exe` in the same job costs one extra step.

## 7. Linux dev loop (CachyOS/Arch)

Prerequisites verbatim from https://v2.tauri.app/start/prerequisites/ (Arch tab):

```sh
sudo pacman -Syu
sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl \
  appmenu-gtk-module libappindicator-gtk3 librsvg xdotool
```

State of this box (`pacman -Q`, 2026-09-13): `webkit2gtk-4.1 2.52.6`, `base-devel`, `openssl
3.6.4`, `librsvg 2.62.3`, `xdotool`, `cmake 4.4.3` (needed by lsl-sys), `nodejs 26.8.1`, `npm
12.0.2`, `rustup 1.29.1` are installed; `appmenu-gtk-module` and `libappindicator-gtk3` are not
(AUR / extra; only needed for tray/menu features — NIRwizard's ubuntu CI likewise installs
`libappindicator3-dev` only because the Tauri template lists it). Nothing else is needed for
`npx tauri dev`; NIRwizard develops on this same Arch machine (`/home/adama/dev/nirwizard/CLAUDE.md`
§"Cross-Platform Notes (Windows + Arch Linux)").

Dev command: `npx tauri dev` (runs `beforeDevCommand: npm run dev` from `tauri.conf.json`, then
`cargo run`), as in NIRwizard's `/home/adama/dev/nirwizard/src-tauri/tauri.conf.json`
(`"devUrl": "http://localhost:5173"`). Linux release bundles (`deb`/`rpm`/AppImage) are
optional; NIRwizard notes the AppImage step needs `NO_STRIP=true npx tauri build` on modern glibc
(`/home/adama/dev/nirwizard/CLAUDE.md` §Commands). For cube-nirs, Linux bundles are useful only
for dry runs; `cargo test` + `npx tauri dev` is the loop.

## 8. Tauri CLI install choice

Options documented at https://v2.tauri.app/reference/cli/: `npm install --save-dev
@tauri-apps/cli@latest` (or yarn/pnpm/deno/bun) or `cargo install tauri-cli --version "^2.0.0"
--locked`.

Choose **npm `@tauri-apps/cli` as a devDependency**, exactly as NIRwizard does
(`/home/adama/dev/nirwizard/package.json`: `"@tauri-apps/cli": "^2.10.0"` in devDependencies,
`"@tauri-apps/api": "^2.11.1"`), because:

- the version is pinned by `package-lock.json`, so the dev box and the CI runner run the same
  CLI after `npm ci` — `cargo install` is a per-machine global that CI would have to rebuild
  from source every run (minutes) or cache separately;
- tauri-action uses the project's CLI automatically and only falls back to a global install
  "which can cause issues" when none is present
  (https://github.com/tauri-apps/tauri-action/blob/dev/README.md);
- `npx tauri …` is what every NIRwizard command and its `release.mjs` next-steps print.

The CLI version should track the `tauri` crate minor (`tauri = "2.11"` ↔ `@tauri-apps/cli ^2.10`
in NIRwizard; keep both current when copying).

## Recommendation

1. **Bundle target: NSIS only** — `"bundle": { "targets": ["nsis"], "windows": { "nsis": {
   "installMode": "currentUser" } } }`. Leave `webviewInstallMode` at its default
   (`downloadBootstrapper`): the Windows 11 lab PC already has the Evergreen WebView2 runtime, so
   the bootstrapper is never invoked; do not pay 127-180 MB for `offlineInstaller`/`fixedRuntime`.
   Skip MSI (WiX, Windows-only, VBSCRIPT dependency, no benefit for one machine).
2. **No native DLLs to bundle.** `lsl-sys 0.1.1` compiles liblsl statically via CMake inside
   `cargo build`; the exe depends only on Windows system DLLs plus the VC++ runtime (already on
   any PC that runs Aurora). Do not create a `tauri.windows.conf.json` unless a real DLL appears;
   if one does, copy NIRwizard's `"dlls/x.dll": "."` resources map verbatim.
3. **Build Windows installers on GitHub Actions, never cross-compile.** Add `release.yml` (§5.4)
   triggered by `v*` tags, `windows-latest` + `tauri-apps/tauri-action@v1`, `args: --bundles
   nsis`, draft release. The runner has CMake + MSVC for liblsl and Tauri fetches NSIS itself.
   Keep `ci.yml` as NIRwizard's ubuntu-only fmt/clippy/test + frontend checks (drop the HDF5
   packages). Copy `scripts/release.mjs` unchanged apart from the crate name regex; its
   `vX.Y.Z` tag is what fires the release workflow, so its printed "next steps" become just
   `git push origin HEAD && git push origin vX.Y.Z`, then publish the draft release.
   `cargo-xwin` cross-compilation is documented by Tauri as "last resort … not tested as much";
   lsl-sys under xwin is plausible (xwin auto-generates a CMake toolchain, needs ninja) but
   unverified — record it as a fallback, do not build on it.
4. **Install day on the lab PC:** download `cube-nirs_X.Y.Z_x64-setup.exe` from the release,
   run it (no admin needed with `currentUser`), accept the SmartScreen "unknown publisher" prompt
   once. A portable `cube-nirs.exe` from `target/release` would also run (no DLLs, WebView2
   present) and can be attached to the release as a fallback, but the installer is the primary
   artifact.
5. **Linux dev loop:** `sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl
   librsvg xdotool cmake` (all already present here), `npm ci`, `npx tauri dev`. Tauri CLI via
   npm `@tauri-apps/cli` devDependency (NIRwizard's choice), not `cargo install tauri-cli`.

## Sources

- https://v2.tauri.app/distribute/windows-installer/ (source: https://github.com/tauri-apps/tauri-docs/blob/v2/src/content/docs/distribute/windows-installer.mdx)
- https://v2.tauri.app/reference/config/
- https://v2.tauri.app/reference/cli/
- https://v2.tauri.app/start/prerequisites/
- https://v2.tauri.app/develop/resources/
- https://v2.tauri.app/develop/configuration-files/
- https://v2.tauri.app/distribute/pipelines/github/
- https://github.com/tauri-apps/tauri-action/blob/dev/README.md
- https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/nsis/mod.rs
- https://github.com/tauri-apps/tauri/discussions/3048
- https://github.com/rust-cross/cargo-xwin
- https://docs.rs/crate/lsl-sys/0.1.1/source/build.rs, https://docs.rs/crate/lsl-sys/0.1.1/source/Cargo.toml, https://static.crates.io/crates/lsl-sys/lsl-sys-0.1.1.crate
- https://github.com/labstreaminglayer/liblsl-rust/blob/main/README.md
- https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes
- https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution
- https://docs.github.com/en/actions/reference/runners/github-hosted-runners
- https://github.blog/changelog/2025-07-31-github-actions-new-apis-and-windows-latest-migration-notice/
- https://github.com/actions/runner-images/issues/12677, https://github.com/actions/runner-images/issues/14017
- https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md
- `/home/adama/dev/nirwizard/.github/workflows/ci.yml`, `/home/adama/dev/nirwizard/src-tauri/tauri.conf.json`, `/home/adama/dev/nirwizard/src-tauri/tauri.windows.conf.json`, `/home/adama/dev/nirwizard/scripts/release.mjs`, `/home/adama/dev/nirwizard/package.json`, `/home/adama/dev/nirwizard/CLAUDE.md`
