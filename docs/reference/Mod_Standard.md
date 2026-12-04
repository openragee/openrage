# OpenRage mod standard

The vendor-neutral package, manifest, load-order, virtual file system, and status-report specification (`openrage-mod/1`) implemented by `crates/tools/or-loader` so loaders, emulators, launchers, and mod managers share one format across every RAGE title and operating system.

## Design goals

The standard exists so that RAGE tools and emulators do not invent incompatible mod folder conventions for each title or host runtime. Five rules govern every part of the contract:

- **Zero-touch game installs.** Runtime mods live strictly under `<game-root>/mods/` (or an explicit external mods root) and never mutate pristine game archives or executables.
- **Zero-config floor, explicit ceiling.** A folder containing `data/`, `stream/`, or `files/` works immediately with no manifest; adding `mod.json` unlocks target gating, dependencies, conflict declarations, custom mounts, and explicit path remapping.
- **Deterministic resolution across operating systems.** Identical `mods/` trees produce identical active sets, load order, virtual path winners, and conflict lists on Windows, Linux, and macOS regardless of filesystem enumeration order or case sensitivity.
- **Separation of concerns.** Runtime loose overlays (`data/`, `stream/`, `files/`) and offline static archive patches (`archive_patches`) coexist in one manifest without forcing a runtime loader to unpack archives or an offline patcher to parse runtime hooks.
- **First-class observability.** Every loader run and every offline validation emits one machine-readable status report (`oml-report.json`) listing active mods, inactive reasons, hooks, conflicts, and diagnostics.

## Directory layout

A game install hosts all mods under `<game-root>/mods/` by default (an external manager or launcher may point to another directory with `--mods <dir>`). Hidden directories whose names begin with `.` are ignored.

```text
<game-root>/
  oml.log                          # Runtime loader log (human-readable)
  oml-report.json                  # Structured status report (openrage-loader-report/1)
  mods/
    load_order.json                # Optional explicit load order and enable/disable table
    my-hud-mod/
      mod.json                     # Optional openrage-mod/1 manifest
      data/                        # Layer 1: path-addressed archive files (<device>/<path>)
        common/data/weather.xml
      stream/                      # Layer 2: named streamed assets (<name>.<ext>)
        input_icons.gfx
      files/                       # Layer 3: disk and DirectStorage files (<relpath>)
        data/ttdb/ui/platform.ttpf
        movies/intro.bk2
      bodies/                      # Optional payloads referenced by archive_patches
        edited.meta
    parked-mod.disabled/           # Parked out of the active set by its .disabled suffix
```

Each immediate subdirectory of `mods/` represents one mod package. A folder whose name ends in `.disabled` is discovered and reported with status `parked` without loading any of its files, unless an explicit entry in `mods/load_order.json` overrides it.

## Virtual file system layers

The standard defines three orthogonal runtime overlay layers, plus an offline archive-patch layer for environments where runtime hooks are unavailable or a mod targets static archive rows.

| Layer | Folder | Virtual key | Typical formats | Runtime semantics |
|---|---|---|---|---|
| Archive data | `data/` | `<device>/<path>` | `.meta`, `.xml`, `.ymt`, `.ymf`, `.zmt`, `.gxt2`, `.dat`, `.cfg`, `.pso`, `.rbf` | Replaces a path-addressed file opened from a game archive device (such as `common:/data/...` or `platform:/data/...`), supporting arbitrary file lengths |
| Streamed assets | `stream/` | `<name>.<ext>` or `<subpath>/<name>.<ext>` | `.gfx`, `.swf`, and streamed resources (`.ydr`, `.ydd`, `.ytd`, `.yft`, `.ycd`, `.ybn`, `.ymap`, `.ytyp`, `.awc`, `.ysc`) | Replaces an existing streamed asset by canonical name or serves a newly requested asset directly where the title backend supports additive loading |
| Disk and DirectStorage | `files/` | `<relpath>` under `<game-root>` | `.ttpf`, `.bk2`, loose configs, shaders, patched `.rpf` copies | Redirects read-only host and virtual-drive file opens (`CreateFileW`, `GetFileAttributesW`, `GetFileAttributesExW`, `IDStorageFactory::OpenFile`) while preserving the caller's root namespace |
| Static archive patches | `archive_patches` | `(archive, row)` | In-place RPF9 row bodies | Applied offline as verified patched copies by tools such as `openrage-cli`; runtime loaders recognize and report these mods cleanly as `static_only` when they contain no runtime layers |

## Mod manifest (`mod.json`)

A mod folder may place a UTF-8 JSON file named `mod.json` at its root. When `mod.json` is absent, a conformant loader checks for legacy `install.xml` and otherwise synthesizes an implicit manifest with `id` and `name` derived from the folder name (stripping a trailing `.disabled` suffix) and default mounts (`data`, `stream`, `files`).

### Example manifest

```json
{
  "schema": "openrage-mod/1",
  "id": "dualsense-prompts",
  "name": "DualSense Prompts and Controller Diagram",
  "version": "1.2.0",
  "author": "example-author",
  "description": "Replaces Xbox button prompts and the Settings controller diagram with DualSense art.",
  "enabled": true,
  "targets": [
    {
      "title": "gta6",
      "platform": "xbox-series",
      "builds": ["1.0.2.1"]
    }
  ],
  "requires": [],
  "conflicts": ["xbox-classic-icons"],
  "load_after": ["hud-framework"],
  "load_before": [],
  "mounts": {
    "data": "data",
    "stream": "stream",
    "files": "files"
  },
  "replacements": [
    {
      "virtual": "stream/input_icons.gfx",
      "source": "assets/input_icons_ps5.gfx"
    }
  ],
  "archive_patches": []
}
```

### Field reference

| Field | Type | Required | Default | Semantics |
|---|---|---|---|---|
| `schema` | string | Yes (for v1) | — | Must be `"openrage-mod/1"`. Loaders also recognize legacy `"format": "openrage-gta6-mod"` when `schema` is absent |
| `id` | string | No | normalized folder stem | Stable lowercase identifier matching `[a-z0-9._-]+`. Uppercase letters normalize to lowercase; spaces normalize to `-` |
| `name` | string | No | `id` | Human-readable display title |
| `version` | string | No | `""` | Free-form version string (SemVer recommended) |
| `author` | string | No | `""` | Creator or team attribution |
| `description` | string | No | `""` | Short summary of what the mod changes |
| `enabled` | boolean | No | `true` | Default activation state when neither `.disabled` nor `load_order.json` overrides it |
| `targets` | array of object | No | `[]` (matches all) | Non-empty list of `{ title, platform, builds }` compatibility rules; the mod activates if at least one rule matches the active target |
| `requires` | array of string | No | `[]` | Mod IDs that must be active for this mod to load; also implies `load_after` for every listed ID |
| `conflicts` | array of string | No | `[]` | Mod IDs mutually incompatible with this mod; treated symmetrically even if only one side declares it |
| `load_after` | array of string | No | `[]` | Soft ordering constraints: if a named mod is active, this mod loads after it (and therefore overrides shared files) |
| `load_before` | array of string | No | `[]` | Soft ordering constraints: if a named mod is active, this mod loads before it |
| `mounts` | object | No | `{ "data": "data", "stream": "stream", "files": "files" }` | Relative subdirectories inside the mod folder for each runtime layer; path traversal (`..`) and absolute paths are refused |
| `replacements` | array of object | No | `[]` | Explicit `{ "virtual": "<layer>/<path>", "source": "<mod-rel-path>" }` mappings applied after directory walks within the same mod |
| `archive_patches` | array of object | No | `[]` | Static `{ "archive": "<rel>", "row": ["..."], "body": "<mod-rel-path>" }` entries for offline patchers |

### Canonical target identifiers

Third-party tools and mod authors should use these lowercase slugs in `targets` so cross-tool filtering stays consistent:

| Field | Canonical values |
|---|---|
| `title` | `gta5-legacy`, `gta5-enhanced`, `rdr2`, `gta6`, `*` |
| `platform` | `windows`, `linux`, `macos`, `xbox-series`, `ps5`, `*` |
| `builds` | Empty array (matches any build), `["*"]`, or exact build version strings such as `["1.0.2.1"]` |

### JSON Schema (Draft 2020-12)

Tools and editors can validate `mod.json` directly against this schema:

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://openrage.dev/schemas/openrage-mod-v1.json",
  "title": "OpenRage Mod Manifest v1",
  "type": "object",
  "required": ["schema"],
  "properties": {
    "schema": { "const": "openrage-mod/1" },
    "id": { "type": "string", "pattern": "^[A-Za-z0-9._ -]+$" },
    "name": { "type": "string" },
    "version": { "type": "string" },
    "author": { "type": "string" },
    "description": { "type": "string" },
    "enabled": { "type": "boolean", "default": true },
    "targets": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "title": { "type": "string", "default": "*" },
          "platform": { "type": "string", "default": "*" },
          "builds": { "type": "array", "items": { "type": "string" }, "default": [] }
        },
        "additionalProperties": false
      },
      "default": []
    },
    "requires": { "type": "array", "items": { "type": "string" }, "default": [] },
    "conflicts": { "type": "array", "items": { "type": "string" }, "default": [] },
    "load_after": { "type": "array", "items": { "type": "string" }, "default": [] },
    "load_before": { "type": "array", "items": { "type": "string" }, "default": [] },
    "mounts": {
      "type": "object",
      "properties": {
        "data": { "type": "string", "default": "data" },
        "stream": { "type": "string", "default": "stream" },
        "files": { "type": "string", "default": "files" }
      },
      "additionalProperties": false
    },
    "replacements": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["virtual", "source"],
        "properties": {
          "virtual": { "type": "string", "pattern": "^(data|stream|files)/.+" },
          "source": { "type": "string", "minLength": 1 }
        },
        "additionalProperties": false
      },
      "default": []
    },
    "archive_patches": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["archive", "row", "body"],
        "properties": {
          "archive": { "type": "string", "minLength": 1 },
          "row": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
          "body": { "type": "string", "minLength": 1 }
        },
        "additionalProperties": false
      },
      "default": []
    }
  }
}
```

## Load order manifest (`mods/load_order.json`)

Users and mod managers can pin an explicit load order and toggle mods without renaming folders by placing `load_order.json` directly inside `mods/`. Later entries have higher precedence and win shared virtual paths.

```json
{
  "schema": "openrage-load-order/1",
  "order": [
    "base-overhaul",
    { "id": "optional-tweaks", "enabled": false },
    "dualsense-prompts"
  ]
}
```

- Each entry in `order` is either a mod ID string (implicitly enabled) or an object `{ "id": "<mod-id>", "enabled": <bool> }`.
- Mods listed in `order` receive ranks `0, 1, 2, ...` in the order listed. Mods discovered on disk that are not listed in `order` are appended afterwards in deterministic ASCII-lowercase folder-name order.
- **Enable/disable precedence** is strict: an explicit `enabled: false` in `load_order.json` wins first, then a `.disabled` folder suffix (`parked`), then `enabled: false` in `mod.json` (`disabled`). Note that renaming a folder to end in `.disabled` always parks it unless the user removes the suffix.

## Deterministic resolution algorithm

Every conformant loader MUST execute these eight phases in order so two independent implementations produce byte-equivalent overlay tables from the same `mods/` directory:

1. **Discover and parse.** Enumerate direct subdirectories of `mods/` whose names do not start with `.`, sorted by `(folder_name.to_ascii_lowercase(), folder_name)`. Parse each folder using the fallback chain: `mod.json` (`openrage-mod/1`), then `mod.json` (legacy `openrage-gta6-mod`), then `install.xml` (legacy LML), then an implicit zero-config folder. Malformed manifests receive status `invalid_manifest` and emit a diagnostic without aborting other mods.
2. **Deduplicate IDs.** If two folders claim the same normalized `id`, the first folder in sorted order keeps the ID and the second is marked `disabled` with a diagnostic.
3. **Filter activation and targets.** Apply enable/disable precedence and evaluate `targets` against the active `(title, platform, build)`. Non-matching mods receive status `skipped_target`.
4. **Assign base rank.** Sort candidate mods by `(explicit_load_order_rank_or_max, folder_name.to_ascii_lowercase())`.
5. **Prune missing dependencies.** Repeatedly mark any active mod whose `requires` contains a mod ID not currently active as `missing_dependency`, until a fixed point is reached.
6. **Topological sort.** Build directed edges `A -> B` (`A` loads before `B`) whenever `B` lists `A` in `requires` or `load_after`, or `A` lists `B` in `load_before`. Run Kahn's algorithm with a min-heap (or ordered set) keyed by base rank so every tie preserves base rank deterministically. If a cycle remains, emit a diagnostic naming the cyclic mods and append them in base-rank order.
7. **Enforce declared conflicts and re-prune.** Walk active mods in resolved topological order. Maintain an accepted set; if a mod declares a conflict with any accepted mod (or vice versa), mark the later mod `declared_conflict` with a diagnostic. If any mod was deactivated by a conflict, rerun step 5 so dependents of a deactivated mod never load without their requirement.
8. **Index VFS overlay.** Walk active mods in final load order (`rank = 0, 1, ...`). For each active mod, index `mounts.data`, `mounts.stream`, and `mounts.files` (skipping symlinks and capping recursion depth), then apply `replacements`. Later active mods overwrite earlier entries for the same virtual key, and every key touched by more than one mod is recorded in `conflicts` with its winning mod and ordered list of overridden mods. An active mod with zero runtime files and one or more `archive_patches` is reclassified as `static_only`.

## Path normalization and lookup rules

### Data layer (`data/`)

Engine packfile paths arrive as `<device>:/<path>` or `<device>:\<path>` (for example `common:/data/levels/weather.xml`). Normalization replaces `\` with `/`, removes `:`, drops empty and `.` segments, refuses any `..` segment or NUL byte, and lowercases ASCII characters to produce the index key `common/data/levels/weather.xml`. Lookup is a single hash-map probe.

### Stream layer (`stream/`)

Streamed asset requests arrive as bare stems (`input_icons`), filenames (`input_icons.gfx`), engine device paths (`platform:/scaleform/input_icons.gfx`), or relative subpaths (`ui/panel.gfx`). Normalization strips any multi-character engine device prefix (`<dev>:/`), refuses host drive letters (`C:/`), `memory:` URLs, and `..` segments, and splits the request into `(optional_subpath, lowercase_stem, lowercase_ext)`.

Lookup checks both the exact subpath key and the flat `(stem, ext)` key:

- When two different mods provide a subpath match and a flat stem match, the mod with the higher `order_rank` wins.
- Within the same mod, an exact subpath match takes precedence over a flat stem match.
- For Scaleform movies (`.gfx` and `.swf`), loaders validate the `GFX`/`CFX`/`FWS`/`CWS` header before serving and may adapt cross-console platform symbol prefixes in memory (for example rewriting `platform_ps5` to `platform_xbsx` when serving a PlayStation 5 movie on an Xbox runtime).

### Disk and DirectStorage layer (`files/`)

Host and virtual-drive file APIs receive OS-formatted paths such as `G:\.\data\ttdb\ui\platform.ttpf`, `\\?\K:\Games\gtavi\movies\intro.bk2`, or `data/ttdb/ui/platform.ttpf`. Normalization strips an optional `\\?\` extended-path prefix, identifies the root prefix (the game build root, a console virtual title drive such as `G:\`, or an empty relative prefix), collapses `.` segments, refuses `..` and paths outside the game root, and lowercases ASCII characters.

⚠ **Two safety invariants are mandatory for `files/` hooks.** First, paths already inside `mods/` or `.openrage/` MUST NOT be redirected, preventing infinite recursion and letting tools read mod files directly. Second, `CreateFileW` (or POSIX `open`/`openat`) MUST ONLY redirect read-only opens of existing files (no write, append, delete, or create flags), so save files, logs, and user preferences are never diverted into a mod folder. When rewriting a matched path, the loader preserves the caller's original root prefix and separator style (for example rewriting `G:\.\data\ttdb\ui\platform.ttpf` to `G:\mods\dualsense\files\data\ttdb\ui\platform.ttpf`) so emulator virtual drives and native filesystems resolve it identically.

## Status report (`oml-report.json`)

After indexing mods and installing runtime hooks (or on `openrage-loader check --json` / `--write-report`), a conformant loader writes `oml-report.json` atomically (`oml-report.json.tmp` renamed over `oml-report.json`) using schema `openrage-loader-report/1`:

```json
{
  "schema": "openrage-loader-report/1",
  "loader_version": "0.2.0",
  "target": {
    "title": "gta6",
    "platform": "xbox-series",
    "build": "1.0.2.1"
  },
  "game_dir": "K:\\Games\\gta6",
  "used_load_order_file": true,
  "totals": {
    "data": 28,
    "stream": 2,
    "files": 1,
    "archive_patches": 0
  },
  "hooks": [
    {
      "name": "packfile_io",
      "active": true,
      "detail": "vtable +0x62fd480 (Open/Read/Close, found by its measured offsets)"
    },
    {
      "name": "scaleform_url",
      "active": true,
      "detail": "vtable slot +0x62f3388 (found by its measured offsets)"
    },
    {
      "name": "dstorage_files",
      "active": true,
      "detail": "DStorageGetFactory (XCRDAPI.dll +0x6793fb8), OpenFile (+0x20) armed on factory creation"
    }
  ],
  "mods": [
    {
      "id": "dualsense-prompts",
      "name": "DualSense Prompts and Controller Diagram",
      "version": "1.2.0",
      "folder": "dualsense-prompts",
      "status": "active",
      "manifest_origin": "mod_json_v1",
      "counts": { "data": 0, "stream": 1, "files": 1, "archive_patches": 0 },
      "notes": []
    }
  ],
  "conflicts": [],
  "diagnostics": []
}
```

External launchers, emulators, crash reporters, and mod managers read `oml-report.json` to display active mods, highlight conflicts, and verify hook status without scraping free-form log text.

## Backwards compatibility

To ease migration from existing RAGE ecosystems without breaking existing mod packs, conformant loaders support three legacy layouts alongside `openrage-mod/1`:

- **OpenRage static GTA VI packages (`openrage-gta6-mod`).** A `mod.json` with `"format": "openrage-gta6-mod"` ([GTA_VI_Mods.md](../features/GTA_VI_Mods.md)) parses cleanly into `archive_patches` with `manifest_origin: "legacy_gta6_mod_json"`. If the folder also adds `data/`, `stream/`, or `files/`, runtime layers activate alongside the recorded static patches.
- **Lenny's Mod Loader (`install.xml`).** A folder containing `install.xml` parses `<Name>`, `<Author>`, `<Version>`, and `<FileReplacement>` blocks (`<GamePath>` and `<FilePath>`) with `manifest_origin: "legacy_lml_xml"`, while still mounting any standard `data/`, `stream/`, or `files/` directories present.
- **Zero-config folders.** A folder with no manifest file at all mounts `data/`, `stream/`, and `files/` directly with `manifest_origin: "implicit_folder"`.

## Security and sandboxing rules

Every implementation of `openrage-mod/1` MUST enforce these boundaries:

- **No path escape.** All `mounts.*`, `replacements[].source`, `replacements[].virtual`, and `archive_patches[].body` values MUST be relative paths containing no `..` segment, no leading slash, no Windows drive prefix, and no NUL byte. Any manifest violating this rule is rejected with status `invalid_manifest`.
- **No symlink traversal.** Directory walks over mod layers ignore symbolic links and bound nesting depth (`MAX_WALK_DEPTH` in `crates/tools/or-loader/src/core/vfs.rs`) so crafted archives cannot loop or read host files outside the mod folder.
- **Fail-safe hook degradation.** If a runtime hook cannot verify its target function prologue or IAT slot on a new game build, it refuses to patch that seam, records `active: false` in `oml-report.json`, and leaves the game untouched rather than crashing.
- **Graceful file fallback.** If a redirected file open fails at runtime (for example because a user deleted a mod file mid-session), the hook falls back to opening the original game file and logs the fallback.

## Conformance checklist and reference implementation

An external loader, emulator, or mod manager conforms to `openrage-mod/1` when it satisfies all items below:

- [ ] Discovers `mods/*` in case-insensitive deterministic order, skipping dot-prefixed folders and parking `.disabled` folders.
- [ ] Parses `mod.json` (`openrage-mod/1`), falls back to legacy `openrage-gta6-mod`, legacy `install.xml`, and implicit zero-config folders, and rejects path-traversal manifests without crashing other mods.
- [ ] Supports `mods/load_order.json` (`openrage-load-order/1`) with the exact enable/disable precedence and deterministic Kahn topological sort for `requires`, `load_after`, and `load_before`.
- [ ] Enforces mutual `conflicts` in topological order and cascades `requires` pruning after conflict deactivation.
- [ ] Normalizes `data/`, `stream/`, and `files/` paths according to the lookup rules, never redirects `mods/` or `.openrage/`, and never redirects write/create opens into `mods/`.
- [ ] Emits valid `openrage-loader-report/1` JSON (`oml-report.json`) listing every discovered mod, conflict, hook status, and diagnostic.

The reference Rust implementation lives in `crates/tools/or-loader/src/core/` (zero OS dependencies; builds natively on Windows, Linux, macOS, and `wasm32-unknown-unknown`). Any project can embed the `or-loader` library directly or validate a game directory from the command line with:

```text
openrage-loader check <game-dir> [--title <id>] [--platform <id>] [--build <ver>] [--json] [--write-report]
```

For the comparative analysis of RAGE mod loaders, cross-platform runtime architecture, and verified engine seams, see [Mod_Loader_Architecture.md](../direction/Mod_Loader_Architecture.md).
