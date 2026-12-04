# GTA VI mods

How a GTA VI static mod package is made, checked, installed into an install, put in another order and taken out again, what an install that is stopped half way leaves and how the next run repairs it, and what is refused. For the unified runtime and static OpenRage Mod Standard (`openrage-mod/1`), which natively recognizes `openrage-gta6-mod` manifests alongside runtime `data/`, `stream/`, and `files/` layers, see [Mod_Standard.md](../reference/Mod_Standard.md).

The code is `crates/domain/or-project/src/gta6_mod.rs`; the `gta6 mod` verbs are `crates/tools/or-cli/src/gta6/package.rs`, and the app's part is the Mods panel (`src/ui/panels/mods_gta6.rs`, `src/state/gta6/modding/mod_package/mod.rs`, `src/state/gta6/modding/mod_package_install/mod.rs`). What this page says an install does was watched on 2026-11-29 in a rehearsal over copies of a build's archives in a scratch folder, described [at its end](#how-this-was-checked).

⚠ **Every archive an install puts in place is a patched copy**, and nothing else. Its bodies are changed chunk by chunk and every header, table and names span of every archive in it, nested ones included, stays byte-identical to the original's, so the signature the game checks over the table still matches, and no check read in the game's code rejects one. OpenRage has made no run of the game with a patched copy, so whether the game loads one is not known, and every verb and the app's question say so. A body that does not fit its row is refused rather than written into a rebuilt archive, because the game refuses a rebuilt archive: only its maker can sign the table. [GTA_VI_Builds.md](GTA_VI_Builds.md#a-patched-copy) says what a patched copy is and what was checked of it.

## What a package is

A package is a folder holding a `mod.json` and the new body of each row it changes. A body is the row's whole inflated body, the bytes `rpf9 extract` writes for it, changed where the mod changes it and the same length as the row states.

```
my-mod/
  mod.json
  bodies/
    a.meta
    b.bin
```

```json
{
  "format": "openrage-gta6-mod",
  "name": "my-mod",
  "version": "1.0",
  "author": "someone",
  "about": "what it changes",
  "files": [
    { "archive": "example.rpf", "row": ["data/example.meta"], "body": "bodies/a.meta" },
    { "archive": "example.rpf", "row": ["data/nested", "hash_0123456789abcdef"], "body": "bodies/b.bin" }
  ]
}
```

- **`format`** is always `openrage-gta6-mod`, and a manifest without it is not a package.
- **`archive`** is the top archive, by its path under the install with forward slashes. A path that leaves the install, uses a backslash or points into the install's `.openrage` folder is refused.
- **`row`** names the row one part per nesting level: the nested archive's row, then the row inside it. Each part is a path the hash of which is the row's name, or `hash_` and the row's name hash in hex as the tree shows it, which matches whatever name the tree shows; the case of a name does not matter.
- **`body`** is the file of the package that holds the new body, by its path under the package folder.
- `name` is required and names the package in the order; `version`, `author` and `about` are shown and are otherwise free. A row listed twice in one package is refused.

## Making a package

**From the command line.** Extract each row with `rpf9 extract`, change its bytes without changing its length, put each body in the folder and write the `mod.json` by hand. Then `gta6 mod pack <folder>` reads the package back and checks it, writing nothing: it lists each row with its archive and body, and says how many rows and archives the package changes. Whether each body fits its row is not known until it is planned against an install by `gta6 mod install --dry-run`. `gta6 mod pack --from-export` writes a package from an edited `rpf9 export` folder instead ([GTA_VI_Builds.md](GTA_VI_Builds.md#commands)); the rehearsal did not use it.

**From the app.** Edit rows in an open GTA VI archive and save each into its tree, then press **Make a package from the edits…** in the Mods panel. It asks for the package's name, version, author and about, and a folder, and writes every row saved into an open archive's tree as a body under `bodies/` with the manifest, as a job the list shows and stops. It names each row by its hash, so the package matches the row whatever name the tree shows it by. Nothing in the game folder is written, and a folder in the game folder is refused. A row added to an archive, or moved in from another, cannot be packaged, because a patched copy changes only the rows an archive holds; the panel says which rows were left out and why.

## Checking conflicts

`gta6 mod conflicts <folder>...` lists every row two or more of the packages change, with the packages that change it in the order given and the one that wins: the last. It writes nothing. The Mods panel shows the same list under the packages, as the rows two packages change and which wins.

## Installing, with a dry run first

```
openrage-cli gta6 mod install <install> --exe <game executable> <folder>... --dry-run
openrage-cli gta6 mod install <install> --exe <game executable> <folder>...
```

The install takes the whole ordered list of packages, the last winning a row two change, and brings the install to exactly that list: it is not a step on top of what was installed before. `--dry-run` does every check of a real install and plans every body against its row, then writes nothing; it says which archives would be patched or restored and that every row fits. The keys come from `--exe` or `--keys` as for every `rpf9` verb ([GTA_VI_Modding.md](../guides/GTA_VI_Modding.md#give-openrage-your-executables-keys)). A line on standard error each tenth of the way shows how far it is.

In the app, **Add a package folder…** adds a package to the list of the active install, the arrows move it earlier (it wins less) or later (it wins more), and the list is kept per install in `gta6_mod_packages.json` under the configuration folder, never in the game folder. **Install the list…** asks one question before anything is moved: it names the install, the packages in order, the archives replaced and those put back, how many rows two packages change, where the originals are kept, that each archive replaced is a patched copy, and that no run of the game was made. Only **Install** moves anything, as a job.

## What happens to the game folder

An install changes the game folder in this order, and nothing is moved until every copy it puts in place is written and proven.

1. **Checks.** It refuses while a journal of an earlier run is there, while the state file does not read, while the folder of kept originals holds a file the state does not list, and while any archive it changed before is not the one it recorded: the archive in place and its kept original must each have the size and the header and table digest the state recorded. A file named `<archive>.openrage-new`, `<archive>.openrage-new.partial` or `<archive>.openrage-old` beside an archive it is about to write refuses it too.
2. **Planning.** Each body is read and planned against its row, chunk by chunk: each chunk is compressed again until it fits in the bytes the row stores it in. A body that does not fit refuses the install here, naming the package, the archive, the row and the bytes over.
3. **Writing.** For each archive to change, a new copy is written beside it as `<archive>.openrage-new.partial` from its original (from the kept original when the archive was changed before, so changes never stack), renamed to `<archive>.openrage-new`, and proven by the rule `rpf9 verify-patch` applies: the same length, every table span byte-identical, every differing byte inside a row put in place, and each such row reading back through its table as the body put in it.
4. **The journal.** Every move about to be made, and the state to go back to, is written to `.openrage/journal.json` and synced.
5. **The moves.** The archive in place goes to `.openrage/originals/<archive>` the first time it is changed, or aside to `<archive>.openrage-old` when an earlier patched copy is replaced; then the new copy is renamed into place. An archive no package changes any more has its copy moved aside and its kept original moved back.
6. **The state.** `.openrage/mods.json` records the order and, for each archive, its original's size and table digest, a digest of the rows and bodies applied, and where those rows lie in the copy. Then the journal is removed, the copies moved aside are deleted, and empty folders under `.openrage` are removed.

The kept original is the archive as it was, moved and not copied: in the rehearsal its SHA-256 was the start's. An archive whose rows and bodies are already the ones in place, and whose copy in place is still that copy, is left alone and reported unchanged.

## Ordering

Reordering is installing the list again in the new order. In the rehearsal, two packages each changed a row of their own and shared one: installed in one order the shared row read back as the later package's body, and installed in the other order as the other's, read back with `rpf9 extract` both times. The archive only one of them touched was reported unchanged by the reorder and not written again.

Installing a shorter list takes out what is no longer in it. With only one of the two packages, the archive the other alone had changed was reported restored, and its SHA-256 was its original's; the other archive was unchanged, since the package alone wins the shared row as it did last in the order before.

## Listing and uninstalling

`gta6 mod list <install>` prints the packages installed, in their order, and the archives they changed; it refuses by name while a journal is there. `gta6 mod uninstall <install>`, or **Take every package out…** in the app after its own question, moves every kept original back into place and removes the state. It makes the same checks as an install first, so it refuses an archive that is no longer the one recorded. In the rehearsal, after installing in both orders and with one package, the uninstall left every archive with the SHA-256 it had before the first install and no `.openrage` folder.

## An install that is stopped half way

A run that dies before the journal is written has moved nothing, and a run that dies after it is put back by the next run: `gta6 mod install` and `gta6 mod uninstall` each read a journal first and undo its moves, last first, a move counted as made only where its target is there and its source is not, so an undo never writes over a file. Then they write back the state the journal holds, remove the new copies it moved, and carry on with what they were asked. The unit test `a_run_that_died_at_any_move_is_put_back_by_the_next` dies after each move of an install and requires the next run to put the original back.

In the rehearsal the process was killed by its process id, at many delays and on the progress line that ends the proof, while it installed over a clean folder, installed a package over another and uninstalled. What each kill left, and what the next run did:

| The kill came | The folder held | `gta6 mod list` | The next run |
|---|---|---|---|
| while bodies were planned | nothing new | no mod installed | installed |
| while the new copy was written | `<archive>.openrage-new.partial` beside the archive | no mod installed | refused it as left by an install that did not end, until it was removed by hand; an install or uninstall now removes it first |
| while the new copy was proven, or the journal written | `<archive>.openrage-new`, sometimes `.openrage/journal.json.partial` | no mod installed, or the earlier list | refused it the same way, and an install of the list already in place reported unchanged and left it there; an install or uninstall now removes it first |
| after the journal, before a move | the journal, every archive as it was | refused, naming the journal | undid the run and went on |
| after both moves, while the state was written | the journal, the copy in place, the original kept, an empty `.openrage/mods.json.partial` | refused, naming the journal | undid the run, the original back in place, and went on; the copy it then wrote was proven again by `rpf9 verify-patch` |
| after the journal was removed | the finished run, at most an empty `.openrage/originals` folder | the new list | as for any install |

After every kill and the next run, uninstalling left the archive with the SHA-256 it had at the start. No kill came between the two renames of one archive, a window as long as one rename; the unit test covers it.

A run killed while it writes or proves its new copy, before the journal, leaves a file the size of the whole archive beside it in the game folder. Nothing moves a copy into place before a journal names it, so once no journal is left, `gta6 mod install` and `gta6 mod uninstall` remove every new, partial or moved-aside copy under the install before they go on; the unit test `a_copy_left_with_no_journal_is_removed_by_the_next_uninstall` checks it. These two rows of the table were rehearsed before that removal was written, and it has not been rehearsed since. A dry run still refuses, naming the file, and `gta6 mod list` does not name it.

## What is refused, and why

Every refusal moves nothing, and says so.

| Refused | Why |
|---|---|
| A body longer or shorter than its row | A patched copy keeps every length; the message gives the two lengths, and the bytes over for a longer body |
| A body that does not compress into the bytes its row stores it in | Only a rebuilt archive could hold it, and the game refuses one; the message names the package, the archive, the row and the bytes the best compression still runs over |
| A row the archive does not hold, or a part of a row that is a row and not a nested archive | A patched copy changes the rows an archive holds and adds none |
| An archive changed since the install, by its size or its table, as a game update changes them | The kept original is not the original of what is there now; the message says where it is kept |
| A file the installer names its copies by, beside an archive a dry run is to write | It is left by a run that did not end, and only an install or an uninstall removes it |
| A journal of a run that did not end, for `gta6 mod list` | Only an install or an uninstall puts its moves back |
| A kept original the state does not list, or a state that does not read | The folder is not one this installer left |
| Two packages of one name, a package with no row, a row listed twice, a path outside the install or the package | The order names each package once, and a package names only what it holds |

⚠ After a game update changes an archive a package was installed into, `gta6 mod install` and `gta6 mod uninstall` both refuse, and no verb drops that archive from the state: the game's new archive is in place and the old original is still kept under `.openrage/originals`, so the way out is to remove the `.openrage` folder by hand once nothing in it is wanted.

## How this was checked

On 2026-11-29, with the CLI built from this tree, two small top archives of an Xbox Series build were copied into a scratch folder that stood for the install, and their SHA-256 recorded; the game folder itself was only read. Two packages were written by hand, each changing a row of its own and both changing one row, one of them a row of a nested archive. The rehearsal ran `gta6 mod pack` on each, `gta6 mod conflicts`, `gta6 mod install --dry-run`, the install in one order, `gta6 mod list`, `rpf9 verify-patch` of each archive in place against its kept original, the install in the other order with the shared row read back, the install of one package alone and `gta6 mod uninstall`, then compared every SHA-256 with the start. Packages whose body was of random bytes, longer than its row and shorter than it were refused before anything was written. An archive swapped in place, as a game update would, was refused by both install and uninstall. The kills of the section above were made on a copy of a top archive of a few hundred megabytes. Every copy was deleted once checked.
