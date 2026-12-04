# App storage

Each app has one key-value store of strings, which bundles use through `Storage` and
`AsyncStorage` ([host-apis.md](host-apis.md#storage)). This file is how the runner keeps
it: where it lives, how a launch decides whether changes reach the disk, the limits, the
file format, how a damaged file is repaired, what survives a crash, and the `[storage]`
lines the runner prints.

Three crates share the work:

- `dekto-storage` holds the limits, the file format, the store directory (`Store`) and the
  process-wide handle (`Storage`) that every session calls. It has no thread, clock, UI,
  engine or network dependency.
- `dekto-js` gives each session's JS the handle as `__dekto.storage`, a synchronous host
  member ([host.md](host.md#key-value-storage-host-interface-7)).
- `dekto-runner` decides at launch where the store is, owns the writer thread that puts
  changes on disk, and flushes the store at quit.

## Where it lives

The app id names the directory, never the bundle, so an update cannot reach another app's
data ([dev.md](dev.md), [packaging.md](packaging.md#what-it-runs)):

| Run                                                                                   | Directory                                                |
| ------------------------------------------------------------------------------------- | -------------------------------------------------------- |
| A packaged app, `dekto-runner <bundle.js> --app <id>`, a run with `--update-app <id>` | `$HOME/Library/Application Support/<app id>/storage`     |
| `dekto-runner --dev --app <id>`, as `dekto dev` starts it                             | `$HOME/Library/Application Support/<app id>/storage-dev` |
| No app id, or a `HOME` that is not set, empty, not UTF-8 or not absolute              | none: changes stay in memory                             |

## One store for the whole process

The store's data lives in one map in the runner's memory, under one lock, shared by every
session. A JS call takes the lock once, checks the whole call and applies all of it or none
of it, and returns; it never touches the disk and never waits for a thread that does. So a
call that returned has changed the store for every later call, in this session and in the
next one after a `dekto dev` reload or an update replacement. Each change is also recorded
for the writer, coalesced per key: a key's newest value or its removal, after a clear if
there was one.

A session that is being replaced has its interrupt raised before the next one starts, and
every storage call checks that interrupt again under the lock, so none of its calls can
apply after a call of the session that replaced it.

## Launch

The runner decides on the main thread before the window opens. A run of a bundle or a
packaged app decides after it has read the bundle and chosen an update package, so a run
that fails at either step never touches a store; `--dev` decides before the first load:

| Found                                      | Storage                                                                     |
| ------------------------------------------ | --------------------------------------------------------------------------- |
| No directory to name                       | in memory, empty; one line says why                                         |
| No store yet                               | persistent and empty; the writer creates the directory at the first change  |
| A store this process now holds the lock of | persistent, with the store's data; a repair the open made prints one line   |
| A store another instance holds             | in memory, starting from a read-only snapshot of its file; one line says so |
| A store a newer Dekto wrote                | in memory, empty; the file is left as it is; one line says so               |
| A directory that cannot be opened          | in memory, empty; one line names the error                                  |

In memory, every call works as on a persistent store and nothing throws; `persistent` is
`false`, and the changes last as long as the process. A store found absent at launch can
still turn out to be another instance's at the first write: when another instance holds
its lock by then, or has created its file meanwhile, the writer leaves the directory
untouched and the store goes on in memory from that moment, with one line. Writing there
would append to, or compact away, data this process never read.

An app that never writes creates nothing. Only a directory that exists is read at launch.

## Limits

These are Rust constants in `dekto-storage` (and the stop wait in `dekto-runner`); a test
reads this table and pins each value to its constant.

| Constant               | Value            | Bounds                                                                                   |
| ---------------------- | ---------------- | ---------------------------------------------------------------------------------------- |
| `MAX_KEY_BYTES`        | 1,024 bytes      | one key, UTF-8                                                                           |
| `MAX_STORE_BYTES`      | 8,388,608 bytes  | every live entry's key and value bytes plus `ENTRY_OVERHEAD_BYTES`                       |
| `ENTRY_OVERHEAD_BYTES` | 64 bytes         | the charge per entry on top of its strings, so empty values cannot pack in without bound |
| `MAX_ENTRIES`          | 65,536 entries   | live keys                                                                                |
| `MAX_CALL_BYTES`       | 8,388,608 bytes  | the keys and values one call carries or reads; a read of a whole full store fits         |
| `MAX_PENDING_BYTES`    | 16,777,216 bytes | changes waiting for the disk before they become one rewrite of the whole store           |
| `COMPACT_SLACK_BYTES`  | 1,048,576 bytes  | how far the file may grow past twice the live bytes before a write compacts it           |
| `MAX_FILE_BYTES`       | 33,554,432 bytes | the file read at open; above anything this code writes, so only damage reaches it        |
| `FORMAT`               | 1                | the file format this code writes and reads                                               |
| `STORAGE_STOP_WAIT`    | 1,000 ms         | how long a quit waits for the writer                                                     |

A call that would break a store limit is refused `storage_full` and changes nothing; a key
or call over its limit is refused `too_large`.

## The store directory

```
<dir>/lock       the advisory lock (flock), held by the one process that writes the store
<dir>/data       the store file: header, then frames
<dir>/data.tmp   a rewrite (compaction or repair) in progress; removed when the store opens
<dir>/data.bad   the last file a repair set aside; the next repair replaces it
```

The writer creates `<dir>` and any missing parent with mode 0700; the files are mode 0600.
Entries inside the directory are opened without following a symlink, and are untrusted
input: whatever they hold gives a reported line, never a panic or a refusal to start.

## File format

- Header: the 8 bytes `DEKTOKV\n`, then the format as a `u32`, little-endian: 1. 12 bytes.
- Then frames, each `u32` payload length, `u32` CRC32 of the payload (IEEE, the zlib
  checksum), and the payload: a `u8` of flags (bit 0: clear every key first; every other
  bit must be 0), a `u32` entry count, then per entry a `u8` kind (0 remove, 1 set), a
  `u32` key length and the key, and for a set a `u32` value length and the value. Every
  integer is little-endian; every string is UTF-8.
- A frame applies whole or not at all, and the limits are checked on the state after the
  whole frame. Each writer turn writes one frame, which holds whole calls, so a file never
  holds part of a `multiSet`.

Reading replays at most `MAX_FILE_BYTES` and stops at the first frame that is short, whose
length passes the end, whose CRC32 fails, that does not decode (an unknown flag bit or kind,
a length past the payload, invalid UTF-8, bytes after the last entry), that holds a key
over `MAX_KEY_BYTES`, or that would take the store past a limit. How the file ended:

| Ending           | When                                                                                                                                                                                                                          |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| clean            | every byte was the header or a whole valid frame                                                                                                                                                                              |
| unfinished write | the file is a prefix of the header (an empty file too); or the first bad frame's header or payload passes the end; or its CRC32 fails and it ends exactly at the end; or everything from the first bad frame on is zero bytes |
| damaged          | anything else: a foreign header, a CRC32 failure with bytes after the frame, a frame that does not decode or breaks a limit, or a file over `MAX_FILE_BYTES`                                                                  |
| newer            | the header names a format above 1; nothing after the header is read                                                                                                                                                           |

## Opening and repair

The process that takes the lock removes a leftover `data.tmp` and replays `data`. When the
file does not replay clean, or `data` is not a regular file (a symlink, which is never
followed, a directory, a FIFO), it repairs, and this is the only repair:

1. it writes what it could read (nothing, for a non-file) as a fresh compacted file to
   `data.tmp` and flushes it to storage;
2. it removes the previous `data.bad`;
3. it sets `data` aside as `data.bad`: a regular file by a second name (a hard link), so
   `data` keeps naming it until step 4; a non-file by a rename;
4. it renames `data.tmp` over `data` and flushes the directory to storage.

A crash at any step leaves a `data` that replays to what was readable. Nothing is
truncated in place, so damage is never dropped without a copy in `data.bad`, and the app
gets the newest state the file proves.

A process that finds the lock held reads the same way but repairs and writes nothing: the
file only grows by whole appends and changes only by an atomic rename, so it sees a whole
file plus at most an unfinished frame, which it ignores.

## Writing

The writer is a thread named `dekto-storage`, started at launch for a persistent store. It
waits until there are changes, takes them all in constant time and writes them outside the
lock:

- as one frame appended to `data`, followed by a plain `fsync`, which on macOS hands the
  bytes to the drive without emptying its cache;
- or, when the append would take the file past the header, twice the live bytes and
  `COMPACT_SLACK_BYTES`, before the first write, and after an append that failed and
  could not be cut back, as a compaction: the whole store as one clear frame written to
  `data.tmp`, flushed to storage (`F_FULLFSYNC`), renamed over `data`, and the directory
  flushed. A crash leaves the old file or the new one. No file the writer leaves passes
  12 bytes + 2 × `MAX_STORE_BYTES` + `COMPACT_SLACK_BYTES` (17 MiB), below `MAX_FILE_BYTES`.

When the changes waiting for the disk pass `MAX_PENDING_BYTES` (a disk that stalls while
JS changes ever new keys), they are dropped and the next write rewrites the whole store
instead.

A write that fails changes nothing on disk: a failed append is cut back to the file's
length before it. The writer keeps the changes, merged with the next ones, and writes them
when the next change wakes it, and at quit; it never retries by itself, so a failing disk
costs nothing while the app changes nothing. JS is not told: the map keeps serving, and
the runner prints one line when writing starts to fail and one when it works again. Kept
changes larger than `MAX_PENDING_BYTES` become a copy of the whole store, so they stay
bounded however long the disk fails.

At a clean quit, after the last session's JS thread has ended and the native modules have
stopped, the runner asks the writer to finish: it writes every change made so far, flushes
the file to storage (`F_FULLFSYNC`) and releases the lock. The runner waits at most
`STORAGE_STOP_WAIT`; a writer still inside a write then is left to end with the process,
and the file keeps what was written before. A `dekto dev` reload does nothing to storage.

## What survives

| Event                                             | What the next launch finds                                                                                    |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| A clean quit (menu Quit, window close, `quit`)    | every change, written and flushed within `STORAGE_STOP_WAIT`                                                  |
| A `dekto dev` reload, an update replacement       | nothing is lost: the map belongs to the process                                                               |
| A crash (`kill -9`, an abort)                     | every change the writer had appended; the writer's turn follows each change at once                           |
| A crash during an append, before its bytes land   | the state before it                                                                                           |
| A crash during an append, after its bytes landed  | the state after it                                                                                            |
| An append torn at any byte, or a zero-filled tail | the state before it, repaired as an unfinished write                                                          |
| A crash during a compaction                       | the old state before the rename, the new one after; a leftover `data.tmp` is removed                          |
| A crash during a repair                           | what was readable                                                                                             |
| Power loss                                        | a prefix of the frames: the drive's cache may hold the newest, since an append is not fully flushed           |
| A disk that is full or fails                      | every change written before the failure; the rest while the process runs, and after it if a later write works |

## `[storage]` lines

The runner prints these on stderr, one per cause, never to JS and never on stdout (the line
protocol under `--dev`; `dekto dev` passes the runner's stderr on as it is):

| When                                        | Line                                                                                                                            |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| No directory                                | `[storage] changes last only as long as this process: <why>`, where why is the missing app id or `HOME`'s problem               |
| Another instance holds the store            | `[storage] changes last only as long as this process: another instance of the app is using its storage`                         |
| Another instance created it after launch    | `[storage] changes last only as long as this process: another instance of the app created its storage after this one started`   |
| A newer Dekto wrote it                      | `[storage] changes last only as long as this process: its storage was written by a newer Dekto (format N) and is left as it is` |
| It cannot be opened                         | `[storage] changes last only as long as this process: its storage could not be opened: <error>`                                 |
| An unfinished write was repaired            | `[storage] an unfinished write was dropped (N keys kept); the file as found is data.bad`                                        |
| Damage was repaired                         | `[storage] the file was damaged (<what>); kept what was readable (N keys); the file as found is data.bad`                       |
| `data` was not a regular file               | `[storage] data was not a regular file; started empty; what was found is data.bad`                                              |
| A write failed                              | `[storage] could not write: <error>; the changes are kept and written with the next ones`                                       |
| A write works again                         | `[storage] the changes a failed write kept are written now`                                                                     |
| The last write at quit failed               | `[storage] could not write the last changes before quitting: <error>`                                                           |
| The flush at quit failed                    | `[storage] could not flush the store before quitting: <error>`                                                                  |
| The writer did not end within the stop wait | `[storage] the last changes were not written within 1000 ms of quitting; the file keeps what was written before`                |

## Startup cost

Measured once in release on an Apple M4 Pro (APFS, warm cache): opening a compacted store
of 4,899 keys of 1,000-byte values (4,987,207 bytes) took 13.0 ms; the same live data in a
10,038,076-byte file of 4,900 frames, about the longest file the writer leaves before it
compacts, took 21.1 ms. Each includes the lock, the read, the CRC32 and replay. One sample
each; not a benchmark.
