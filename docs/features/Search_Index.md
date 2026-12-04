# Search index

How OpenRage keeps a search index of an install on disk, what it holds, how it is built and
updated, and how the Search panel and `openrage-cli` ask it.

## What it is

The index is one file per install, `search_index/<hash of the install path>.idx` in the
configuration folder, written by an own inverted index: no full-text engine is in the lock, and
the index needs only a token dictionary searched by substring, delta-coded postings and deflated
texts. The engine is `crates/title/or-title/src/install/search_index/mod.rs`, the app's glue
`src/state/search_index.rs`, the panel `src/ui/panels/search.rs` and the command line
`crates/tools/or-cli/src/search_index.rs`.

It holds, for every file of the install, loose or inside an archive at any depth:

| Kind | What is indexed | Text a hit's offsets point into |
|---|---|---|
| names | the entry's path inside its archive, or below the root when loose | the path |
| hashes | the 32-bit name hash of the leaf and of its stem; the 64-bit hash a GTA VI `hash_` name states and a GTA VI entry's own path hashed; each `.gxt2` and GTA VI text key; each `.nametable` name | the line of the key or name; nothing for an entry |
| text | `.xml`, `.meta`, `.txt`, `.ini`, `.dat`, `.ide`, `.ipl`, `.cfg`, `.csv`, `.json`, `.lua`, `.log` with no zero byte in their first 8 KiB, and `.nametable` a name a line | the file's own text |
| game-text | GTA V `.gxt2` and clear GTA VI text tables, a line per key: `0x` and its eight hex digits, a tab, the text | that rendering |
| metadata | only when built with the metadata option: PSO and RBF files (`.ymt`, `.ymf`, `.pso`, `.rbf`, and binary `.meta`, `.xml`, `.dat`) written as XML by `or_io::meta::canonical::export` | the XML |

A game text's language is the innermost archive's name up to its first `_` or `.`, without a
trailing `dlc`, so archives named `xx_text.rpf` and `xxdlc.rpf` both read as `xx`. A GTA VI
language archive with no recovered name has no language.

## Building and updating

A build is one walk of the install through `or_title::install::crawl`, which opens each archive
once; the walk reads only the files the table above names, and each text is deflated into the
index file as it is found, so no text is held after its record is written. The postings are held
in memory, delta-coded, until the build ends. The file is written beside the index and moved over
it once finished, so a stopped or failed build leaves the last index as it was.

An update keys each file on disk below the root (a loose file or a top-level archive) by its path,
size and modification time. A file whose three match the last index has its records, texts and
hashes copied from the old index without being opened; any other is walked again. A build with
the other metadata choice than the index holds is a whole build.

⚠ The progress a build reports counts files on disk, not entries: one large archive is one step
and can hold the bar still for a long time.

A GTA VI install is opened with the keys and names of its own build, as the file index opens it;
a text table stored ciphered is named but not read, and the build's summary counts those.

## Asking it

A query is split into tokens (runs of letters, digits and `_`, lower-cased). A token of three
characters or more finds every indexed token that contains it; a two-character one finds those
that start with it; one character is not looked up. A record must hold every token; then its text
is searched for the whole query, ASCII case folded, and the byte offsets of the matches (at most
64) and a snippet of the first line are returned. A record whose text holds no whole match
returns each token's matches instead.

A query that spells a hash also finds what hashes to it: `0x` and hex digits, eight or sixteen
hex digits (with or without `hash_`), an unsigned decimal, or a signed 32-bit decimal read as its
unsigned hash. Hash hits come first.

## The Search panel

The panel's **Index** mode, beside **Scan** (the content search that reads the install each
time and stays the fallback where no index exists), shows whether the active install is indexed,
when (UTC) and the file's size, with **Build**, **Update**, **Stop** and the **Metadata as XML**
choice. The query box takes words or a hash; the kind boxes and the language box filter the
hits, and none ticked asks for every kind. A double click or **Open** goes to the entry as a
scan's hit does; **Reveal in tree** selects it in Files. The index loads, builds and answers on
worker threads, and a build is listed in the job list, where Cancel stops it.

## The command line

```text
openrage-cli index build|update|status --install DIR [--metadata] [--keys FILE] [--json]
openrage-cli search --index QUERY --install DIR [--kind KINDS] [--lang LANG] [--limit N] [--json]
```

`--kind` takes `names`, `hashes`, `text`, `game-text` and `metadata`, comma-separated. `--json`
prints each hit with its `archive` (the file on disk), `container`, `path`, `kind`, `lang`,
`offsets`, `hash` and `snippet`.

## What is not done or not checked

- No build has been run against a retail install, so the time, the index size and the memory
  of a whole GTA V Enhanced or GTA VI build are not measured. The suite
  `an_index_finds_text_names_game_text_and_hashes_and_an_update_carries_them_unopened` builds,
  asks and updates an index over a hand-built install.
- GTA VI text tables are found by the kind their row states; reading them through the archive has
  not been run on a real build. Headerless GTA VI metadata and RSC7 resources (`.ymap`, `.ytyp`)
  are not written as XML.
- Offsets are byte offsets into the text listed above; a file that is not valid UTF-8 is indexed
  as its lossy UTF-8 reading, so its offsets are into that reading.
- Matching folds ASCII case only, so an accented capital does not match its small letter.
- An index is per install path: the same install under another path is indexed again.
