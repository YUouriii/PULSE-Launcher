# PULSE performance audit (2026-12)

Evidence-first baseline for the launcher fork. Read
[performance.md](performance.md) before turning any item here into a claim:
a build or a log alone does not establish a gameplay win.

> **Status (2026-12-23):** the first section below is the current PULSE 1.0.1
> deep audit. The Dec 19-20 sections that follow are the pre-merge VODKA/PULSE
> baseline and P0 capture; keep them as historical evidence, not as the current
> state. No defaults or budgets were changed by this audit.

## PULSE 1.0.1 deep performance audit (2026-12-23)

This audit covers the runtime execution pipeline end to end (loader/runtime/HLE,
GPU command recording and submission, list translation, streaming/memory, frame
pacing) and the launcher's launch setup. It deliberately excludes graphics
preset/resolution/upscaler tuning, overclocking, Windows power tweaks and
launcher cosmetics. The goal is throughput and frame-time stability: fewer CPU
milliseconds per submitted frame, fewer translation stalls, less allocator and
lock overhead, and less memory churn without changing visual intent.

### Scope, machine, data and limits

| | |
| --- | --- |
| Checkout | `D:\projects\pulse`, branch `pulse/launcher-v1`, HEAD `f31b296` (PULSE 1.0.1) |
| CPU | AMD Ryzen 7 5700, 8C/16T |
| GPU | NVIDIA RTX 5060 8 GB, driver 32.0.16.2147 (NVIDIA 621.47) |
| Memory | 15.9 GB RAM, 16 GB pagefile |
| Display | 1920x1080 @ 179 Hz |
| Live settings (unchanged) | DLSS Balanced, DLSS frame generation 3x, Reflex Boost, Ray Reconstruction on, Frame Warp on, full reflections on, texture detail 1 level down, draw scale 80%, crowd/traffic 65%, RT hardware, Series S, full shader preparation, async compute on |
| Telemetry | `%APPDATA%\app.yuouriii.pulse\logs\launcher.log` (20,461 lines, 7.1 MB) parsed with `python scripts/pulse-scorecard.py` into `%TEMP%\opencode\score-all.json` |
| Build ID in log | `f31b296bfc76-20261222215115` |
| Code read | `docs/development/architecture.md`, `larp-gpu` submission/translation/texture/memory paths, `larp-hle` settings/streaming/DStorage, loader/launcher process setup, `scripts/pulse-scorecard.py` |

**Evidence limits.** Logs report about 5 s/all-window percentile summaries, not
raw frame times, so the scorecard's 1% low is an estimate from median P99
window intervals. Session 2 covers 216 minutes and contains pauses/relaunches;
session 1 is an 18.6 minute first run and shows a different GPU-wait profile.
The log analyzer uses `--split-gap` defaults and merged the long session. No
clean locked-route A/B capture exists yet for PULSE 1.0.1; the existing
diagnostics+Tracy capture from Dec 20 predates the VODKA v0.9.0 merge and is
not driving-complete. Therefore the conclusions below distinguish measured
facts from attribution hypotheses.

### Measured baseline (current log)

| Metric | Session 1 (22:09Z, 18.6 min) | Session 2 (22:28Z-02:04Z, 216 min) |
| --- | ---: | ---: |
| Base fps mean / p50 / p10 / p90 | 29.9 / 27.2 / 22.2 / 60.0 | 35.3 / 31.2 / 25.8 / 60.0 |
| Draws/frame p50 | 5,760 | 4,870 (tail reports up to ~12k) |
| Window frame interval ms p50 / p95 / p99 / worst | 35.9 / 44.4 / 52.5 / 5,948 | 31.6 / 39.4 / 43.9 / 5,745 |
| Estimated 1% low fps | 19.0 | 22.8 |
| Hitches / minute | 25.3 | 7.0 |
| Hitch dt p50 / p90 / p99 / max ms | 211 / 397 / 1,611 / 5,948 | 79 / 126 / 402 / 5,745 |
| Dominant hitch component counts | `gpu_wait` 187, `prep` 115, `thin_wait` 60, `present` 58, `reflex` 24, `pso_wait` 16 | `thin_wait` 746, `prep` 635, `reflex` 84, `pso_wait` 26, `gpu_wait` 17 |
| `prep_ms` when present (mean / p50 / p95 / max) | 20.7 / 13.7 / 27.8 / 1,088 ms | 17.7 / 15.3 / 29.0 / 742 ms |
| `thin_wait_ms` present (mean / p50 / p95 / max) | 26.7 / 10.9 / 63.9 / 850 ms | 28.6 / 16.8 / 72.7 / 4,415 ms |
| `gpu_wait_ms` present (mean / max) | 151.8 / 923 ms (252 events) | 255.9 / 1,162 ms (20 events) |
| `reflex_ms` present (mean / p95) | 12.6 / 30.6 ms | 9.4 / 30.6 ms |
| `copies_ms` / `copyback_ms` mean | 0.33 / 0.10 ms | 0.28 / 0.14 ms |
| `heapfeed_ms` / `residency_ms` mean | 0.46 / 0.06 ms | 0.65 / 0.05 ms |
| `sendprep` samples / calls / busy fraction | 219 / 177,515 / 0.56 | 2,560 / 2,678,720 / 0.544 |
| RAM working set p50 / free RAM min-p50 | 7,576 MB / 243-998 MB | 6,311 MB / 600-1,548 MB |
| Card used max / budget p50 | 6,709 / 6,992 MB | 6,712 / 6,941 MB |
| Streamed pool p50 / budget / pressure events | 2,546 / 3,977 MB / 12 | 2,643 / 3,977 MB / 96 |
| Heap moved p50 / dropped p50 | 165 MB / 3,280 | 3,824 MB / 26,941 |
| Shader shed count total | 23,637 | 8,509 |

Per-window tail lines in session 2 show 30-31 fps frames around 33 ms with
which `prep_ms` 10-12 ms and 4.8k-12k draws/frame; hitch lines of 65-136 ms
carry `prep_ms` 8-64.5 ms, `thin_wait_ms` 6.9-42.6 ms, and occasional
`reflex_ms` 0-34.1 ms. Card summaries show `card_mb` near budget
(6,283-6,712 / ~6,941-6,992 MB), `over_target_samples=550/900`,
`no_room=6,904`, `pool_mb=2,908/3,977`, `level=2`, `pipelines=13,167`.
`sendprep` per-5s lines report real positive `ms_gained_per_frame` (for
example 0.42-1.17 ms/frame at 02:04 with 1-3 groups per frame and
`outside_steps_ms_per_submission` ~0.6-1.3 ms), while the old scorecard
aggregate read `0.0` because it summed already-per-frame window values and
divided by total frames. The fixed scorecard reports frame-weighted averages:
**0.03 ms/frame** in session 1 and **0.21 ms/frame** in session 2 (positive
but small, confirming that send-as-prepared is not currently hiding most of
`prep_ms`).

### Execution-pipeline architecture map

```
Title render/worker threads
  -> ID3D12GraphicsCommandList / queue ExecuteCommandLists (larp-hle + larp-gpu)
  -> list.rs: list recording, cuts, memory-value waits, recycling
     -> list/thin.rs (deferred lists, default on):
          console words -> CHUNK=384-word recordings -> 8 translator workers
          (demand_above_normal, largest_first, early_priority/early_large)
          -> host lists; submission waits on translation (thin_wait_ms)
     -> queue.rs: submission ordering / submit-ahead, held lists and fences
  -> Host::submit (host.rs; serialized by SubmissionGuard):
       1. prepare_copies: snapshot relay line, gather deferred Step copy/refresh/
          fill/GpuWrite records into TLS SubmitCopies, optional card planning
       2. settle / relay waits where dependencies require
       3. thread-local scratch lists: object_send, pieces_send, small_send,
          heap_send (heapfeed), copy_batch (copy_stream planner)
       4. per-list run_deferred: replay deferred steps (title-buffer copies,
          refreshes, fills, host closures, declared shader writes)
       5. shadow::take_snapshots, card_before (card copies/compare), texture_send:
            mips_send -> mips::submission/land_needed/take (OPS mutex)
            texevents::take (global QUEUE mutex, filled_watch, uploads/mirrors/
              unbind/changed_mips) -> texture_drain (D3D12 barrier/copy list)
            card_before -> shadow copies, declared_writes
       6. close_prelude / prelude sends, copy queue flush, signal copies,
          sparse/poolheap tile mappings
       7. send_groups (ExecuteCommandLists groups + fence Signal) and
          async send-as-prepared split at closed boundaries (sendprep.rs)
       8. non-late synchronous path: wait for card event (gpu_wait_ms)
       9. card_back, hand_back; late path returns a Sent flight whose
          completion is landed on the relay thread: relay_card_back,
          relay_hand_back, release(flight) per flight (shadow range release),
          writes/signals; landed lists recycled
  -> GPU: graphics/compute queues, DLSS frame generation, Reflex pacing/
     frame warp, presentation (host present path)
```

Supporting subsystems on the same path:

- **Texture/mip residency and uploads** (`texevents.rs`, `mips.rs`,
  `texheap.rs`, `descriptor/stage.rs`): address-keyed registry, sharded
  texture reader threads (`texture_shards`), upload arena thread, uploads/
  mirrors/lingers/holds, mip handle ops queue, kept-mip store and background
  compaction (`CompactionMode::Worker`, `compact_textures`), filled-level
  watch every `WATCH_FRAMES=8` frames.
- **Streamed resource paging** (`pager.rs`, `larp-hle/src/modules/dstorage.rs`,
  `heapfeed.rs`, `cardmem.rs`): DStorage priority lanes and 4 workers, pager
  buddy allocator with elastic budget (3,977 MB), host texture heap placement
  and compaction, card budget/target pressure regulator and streaming
  pressure level, fed-heap scatter/direct feed.
- **CPU allocation/retirement**: mimalloc global allocator in `apps/larp`,
  TLS scratch reuse in `Host::submit`/`draw`/`sendprep`, retirement queues and
  release thread (`release_later`, copy lists, scratch chunks), slotfree
  deferred view-slot returns.
- **Translator/pipeline cache** (`larp-shader`, `pipeline.rs`,
  `shader_cache.rs`, `shader_replace.rs`, `apps/larp`): offline shader
  preparation (25,758 pipelines for 25,985 shaders in the 1.0.1 prep log),
  runtime PSO creation and bind trace (`pso_wait_ms`), shader cache shedding
  under memory pressure.
- **Launcher and loader** (`launcher/src-tauri`, `apps/larp`,
  `crates/larp-loader`, `larp-hle` settings/services): launcher constructs
  environment/args, checks overrides and starts `pulse.exe`; Play Boost closes
  a configured app list and requests services (needs elevation to stop
  services); loader handles image validation/patches and startup; in-game
  hooks/HLE provide filesystem, DStorage, input, settings. This layer is not
  on the measured per-frame hitch components; startup and prepare-mode work
  affect first-run time and pipeline cache readiness rather than steady-state
  frame cost.

### Findings: what is measured vs hypothesis

**Measured (current log and source):**

1. **The dominant steady-state cost is CPU-side command preparation and list
   translation, not GPU wait or copy bandwidth.** `prep_ms` (~17.7-20.7 ms mean
   when present; p95 ~29 ms) and `thin_wait_ms` (~28 ms mean; p95 ~64-73 ms)
   dominate hitch attribution in the long session (746 + 635 dominant events).
   `copies_ms`, `copyback_ms`, `heapfeed_ms` and `residency_ms` are each well
   under 1 ms on average in the same log. `gpu_wait_ms` is rare in the long
   session (17 dominant) but catastrophic when it occurs (up to 1.16 s).
2. **The workload is high draw count.** Gameplay reports 4.8k-12k draws per
   frame with base fps around 26-35. At 30 fps, 5k-10k draws leave only a few
   microseconds per draw of CPU budget; any per-draw descriptor resolution,
   barrier emission, state check or allocator call adds up directly in
   `prep_ms`.
3. **Deferred translation is active and waiting.** Logs show deferred lists
   default on with 8 translators on 16 threads (workers resolve to `cap6`);
   `thin_wait_ms` is present on nearly every hitch report and is the largest
   dominant hitch component in session 2. Send-as-prepared split is active
   (splits 3-120 per 5 s, 0 order violations) but average gain is ~1 ms/frame
   at best, not enough to hide a 15-20 ms preparation.
4. **VRAM sits at the target and the streaming regulator is active.** Card use
   is 6.3-6.7 GB against ~6.9-7.0 GB budget, over-target samples are common
   (`550/900` in the latest summary), streamed pool 2.5-3.0 GB of 3,977 MB, 96
   streaming-pressure transitions in session 2, `level` up to 2, `no_room`
   thousands, heap `moved_mb` p50 3.8 GB / dropped p50 26.9k over the long
   session. `refused=0` and `shortage=0`: the title's demand is admitted and
   pressure is handled by thinning/compaction, not by refusing loads.
5. **System RAM is tight and is an environmental amplifier.** Working set p50
   is 6.3-7.6 GB on a 15.9 GB machine; free RAM falls to 243-600 MB and stays
   under ~1.5 GB at median in the long session. Hard page faults/descheduling
   can inflate `prep_ms`/`thin_wait_ms` without any explicit wait in the
   runtime; this was already observed in the Dec 20 P0 run and remains likely.
6. **Hot-path per-submission fixed work still exists in source.** Every
   submission creates `CopyBatch::new()` instead of reusing TLS, locks the
   global `mips::OPS` mutex in `mips::take()` even when empty, locks
   `texevents::QUEUE` in `texevents::take()` and calls `filled_watch()` every
   submission (the watch itself is amortized over `WATCH_FRAMES=8`), and
   `release(flight)` on flight landing clones `flight.back` and performs
   linear `find`/`contains` scans per closed group. These are concrete overhead
   sites, but their absolute size relative to per-draw recording must be
   measured with diagnostic counters before claiming a gameplay delta.
7. **Scorecard instrumentation has a reporting defect.** `sendprep` aggregate
   `gained_ms_per_frame` is computed as a sum of per-window per-frame values
   divided by total frames, so it displays 0.0 despite positive per-window
   lines. This must be fixed before using the scorecard as an A/B acceptance
   metric.

**Hypotheses needing diagnostic capture, not assumptions:**

- **How much of `prep_ms` is D3D12 draw recording vs descriptor staging vs
  shadow refresh/copy-back vs texture event draining vs page faults.** The
  existing submit zones (`texture_send`, `card_before`, `steps of a list`, etc.)
  and diagnostics counters (`texevents::report`, `mips::line`, `pager::line`,
  `heapfeed::line`, `dstorage::stats`) are already present but were not
  captured cleanly for PULSE 1.0.1. Whole-session Tracy from Dec 20 had
  `submit: texture_send` 1,334.7 s / 471,379 calls / 2.83 ms mean and
  `texture events: take` 100.7 s, but that build/run included diagnostics and
  menu/prep work and is not comparable to release gameplay.
- **Whether `thin_wait_ms` is mostly translator worker scheduling contention,
  submit-thread descheduling from page faults, or host-side replay load inside
  translation.** Thread-count experiments in the old audit were confounded by
  drifted settings and are not reusable.
- **Whether compaction bursts (`moved_mb`/`dropped`) cause the long `prep_ms`
  tail or are merely correlated with streaming load.** Card summaries are on
  900-frame windows and too coarse for per-hitch attribution.
- **Whether shader/PSO waits are serialization or first-use compilation.** PSO
  waits are rare (29-31 events) but average 116-129 ms when present; pipeline
  count is ~13k, with 25.8k offline-prepared pipelines. Need the existing
  `bind_trace`/diagnostics path on a clean drive before changing lazy/full
  pipeline policy.

### Ranked bottlenecks and optimization candidates

Ranking is by expected impact on the measured gameplay profile and confidence
from current evidence. Each candidate is one logical change with its own A/B.

| Rank | Candidate | Evidence | Expected impact | Complexity / risk | Next validation |
| ---: | --- | --- | --- | --- | --- |
| 1 | **Per-draw/descriptor/command-recording cost inside `run_deferred`/`draw::bind`** | `prep_ms` 17.7-20.7 ms mean on 4.8k-12k draws/frame; `copies_ms` <0.4 ms so it is mostly command/descriptor/state work plus any faults | Largest potential base fps and tail win; target 10-25% of `prep_ms` after profiling | High: touches descriptor staging, state cache and D3D12 recording; must preserve views/barriers | Clean diag+Tracy drive or per-stage submit counters; inspect `steps of a list`, `draw: bind`, descriptor cache hit rates; then targeted fast path + unit/regression tests, visual check |
| 2 | **Deferred-list translation scheduling and wait** | `thin_wait_ms` dominant 746/1,516 hitches, mean 28.6 ms, p95 72.7 ms; 8 translators on 16 threads plus title/GPU/FG threads | Potentially large tail/1% low win; base fps only if translation is on critical path | Medium-high: concurrency, ordering, carries; thread policy is hardware-dependent | First remove RAM pressure and record translation worker/timeline stats in diagnostics; then A/B `LARP_THIN_SPIN_US`, thread count, inline policy as existing knobs; code change only after attribution |
| 3 | **Flight landing/release and per-submission fixed overhead** (`release_ranges` port, `mips::take`/`texevents::take` empty fast paths, TLS `CopyBatch`) | `release()` clones and scans declared ranges on every landing; global mutex lock per submission; per-submission allocation | Small-moderate CPU/allocator reduction, fewer priority inversions; likely low single-digit % of prep at best | Low: self-contained in `larp-gpu`; exact ordering/identity semantics required | Unit tests for range merge/identity/duplicate reports; `cargo test -p larp-gpu`; compare `prep_ms`/`pre_prep_ms` on locked route; keep only if measurable and no regressions |
| 4 | **VRAM/streaming compaction and heap churn pacing** | `moved_mb` p50 3.8 GB, dropped 26.9k, 96 pressure events, over-target 550/900, `no_room` 6,904; `refused=0` | Could reduce `prep_ms` spikes and texture-event stalls if movement/faults land in hitches; base fps unchanged if GPU-bound | Medium-high: risk of `no_room`, pop-in, memory regression; needs 8 GB / RTX+RX evidence | Diagnostics capture correlating moved/dropped windows with hitch `dt`/`prep_ms`/`thin_wait_ms`; then one pacing knob test (not budget raise, not #4251 eviction) |
| 5 | **System RAM pressure mitigation** | Free RAM 243-600 MB min, p50 998-1,548 MB; WS 6.3-7.6 GB on 16 GB; P0 hard-fault evidence | Likely reduces apparent `prep`/`thin_wait` tail without runtime risk | Low for harness/environment (close apps, Play Boost elevation); runtime pool/keep caps medium risk | Locked-route run with free RAM >2 GB before any runtime change; track pages-in/s and fault attribution |
| 6 | **PSO bind / pipeline preparation latency** | `pso_wait_ms` rare but 116-129 ms mean when present; 13k pipelines, full shader prep | Improves specific hitches/loading, not steady fps | Medium: pipeline cache correctness and shader manifest must stay intact | Existing bind trace/diagnostics during a clean drive; only then examine lazy/full policy or pipeline cache dedupe |
| 7 | **Launcher/backend startup and setup** | Launcher constructs child env/args and launches runtime; Play Boost stops 0 services when launcher is not elevated | Startup/UX only; not on measured per-frame path | Low impact for frame-time mission | Separate startup timing if requested; do not conflate with runtime gains |

**Not proposed without new evidence:** raising VRAM/streaming budgets or pool
size (`refused=0`), idle-texture eviction (#4251: device-hang risk and wrong
bottleneck), adding hardware-specific coefficients/paths, changing presets/
resolution/upscaler settings for a "win", or broad thread-count matrices on
unlocked runs.

### `thin_wait_ms` investigation (2026-12-23, after scatter)

`thin_wait_ms` is `HITCH_THIN_WAIT`, recorded once per deferred submission in
`Translation::finish` (`crates/larp-gpu/src/list/thin.rs`):
`total_us = elapsed - send_us`. The clock starts at the batch's `close` when
this thread may steal work, else at `finish`; `send_us` is the one early
prefix flush, so sending is excluded. It is not a GPU fence, a driver call or
a page-fault counter.

| Part of the interval | Code | Separately counted |
| --- | --- | --- |
| Closing the batch, placing recordings, locking `READY`, waking workers | `close`, `place`, `promote_pending` | `closed_us`, tracing only |
| Translating its lists itself | `finish`'s `run_inline` (`run_guarded`) | `inline_us`, tracing only |
| Sleeping for its own list (5 ms timeouts) | `wait_for_change` | `sleep_us`/`waits`, tracing only |
| Sleeping for another submission's list (2 ms timeouts) | `placed.waits` | same `sleep_us` |
| Queue locks, settle/prefix scans, sealing, flush bookkeeping | remainder | `other_us`, tracing only |

The sleep is a `Condvar::wait_timeout` on the recording's `moved` condition.
It ends when a translator finishes a chunk, or when the recording's list is
closed; workers are woken by `promote_pending`/`enqueue`, and a worker holding
a list a submission waits for is priority-boosted. It is a CPU wait for
translation progress, not for the GPU. It runs once per title submission and
the hitch line sums it over the frame.

Evidence from the current log (512 hitch lines across three sessions and
builds; hitch frames only): `thin_wait/dt` is p50 19.5%, p95 76.8%, and the
p50 `thin_wait` is 15.9 ms. Its mean share of the frame rises with draw volume:
18% at <=4k draws, 20% at 4-8k, 27% at 8-12k, 41% above 12k. That pattern fits
translation work or placement that scales with the number of lists, not a
fixed lock delay, but the counter cannot tell work from waiting: the log has
no breakdown because `LARP_THIN_TRACE_MS` was unset, and the 5 s scheduling
debug line is not captured at the configured log level.

To split it, `LARP_THIN_BREAKDOWN=1` (off by default; no clock is read when
off) now times each submission on the calling thread and logs one INFO line
every 5 s from the existing `scheduling_line`: per-frame `closed`, `inline`,
`sleep_own`, `sleep_other` and remainder `other` milliseconds, inline list
count, own/other wait counts, the longest submission and wait, and the
p50/p95/p99 of submission totals and of single waits (log2 buckets in
quarters, so a percentile is at most a quarter under the true value). For
own-list waits it also counts how many were woken, how many timed out, how
many slept while no worker owned the chunk, and the mean number of running
translators, which separates a scheduling gap from translation throughput.

Hypotheses the first breakdown run will separate, none decided yet:

- **Work, not waiting:** most of the interval is `inline_ms` because the
  submitting thread translates its own batch while workers are busy. The fix
  would be scheduling/parallelism, not removing a wait.
- **Own-list waits:** `sleep_own_ms` dominates and workers are not finishing
  chunks promptly; check worker count, wake count and priority inheritance.
- **Cross-submission waits:** `sleep_other_ms` dominates, i.e. lists shared
  with an earlier submission serialize this one; check `placed.waits` order.
- **Placement overhead:** `closed_ms`/`other_ms` dominate, pointing at the
  `READY` lock and the per-submission queue scans in `place`/`promote_pending`.

### Measurement and acceptance plan

1. **Harness correctness first (done for `sendprep`).** The scorecard
   `sendprep` aggregation is fixed and covered by a synthetic window-line
   regression test; verify any future fields preserve existing JSON
   compatibility.
2. **Reproducible baseline.** Use one locked save/route/settings/display and
   `scripts/pulse-run.ps1` for baseline and each candidate. Record exact build
   ID, settings, route/duration, system and GPU monitors, and `LARP_LOG=info`
   (plus a separate diagnostics/Tracy run with existing counters; never mix
   diagnostics overhead with release fps comparisons). Capture raw frame
   intervals if a profiling build allows it; otherwise report the scorecard's
   windowed p50/p95/p99, estimated 1% low, hitches/min and component sums with
   the known limitation.
3. **Per-change acceptance.** One logical change per run. Keep a change only
   if it improves the target metric (base fps mean/p50 or hitch/tail count)
   without regressing the other, correctness tests pass, and visual checks
   show no new artifacts/pop-in. Revert/flag-gate on neutral or negative
   results. For graphics-risky memory changes, check online and offline
   preparation, RTX and RX 6000+ with >=8 GB VRAM and fallbacks.
4. **Attribution before larger rewrites.** Before optimizing draw recording
   broadly, run one clean diagnostics drive to split `prep_ms` across
   `run_deferred` step kinds, descriptor staging/resolution, shadow copies,
   texture events, and blockers; split `thin_wait_ms` across worker
   availability, inline translation and page-fault stalls.

### Change log (2026-12-23 mission)

- **Audit baseline recorded** (this section). No defaults, budgets, scheduling
  or production runtime code changed in the audit itself.
- **Scorecard `sendprep` aggregation fixed** (`scripts/pulse-scorecard.py`,
  `scripts/tests/test_pulse_scorecard.py`): per-window `ms_gained_per_frame`
  and `sent_early_per_frame` are now frame-weighted before averaging, so the
  aggregate is a true per-frame average. Verified on the current log
  (session 1 = 0.03 ms/frame, session 2 = 0.21 ms/frame) and with a synthetic
  weighted-average regression test. This corrects measurement only; it does
  not change runtime behavior.
- **Flight-landing range merge optimization implemented** (`larp-gpu`
  `host.rs`, candidate 3 / first runtime increment): ported upstream `28dfec1`
  `release_ranges` so `release(flight)` borrows `flight.back` when there are
  no closed groups, indexes repeated shadow groups once batches grow, and
  deduplicates large range sets with a `FastSet` instead of repeated linear
  `clone`/`find`/`contains` scans. Preserves first-seen destination/range
  order, `Arc` pointer identity and duplicate race reporting. Added the
  `release_ranges_preserves_order_identity_and_duplicate_reports` unit test
  (passes). No behavior/default change; in-game A/B evidence for `prep_ms`/
  `pre_prep_ms` is still pending a locked-route run, so keep/revert is not yet
  decided by gameplay measurement.
- **Empty-queue fast paths for per-submission drains implemented**
  (`crates/larp-gpu/src/mips.rs`, `crates/larp-gpu/src/texevents.rs`, also
  candidate 3): added `OPS_PENDING` / `QUEUE_PENDING` lock-free hints so
  `mips::take()` and `texevents::take()` skip their global mutex when there is
  nothing queued. Producers publish the hint under the same lock that mutates
  the queue; drains clear it under that lock, so a racing producer can only
  defer its ops to the next drain, never lose them. Added focused unit tests
  (`empty_take_keeps_the_queue_hint_in_step_with_shows`,
  `queue_pending_reports_each_drained_collection`). Full `larp-gpu` lib tests
  pass; gameplay A/B for `prep_ms`/`pre_prep_ms` is still pending the
  locked-route run, so keep/revert is not yet decided by gameplay measurement.
- **Fed-snapshot slab wipe implemented** (`crates/larp-gpu/src/host.rs`,
  `barriers.rs`, `pipeline/manifest.rs`; candidate 1 `prep_ms`/recording path):
  ported upstream `025ee74` with the `32cab00` command-order step split. A
  prelude batch with at least four zero-padded snapshots now clears each
  touched slab span with one copy per 64 KiB, orders the payload copies behind
  the wipe with one copy-to-copy buffer barrier (`copies_again`), and skips the
  per-snapshot zero-tail `CopyBufferRegion` calls. Slots, bytes, barrier
  brackets and source lifetime are unchanged. `LARP_SNAPSHOT_WIPE=0` restores
  the old per-tail copies; the switch is runtime-only in the shader manifest.
  Added unit tests pinning span extent (including not clearing older batch
  slots), zero/payload command order, and unchanged final bytes; the WARP
  replay test now runs both copy and wipe forms on direct and compute lists.
  Full `larp-gpu` lib tests: 2,518 passed, 0 failed, 82 ignored. Upstream
  measured 1.3-1.9 ms less recording per frame on an RTX 3090 downtown;
  locked-route gameplay A/B on this machine is still pending, so keep/revert
  is not yet decided by gameplay measurement.
- **Local test build installed for gameplay A/B** (`f31b296bfc76-20261223133411`):
  fat-LTO release build from the dirty working tree with the three changes
  above, both core and launcher carrying the paired build ID. Installed
  `pulse.exe` SHA-256
  `5F56CAA24350C2CA4023071259D473923DA49DF5ACAE0F9EC8AFEEC35C5EC8F2`
  and paired `pulse-launcher.exe` SHA-256
  `0E96B1F9759448E35970B9E63A2C688FCC0F1787E88787A056A9B5EFBAF1AE6C`
  (Desktop copy updated to match). The previous installed test build
  `f31b296bfc76-20261223120804` is backed up in
  `%LOCALAPPDATA%\PULSE-backup-f31b296bfc76-20261223133411`; saves, settings,
  mods, runtimes and shader replacement were untouched. The pre-wipe gameplay
  log and scorecard are preserved in
  `C:\Users\Ali\pulse-perf\phase2-f31b296-20261223` as the comparison baseline.
- **Post-wipe gameplay session scored** (`f31b296bfc76-20261223133411`,
  log 14:01:42Z-14:07:15Z): 5.5 min including the 2.1 min full shader
  preparation, then 39 frame reports over 3.5 min of play. Settings line and
  loaded mod are identical to the pre-wipe session. Whole-session scorecard:
  fps mean 35.9 / p50 26.4 / p10 23.5, window interval p50/p95/p99
  35.2/48.1/59.0 ms, estimated 1% low 16.9, 67 hitches (19.3/min of play),
  dominant `prep_ms` 31 / `thin_wait_ms` 26, `prep_ms` present mean 24.33
  (p95 35.2), `thin_wait_ms` 34.64, WS p50 9252 MB, free RAM 318-593 MB,
  card 5897/7054 MB, streaming pressure 0. The handoff's 41.1 fps mean for
  the 58.8 min baseline aggregate is **not** a like-for-like comparison to
  this 3.5 min launch and is not used.
- **Matched control for the wipe** (`baseline-39reports.log` =
  the first 39 post-Play frame reports of the pre-wipe session,
  12:23:47Z-12:27:00Z, same 5 s cadence and settings; `postwipe-39reports.log`
  = 14:04:02Z-14:07:15Z): fps mean 36.8 -> 35.9, p50 27.6 -> 26.4, interval
  p50/p95/p99 34.3/44.8/56.6 -> 35.2/48.1/59.0 ms, hitches 45 -> 67,
  `prep_ms` present mean 22.91 -> 24.33, `thin_wait_ms` 40.65 -> 34.64, WS
  p50 8754 -> 9252 MB, free RAM 558-1410 -> 318-593 MB. The post-wipe run
  was in heavier scenes: draws/frame p50 4571 -> 7648, mean 4041 -> 5836.
  Reweighted to the post-wipe draw-band mix over shared bands
  (<1000/4000-6000/6000-8000/8000-10000, n=33), per-report `prep` mean
  11.27 -> 8.02 ms, fps mean 36.72 -> 38.19 and `ms/frame` mean
  38.65 -> 30.68. Excluding the <1000-draw menu band (n=22 vs 21), fps
  25.23 -> 26.11, `ms/frame` 49.81 -> 38.56 and `prep` 17.37 -> 12.29 ms.
  Direction is consistent with
  upstream `025ee74`/`32cab00`'s recording saving and no fps regression
  appears in the matched bands, but the baseline control includes its own
  first gameplay/streaming windows, the post-wipe sample is one 3.5 min run,
  and scene beyond draw count is uncontrolled.
- **Snapshot-wipe keep/revert:** keep in the development tree, opt-out
  `LARP_SNAPSHOT_WIPE=0`; not a verified gameplay win. Do not revert on this
  evidence (no attributable regression) and do not cite it as a win until a
  locked-route repeated A/B exists. Raw evidence and comparison helpers:
  `C:\Users\Ali\pulse-perf\phase2-f31b296-20261223\` (`postwipe-*`,
  `baseline-*`, `compare_postwipe.py`, `compare_39reports.py`).
- **Next runtime candidate: upstream `f1a1b73` fed-snapshot scatter
  dispatch** (`f1f32ec` is its default-enabled follow-up; both are ported
  below). The scored session still puts `prep_ms` at 31/67 dominant
  hitches and 24.3 ms present mean, the largest single component after
  `thin_wait_ms`, so the recording cost this removes is still worth testing.
  See the fedscatter entry below for the port and its verification.
- **Fed-snapshot scatter dispatch ported** (upstream `f1a1b73` plus `f1f32ec`;
  `crates/larp-gpu/src/host/fedscatter.rs`, `host.rs`, `barriers.rs`,
  `pipeline/manifest.rs`): with `LARP_SNAPSHOT_SCATTER` on (now the default,
  `=0` restores per-snapshot copies) a batch of at least 8 dword-aligned
  in-range snapshots writes a 16-byte entry per snapshot into the list's
  scratch memory and fills its slots with one compute dispatch per contiguous
  same-source/same-slab run (at most 8 runs), writing payload and zero tail in
  one dword store instead of the per-snapshot copies plus the slab wipe.
  `barriers::Capture::{Copy,Dispatch}` picks copy or compute
  (`COMPUTE_SHADING` / `SHADER_RESOURCE` / `UNORDERED_ACCESS`) barriers; every
  unaligned, too-large, <8-snapshot or >8-run batch, a failed shader compile
  or a missing scratch allocation falls back to the copy/wipe path unchanged.
  The shader is compiled in the `require_gameplay_device` prewarm; the env key
  is runtime-only in the manifest (identity unchanged). No shader sources or
  graphics settings changed. Verified: `larp-gpu` lib tests 2,520 passed,
  0 failed, 82 ignored (adds the fedscatter entry/planning unit tests and the
  extended WARP fed-prelude replay covering copy, wipe and dispatch on direct
  and compute lists); the replay passes with the default on and with
  `LARP_SNAPSHOT_SCATTER=0`. Gameplay A/B and visual checks are still pending,
  so this is a candidate, not a verified win.
- **Fed-snapshot scatter test build installed** (`f31b296bfc76-20261223171455`):
  fat-LTO release build (`RUSTFLAGS=-C target-cpu=x86-64-v3`, same profile as
  the published build) from the working tree with the fedscatter port and the
  same paired core/launcher build ID. `pulse.exe shader-key` exits 0 with
  `key manifest 4ec4aec68980c465` (unchanged). Installed `pulse.exe` SHA-256
  `677303225001C4E6DB9B0C79A1E06C6A720F6E7DD3AD2B854A1835EF799D9316`;
  `pulse-launcher.exe` and its Desktop copy SHA-256
  `320B48F60E17D3D9DA58BBF6C172ADE3E32706D6AEB398DBC54A9FBA88A13C31`.
  The previous `f31b296bfc76-20261223133411` core/launcher/Desktop copy is
  backed up in `%LOCALAPPDATA%\PULSE-backup-f31b296bfc76-20261223171455\`;
  saves, settings, mods, runtimes and shader replacement were untouched.
  Scatter is on by default in this build; `LARP_SNAPSHOT_SCATTER=0` restores
  the copy path.
- **Scatter gameplay session scored** (build `f31b296bfc76-20261223171455`,
  log 17:27:52Z-17:32:43Z; direct Play, no separate Prepare Shaders step).
  Whole session 4.8 min / 51 frame reports: fps mean 39.0, p50 30.5,
  p10 25.7; window interval p50/p95/p99 31.3/43.0/46.7 ms; estimated 1% low
  21.4; 30 hitches (6.2/min); dominant `thin_wait_ms` 17 / `prep_ms` 8;
  WS p50 9381 MB; free RAM 307-521 MB; card 5737/7060 MB; streaming
  pressure 0. `fed snapshots: one dispatch a batch` at 17:28:17Z confirms
  the scatter shader was made.
- **Scatter gameplay-only comparison**: the player was in gameplay from
  17:29:46Z-17:32:35Z (34 frame reports / 2.8 min); the control is the
  pre-scatter wipe build's gameplay-only window 14:05:03Z-14:07:15Z
  (27 reports / 2.2 min) with identical settings and mod. fps mean
  25.5 -> 29.2, p50 25.4 -> 29.0; window interval p50/p95/p99
  37.9/53.4/65.1 -> 34.0/45.7/52.0 ms; estimated 1% low 15.4 -> 19.2;
  hitches 56 (25.5/min) -> 23 (8.2/min) with dt p50 74.2 -> 69.6 and p99
  145.1 -> 141.5 ms; `prep_ms` present mean 20.54 -> 16.0 (p95 28.4 -> 25.1),
  `thin_wait_ms` 27.25 -> 21.53; WS p50 9732 -> 9554 MB, free RAM
  318-434 -> 307-362 MB. The scatter run was in lighter scenes: draws/frame
  p50 8276 -> 7134, mean 8427 -> 6848. Reweighted to the scatter run's
  draws/frame band mix over shared bands (n=31): fps 26.34 -> 28.42,
  `ms/frame` 38.32 -> 35.47, per-report `prep` 12.05 -> 9.56 ms. Per band:
  6000-8000 (9 vs 21 reports) 25.6 -> 28.3 fps and 12.4 -> 9.8 ms prep;
  8000-10000 (11 vs 4) 26.2 -> 24.9 fps but 12.4 -> 10.6 ms prep; the other
  bands have at most 6 scatter reports. Against the first pre-wipe gameplay
  window (26 reports) the band match is 25.57 -> 29.18 fps and
  16.58 -> 9.33 ms prep.
- **Scatter keep decision:** keep, default on (`LARP_SNAPSHOT_SCATTER=0`
  opts out). This is the first change in the phase with a consistent
  gameplay-only improvement in fps, per-frame preparing time and hitch
  rate, both raw and draws-band-adjusted; the observed 2.5-3.5 ms less
  preparing is larger than upstream's ~1 ms. Limits: one 2-3 min session
  per build, not a locked route/time-of-day, no repeated alternation, and
  no captured-frame visual regression check. Treat as measured candidate
  evidence, not a locked-route verified win; no commit or release on it.
  Raw evidence: `scatter-session.log`, `scatter-play.log`,
  `wipe-only-play.log`, `prewipe-play.log`, `*-scorecard.json` and
  `compare_scatter.py` in `C:\Users\Ali\pulse-perf\phase2-f31b296-20261223\`.
- **`thin_wait_ms` breakdown instrumentation added** (`crates/larp-gpu/src/list/thin.rs`,
  `pipeline/manifest.rs`; see the investigation subsection above):
  `LARP_THIN_BREAKDOWN=1` splits each deferred submission's time on the
  calling thread into placement/close, inline translation, waits for its own
  list and waits for another submission's list, with counts, maximum and
  p50/p95/p99, logged every 5 s. Off by default, no clock read when off, and
  runtime-only in the shader manifest (identity unchanged). Added unit tests
  for bucket bounds, percentile selection and sample aggregation. Full
  `larp-gpu` lib suite: 2,523 passed, 0 failed, 82 ignored. No scheduling
  behavior changed; the next step is one gameplay session with the switch on
  to attribute the wait before any scheduling change.
- **Breakdown build installed for the attribution run**
  (`f31b296bfc76-20261223182556`, includes the scatter work unchanged):
  installed `pulse.exe` SHA-256
  `7EA51D32CF5BFC89A54011E8FAA08D47F6EBCED41D5608D2D66E2F6F003C5471`
  and paired `pulse-launcher.exe` SHA-256
  `59FAEA5FAABF387252DEAB80CD16D880558C3BF542BBC3BFE25E0FCDDA2874E2`
  (Desktop copy updated). The previous scatter build is backed up in
  `%LOCALAPPDATA%\PULSE-backup-f31b296bfc76-20261223182556`; saves, settings,
  mods, runtimes and shader replacement untouched.
- **`thin_wait_ms` attributed** (breakdown run on `f31b296bfc76-20261223182556`,
  4.3 min, 46 five-second windows, `LARP_DEFER_LISTS=auto`, no Play Boost):
  20 windows had any waiting; over them 85.3% of the time inside `finish` was
  sleeping for its own list, 12.2% inline translation, 1.5% placement/close,
  1.0% other, and 0% waiting on another submission. One submitting thread,
  8 submissions/frame. Waits are millisecond-scale (mean ~1.8 ms,
  per-submission sleep p50 3.1-3.6 ms, p99 12-33 ms, max 236 ms), ~1.2 per
  frame in busy windows. So the dominant cost is genuine waiting for
  translators on the title's own recordings, not placement overhead, spin, or
  cross-submission serialization. Session scorecard: fps mean 36.4, p50 26.1,
  hitches 13.1/min, `thin_wait_ms` present mean 31.85, free RAM p50 697 MB.
  Because it ran `auto` deferral without Play Boost, it is an attribution run,
  not a production-default benchmark.
- **PC RAM floor for shadow card copies is opt-in again** (upstream
  `634fc126`, ported on `integration/vodka-v092-performance`):
  `host_ram_floor_mb` (`crates/larp-gpu/src/host.rs`) no longer auto-enables
  a 768 MiB floor on hosts with <= 16 GiB RAM; `LARP_HOST_RAM_FLOOR_MB`
  (positive MiB, bounded) turns it on, as in 0.9.0. This machine (15.9 GB)
  previously crossed the floor whenever free RAM fell under 768 MiB —
  common in the sessions above — and every big shadow mirrored then stayed
  host-only in PC memory for its life instead of promoting to a card copy,
  pinning RAM and adding CPU-snapshot writes. Upstream found no run gained
  from the automatic floor. Card placement remains budget-gated
  (`card_for` failure still falls back to the host copy), and the env key
  was already runtime-only in the shader manifest, so identity is
  unchanged. Verified: `host_ram`/`shadow` floor tests and the full
  `larp-gpu` lib suite pass (2,556 passed, 0 failed, 83 ignored); fast
  iteration build (`target\fast`, thin LTO) compiles. Locked-route
  gameplay A/B (free-RAM floor, pages-in/s, `prep_ms`/`thin_wait_ms`,
  hitches/min, visual pop-in check) is still pending; not a measured win
  yet, and the production build/profile and installed v1.0.1 are unchanged.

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
