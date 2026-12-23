# Storage detail: plan

What every byte on the disk is, measured in the background while the app stays
fast. Read-only: nothing in this view deletes; removal still goes through cards.

"Load" here means how much space applications and macOS take, not CPU or memory.

## Design

1. **Instant top level** (< 100 ms) from APFS (`diskutil apfs list -plist`):
   macOS (System volume), OS support (Preboot, Recovery, Update, VM), and the
   Data volume. On this Mac: macOS 18.4 GB, Preboot 21.8 GB, Recovery 3.0 GB,
   Data 195 GB.
2. **Categories like System Settings → Storage**, measured step by step:
   Applications (per app bundle), Developer, Documents, iCloud Drive, Mail,
   Messages, Photos, Music, Trash, Other Users, macOS (System volume), and
   System Data. Two deliberate differences from Settings: Developer also
   counts toolchains and project folders (`~/dev`, Homebrew, `~/.cargo`,
   `~/.ollama`), and System Data is broken down instead of being one opaque
   number: `~/Library` per app, `/Library`, `/private/var`, Preboot,
   Recovery, VM, and **Unattributed** = Data in use minus everything measured
   (snapshots, purgeable space, folders macOS won't let Alpheus read).
3. **Engine**: a Rust walker on its own thread at macOS background QoS, so CPU
   and disk I/O are throttled and the reclaim scan keeps its speed. It counts
   allocated blocks, follows no symlinks, counts each hard link once, and stays
   on one volume. Breadth-first: categories, then their children, then deeper.
   It emits a throttled event (at most ~5 per second) with the updated tree.
   One walk at a time; cancellable.
4. **Preview**: the last breakdown is cached in app data and shown at launch
   ("as of 14:02"), then updated live by the new walk. Each row shows its size
   counting up while it's being measured.
5. **UI**: a "Storage detail" section below the overview. A row per category
   with a bar; click to drill in (breadcrumb) while the walk continues; the
   rest of the app stays usable. Rows that match a reclaim card link to it.
6. **Live updates**: the top level (APFS volumes, free space) refreshes with
   the existing 60 s tray tick. A full walk reruns when the window comes to
   the front and the last one is over 15 min old, or on Rescan.
7. **Honest gaps**: folders macOS blocks are counted and shown ("12 folders
   unreadable: grant Full Disk Access"), never silently left out.

## Checklist

One item per step, test first. Stop and ask at each gate.

### Before: finish the open work
- [x] Offload verified on the NAS; local copies removed (with approval).
      WorkSpaces and UniFi (root-owned) removed by Franco with his admin password
- [x] Tests pass for the four new cards (Fusion, Codex, diagnostics, Ollama); commit

### Phase A: engine (Rust, no UI)
- [x] A1 APFS volume reader: parse `diskutil apfs list -plist` into OS / Data
- [x] A2 Walker: allocated size, hard-link dedup, no symlinks, one volume,
      unreadable count, cancel flag
- [x] A3 Progressive tree: breadth-first scheduler, throttled snapshots;
      totals only grow; final total matches `du` within 1%
- [x] A4 Category map, as in System Settings → Storage (design item 2)
- [x] A5 Background QoS (utility class, see Gate A), Tauri commands and events (start, cancel, cached),
      cache file
- [x] **Gate A** (2026-10-15, load average ~8 from other sessions): reclaim scan
      alone 18.7 s median (18.7 / 19.0 / 13.4), during a whole-disk walk 13.8 s
      (14.0 / 13.8 / 13.3): no measurable slowdown. Whole-disk walk at utility QoS
      41 s (35.5 s at default), 1.77M files, 195 unreadable folders. Nothing runs
      after a walk ends: its threads are joined. Rerun: `cargo test --release
      --test session_test gate_a -- --ignored --nocapture`

### Phase B: UI
- [x] B1 `useBreakdown` hook: events into state, never blocks other views
- [x] B2 Storage detail section: category rows, live sizes, measuring state
- [x] B3 Drill-down with breadcrumb while the walk continues. The tree keeps
      3 levels below each walked folder (keeping every folder would hold
      hundreds of thousands of rows in memory); drilling past that walks
      just that folder again, into a staging subtree swapped in when done,
      so the totals above it never shrink
- [x] B4 Links to reclaim cards; Full Disk Access notice
- [x] B5 Refresh on focus; top level on the 60 s tick (only while the window is
      visible); a fresh walk after a reclaim that freed space. Done early, at Franco's
      request (2026-10-15): the walk starts at app launch from the backend,
      before the window loads, and the window picks it up when it opens
- [x] **Gate B** (2026-10-15): release build, two launches, screenshots.
      Window in 1.0-1.6 s; storage detail shows under the reclaim scan's spinner;
      finished view with reclaimable links on System Data (15 GB) and Developer
      (14 GB); 80-100 MB of memory. Whole-disk walk took 291 s and 331 s, but the
      load average was ~170 (seven rustc builds from another session); App Nap
      was ruled out (no change with it off). Under Gate A's normal load: 41 s.
      Found: while measuring, rows restart near zero and System Data carries all
      unmeasured space (193 GB): fixed by the snapshot-first items below.
      Not exercised by hand: clicking into rows (no UI automation here).

### Phase S: snapshot first (Franco, 2026-10-15)
Alpheus opens on the last known state, however old, and corrects it in the
background. Proposed; waiting for Franco's go-ahead on the format.
- [x] S1 One snapshot file with the last reclaim cards and the storage detail
      (3 levels), written after every finished scan and walk; read first at launch
- [x] S2 While refreshing, each row keeps its snapshot value until the live walk
      has measured it, then corrects in place; unmeasured space never shows as
      System Data
- [x] S3 Snapshot cards show at once but act only after the fresh scan (the
      backend already refuses ids the last live scan didn't produce)
- [x] **Gate S** (2026-10-15): release build launched from the snapshot. Window in
      0.7-1.5 s; by 2.1-2.6 s it shows the kept cards ("Last scan … · refreshing ·
      actions unlock when it finishes") and every storage row at its kept size,
      marked updating; the end state shows live cards and "Measured …". The
      snapshot file is 20-85 KB. Found and fixed on the way: breakdown_locate ran
      on the main thread and stalled the window under heavy load (66c9873); every
      walk payload re-rendered the whole app and could build a backlog (8fb4149).
      Late screenshots of a window behind others show its last painted frame:
      bring it to the front before judging it.

### Phase C: release (only when asked)
- [x] Version bump to **0.9.1** (Franco, 2026-10-15), universal DMG, release
- [ ] Version bump to **0.9.2** (Franco, 2026-12-22: "Yes" to the packages, the push and this release): F1 and F2.

### Fixes reported by Franco
- [x] F1 Simulator runtimes: size the image, not its mount (Franco, 2026-10-24: "add it to
      alpheus's checklist").
      - **The bug:** `simulators::runtime_volumes` runs `du` on
        `/Library/Developer/CoreSimulator/Volumes/<runtime>`. That path is a read-only, sealed APFS
        volume mounted from a disk image (`/dev/disk5s1`, 17 GiB), so the card counts the image's
        contents: 16.5 GB for iOS 27.0 (24A434).
      - **The space actually taken** is the image file: 8.1 GB, at
        `/System/Library/AssetsV2/com_apple_MobileAsset_iOSSimulatorRuntime/<hash>.asset/AssetData/Restore/*.dmg`.
        `xcrun simctl runtime list -j` gives it as `sizeBytes` (8067000161), with `path`,
        `mountPath`, `kind`, `deletable` and the runtime's id.
      - **The card's advice "delete the listed path with sudo" fails,** because the mount can't be
        written.
      - **Fix, test first,** with a fixture of that JSON:
        - Size disk-image runtimes from `sizeBytes`, and skip their mount points in the `du`.
        - Keep `du` for real bundle folders under `Profiles/Runtimes`.
        - Offer `xcrun simctl runtime delete <id>` (or Xcode → Settings → Components), and drop
          the sudo advice.
        - Say when a runtime has a verified copy in the NAS's `Offload/simulators/`.
      - **Done 2026-12-22** (`simulators.rs`, 10 tests in `tests/simulator_runtimes_test.rs`): images are sized from
        `sizeBytes`, mounts are never measured, real bundle folders still use `du`. The card shows
        `xcrun simctl runtime delete <id>` (one per line when there are several, none for a runtime macOS marks as
        not deletable) and stays information only: Alpheus runs nothing. Without Xcode the images are found under
        `/System/Library/AssetsV2`. A copy counts as checked when `<volume>/Offload/simulators/<OS>-<version>-<build>`
        has `SHA256SUMS`, is not `.partial`, and its `.dmg` is on that list with the same size; a share that does
        not answer in 3 s is given up on. Tried against the real iOS 27.0 copy: found in 10 ms.
      - **Also fixed:** runtimes were never shown when no simulator device was left.
      - **Not checked yet:** the card in the running app with a runtime installed (none is on this Mac).
- [x] F2 Space Alpheus never saw (Franco, 2026-12-13: "why alpheus do not see those??? its really important to
      send all this info to the alpheus session to fix that"). The Mac had 0.4 GB free and could not install the
      macOS 27.3 update (about 15 to 20 GB needed). Alpheus 0.9.1 showed 1.6 GB reclaimable; a manual `du -sxk`
      pass by an HQ session the same evening found about 45 GB it never showed. Measured 2026-12-13:
      - **27.8 GB, Chrome's leftover copies of itself.** `$(getconf DARWIN_USER_TEMP_DIR)/../X/com.google.Chrome.code_sign_clone`
        held 19 `code_sign_clone.XXXXXX` folders of 1.47 GB each (Dec 4 to Dec 10). Chrome copies its app there
        on each launch and leaves the copy behind after a crash or an update. Safe to delete only while Chrome is
        not running (`pgrep -x "Google Chrome"`). Other Chromium browsers do the same (Comet is installed): match
        `X/*code_sign_clone*`. Nothing in `src-tauri/src` reads `/private/var/folders`; this user's folder there
        was 30.2 GB (`X` 27.8, `C` 1.6, `T` 0.8).
      - **12 GB, a VM disk.** `~/Library/Application Support/AgentHarness/vm` (Dictator.app,
        `org.telegram.agent-harness`): `disk.raw` and `base.raw`, sparse files of 16 GiB each. Franco had it
        deleted; `df` went from 0.4 to 9.6 GiB, so it freed about 9.2 GB, not 12: `disk.raw` is an APFS clone of
        `base.raw` and `du` counts their shared blocks twice. Only Claude's `vm_bundles` has a card
        (scan.rs:800). Wanted: a VM-image card under "needs a decision" (`*.raw`, `*.img`, `*.qcow2`, `*.vmdk`,
        `*.sparsebundle`, Virtualization.framework folders holding `efi-variables` or `machine-identifier`),
        sized as "up to N GB" when clones may share space, and History recording what `df` really gained.
      - **8.0 GB, `~/.cache`, skipped on macOS.** scan.rs:707 reads it only when `~/Library/Caches` is missing,
        that is on Linux, and `find_artifacts` (scan.rs:195) skips every dot-folder. Inside:
        `kolk-vendor-recovery` 4.2 GB (a Go cache and mutation-test copies from 2026-10-01, stale),
        `codex-runtimes` 2.8 GB (`codex-primary-runtime` 1.2 GB in use; `codex-runtime-install-*` 1.5 GB was an
        install running that day: never offer a fresh one), `laundry-shop-test` 0.6 GB, `clang` 0.2 GB.
      - **Other folders never shown:** `~/.claude/projects` 5.1 GB (transcripts: an offload candidate, never
        automatic), `~/.vscode` 2.3, `~/.local` 2.2, `~/.npm` 1.6 (the package-manager card showed 34 MB, so
        `~/.npm/_cacache` looks missed: check), `~/.npm-global` 1.6, `~/.cargo` 1.5, `~/.codex-api` 1.0,
        `~/.rustup` 0.8, `~/.BurpSuite` 0.6, `~/.dotnet10` 0.6, `~/.expo` 0.5; WhatsApp's group container 2.8
        and Telegram's 1.2 (cleared in the apps); `/Applications` 23.4, `/opt/homebrew` 9.4,
        `/private/var/db` 3.6, `/private/var/vm` 2.0 (swap).
      - **The free-space figure disagreed:** the sidebar said "1.5 GB free of 228 GB" while `df -h
        /System/Volumes/Data` said 9.6 GiB at the same moment. Check which number it reads and whether it was
        the snapshot (Phase S).
      - **The cause:** the cards come from a fixed list of known places, so a new space hog stays invisible.
        **Fix, tests first** with fixtures of the layout above:
        - Reconcile: compare the volume's used space with what the cards and the breakdown explain, and list
          every folder of 1 GB or more that no card covers ("Unexplained", top-down from the A2 walker: the
          home folder with its dot-folders and `Library/Application Support/*`, `/private/var/folders/<user>`,
          `/Applications`, `/opt/homebrew`).
        - New cards: Chromium `code_sign_clone` (safe while that browser is closed); VM images (decision);
          `~/.cache` on macOS, one row per subfolder (decision unless known); toolchain dot-folders
          (information).
      - **Already handled by hand that day,** so a fresh scan will not show them: the Dictator VM was deleted
        (Franco's OK); `kolk-vendor-recovery` was copied to the old MacBook (`~/mac-offload/` there, with its
        checksum list), all 11,843 file checksums matched, then it was removed here (`df` 9.6 to 14 GiB); the Chrome copies wait for Franco's answer.
      - **Done 2026-12-13 (`c3ebca5`), the new cards:** `code_sign_clones.rs` (safe; the denylist opens for
        exactly `X/<bundle>.code_sign_clone/code_sign_clone.<id>`; copies a running program uses are skipped at
        scan and again at removal), `dot_cache.rs` (macOS `~/.cache`, folders quiet for 30 days, a decision),
        `vm_images.rs` (one decision card per Virtualization-framework VM under Application Support). 10 tests in
        `tests/hidden_space_test.rs`; the whole suite green. A real scan that evening: the 27.8 GB card, "19
        copies left behind since 2026-12-04; none is in use", and 0.4 GB of old `~/.cache` folders.
      - **Seen after:** by 22:21 the same day the Mac had rebooted into macOS 27.3 (26C60), the 19 copies were gone
        and free space was 36 GiB, yet History has no `code-sign-clones` entry: they went by the reboot or by Chrome
        itself, not through the card. Worth knowing for the card's text (a restart may clear them) once confirmed.
      - **Done 2026-12-22, the free-space figure:** it is `df`'s number, not the snapshot (the snapshot holds no
        free space). The window read it only at launch, after a scan and after a removal, so space freed outside
        Alpheus never showed; the menu bar reads it every 60 s. Now that 60 s reading goes to the window too
        (`disk-usage` event), and the window reads again when it comes to the front (`src/storage/usage.ts`, 5
        tests). `disk_usage` no longer runs on the main thread.
      - **Done 2026-12-22, the "Unexplained" list** (`unexplained.rs`, 10 tests; `Unexplained.tsx` under Storage
        detail, 4 tests): once the walk and the scan have finished, every folder of 1 GB or more that no card covers,
        biggest first, information only. Each byte is listed once, at the deepest folder that holds enough by itself;
        what is left goes up to the folder above. Known folders say what they are (this is the "toolchain
        dot-folders" information card). `/private` keeps 6 levels so temp-folder leftovers get rows. A real run that
        evening: 147 GB in 62 folders against 4.1 GB in 9 cards; the biggest are Fusion's builds 11.5, Bambu prints
        7.0, AssetsV2 4.6 + 2.3, DaVinci Resolve 4.6, `~/.claude/projects` 4.1 + 1.1. The answer took 1.2 s; the walk
        before it 315 s at a load average of 100 to 240 (41 s under Gate A's load).
      - **Checked 2026-12-22:** the whole app compiles (F1 and the free-space change too) and all 102 Rust tests passed then;
        built offline from `~/.cargo/registry/src`. Not checked: how the new section looks in the running app
        (`node_modules` is not installed here, so no frontend build).
      - **Done 2026-12-22, `~/.npm`:** the card's figure was right for npm's own cache (`_cacache`); it never looked at
        `~/.npm/_npx`, the tools `npx` installs and never clears (0.55 GB of 0.7 today; taken to be most of the
        1.6 GB on 2026-12-13, which can't be measured any more). New card "Tools npx keeps" (`npx_cache.rs`, 6 tests):
        a decision, so auto-clean never takes it; folders a running program uses are skipped at scan and again at
        removal, as are folders changed in the last day. `~/.nuget/packages` (1.3 GB) was missed the same way and has
        its own card, "NuGet packages": auto-clean is on for the package-manager card on this Mac (daily), and a card
        already ticked must not grow without Franco knowing. The new card is safe tier and not ticked.
      - **Done 2026-12-22, what the disk really gained** (`exec::with_gain`, 7 tests; `src/storage/gain.ts`, 3 tests):
        `df` is read before and after each removal, again for up to 3 s while the gain is short, because APFS gives
        space back late. History keeps both figures and says "disk gained 9.2 GB" where it is clearly less than what
        was removed (its column is now "Removed"); so does the message after a removal. A move to the Trash records
        no gain, since the Trash still holds it. Older entries still load.
      - **CI** now runs the five newer Rust test files too (it names them one by one, and `hidden_space_test` was never
        added). Not run on Linux yet: that happens at the next push.
      - **Looked at in the running app 2026-12-22** (a test copy with its own identifier, so Franco's settings and his
        daily automatic cleaning were not involved): Unexplained showed 146 GB in 60 folders and "Show 52 more"
        opened the rest; History showed "disk gained 9.2 GB" on a sample 12 GB entry and loaded an entry from before
        the change; the free figure changed by itself; NuGet has its own card. Two fixes came out of it: long paths
        now wrap after a slash, and the bare `~` row says it is the home folder. 115 Rust and 49 frontend tests pass.
      - **Left for later:** the runtimes card with a runtime installed, and the icons in the older screens
        (Franco's no-icons rule), to be shown to him before they ship.
