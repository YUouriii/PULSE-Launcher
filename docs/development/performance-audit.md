# PULSE performance audit (2026-12)

Evidence-first baseline for the launcher fork. Read
[performance.md](performance.md) before turning any item here into a claim:
a build or a log alone does not establish a gameplay win.

## Test machine and data source

| | |
| --- | --- |
| CPU | AMD Ryzen 7 5700, 8 cores / 16 threads |
| GPU | NVIDIA GeForce RTX 5060, 8 GB, driver 32.0.16.2147 |
| RAM | 15.9 GB, 16 GB pagefile on `C:` |
| Data | `%APPDATA%\app.skuza.pulse\logs\launcher.log`, 7 sessions (2026-12-19/20), 1469 hitch lines, 1680 frame reports |

`python scripts/pulse-scorecard.py LOG --json OUT` reproduces the tables
below from a log. It is the repeatable A/B harness until a profiled build is
available.

## Baseline (before any core change)

Per session (minutes, presented fps p50 / p90, 1% low estimate from the median
p99 interval, hitches per minute):

| Session | min | fps p50 | fps p90 | 1% low | hitches/min | ws MB | free RAM MB | card/budget MB | stream pressure |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 13:24 | 17.6 | 37.0 | 120.0 | 25.8 | 4.4 | 7195 | 389–4676 | 6354/7127 | 0 |
| 15:15 | 66.6 | 32.8 | 107.7 | 22.7 | 4.7 | 9479 | 782–1330 | 6669/7040 | 0 |
| 16:22 | 11.8 | 29.9 | 120.0 | 18.1 | 15.2 | 7811 | 431–3976 | 6663/7127 | 0 |
| 16:34 | 24.0 | 27.1 | 35.8 | 17.2 | 19.9 | 8508 | 411–1513 | 6920/7054 | 8 |
| 00:35 | 3.1 | 48.3 | 120.0 | 21.3 | 32.8 | 7380 | 188–3979 | 6479/7127 | 0 |
| 00:38 | 4.9 | 28.9 | 120.0 | 18.1 | 22.4 | 8418 | 415–2594 | 5777/7127 | 0 |
| 01:52 | 16.0 | 33.5 | 95.0 | 21.4 | 13.4 | 8862 | 456–1300 | 7068/7080 | 2 |

Baseline cadence: gameplay runs at 27–37 fps with 2,000–6,400 draws per frame;
the high `p90` readings (up to 120) are menu/light scenes at the 120 Hz cap
(draws/frame ~400). The 1% low estimate is 17–26 fps in every session.

Hitch attribution across all 1469 events (dominant component, then total ms
spent in that component when it was present):

| Component | Dominant in | Count present | Total ms | Mean ms when present |
| --- | --- | --- | --- | --- |
| `thin_wait_ms` | 801 (54.5%) | 1454 | 45,247 | 31.1 |
| `prep_ms` | 566 (38.5%) | 1469 | 30,524 | 20.8 |
| `gpu_wait_ms` | 57 (3.9%) | 79 | 9,191 | 116.4 |
| `pre_prep_ms` | 15 (1.0%) | 1468 | 3,923 | 2.7 |
| `reflex_ms` | 12 (0.8%) | 249 | 2,074 | 8.3 |
| `present_ms` | 7 (0.5%) | 1468 | 4,062 | 2.8 |
| `dlssfg_ms` | 7 (0.5%) | 1449 | 4,394 | 3.0 |

## Architecture map (what runs on the frame path)

- `crates/larp-gpu/src/list/thin.rs` — deferred draw-list translation. The
  title's list calls are appended as words to a `Recording`; `CHUNK = 384`
  words hand chunks to translator workers (`threads_for(16, 8)` = 8 workers on
  this CPU, priority `demand_above_normal`, `largest_first`, throttling off).
  A submission waits for its lists, translating inline if no worker claimed
  one. `HITCH_THIN_WAIT` measures exactly this wait.
- `crates/larp-gpu/src/host.rs` (`Host::submit`, ~13.8k–14.7k) — submission
  preparation: copy batches, heap/piece/small sends, write-watch `ask_once`,
  per-list `run_deferred` and `finish_pending_close`, `card_before`,
  `sends_signal`, then `ExecuteCommandLists`/`Signal`. `HITCH_PREP` excludes
  explicit settles (`settled`) but includes all CPU work and any deschedule.
- `crates/larp-gpu/src/cardmem.rs`, `heapfeed.rs`, `mips.rs`, `texheap` —
  VRAM budget, resident heap relocation, streamed-texture thinning under
  pressure and heap compaction (`moved_mb`, `dropped`, `compacted_*`).
- `crates/larp-gpu/src/frame.rs` — frame pacing; `LARP_FLIP_REBASE` default on,
  `SPIN_MARGIN = 1.5 ms`.
- `crates/larp-gpu/src/draw.rs`, `list.rs`, `pipeline` — per-draw translation
  and PSO creation/caching (18k pipelines in the last session).
- `apps/larp`, `crates/larp-hle` — loader and HLE services, not on the
  measured hitch components.

## Ranked bottlenecks (from the data, not assumed)

### 1. CPU list-translation latency (`thin_wait_ms`, 54.5% of hitches, 31 ms mean)

The submit thread waits ~31 ms on average when a translation stalls. It is
either descheduled, inline-translating while the title's own workers and our 8
translators compete for 16 threads, or waiting for a worker that has not been
scheduled. Candidate causes, cheapest test first:

- **Thread oversubscription.** 8 translators + title render/worker threads + FG
  submit share 16 threads. Test `LARP_THIN_THREADS` at 6/8/10/12 and
  `LARP_DEFER_LISTS=auto` on one scene.
- **Memory pressure descheduling the translator** (see 4): hard faults on the
  submit thread appear inside `thin_wait`/`prep` without any explicit wait.
- **Inline claim policy.** `thin.rs` `run_inline` prefers inline work while
  another worker may finish sooner; measure `inline_lists`/`sleep_us` by
  enabling the deferred-lists submission report (`total_us >= trace_us`).

### 2. Submission preparation (`prep_ms`, 38.5%, 20.8 ms mean)

CPU work on the title's submit thread. The `sendprep` report in this baseline
shows the existing "send as prepared" path gains `0.0 ms/frame` in every
session (`busy_fraction` 0.45–0.70), so it is not covering the cost. To split
`prep_ms` without guessing, build the `tracy` feature (`apps/larp`
`--features tracy`) and read the existing `submit: ...` zones
(`submitzones.rs`): `pieces_send`, `texture_send`, `small_send`, `ask_once`,
`steps`, `card_before`. No new instrumentation is needed.

### 3. VRAM at budget and PSO volume (`gpu_wait_ms`, 3.9% but 116 ms mean)

Card memory sits at 5.8–7.1 GB against a 7.0–7.1 GB budget; the last session
ends at 7068/7080 MB with 51 `gpu_wait_ms` samples. Streamed pool is 2.1–3.7 GB
against 4.0–6.2 GB and thins 1–2 levels under pressure. 18,138 pipelines
accumulate. This is where slow material loading while driving comes from:
allocation has to make room while the title is streaming.

### 4. System RAM exhaustion (environmental, amplifies 1 and 2)

Working set 7.2–9.5 GB on a 16 GB machine; free system RAM drops to 188–782 MB
in five of seven sessions. Windows must trim and fault pages back during
submission and streaming. This is a first-order cause of multi-millisecond
stalls inside otherwise-CPU-bound paths and is cheap to control: close other
apps before playing, keep the boost script's app list, and keep textures at
Series S / DLSS Balanced so streamed pool and working set stay lower.
The runtime's own pool sizes are worth auditing only after the external
pressure is removed.

## Prioritized roadmap

1. **Reproducible legs.** Fix one scene/route and use the scorecard JSON on
   both builds. Ship a `tracy`-feature build for the two hot zones
   (`submit: steps`, `submit: card_before`, translator workers) so (1) and (2)
   can be split by stage instead of by total.
2. **Translation scheduling experiment (no code change first).** A/B
   `LARP_THIN_THREADS` 6/8/10 and `LARP_DEFER_LISTS=auto`; keep only what
   lowers `thin_wait` total ms and hitches/min without lowering base fps.
3. **Cut system RAM pressure.** Verify free RAM > 2 GB during a drive session
   before attributing remaining hitches to the port.
4. **Streaming/VRAM path.** With pressure removed, profile `cardmem` eviction
   and heap `moved_mb`/`compactions_abandoned` and test the streamed-pool
   budget and the known eviction-hang candidate (#4251) only with evidence.
5. **Only then** change production code, one measured bottleneck at a time,
   recording the delta in this file.

## Controlled scheduling experiment (runbook)

No production code changes. Each run uses the same build, save, route, display
and graphics settings; close other apps first. `scripts/pulse-run.ps1` sets the
overrides for the launcher it starts, samples system/GPU once per second,
slices `launcher.log` for the run, verifies the overrides in the log and scores
the run.

Baseline (production defaults: `LARP_DEFER_LISTS` unset, threads default 8):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag baseline -Baseline
```

Then, one variable group per run (`LARP_DEFER_LISTS=auto` on all three):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag auto-t6 -Threads 6
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag auto-t8 -Threads 8
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag auto-t10 -Threads 10
```

Close PULSE before starting each run (the environment is inherited at process
start), prepare the same save and drive the same fixed route for the same
length (about 8-10 minutes of driving after loading), then close the game.
The script samples once per second while `pulse.exe` runs:

- system (`<tag>-system.csv`, `typeperf.exe`): available RAM, committed bytes
  and commit limit, pages input/sec, page reads/sec, page faults/sec, paging
  file % usage, disk read/write latency, total and per-logical-core CPU;
- GPU (`<tag>-gpu.csv`, `nvidia-smi.exe` + process counters): GPU utilization,
  dedicated VRAM used, `pulse.exe` working set and private bytes.

Verification lines come from the run script and from `deferred lists: ...
threads=N` and `deferred lists (auto): ...` in the log slice. `pulse-run.ps1`
prints `OK` only when the requested thread count is in the log and (for
`auto`) the auto line is present; otherwise it prints `FAIL`/`WARN`. Files are
written under `%USERPROFILE%\pulse-perf\<tag>\` (`*-scorecard.json`,
`*-summary.txt`, the CSV monitors and the sliced log).

Results to fill from each `*-scorecard.json` (same route/duration per leg):

| Metric | baseline | auto-t6 | auto-t8 | auto-t10 |
| --- | --- | --- | --- | --- |
| duration / settings drift | 4.7 min / 25 opts, perf, FSR FG 2x, no RR | 2.8 min / 26 opts, balanced, DLSS FG 2x, RR on | 4.2 min / 26 opts, balanced, DLSS FG 3x, RR on | 4.4 min / 26 opts, balanced, DLSS FG 3x, RR on |
| base fps mean / p50 | 51.6 / 28.4 | 59.0 / 28.8 | 44.5 / 26.0 | 48.4 / 27.3 |
| 1% low (estimated from median P99 window) | 18.5 | 16.5 | 18.0 | 20.7 |
| frame interval ms p50 / p95 / p99 (median of windows) | 33.8 / 47.8 / 54.2 | 33.0 / 47.5 / 60.6 | 36.8 / 47.2 / 55.7 | 34.2 / 44.7 / 48.4 |
| hitches/min | 14.7 | 30.9 | 24.4 | 12.7 |
| `thin_wait_ms` mean present / p95 | 38.2 / 74.1 | 30.4 / 74.4 | 14.2 / 70.3 | 22.4 / 90.0 |
| `prep_ms` mean present / p95 | 21.5 / 37.2 | 15.9 / 28.3 | 13.6 / 24.9 | 14.9 / 27.0 |
| `gpu_wait_ms` total / max | 161 / 120.6 (n=2) | 169 / 112.7 (n=3) | 241 / 125.4 (n=3) | 164 / 127.9 (n=2) |
| free RAM min / pages input mean / CPU total mean | 164 MB / 14188/s / 69.7% | 303 MB / 17620/s / 62.0% | 203 MB / 15434/s / 63.5% | 378 MB / 14350/s / 61.2% |
| `pulse` WS max / GPU % mean / VRAM max (monitor) | 9854 MB / 55.8% / 7445 MB | 10202 MB / 43.9% / 6878 MB | 10413 MB / 54.0% / 6898 MB | 10557 MB / 58.1% / 7106 MB |

Existing logs report window percentiles every ~5 s, not raw frame times, so a
measured 1% low is not available without a separate profiling build; the
estimate is the median of window P99s. **These four legs are not controlled
and must not be read as a thread-count result:** graphics settings drifted
between legs (see first row), `LARP_DEFER_LISTS=auto` selected title threads
for most/all of the auto legs, durations/routes were not fixed, and every leg
stayed at streaming pressure `level=0` with `refused=0`. No winner is declared;
do not rerun the thread matrix until settings and route are locked (see the
streaming audit below).

## Streaming / memory architecture audit (2026-12-20, investigation only)

Scope: why VRAM approaches budget, system RAM becomes critically low, heap
movement reaches hundreds of MB, and fast driving stalls — mapped over the
whole pipeline before any production change. Data: the four controlled slices
above plus the global `launcher.log` (16,173 lines, 2026-12-19T10:01 to
12-20T12:19), extracted read-only with a per-session parser (card summaries
every 900 frames, pressure transitions, hitch components). No production code
was changed for this audit.

### Pipeline map (producer → consumer)

| Stage | Owner | What it does | Knobs / limits verified in source |
| --- | --- | --- | --- |
| Disk → title staging | `crates/larp-hle/src/modules/dstorage.rs` (+ `dstorage/store.rs`, `inflate_cache.rs`, `stats.rs`) | Per-title priority lanes (`-1..2` → 4 classes), weighted fair scheduling (`COST=[1000,100,10,1]`, `MAX_HOL_BYPASS=4`), staged-byte admission ring, worker pool capped by RAM/CPUs; decompresses (zlib/libdeflate, BCPack) and writes into title destination (`kernel_write_begins`/`kernel_wrote`) | `LARP_DSTORAGE_WORKERS`, `LARP_DSTORAGE_STARVATION_GUARD`, `LARP_DSTORAGE_PRIORITY`, `LARP_INFLATE`; this machine logs `workers=4 requested=4 burst=0` |
| Title streamed pool | `crates/larp-gpu/src/pager.rs` | 64 KiB-page arena replacing title pager windows; buddy blocks >61441 B + 4 KiB small slots; warm committed-page pool (512 MB normal, capped 128 MB below 6 GiB commit headroom, 0 below 3 GiB/low RAM); elastic budget grows 32 MiB/frame (`ELASTIC_STEP`) on refusals when card fits, shrinks after 300 calm frames (`ELASTIC_CALM`) | `LARP_ARENA_KEEP`, `LARP_STREAM_BUDGET`; native pool 3977 MB, category target 3563 MB here (920.9/85.9/89.4/71.6/89.4/16/8/16/1/0 MB); `pager::pressure_sample()` :2101, `pager::elastic_tick()` :2184 |
| Mip residency / kept textures | `crates/larp-gpu/src/mips.rs`, `mips/maintenance.rs` | Streamed mips held on card; CPU detile → upload memory → copy to host textures; content-keyed `Store` can satisfy a new handle with no read/upload; kept-texture limit tied to card budget + heap room; compaction limits 32 MiB/48 textures under pressure vs 8 MiB/12 calm | `GOING_FRAMES=3` (:2640), `LAND_WAIT=50 ms` (:3512), `LARP_COMPACT_TEXTURES`, `LARP_KEPT_MIPS_MB`; worker places without publishing |
| Texture events / upload arenas | `crates/larp-gpu/src/texevents.rs` | Registry keyed by title address/description; uploads queued in event order; spares and linger/hold state machines keep slots showing released textures until lists finish (`slotfree::may_stamp`/`freed_held`, `Linger` waits ≥3 frames + submission stamp) | `BOUND=256 MiB` (:108), `ARENA=32 MiB` (:111), `OWN_UPLOAD=8 MiB` (:112), `SPARES=2` (:2147), `LARP_UPLOAD_ARENA_SHARED/AHEAD` |
| Placed texture heaps | `crates/larp-gpu/src/texheap.rs` | Placed textures cut from D3D12MA pools in blocks; pieces return on host-texture destroy; growth gated by `cardmem::may_grow`, else reuse/free space or drop kept mips | `BLOCK=64 MiB` (:100), `BLOCK_COMPACT=32 MiB` under tight budget, `BLOCK_STREAMING=128 MiB` >12 GiB budget (:101-102), `compaction_wanted()` :315, `LARP_TEX_BLOCK_MB` |
| Title graphics-heap feed | `crates/larp-gpu/src/heapfeed.rs`, `heapfeed/direct.rs` | One card buffer fed from title memory on write announcements; whole range filled once; 8 shards; small writes coalesced (≤4096 B); optional in-place direct writes on mapped card heap | `LARP_HEAP_DIRECT`, `LARP_HEAP_CHECK=1`, `LARP_OPT_FEED_UNLOCKED` (default on); one ~2 ms `waited_ms` warning per session only |
| Host submission | `crates/larp-gpu/src/host.rs` | `texture_send` → `mips_send` → `texevents::take()` → uploads/barriers; `card_before` shadow copies; hitch slots `present/dlssfg/prep/pre_prep/gpu_wait/thin_wait/reflex/frame_wait/heapfeed/pso_wait/residency` | `LARP_HITCH_MS` threshold; `pager::line`/`mips::line`/`heapfeed::line` called at `host.rs:18616,18651-18652` (debug/diagnostics, see gaps) |
| VRAM budget / pressure regulator | `crates/larp-gpu/src/cardmem.rs` | Budget = min(configured, system); target = budget − reserve; pressure floor `over_budget→4`, `used>target→2`, else 0; raise 8 frames, lower 150 (doubled by bounces), 300-frame bounce window, max 3 bounces | `MOST_PRESSURE=4` (:372), `CARD_OVER_MOST=2`, `RAISE_FRAMES=8`, `LOWER_FRAMES=150`, `BOUNCE_FRAMES=300`, `SUMMARY_FRAMES=900` (:551), `summary()` :590, `may_grow()` :698, `may_place()` :720, `pressure_tick()` :495 |
| Residency | `crates/larp-gpu/src/residency.rs` | Async `EnqueueMakeResident` pending table with fence reuse; queue-wait gate; WDDM priorities (high RT/DS, elevated UAV, low upload/readback) | `LARP_ASYNC_RESIDENT` (on here), `LARP_RESIDENCY_PRIORITY` (default on); only 1 `residency_ms` sample per controlled leg |

### Observed evidence (what the logs actually show)

- **VRAM approaches budget by design, not by leak.** In every session `card_mb`
  climbs from ~850 MB to 5.6–6.9 GB against budget ~6.8–7.1 GB (target ~6.6–6.9
  GB) within the first minute of driving and then hovers 100–1200 MB below
  budget. Streamed pool runs 1.7–3.7 GB of a 3977 MB budget (6236 MB in the
  16:34 session). `refused=0` and `window_refused=0` in all controlled legs, so
  the pager elastic budget never had to refuse — the card saturates because
  allocation is *allowed* up to budget, and `may_grow` only stops new heaps
  past target.
- **Pressure regulator rarely engages.** Only 10 `streaming pressure` lines in
  the whole global log: 8 in the 16:34 session (levels 0→1→2→1→0 twice, pool
  2675–3651 / 6236 MB, `card_over=true`, never `card_over_budget`) and 2 in the
  01:52 session (level 1 then 0, pool ~2100 / 3977 MB, one `card_over_budget`).
  All four controlled legs and the 66-minute 15:15 session stayed at `level=0`.
  Thinning therefore cannot explain the controlled-leg hitches.
- **Heap movement is the long-session story.** `moved_mb`/`dropped` only start
  once heaps fill (~1.2–1.5 GB taken): 15:15 ends at `moved=6810 (423 MB)`,
  `dropped=7105` over 66 min with only 7 abandoned compactions; 16:34 reaches
  `moved_mb=1011`, `dropped=7525`; 01:52 reaches `moved_mb=570`, `dropped=3828`
  with **295 abandoned compactions** (the spike at 02:03:56, `moved` jump
  5591→8807 in one window as headroom went to −1358 MB). Controlled legs show
  the same onset compressed: baseline `moved_mb=73, dropped=2527, abandoned=50`
  in 4.7 min. Movement is bursty, not steady — long plateaus, then a window
  where thousands of textures move/drop at once.
- **System RAM collapses in parallel.** `pc_ram_free_mb` falls to 188–782 MB in
  most sessions (200 MB baseline, 237 MB auto-t8); process `ram_mb` reaches
  9.8–10.8 GB, committed 16.6–18.4 GB on a 15.9 GB machine with a 16 GB
  pagefile. Monitor pages-in averages 14–17k/s. This is the amplifier: submit
  and streaming threads hard-fault pages inside `prep`/`thin_wait` with no
  explicit wait recorded.
- **Hitch attribution in info logs is CPU-side, not GPU-wait.** Across the
  global baseline, `thin_wait_ms` (54.5% dominant, 31.1 ms mean present) and
  `prep_ms` (38.5%, 20.8 ms) dominate; `gpu_wait_ms` is only 3.9% dominant but
  116 ms mean when present. In controlled legs `heapfeed_ms` totals ≤76 ms and
  `residency_ms` ≤3.7 ms — heap feed and residency waits are *not* the
  fast-driving stall in these captures. `present_ms` has rare 100+ ms outliers
  (max 592 ms baseline) consistent with descheduling under memory pressure.
- **Shader shedding is a non-issue here:** one ~8747-blob / ~320 MB shed per
  session after warmup in every leg, then stable (18,140 pipelines).

### Causal links (established vs not)

Established from logs + source:

1. Fast driving → title streams new world chunks → pager admits up to the
   3977 MB pool / card budget (`refused=0`) → DStorage workers (4) read +
   detile/inflate on a RAM-starved machine → host texture heaps fill
   (`taken_mb` ~1.3 GB) → `texheap`/`mips` compaction starts moving/dropping
   kept textures in bursts → page faults + CPU work land inside `prep` and
   `thin_wait` on the submit thread → 65–1000 ms frame intervals at 12–31
   hitches/min. VRAM pressure and RAM pressure peak together because both are
   driven by the same streaming working set growing until budget/target.
2. The pressure regulator (`cardmem::pressure_tick`) thins mip levels only
   after sustained over-target samples (raise 8 frames, bounce-guarded); brief
   bursts that produce `moved`/`dropped` spikes (e.g. 01:52 02:03) mostly occur
   at `level=0`, so thinning is not the mechanism relieving — or causing — the
   controlled-leg stalls.

Not established (needs the diagnostics build below): how much of a given
`prep_ms` spike is texture upload vs compaction placement vs page faults;
DStorage queue depth/lane waits during a hitch; arena wait/hold time in
`texevents`; per-frame copy bytes (`copies_ms` in hitch lines is ≤1.8 ms p95,
suggesting upload *bytes* are not the direct cost).

### Instrumentation gaps (why info logs cannot finish this)

- `pager::line`, `mips::line`, `heapfeed::line`, `texevents::report`,
  `slotfree::line` and DStorage `stats::report` are debug/`diagnostics`-feature
  gated (called from `host.rs:18616,18651-18652`); none appear in the captured
  info-level slices (verified by template scan). The first profiled run must
  use a `diagnostics`/`tracy` build — proposals below assume that, with **no
  new instrumentation added** until the existing counters are read.
- Card summaries every 900 frames (~30 s at gameplay cadence; windows as short
  as ~8 s in captures) are too coarse to attribute a 100 ms hitch to the
  compaction burst in the same window, and `level` is a single sampled value.
- No raw frame times → 1% low remains an estimate; no per-frame copies MB
  timeline; no DStorage lane/oldest-wait series; no arena `ARENA_WAIT` hits.

### Upstream #4251 safety constraints (mandatory for any eviction proposal)

Upstream PR #4251 (open, `upstream`, not in this checkout; there is no
local `LARP_RESIDENCY_EVICT` switch) attempted idle-texture eviction and caused
`DXGI_ERROR_DEVICE_HUNG` (`0x887A0006`): shaders read textures through directly
indexed resource-heap slots past the stage's named descriptor, so
`UsedResource` naming only the first descriptor missed unnamed entries, and
render targets read every frame were wrongly evicted. Its fix requires, before
any eviction may be proposed here:

- Evict only when nothing but the texture's own record holds it; **every** host
  slot showing the texture (including staged views and descriptor-array entries
  past the named descriptor) retains a reference; creating a new view makes the
  texture resident first.
- Fence-gate eviction: wait for both host queues at choice time, evict, then
  re-check idle state. Wall-clock idle alone is not proof of no in-flight use.
- Track at least one noted use per texture; on failed `MakeResident`, evict
  ready targets, retry 3× (2/4/8 ms), and disable eviction for the session if
  still failing.
- Treat #4251's global default changes as unproven for AMD / 8–12 GB / Linux;
  its tests cover predicates/arithmetic, not all use-path wiring. Later reports
  (RTX 5070 12 GB: 90 min clean; RTX 4070 12 GB: `evicted=0`, stalls dominated by
  `gpu_wait_ms`) show eviction may simply never engage on this class of card.

**Conclusion for this fork: do not implement idle eviction.** The observed
stalls are CPU-side (`prep`/`thin_wait`) under RAM pressure with `refused=0`;
evicting VRAM textures would not fix page faults and risks device hangs.

### Prioritized, approval-gated proposals (no production code yet)

| # | Proposal | Bottleneck / files | Expected impact | Risk | Benchmark |
| --- | --- | --- | --- | --- | --- |
| P0 | One diagnostics+Tracy run on a locked route (existing counters only) | All gaps above; `host.rs` submit zones, `pager/mips/heapfeed/texevents::line`, `dstorage/stats.rs` | Splits `prep_ms` into upload/compaction/faults; decides P2–P4 | Diagnostics build overhead — compare fps mean vs baseline leg, discard if >2% | Fixed 10-min drive, locked settings, free RAM >2 GB at start; scorecard + Tracy capture; success = attribution, not fps |
| P1 | Lock settings + rerun *one* baseline leg (no matrix) | Removes the confound that invalidates the table above | A trustworthy ref for every later A/B | None (test hygiene) | Same route/duration/save; verify `settings` line identical; `level/refused` recorded |
| P2 | Reduce RAM pressure at source (test first, code only if data says so) | `pc_ram_free_mb`→200 MB; candidates: `LARP_ARENA_KEEP` warm-page cap, `LARP_STREAM_BUDGET`, kept-mips limit (`mips.rs`) | Fewer hard faults inside `prep`/`thin_wait`; expected largest hitch reduction | Lower warm pool may slow re-streaming (pop-in); smaller pool may cause `refused` | A/B one knob at a time on locked route: pages-in/s, free-RAM min, hitches/min, `moved_mb` rate, visual pop-in check |
| P3 | Pace/bound compaction bursts | `texheap.rs compaction_wanted` :315, `mips/maintenance.rs place_limited`, `cardmem.rs compaction_threshold` :885; 01:52 abandoned=295 spike | Smooths the bursty `moved` windows that coincide with worst intervals | Delaying compaction can strand heap space (`no_room`) | Diagnostics capture: correlate `moved` windows with hitch dt; then A/B limits (32 MiB/48 vs 8 MiB/12 already exist) |
| P4 | DStorage scheduling audit | `dstorage.rs` lanes/`COST`/`MAX_HOL_BYPASS`, worker priority aging (30/10 ms urgent, guard 25/8 ms) | Only if P0 shows lane waits during hitches | Starving urgent world-streaming reads → pop-in | `stats::report` series during locked run; no change without queue-depth evidence |

Explicitly **not** proposed: raising the VRAM/streaming budget or pool size
(`refused=0` — budget is not the binding constraint), idle-texture eviction
(#4251 hang risk, wrong bottleneck), or another thread-count matrix before
P1. Each proposal needs separate user approval, one-variable A/B on the locked
route, visual checks (pop-in/artifacts), and ≥8 GB VRAM / RTX + RX evidence
before any default changes.

## Change log

## P0 diagnostics capture (2026-12-20, partial driving capture)

**Build/config (locked):** diag+tracy build `target\diag\pulse.exe` (`--profile diag --features diagnostics,tracy --locked`, DXC set; build id `PULSE-BUILD-ID:dev`, 43.1 MB) swapped in by hash-verified runner and restored after exit. Same settings as the locked table above (1920x1080 borderless, DLSS balanced, FG 3x DLSS, RR on, Reflex+frame warp on, texture detail full, draw scale 70%, crowd/traffic 65%, Series S). No budgets/scheduling/pool/eviction/runtime code changed.

**Artifacts (raw):** `C:\Users\Ali\pulse-perf\p0\p0-diag-3.trace` (166 MB, Tracy 0.14.1 capture, real game connection = attempt 3), `C:\Users\Ali\pulse-perf\p0\p0-diag-diag.log` (diag log), `C:\Users\Ali\pulse-perf\p0\p0-diag-gpu.csv` (511 samples), `C:\Users\Ali\pulse-perf\p0\p0-diag-system.csv`, `C:\Users\Ali\pulse-perf\p0\p0-diag-settings-lock.txt`, `C:\Users\Ali\pulse-perf\p0\p0-drive-audit.json`, `C:\Users\Ali\pulse-perf\p0\drive-timeline.txt`, `C:\Users\Ali\pulse-perf\p0\p0-tracy-zones.csv` / `tracy-summary.txt`. Prior menu-only captures preserved under `C:\Users\Ali\pulse-perf\p0\prev-menu-run\` (including `p0-diag-5.trace` 151.3 MB).

**What was actually captured (measured):** 10.1 min total (13:43:47Z–13:53:53Z). Shader warmup finished during the run (`pipelines ... (N being made)` went 51279 → 0). Real driving appears only in the last ~4.3 min: 50 frame reports with 2.8k–11.0k draws/frame (first at 13:49:36Z, 1.6 fps / 9188 draws). This is **not** the requested 10-minute continuous fast-drive; route/duration are not controlled. The diag+Tracy build also adds overhead, so absolute fps/hitch rates are not baseline-comparable.

### P0 driving-window measurements

| Metric | Value (driving window, draws>1000) |
| --- | --- |
| Driving frame reports | 50 (5.4–24.2 fps, 38.8–185.2 ms/frame, 2834–10977 draws) |
| Hitches during driving | 837 (83.2/min over the session; first driving hitch window starts 13:49:24Z) |
| Dominant hitch component | `thin_wait_ms` 484, `prep_ms` 344, `gpu_wait_ms` 8, `present_ms` 2, `dlssfg_ms` 1, `pre_prep_ms` 1 |
| `thin_wait_ms` (present) | n=828 sum=38,486 ms mean=46.5 p50=35.9 p95=76.9 max=1205.3 |
| `prep_ms` (present) | n=837 sum=28,120 ms mean=33.6 p50=32.3 p95=44.7 max=147.7 |
| `gpu_wait_ms` (present) | n=11 sum=2816 ms mean=256.0 p50=88.4 p95=1990.0 max=1990.0 |
| `heapfeed_ms` / `residency_ms` | 85.7 ms total / 0.2 ms total (1 event) |
| GPU util / VRAM max (monitor) | mean 29.2%, median 10%, max 89% / 7120 MB |
| `pulse` working set / private max | 9.7 GB / 19.9 GB |
| System RAM free min/median | 211 MB / 2732 MB (driving windows ended 322–957 MB free) |
| Pages-in mean / p95 / max | 8898 / 33551 / 146541 /s; page faults mean 56121/s |
| Commit min/max | 8.5 GB / 29.3 GB (16 GB RAM + 16 GB pagefile machine) |
| Streaming pressure | 0 events, `level=0` throughout, `window_refused=0` |

### Memory / heap timeline (card summaries, 900-frame windows)

| Window end | card/budget | min headroom | pool | moved MB (+delta) | dropped (+delta) | aband. | free RAM | hitch n / dt p50 / p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 13:49:24 (load) | 2522/7127 | 4604 | 1902 | 0 | 0 | 0 | 1263 MB | 0 |
| 13:50:02 | 5855/6981 | 1053 | 3033 | 7 (+7) | 5 (+5) | 0 | 658 MB | 111 / 109.8 / 538.0 |
| 13:50:54 | 5976/6981 | 884 | 2626 | 10 (+3) | 9 (+4) | 4 | 331 MB | 188 / 73.9 / 177.8 |
| 13:51:41 | 5397/6935 | 884 | 2084 | 56 (+46) | 2069 (+2060) | 5 | 957 MB | 127 / 82.0 / 265.1 |
| 13:52:24 | 5496/6981 | 1335 | 2217 | 56 (+0) | 2124 (+55) | 6 | 547 MB | 82 / 73.3 / 118.9 |
| 13:53:09 | 5551/6981 | 1348 | 2475 | 61 (+5) | 2152 (+28) | 7 | 322 MB | 149 / 74.0 / 99.9 |

Worst individual hitches (measured): `dt=4096 ms` (thin_wait 1104, present 532, prep 312, gpu_wait 0, copies 8.2 MB) at 13:49:34; `dt=2084 ms` (gpu_wait 1990) at 13:49:38; `dt=860 ms` (thin_wait 824) at 13:51:03 during the +46 MB/+2060 dropped window.

### Tracy whole-session zone evidence (aggregated, includes prep)

Top submission sub-stages by total time (Tracy CSV, whole session): `submit: texture_send` 1334.7 s / 471,379 calls / 2.83 ms mean / 33.6 ms max; `submit: small_send` 24.7 s / 0.052 ms mean; `submit: execute and signal` 30.1 s; `submit: card_before` 4.0 s; `submit: make_waiting` 0.85 s; `pieces_send` 0.37 s. Texture-event zones: `texture events: take for a submission` 100.7 s / 0.214 ms mean; `texture events: check` 99.8 s. Streaming/DStorage/residency: `dstorage: request` 14.0 s / 0.61 ms mean / 93.5 ms max; `mips: a loaded texture handed out` 0.20 s; `streamed: loaded textures' pages given up` 0.11 s; `residency: a view waits for its texture` 0.003 s / 12 calls. (These are whole-trace aggregates, not driving-only; use hitch components for driving attribution.)

### Findings (evidence vs hypothesis)

**Measured**
- The dominant driving hitch cost is CPU-side: `thin_wait_ms` + `prep_ms` account for ~828/837 hitch events and ~66.6 s combined. `heapfeed` and `residency` are near-zero.
- GPU wait is rare but catastrophic when present (11 events, max 1990 ms). It is not the common stall.
- Memory pressure is real during driving: free RAM 211–957 MB, 146k pages-in/s peak, 29.3 GB commit peak, VRAM at budget (7.1 GB) with no refusal/pressure leveling.
- Heap movement/compaction correlates with pressure windows but not proportionally with the worst hitch: the +46 MB/+2060 drop window had bad hitches (dt p95 265 ms) but the worst single dt (4096 ms, thin_wait-dominated) happened in the previous +7 MB window during initial world load/stream-in. This matches the earlier 16:34 evidence where the largest +145 MB jump had 3 hitches and a 0-hitch window also existed.
- `submit: texture_send` / texture-event take/check dominate submission CPU time in Tracy (whole session), consistent with prep_ms being a top hitch component; thin_wait remains a separate dominant component.

**Hypotheses (not proven by this capture)**
- Hard page faults from system RAM exhaustion are a likely amplifier for both `prep` and `thin_wait` (sustained 8.9k pages-in/s mean, 56k faults/s, 211 MB free) — but page-fault attribution inside specific hitch stacks was not captured.
- The 1990 ms `gpu_wait` spikes may be driver/VRAM-pressure stalls; no `card_over_budget`/pressure event was logged, so cause is unresolved.
- Texture_send cost may include compaction/upload work triggered by streaming; debug `pager/mips/heapfeed/texevents` counters were suppressed (see limitations).

### Limitations (blocking P0 confidence)

- Not a clean 10-minute fast-drive: only ~4.3 min driving after prep; route not fixed; no A/B.
- Launcher forced `LARP_LOG=info`, so debug-gated counters (`pager::line`, `mips::line`, `heapfeed::line`, texture-event/slotfree diagnostics) did not emit. Per-frame allocator/streaming counters are missing.
- Tracy CSV is whole-session aggregated (includes shader compile/PSO creation and menu), not driving-only; use it for relative subsystem weight, not absolute driving cost.
- Diag+Tracy build has overhead; fps/hitch rates are not comparable to release baseline.
- No raw frame timeline / true 1% low; existing windowed estimates only.
- Tracy capture required runner fixes (probe WS filter, capture respawn, delayed restore) — harness issue, not product evidence.

### Recommendation (next step, STOP here)

**P0 is partial.** Do not start P1 or change production code.

Next capture should be one clean driving run: same locked settings/save/route, **release or diag build launched directly** (not through launcher) with `LARP_LOG=info,larp=debug` (or equivalent) so existing `pager/mips/heapfeed/texevents` debug counters emit; keep Tracy connected for the full session; start capture only after world is loaded and driving begins (or mark the timestamp). Success criteria: >=8 min continuous driving, debug counter lines present, trace saved, and a timeline that can separate texture_send internals / paging / compaction from thin_wait. After that, re-evaluate P2/P3 with evidence. No #4251 eviction. No budget/scheduling/pool changes.
