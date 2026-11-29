# Installs the OpenRage mod loader for GTA VI under victory.
#
# A victory build loads the loader by itself once it has a mods folder
# (https://github.com/trustno1-coder/VIctory-NVIDIA/pull/1892). Until your victory has it, this
# script adds it to your own clone, rebuilds victory, and copies the loader in.
#
#   powershell -ExecutionPolicy Bypass -File install-gta6-mod-loader.ps1 -Victory C:\path\to\VIctory-NVIDIA
#
# -Victory  your victory clone (the folder holding Cargo.toml and apps\victory)
# -Dll      or_loader.dll, by default the one beside this script
# -NoBuild  patch and copy only; rebuild victory yourself
param(
    [Parameter(Mandatory)][string]$Victory,
    [string]$Dll = (Join-Path $PSScriptRoot 'or_loader.dll'),
    [switch]$NoBuild
)
# The change of pull request 1892, as a patch.
$PATCH = @'
diff --git a/apps/victory/src/main.rs b/apps/victory/src/main.rs
index e26c347..b7f9b70 100644
--- a/apps/victory/src/main.rs
+++ b/apps/victory/src/main.rs
@@ -446,6 +446,8 @@ fn main() -> Result<()> {
             victory_core::logging::init("info");
             // F1's MFG UNLOCKER: the mod, before the layer makes its device or loads Streamline.
             play::load_mfg();
+            // Other mods, each in its own place: after MFG's slot, before the title runs.
+            play::load_mods();
             let console = if ready.series_s { Console::SeriesS } else { Console::SeriesX };
             run::run(&ready.exe, Unimplemented::Trap, false, true, console)
         });
@@ -544,6 +546,9 @@ fn main() -> Result<()> {
             title_args,
         } => {
             victory_hle::runtime::set_title_args(title_args);
+            // The mods folder is every path's, not only play's: a script that runs the
+            // title directly loads the same DLLs.
+            play::load_mods();
             run::run(&exe, unimplemented, strict, execute, console)
         }
         #[cfg(all(windows, feature = "diagnostics"))]
diff --git a/apps/victory/src/play.rs b/apps/victory/src/play.rs
index 40c7e66..ef4dbf4 100644
--- a/apps/victory/src/play.rs
+++ b/apps/victory/src/play.rs
@@ -693,6 +693,31 @@ pub(crate) fn load_mfg() {
     }
 }
 
+/// Loads every mod DLL of `%LOCALAPPDATA%\victory\mods`, by name, after MFG Unlocker's own
+/// slot: mods that are not it, in their own place, each named in the log. A DLL that does not
+/// load says so and costs the run nothing.
+pub(crate) fn load_mods() {
+    let Some(dir) = home().ok().map(|h| h.join("mods")) else {
+        return;
+    };
+    let Ok(listed) = std::fs::read_dir(&dir) else {
+        return;
+    };
+    let mut dlls: Vec<PathBuf> = listed
+        .flatten()
+        .map(|entry| entry.path())
+        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")))
+        .collect();
+    dlls.sort();
+    for dll in dlls {
+        let name = dll.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
+        match victory_hle::streamline::load_mod(&format!("mod {name} (victory\\mods)"), &dll) {
+            Ok(()) => println!("Mod {name} loaded ({}).", dll.display()),
+            Err(code) => println!("Mod {name} did not load (Windows error {code}): running without it."),
+        }
+    }
+}
+
 /// `D3D12` beside this program: where Windows looks for Microsoft's newer
 /// Direct3D 12 runtime (main.rs's `D3D12SDKPath`).
 fn d3d12_dir() -> Result<PathBuf> {
'@
$ErrorActionPreference = 'Stop'
$play = Join-Path $Victory 'apps\victory\src\play.rs'
if (-not (Test-Path $play)) { Write-Host "Not a victory clone: $play is not there."; exit 1 }
if (-not (Test-Path $Dll)) { Write-Host "or_loader.dll not found at $Dll. Name it with -Dll."; exit 1 }
if (Get-Process victory -ErrorAction SilentlyContinue) { Write-Host 'The game is running. Close it and run this again.'; exit 1 }

if (Select-String -Path $play -Pattern 'fn load_mods' -Quiet) {
    Write-Host 'This victory already has a mods folder: nothing to patch.'
} else {
    $patch = Join-Path ([IO.Path]::GetTempPath()) 'openrage-victory-mods-folder.patch'
    [IO.File]::WriteAllText($patch, $PATCH.Replace("`r`n", "`n"))
    git -C $Victory apply --3way --whitespace=nowarn $patch
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'The patch does not fit this victory. Nothing was changed that git cannot show you (git -C <clone> status).'
        Write-Host 'Without it: start the game, then run openrage-loader.exe.'
        exit 1
    }
    Write-Host 'Added the mods folder to victory (apps\victory\src\play.rs and main.rs).'
    if (-not $NoBuild) {
        Write-Host 'Rebuilding victory: this takes a few minutes the first time.'
        Push-Location $Victory
        try { cargo build --release -p victory } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { Write-Host 'victory did not build. Undo the patch with: git checkout -- apps/victory/src'; exit 1 }
    }
}

$mods = Join-Path $env:LOCALAPPDATA 'victory\mods'
New-Item -ItemType Directory -Force $mods | Out-Null
Copy-Item $Dll (Join-Path $mods 'or_loader.dll') -Force
Write-Host "Loader installed: $mods\or_loader.dll"
Write-Host 'Put mods in <game folder>\mods\<mod name>\data\<device>\<path> and start the game.'
Write-Host "What it found and served is in $mods\oml.log."