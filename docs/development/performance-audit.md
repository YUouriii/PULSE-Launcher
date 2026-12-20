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
| Data | `%APPDATA%\app.skuza.vodka\logs\launcher.log`, 7 sessions (2026-12-19/20), 1469 hitch lines, 1680 frame reports |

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
The script samples once per second while `vodka.exe` runs:

- system (`<tag>-system.csv`, `typeperf.exe`): available RAM, committed bytes
  and commit limit, pages input/sec, page reads/sec, page faults/sec, paging
  file % usage, disk read/write latency, total and per-logical-core CPU;
- GPU (`<tag>-gpu.csv`, `nvidia-smi.exe` + process counters): GPU utilization,
  dedicated VRAM used, `vodka.exe` working set and private bytes.

Verification lines come from the run script and from `deferred lists: ...
threads=N` and `deferred lists (auto): ...` in the log slice. `pulse-run.ps1`
prints `OK` only when the requested thread count is in the log and (for
`auto`) the auto line is present; otherwise it prints `FAIL`/`WARN`. Files are
written under `%USERPROFILE%\pulse-perf\<tag>\` (`*-scorecard.json`,
`*-summary.txt`, the CSV monitors and the sliced log).

Results to fill from each `*-scorecard.json` (same route/duration per leg):

| Metric | baseline | auto-t6 | auto-t8 | auto-t10 |
| --- | --- | --- | --- | --- |
| base fps mean / p50 | | | | |
| 1% low (estimated from median P99 window) | | | | |
| frame interval ms p50 / p95 / p99 | | | | |
| hitches/min | | | | |
| `thin_wait_ms` mean present / p95 | | | | |
| `prep_ms` mean present / p95 | | | | |
| `gpu_wait_ms` total / max | | | | |
| free RAM min / pages input mean / CPU total mean | | | | |
| `vodka` WS mean-max / private max / GPU % mean / VRAM max | | | | |

Existing logs report window percentiles every ~5 s, not raw frame times, so a
measured 1% low is not available without a separate profiling build; the
estimate is the median of window P99s. `auto-t8` versus `baseline` isolates
`LARP_DEFER_LISTS=auto`; `auto-t6`/`auto-t10` then vary only thread count.

## Change log

| Date | Change | Measured impact |
| --- | --- | --- |
| 2026-12 | Added `scripts/pulse-scorecard.py` and this audit (analysis only) | No production code changed; baseline above |
| 2026-12 | `pulse-scorecard.py` adds monitor-CSV summaries and per-component p50/p95/max; added `scripts/pulse-run.ps1` run harness | Tooling only; no production code changed |
