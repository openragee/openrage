# Mod loader architecture

Comparative analysis of existing RAGE and modern mod loaders, evaluation of a cross-platform mod-loading architecture, the layered design of `or-loader`, its verified engine seams, and the complete file-format coverage map. For the normative package, manifest, load-order, and report contract that third-party projects implement, see [Mod_Standard.md](../reference/Mod_Standard.md).

## Why redesign RAGE mod loading

RAGE modding has historically split across incompatible tools per title and per file type: `OpenIV.asi` duplicates gigabyte archives on GTA V, Lenny's Mod Loader (`vfs.asi`) uses closed-source inline hooks with XML manifests on GTA V and RDR2, and early GTA VI workflows either rewrite signed RPF9 tables (which the game rejects) or bake mod assets directly into emulator patches. None of these approaches composes cleanly across multiple mods, multiple host runtimes, or multiple operating systems.

`or-loader` replaces ad-hoc per-build patching with five architectural invariants:

- **Zero code-byte patching.** Every runtime seam rewrites a single data pointer (a C++ vtable slot, a PE32+ Import Address Table slot, or a COM vtable slot). No instruction bytes are overwritten, no trampolines are allocated, and Control Flow Guard or code-integrity checks are never tripped.
- **Zero-touch pristine game files.** Loose mods live strictly in `<game-root>/mods/` and never mutate base `.rpf`, `.ttpf`, or executable files.
- **Portable core, thin runtime adapters.** Manifest parsing, dependency sorting, conflict tracking, VFS indexing, Scaleform codec, path rewriting, and JSON reporting live in pure cross-platform Rust (`crates/tools/or-loader/src/core/`), isolated from Windows hooks (`crates/tools/or-loader/src/win/`).
- **One standard across runtime and static workflows.** `openrage-mod/1` unifies zero-config loose folders, rich JSON manifests, legacy `openrage-gta6-mod` packages, and legacy LML `install.xml` packs under one load-order and conflict engine.
- **Pre-indexed O(1) lookups and full observability.** The VFS overlay is indexed once before any hook fires, eliminating per-file directory scans during loading screens, and writes `oml-report.json` atomically for launchers and bug reports.

## Comparative analysis of mod loaders

Each established mod loader solved a real engineering constraint for its era. Evaluating their trade-offs directly shaped what OpenRage keeps, drops, and improves.

| System | Ecosystem | Mechanism | Strengths worth adopting | Weaknesses to avoid | How `or-loader` improves on it |
|---|---|---|---|---|---|
| Lenny's Mod Loader (LML) | GTA V, RDR2 | Closed-source C++ ASI with inline hooks + `install.xml` + `mods.xml` | Loose `data/` and `stream/` overrides outside base RPFs; zero archive duplication | Windows-only closed source; brittle code detours; verbose XML even for single-file swaps; silent overrides with no conflict ledger or dependency graph | Open-source Rust; zero code-byte patching; zero-config folders plus optional JSON manifest; Kahn topological dependency sort; `oml-report.json` conflict ledger |
| OpenIV `mods/` folder | GTA V | `OpenIV.asi` redirects archive opens to copied `.rpf` files in `mods/` | Simple user mental model; base archives remain untouched | Duplicates gigabyte archives for one small edit; breaks on every title update; fails completely on signed RPF9 tables (GTA VI); cannot merge two mods editing the same archive | Serves individual loose files inside `data/`, `stream/`, and `files/` without duplicating archives; supports patched `.rpf` overrides in `files/` only when explicitly needed |
| REDmod, ArchiveXL, TweakXL | Cyberpunk 2077 | Official archive layering + additive resource registration + structured tweak patching | Clean distinction between file replacement, additive asset registration, and partial record patching; explicit load order | Depends on engine-side mod hooks or deep schema reflection unavailable out of the box on closed RAGE builds | Supports additive loading wherever the engine seam allows (such as Scaleform `stream/*.gfx` serving brand-new movies via `loadMovie` or `ImportAssets`) while keeping file-level layers engine-agnostic |
| Reloaded-II | Universal PC | .NET Core launcher + JSON manifests + native hook libraries | Clean JSON manifest with explicit IDs, `requires`, target gating, and modular hooks | Heavy .NET runtime footprint unsuitable for lean injection into console emulators or Steam Deck prefixes | Zero-dependency native Rust `or_loader.dll` and standalone `openrage-loader` binary; same clean JSON manifest discipline (`openrage-mod/1`) |
| Mod Organizer 2 (USVFS) and Vortex | Bethesda / general PC | Ntdll kernel-boundary VFS hooks (MO2) or hardlink/symlink deployment (Vortex) | Rich pre-launch conflict visibility, profiles, untouched install folder | USVFS breaks under custom DirectStorage or Xbox GDK `G:\` virtual drives; Vortex hardlinks fail across volumes and FAT/exFAT drives | Hooks above virtual-drive translation at the game's PE IAT and COM `IDStorageFactory::OpenFile`, preserving `G:\` namespaces cleanly; works on any filesystem with no links |
| Emulator-embedded asset patches | Early GTA VI Xbox hosts | Modded files compiled into host forks or asset folders | Fast one-off prototyping for a single controller or HUD swap | Forks the host per mod; mixes copyrighted assets with emulator code; impossible to compose multiple mods cleanly | Externalizes all mods into `mods/` under one vendor-neutral standard; performs PS5-to-Xbox Scaleform symbol renaming in memory with zero bundled game assets |

## Cross-platform mod loader evaluation

A single binary runtime hook cannot run natively across Windows PE, Linux ELF, macOS Mach-O, and console SELF executables because dynamic linkers, calling conventions, and executable formats differ fundamentally across operating systems. However, evaluating where code is platform-specific versus platform-neutral shows that almost all complexity in a mod loader is pure data logic, not OS hooking.

### Architectural boundary

`or-loader` splits cleanly at the crate boundary:

- **Cross-platform core (`crates/tools/or-loader/src/core/`).** Zero OS-specific imports or conditional compilation (`cargo check -p or-loader --target wasm32-unknown-unknown --lib` passes cleanly). Implements `openrage-mod/1`, legacy `openrage-gta6-mod` and LML `install.xml` parsing, target gating, dependency and conflict resolution, indexed VFS lookup, Scaleform `.gfx`/`.swf` validation and PS5-to-Xbox rewriting, root-preserving path rewriting, and `oml-report.json` serialization.
- **Cross-platform CLI (`crates/tools/or-loader/src/main.rs`).** `openrage-loader check <game-dir>` builds and runs natively on Windows, Linux, and macOS, auto-detecting GTA V Legacy, GTA V Enhanced, RDR2, and GTA VI (Xbox Series and PS5) installs, validating manifests, and reporting load order and conflicts before launch.
- **Thin OS and title runtime backends (`crates/tools/or-loader/src/win/`).** Only memory inspection, DLL entrypoints, and vtable/IAT pointer patching depend on the host OS.

### Platform feasibility matrix

| Target platform | How the game runs | Core and CLI | Runtime hooking strategy | Feasibility and recommendation |
|---|---|---|---|---|
| Windows native PC | `GTA5.exe`, `GTA5_Enhanced.exe`, `RDR2.exe`, future GTA VI PC | Native | Drop-in proxy DLL (`winmm.dll` / `dinput8.dll`) or `openrage-loader --engine` suspended injection; RAGE vtables + Win32/DirectStorage IAT | **First-class.** Same DLL architecture, one small title probe per game |
| Windows + Xbox GDK host | `victory.exe` or `Kelvaroq` hosting `game_scarlett_master.exe` | Native | Auto-load from `%LOCALAPPDATA%\victory\mods\or_loader.dll` or `openrage-loader --game <dir> [--engine <exe>]`; `fiPackfile` + Scaleform `URLBuilder` + Win32/DirectStorage IAT preserving `G:\` | **Implemented and verified** in `crates/tools/or-loader/src/win/` |
| Linux and Steam Deck (Proton / Wine) | Windows RAGE executables or Windows GDK hosts inside Proton/Wine prefix | Native Linux `openrage-loader check` + Linux OpenRage app | Proton and Wine execute the exact same Windows PE `or_loader.dll` via `WINEDLLOVERRIDES="winmm=n,b"` or the host's `mods/` folder; zero Wine-specific runtime code required | **High, immediate.** Ship `or_loader.dll` alongside native Linux `openrage-loader` for Deck mod managers |
| macOS (CrossOver / Whisky / GPTK) | Windows RAGE executables inside Wine/CrossOver bottle | Native macOS `openrage-loader check` + macOS OpenRage app | Same Windows PE `or_loader.dll` inside the Wine bottle | **Medium-high.** Inherits CrossOver's DirectX/DirectStorage translation limits; zero loader rewrite needed |
| Native Linux or macOS host emulators | Hypothetical native ELF/Mach-O host running translated RAGE code | Native shared library or direct Rust crate dependency | Best path: host calls `or-loader::core` directly in its virtual filesystem layer (zero hooking!). Fallback: `LD_PRELOAD` / `DYLD_INSERT_LIBRARIES` interposing `openat`/`stat` | **High.** Cooperative host embedding is cleaner than any preload hook and uses `or-loader::core` directly |
| Consoles (jailbroken PS5 / Xbox Dev Mode) | Native `eboot.bin` or packaged title | Offline validation via PC CLI (`--platform ps5`) | Runtime PRX (`sceKernelLoadStartModule`) patching vtables in `eboot.bin`, or offline static `archive_patches` applied on PC before transfer | **Medium.** Shared `openrage-mod/1` package format ensures one mod works across PC emulators and consoles |

**Verdict.** A cross-platform mod loader ecosystem is practical and already real when structured as one portable Rust core + one vendor-neutral standard (`openrage-mod/1`) + thin runtime adapters. Every Windows, Linux/Proton, Steam Deck, and macOS user shares the exact same mod layout, load-order file, validator CLI, and report format, while Wine and Proton reuse the Windows PE `or_loader.dll` directly without maintaining a second hooking implementation.

## Layered system architecture of `or-loader`

```mermaid
flowchart TD
    Mods["mods/ folders, mod.json, load_order.json"] --> Core["or-loader::core (cross-platform Rust)"]
    Core --> Manifest["manifest.rs (v1, legacy gta6, LML XML, implicit)"]
    Manifest --> Order["order.rs (target gate, Kahn sort, conflict cascade)"]
    Order --> Vfs["vfs.rs (immutable O(1) VfsIndex)"]
    Vfs --> Report["report.rs (oml-report.json + CLI check)"]
    Vfs --> Win["or-loader::win (Windows runtime hooks)"]
    Win --> Packfile["packfile.rs (fiPackfile vtable)"]
    Win --> Scaleform["scaleform.rs (URLBuilder vtable + gfx_codec.rs)"]
    Win --> FilesIat["files_iat.rs (Win32 IAT + DirectStorage COM + path_rewrite.rs)"]
```

### Startup lifecycle and concurrency guarantees

1. **Bootstrap.** Either the host loads `or_loader.dll` directly (for example from `%LOCALAPPDATA%\victory\mods`), `openrage-loader.exe` injects it into a suspended host process via `CreateRemoteThread(LoadLibraryW)`, or Windows loads it as a `winmm.dll` proxy (binding the real `System32\winmm.dll` under the loader lock before spawning a raw thread).
2. **Image discovery.** The worker thread waits for the game executable to map by probing `fiPackfile`'s vtable (fast-path verified measured offsets on Xbox Series 1.0.2.1, falling back to masked prologue scans on unknown builds).
3. **Immutable VFS publication.** Before patching a single pointer in the game, the worker resolves `game_dir` (checking `OPENRAGE_GAME_DIR`, `VICTORY_GAME_DIR`, then the host command line), builds one immutable `VfsIndex`, and publishes it into `ACTIVE_VFS`. Hook callbacks never observe a half-built index and never walk `mods/` on hot game threads.
4. **Verified pointer patching.** Each hook validates its target slot before writing via `VirtualProtect` (`mem::patch_pointer`). Failure in one optional seam (for example DirectStorage on a build that does not import it) logs a diagnostic and sets `active: false` in `oml-report.json` without disabling other hooks.
5. **Structured reporting.** Startup finishes by writing `<game-root>/oml-report.json` atomically alongside human-readable lines in `<game-root>/oml.log`.

## Verified GTA VI runtime seams

Every hook in `crates/tools/or-loader/src/win/` has been verified directly against GTA VI Xbox Series 1.0.2.1 (`game_scarlett_master.exe`, image base `0x140000000`) and carries build-independent discovery or verification guards:

| Hook name (`oml-report.json`) | Seam kind | Measured target (1.0.2.1) | Fallback / portability | What it serves and safety invariants |
|---|---|---|---|---|
| `packfile_io` | C++ vtable (`fiPackfile`) | Vtable `+0x62FD480`: `Open` (`+0x20`), `Read` (`+0x50`), `Close` (`+0x88`) | Masked prologue scan across committed image regions | Serves `mods/<mod>/data/<device>/<path>` through the game's own stream handles; verifies opening bytes of every slot before patching |
| `packfile_sizes` | C++ vtable (`fiPackfile`) | `Seek32` (`+0x78`), `Seek` (`+0x80`), `Size` (`+0x98`), `Size64` (`+0xA0`) | Patched atomically all-or-none after prologue checks | Removes row-length limits so modded `.meta`, `.xml`, `.ymt`, and `.gxt2` files can be larger or smaller than archive entries |
| `packfile_filesize_by_name` | C++ vtable (`fiPackfile`) | `GetFileSize(this, name)` (`+0xF8`, RVA `0x5CD3F00`) | Masked prologue check (`mask 0xC3FF`) | Returns loose file length to callers querying size before `Open`; invokes original first and substitutes only when the archive owns that path (`original != 0`) |
| `scaleform_url` | C++ vtable (`URLBuilder`) | Slot `+0x62F3388` (`BuildURL` RVA `0x1A30040`), `String::Assign` (`0xEBBA60`) | Unique prologue scan + `call rel32` extraction of `String::Assign` | Serves `mods/<mod>/stream/<name>.gfx` and `.swf`; identifies streamed movies by `ExporterInfo` tag (code 1000), replaces existing movies with no size cap, adds new movies on `ImportAssets` / `loadMovie`, and rewrites `platform_ps5` symbols to `platform_xbsx` in memory |
| `local_device_files` | C++ vtables (`DirectStorageDevice`, `fiDeviceLocal`) | `DirectStorageDevice::Open` (`+0x62FDAA8`), `fiDeviceLocal::OpenEx` (`+0x62FDAE8`), `OpenBulk` (`+0x62FDB08`), `GetFileSize` (`+0x62FDBD8`), `GetFileTime` (`+0x62FDBE8`), `GetAttributes` (`+0x62FDC48`) | Verified target address + 16-byte prologue checks | Serves `mods/<mod>/files/<relpath>` (`xg:\`, `xd:\`, `G:\`, `D:\`, host, and relative paths) directly at the engine's `.rdata` vtables, staying active even when an Xbox GDK host rewrites the PE IAT after mapping |
| `win32_files_iat` | PE32+ IAT | `api-ms-win-core-file-l1-1-0.dll`: `CreateFileW` (`+0x6793900`), `GetFileAttributesW` (`+0x6793950`), `GetFileAttributesExW` (`+0x6793948`), `GetFileAttributesA` (`+0x6793940`) | Build-independent PE32+ IAT lookup across any DLL name, falling back to measured IAT slots | Serves `mods/<mod>/files/<relpath>` on native Windows executables; redirects read-only `OPEN_EXISTING` opens only; refuses `mods/` and `.openrage/` recursion; falls back to original file if redirected open fails |
| `dstorage_files` | PE32+ IAT + COM vtable | `XCRDAPI.dll!DStorageGetFactory` (`+0x6793FB8`), global `g_dstorageFactory` (`+0x78F5E78`), `IDStorageFactory::OpenFile` (`+0x20`) | Fully build-independent IAT lookup (`XCRDAPI.dll` or `dstorage.dll`) + live factory check on measured build | Redirects DirectStorage opens (such as `G:\.\data\ttdb\ui\platform.ttpf`) preserving the virtual `G:\` namespace, with automatic fallback on error |
| `rpf9_signature` | In-place code patch (`.text`) | Signature switch RVA `0x8EC200`: `mov al,[rdx+8]; test al,1; sete dl; jmp` (`8A 42 08 A8 01 0F 94 C2 E9`) | Unique 9-byte `.text` pattern scan when the measured RVA does not match; refuses a non-unique match | Rewrites `sete dl` (`0F 94 C2`) to `xor dl,dl; nop` (`30 D2 90`) so the archive mount computes `check = 0` and never verifies chunk 6's RSA signature; lets a rebuilt RPF9 archive (whose table signature no longer matches) mount in place. Guards the opening bytes before patching, patches three bytes all-or-none, and flushes the instruction cache. Blanket: the check is off for every archive while the loader is installed (nothing on disk changes). Not run in game by this change; the switch, RVA, and in-game effect are the public finding it ports (see guide). |

## Complete file and format coverage matrix

The table below maps every major RAGE file category to its layer in `openrage-mod/1`, its current runtime status in `or-loader`, and the remaining engine seam needed for full loose streaming of binary paged resources.

| Format family | Extensions | Mod standard layer | Runtime support today (GTA VI Xbox) | Notes |
|---|---|---|---|---|
| Metadata and data configs | `.meta`, `.xml`, `.ymt`, `.ymf`, `.zmt`, `.dat`, `.cfg`, `.pso`, `.rbf` | `data/<device>/<path>` | **Full loose replacement** (arbitrary length) | Served via `fiPackfile` (`Open`/`Read`/`Size`/`Size64`/`Seek`/`GetFileSize`) |
| Localized text tables | `.gxt2` | `data/<device>/<path>` | **Full loose replacement** (arbitrary length) | Served via `fiPackfile` |
| Scaleform UI movies | `.gfx`, `.swf` | `stream/<name>.gfx` or `.swf` | **Full replacement and additive new movies** | Served via `URLBuilder::BuildURL` pinned `memory:$` URLs; auto-adapts PS5 `platform_ps5` symbols to `platform_xbsx` |
| UI texture packs and disk bundles | `.ttpf` (for example `data/ttdb/ui/platform.ttpf`) | `files/<relpath>` | **Full loose replacement** | Served via Win32 IAT and DirectStorage `IDStorageFactory::OpenFile` |
| Bink video and loose media | `.bk2`, loose shaders, loose configs | `files/<relpath>` | **Full loose replacement** | Served via Win32 IAT and DirectStorage `OpenFile` |
| Patched archive overrides | `.rpf` (verified patched copies) | `files/<relpath>` or `archive_patches` | **Runtime redirect via `files/`**; offline apply via `openrage-cli` | Lets a mod ship a verified patched `.rpf` copy without touching the base install |
| Streamed models, textures, animations, bounds, maps, audio, scripts | `.ydr`, `.ydd`, `.ytd`, `.yft`, `.ycd`, `.ybn`, `.ymap`, `.ytyp`, `.ypt`, `.awc`, `.ysc` | `stream/<name>.<ext>` | **Indexed in `VfsIndex` today**; runtime overrides currently route through `files/` patched `.rpf` or `archive_patches` | Direct loose runtime serving requires mapping one additional data-pointer seam in the title's streaming store (`strStreamingModule` / `pgStreamer`), reusing `VfsIndex::resolve_stream` with zero mod-layout changes |

## Extending to GTA V, RDR2, and future RAGE titles

Adding runtime support for GTA V Legacy, GTA V Enhanced, RDR2, or a future PC build of GTA VI requires zero changes to `openrage-mod/1` or `crates/tools/or-loader/src/core/`. A new title backend plugs in at one clean boundary inside `crates/tools/or-loader/src/win/`:

1. **Title detection.** Match the host executable (`GTA5.exe`, `GTA5_Enhanced.exe`, `RDR2.exe`, `game_scarlett_master.exe`) to construct the active `TargetContext` (already implemented in `crates/tools/or-loader/src/main.rs` for `openrage-loader check`).
2. **Reuse build-independent layers immediately.** `files_iat.rs` (`CreateFileW`, `GetFileAttributesW`, `GetFileAttributesExW`, `DStorageGetFactory`) works across every 64-bit Windows RAGE executable with zero title-specific offsets.
3. **Add one thin vtable table per title.** Provide the title's `fiPackfile` vtable signatures (for `data/`) and streaming-module or Scaleform vtable signatures (for `stream/`), querying the shared `active_vfs()` handle.
4. **Structured partial patching (future `openrage-mod/2` seam).** Because `mod.json` carries an explicit versioned `schema` tag and `or-io` already owns typed readers and writers for RAGE metadata (`PSO`/`RBF`/`XML`), a future additive `patches/` layer (for field-level `.meta` / `.ymt` merges across multiple mods, analogous to TweakXL) can be added cleanly without breaking `openrage-mod/1` packages.
