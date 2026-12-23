"""Summarise PULSE / PULSE launcher.log runs into the performance scorecard.

Parses the per-frame reports the GPU layer already writes, so a change can be
compared before and after on the same machine without a profiler attached:

  * frame intervals between presents (shortest / median / p95 / p99 / longest)
    and an estimated 1% low from the median p99 interval;
  * base frames per second and draws per frame ("N fps, M ms/frame ... draws"),
    the cadence frame generation multiplies;
  * every "hitch: frame interval exceeded" line, attributed to the component
    that took the largest share of the interval;
  * streamed texture pressure, card memory and working-set samples;
  * Reflex pacing sleeps, deferred-list send preparation and shader shedding.

The intervals are per-report percentiles, not raw frames: medians below are
medians across reports, and the 1% low is estimated from the median P99
window. `--system-csv` / `--gpu-csv` summarise the one-second monitors that
`scripts/pulse-run.ps1` records alongside each run. Compare legs on the same
build, scene and capture window.

Usage:
    python scripts/pulse-scorecard.py LOG [LOG ...] [--system-csv CSV] [--gpu-csv CSV]
        [--json OUT] [--split-gap S]
    python scripts/pulse-scorecard.py --system-csv CSV --gpu-csv CSV
"""

from __future__ import annotations

import argparse
import csv
from dataclasses import dataclass, field
from datetime import datetime
import json
from pathlib import Path
import re
import statistics
from typing import Any

# Hitch components printed by `crates/larp-gpu/src/host.rs` (HITCH_*).
HITCH_COMPONENTS = (
    "present_ms",
    "dlssfg_ms",
    "prep_ms",
    "pre_prep_ms",
    "gpu_wait_ms",
    "thin_wait_ms",
    "reflex_ms",
    "frame_wait_ms",
    "heapfeed_ms",
    "pso_wait_ms",
    "residency_ms",
    "copies_ms",
    "copyback_ms",
)

TIMESTAMP = re.compile(r"^\[stderr\]\s+(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})")
PAIRS = re.compile(r"(\w+)=(-?[\d.]+)")
FPS = re.compile(r"(\d+(?:\.\d+)?) fps, (\d+(?:\.\d+)?) ms/frame")
DRAWS = re.compile(r"(\d+) draws/frame")
INTERVALS = re.compile(
    r"times between presents over (\d+) frames: shortest ([\d.]+) ms, median ([\d.]+), "
    r"95th percentile ([\d.]+), 99th ([\d.]+), longest ([\d.]+)"
)
REFLEX = re.compile(
    r"Reflex since the last line: (\d+) sleeps before a game tick, ([\d.]+) ms on average, "
    r"the longest ([\d.]+) ms"
)
SENDPREP = re.compile(
    r"send as prepared \(LARP_SEND_AS_PREPARED=\d+\) last \d+ s: frames=(\d+) calls=(\d+) "
    r"split_calls=(\d+) small_calls=(\d+) busy_calls=(\d+) groups_per_frame=([\d.]+) "
    r"sent_early_per_frame=([\d.]+) ms_gained_per_frame=([\d.]+)"
)
STAMP_FORMAT = "%Y-%m-%dT%H:%M:%S"


def _median(values: list[float]) -> float | None:
    return statistics.median(values) if values else None


def _pct(values: list[float], p: float) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, round((len(ordered) - 1) * p)))
    return ordered[index]


def _round(value: float | None, digits: int = 1) -> float | None:
    return None if value is None else round(value, digits)


def _seconds(stamp: str) -> float:
    return datetime.strptime(stamp, STAMP_FORMAT).timestamp()


@dataclass
class Session:
    label: str
    start: str | None = None
    end: str | None = None
    fps: list[float] = field(default_factory=list)
    ms_per_frame: list[float] = field(default_factory=list)
    draws: list[int] = field(default_factory=list)
    interval_median: list[float] = field(default_factory=list)
    interval_p95: list[float] = field(default_factory=list)
    interval_p99: list[float] = field(default_factory=list)
    interval_longest: list[float] = field(default_factory=list)
    hitches: list[dict[str, float]] = field(default_factory=list)
    reflex_sleeps: list[int] = field(default_factory=list)
    reflex_mean_ms: list[float] = field(default_factory=list)
    reflex_longest_ms: list[float] = field(default_factory=list)
    sendprep: dict[str, float] = field(default_factory=lambda: {
        "samples": 0, "frames": 0, "calls": 0, "busy_calls": 0,
        "gained_ms": 0.0, "sent_early": 0.0,
    })
    working_set_mb: list[float] = field(default_factory=list)
    free_ram_mb: list[float] = field(default_factory=list)
    card_mb: list[float] = field(default_factory=list)
    card_budget_mb: list[float] = field(default_factory=list)
    stream_pool_mb: list[float] = field(default_factory=list)
    stream_pool_budget_mb: list[float] = field(default_factory=list)
    stream_level: list[float] = field(default_factory=list)
    stream_refused: float = 0.0
    stream_shortage: float = 0.0
    streaming_pressure_events: int = 0
    shader_shed: list[int] = field(default_factory=list)
    heap_moved_mb: list[float] = field(default_factory=list)
    heap_dropped: list[float] = field(default_factory=list)

    def minutes(self) -> float | None:
        if not self.start or not self.end:
            return None
        span = (_seconds(self.end) - _seconds(self.start)) / 60.0
        return span if span > 0 else None

    def summary(self) -> dict[str, Any]:
        minutes = self.minutes()
        components: dict[str, dict[str, Any]] = {
            name: {"values_ms": [], "count": 0}
            for name in HITCH_COMPONENTS
        }
        dominant = {name: 0 for name in HITCH_COMPONENTS}
        dominant["other"] = 0
        for hitch in self.hitches:
            best, best_ms = "other", 0.0
            for name in HITCH_COMPONENTS:
                ms = hitch.get(name, 0.0)
                components[name]["values_ms"].append(ms)
                if ms > 0.05:
                    components[name]["count"] += 1
                if ms > best_ms:
                    best, best_ms = name, ms
            if best_ms < 1.0:
                best = "other"
            dominant[best] += 1
        for entry in components.values():
            values = entry.pop("values_ms")
            entry["ms"] = round(sum(values), 1)
            entry["mean_ms_all"] = _round(sum(values) / len(values), 2) if values else None
            entry["p50_ms"] = _round(_median(values), 2)
            entry["p95_ms"] = _round(_pct(values, 0.95), 2)
            entry["max_ms"] = _round(max(values), 1) if values else None
            entry["mean_ms_when_present"] = _round(
                sum(values) / entry["count"], 2) if entry["count"] else None

        total = len(self.hitches)
        dt = [hitch.get("dt_ms", 0.0) for hitch in self.hitches]
        p99_interval = _median(self.interval_p99)
        sendprep = self.sendprep
        return {
            "session": self.label,
            "start": self.start,
            "end": self.end,
            "minutes": _round(minutes),
            "fps": {
                "samples": len(self.fps),
                "mean": _round(statistics.fmean(self.fps)) if self.fps else None,
                "p10": _round(_pct(self.fps, 0.10)),
                "p50": _round(_median(self.fps)),
                "p90": _round(_pct(self.fps, 0.90)),
                "max": _round(max(self.fps)) if self.fps else None,
                "draws_per_frame_p50": _round(_median(self.draws), 0),
            },
            "frame_interval_ms": {
                "reports": len(self.interval_median),
                "median_p50": _round(_median(self.interval_median)),
                "p95_p50": _round(_median(self.interval_p95)),
                "p99_p50": _round(p99_interval),
                "longest_worst": _round(max(self.interval_longest)) if self.interval_longest else None,
                "one_percent_low_fps_estimate": (
                    _round(1000.0 / p99_interval) if p99_interval else None
                ),
            },
            "hitches": {
                "count": total,
                "per_minute": _round(total / minutes) if minutes and total else None,
                "dt_p50": _round(_median(dt)),
                "dt_p90": _round(_pct(dt, 0.90)),
                "dt_p99": _round(_pct(dt, 0.99)),
                "dt_max": _round(max(dt)) if dt else None,
                "dominant": {k: v for k, v in dominant.items() if v},
                "components": components,
            },
            "reflex": {
                "reports": len(self.reflex_sleeps),
                "sleeps_p50": _round(_median([float(x) for x in self.reflex_sleeps]), 0),
                "mean_ms_p50": _round(_median(self.reflex_mean_ms), 2),
                "longest_ms_worst": (
                    _round(max(self.reflex_longest_ms), 1) if self.reflex_longest_ms else None
                ),
            },
            "sendprep": {
                "samples": int(sendprep["samples"]),
                "calls": int(sendprep["calls"]),
                "busy_fraction": _round(
                    sendprep["busy_calls"] / sendprep["calls"], 3
                ) if sendprep["calls"] else None,
                "gained_ms_per_frame": _round(
                    sendprep["gained_ms"] / sendprep["frames"], 2
                ) if sendprep["frames"] else None,
            },
            "memory": {
                "working_set_mb_p50": _round(_median(self.working_set_mb), 0),
                "free_system_ram_mb_min": (
                    _round(min(self.free_ram_mb), 0) if self.free_ram_mb else None
                ),
                "free_system_ram_mb_p50": _round(_median(self.free_ram_mb), 0),
                "card_used_mb_max": _round(max(self.card_mb), 0) if self.card_mb else None,
                "card_budget_mb_p50": _round(_median(self.card_budget_mb), 0),
            },
            "streaming": {
                "pool_mb_p50": _round(_median(self.stream_pool_mb), 0),
                "pool_budget_mb_p50": _round(_median(self.stream_pool_budget_mb), 0),
                "level_p50": _round(_median(self.stream_level), 0),
                "refused": self.stream_refused,
                "shortage": self.stream_shortage,
                "pressure_events": self.streaming_pressure_events,
            },
            "heap": {
                "moved_mb_p50": _round(_median(self.heap_moved_mb), 0),
                "dropped_p50": _round(_median(self.heap_dropped), 0),
            },
            "shader_shed_count_total": sum(self.shader_shed),
        }


def _last_float(line: str, key: str, fallback: float) -> float:
    matches = re.findall(rf"\b{key}=(-?[\d.]+)", line)
    if not matches:
        return fallback
    try:
        return float(matches[-1])
    except ValueError:
        return fallback


def parse(paths: list[Path], split_gap: float) -> list[Session]:
    sessions: list[Session] = []
    current: Session | None = None
    last_second: float | None = None

    def start_session(label: str, ts: str | None) -> Session:
        return Session(label=label, start=ts, end=ts)

    for path in paths:
        with path.open(encoding="utf-8", errors="replace") as handle:
            for line in handle:
                match = TIMESTAMP.match(line)
                ts = match.group(1) if match else None
                if ts is not None:
                    second = _seconds(ts)
                    if current is None or (
                        split_gap > 0 and last_second is not None
                        and second - last_second > split_gap
                    ):
                        if current is not None:
                            sessions.append(current)
                        current = start_session(f"{path.name}:{ts}", ts)
                    elif current.fps and "pulse build version=" in line:
                        # A fresh title launch inside the gap window.
                        sessions.append(current)
                        current = start_session(f"{path.name}:{ts}", ts)
                    current.end = ts
                    last_second = second
                if current is None:
                    continue
                if "hitch: frame interval exceeded" in line:
                    current.hitches.append({k: float(v) for k, v in PAIRS.findall(line)})
                    continue
                match = INTERVALS.search(line)
                if match:
                    current.interval_median.append(float(match.group(3)))
                    current.interval_p95.append(float(match.group(4)))
                    current.interval_p99.append(float(match.group(5)))
                    current.interval_longest.append(float(match.group(6)))
                    continue
                match = FPS.search(line)
                if match:
                    current.fps.append(float(match.group(1)))
                    current.ms_per_frame.append(float(match.group(2)))
                    draws = DRAWS.search(line)
                    if draws:
                        current.draws.append(int(draws.group(1)))
                    continue
                match = REFLEX.search(line)
                if match:
                    current.reflex_sleeps.append(int(match.group(1)))
                    current.reflex_mean_ms.append(float(match.group(2)))
                    current.reflex_longest_ms.append(float(match.group(3)))
                    continue
                match = SENDPREP.search(line)
                if match:
                    current.sendprep["samples"] += 1
                    frames = int(match.group(1))
                    current.sendprep["frames"] += frames
                    current.sendprep["calls"] += int(match.group(2))
                    current.sendprep["busy_calls"] += int(match.group(5))
                    # These two fields are per-frame averages over the window;
                    # weight them by the window's frame count so the session
                    # value stays a per-frame average instead of dividing a
                    # sum of averages by total frames.
                    current.sendprep["sent_early"] += float(match.group(7)) * frames
                    current.sendprep["gained_ms"] += float(match.group(8)) * frames
                    continue
                if "card memory summary" in line:
                    fields = dict(PAIRS.findall(line))
                    for key, bucket in (
                        ("ram_mb", current.working_set_mb),
                        ("pc_ram_free_mb", current.free_ram_mb),
                        ("card_mb", current.card_mb),
                        ("budget_mb", current.card_budget_mb),
                        ("pool_mb", current.stream_pool_mb),
                        ("pool_budget_mb", current.stream_pool_budget_mb),
                        ("level", current.stream_level),
                        ("moved_mb", current.heap_moved_mb),
                        ("dropped", current.heap_dropped),
                    ):
                        if key in fields:
                            bucket.append(float(fields[key]))
                    current.stream_refused = _last_float(line, "refused", current.stream_refused)
                    current.stream_shortage = _last_float(line, "shortage", current.stream_shortage)
                    continue
                if "streaming pressure:" in line:
                    current.streaming_pressure_events += 1
                    continue
                match = re.search(r"shader translations: shed DXIL blobs.*?count=(\d+)", line)
                if match:
                    current.shader_shed.append(int(match.group(1)))
    if current is not None:
        sessions.append(current)
    return [s for s in sessions if s.hitches or s.fps or s.interval_median]


def _to_float(text: str) -> float | None:
    text = (text or "").strip()
    if not text:
        return None
    try:
        return float(text.replace(",", ""))
    except ValueError:
        return None


def _dist(values: list[float]) -> dict[str, Any]:
    if not values:
        return {"samples": 0}
    return {
        "samples": len(values),
        "mean": _round(statistics.fmean(values), 2),
        "p50": _round(_median(values), 2),
        "p95": _round(_pct(values, 0.95), 2),
        "max": _round(max(values), 2),
        "min": _round(min(values), 2),
    }


def parse_system_csv(path: Path) -> dict[str, Any]:
    """Summarise the typeperf CSV written by `scripts/pulse-run.ps1`."""
    with path.open(encoding="utf-8", errors="replace", newline="") as handle:
        rows = list(csv.reader(handle))
    if len(rows) < 3:
        return {"samples": 0}
    header = rows[0]
    columns: dict[str, int] = {}
    for index, name in enumerate(header[1:], start=1):
        # "\\PC-ALI\Memory\Available MBytes" -> "Memory\Available MBytes"
        short = re.sub(r"^\\\\[^\\]+\\", "", name)
        columns[short] = index
    series: dict[str, list[float]] = {name: [] for name in columns}
    cores: dict[str, list[float]] = {}
    for row in rows[2:]:
        if not row or not row[0]:
            continue
        for name, index in columns.items():
            if index >= len(row):
                continue
            value = _to_float(row[index])
            if value is None:
                continue
            series[name].append(value)
            if name.startswith("Processor(") and name.endswith(")\\% Processor Time"):
                core = name[len("Processor("):-len(")\\% Processor Time")]
                if core != "_Total":
                    cores.setdefault(core, []).append(value)

    def get(suffix: str) -> list[float]:
        for name, values in series.items():
            if name.endswith(suffix):
                return values
        return []

    committed_mb = [value / (1024 * 1024) for value in get("Memory\\Committed Bytes")]
    limit_mb = [value / (1024 * 1024) for value in get("Memory\\Commit Limit")]
    disk_read = [value * 1000.0 for value in get("PhysicalDisk(_Total)\\Avg. Disk sec/Read")]
    disk_write = [value * 1000.0 for value in get("PhysicalDisk(_Total)\\Avg. Disk sec/Write")]
    per_core = {core: _round(statistics.fmean(values), 1) for core, values in sorted(
        cores.items(), key=lambda item: int(item[0]) if item[0].isdigit() else 999)}
    busiest = max(per_core.items(), key=lambda item: item[1]) if per_core else None
    return {
        "samples": len(next(iter(series.values()), [])),
        "available_ram_mb": _dist(get("Memory\\Available MBytes")),
        "committed_mb": _dist(committed_mb),
        "commit_limit_mb": _round(_median(limit_mb), 0),
        "pages_input_per_sec": _dist(get("Memory\\Pages Input/sec")),
        "page_reads_per_sec": _dist(get("Memory\\Page Reads/sec")),
        "page_faults_per_sec": _dist(get("Memory\\Page Faults/sec")),
        "pagefile_pct": _dist(get("Paging File(_Total)\\% Usage")),
        "disk_read_latency_ms": _dist(disk_read),
        "disk_write_latency_ms": _dist(disk_write),
        "cpu_total_pct": _dist(get("Processor(_Total)\\% Processor Time")),
        "cpu_per_core_mean_pct": per_core,
        "busiest_core": {"core": busiest[0], "mean_pct": busiest[1]} if busiest else None,
    }


def parse_gpu_csv(path: Path) -> dict[str, Any]:
    """Summarise the nvidia-smi + process CSV written by `scripts/pulse-run.ps1`."""
    gpu: list[float] = []
    vram: list[float] = []
    ws: list[float] = []
    private: list[float] = []
    with path.open(encoding="utf-8", errors="replace", newline="") as handle:
        for row in csv.DictReader(handle):
            for key, bucket in (
                ("gpu_util_pct", gpu), ("vram_used_mb", vram),
                ("pulse_ws_mb", ws), ("pulse_private_mb", private),
            ):
                value = _to_float(row.get(key, ""))
                if value is not None and value >= 0:
                    bucket.append(value)
    return {
        "samples": len(gpu),
        "gpu_util_pct": _dist(gpu),
        "vram_used_mb": _dist(vram),
        "pulse_working_set_mb": _dist(ws),
        "pulse_private_mb": _dist(private),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="*", type=Path)
    parser.add_argument("--json", type=Path, default=None)
    parser.add_argument("--split-gap", type=float, default=300.0,
                        help="seconds between lines that start a new session (0 = never)")
    parser.add_argument("--system-csv", type=Path, default=None,
                        help="typeperf CSV from scripts/pulse-run.ps1")
    parser.add_argument("--gpu-csv", type=Path, default=None,
                        help="nvidia-smi/process CSV from scripts/pulse-run.ps1")
    args = parser.parse_args()
    if not args.logs and not args.system_csv and not args.gpu_csv:
        parser.error("give at least one log or monitor CSV")

    sessions = parse(args.logs, args.split_gap) if args.logs else []
    summaries = [session.summary() for session in sessions]
    report: dict[str, Any] = {"logs": [str(path) for path in args.logs], "sessions": summaries}
    if args.system_csv:
        report["system"] = parse_system_csv(args.system_csv)
    if args.gpu_csv:
        report["gpu"] = parse_gpu_csv(args.gpu_csv)
    if args.json:
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    for item in summaries:
        fps, interval = item["fps"], item["frame_interval_ms"]
        print(f"== {item['session']}  ({item['minutes']} min)")
        print(f"   fps mean={fps['mean']} p50={fps['p50']} p10={fps['p10']}"
              f" p90={fps['p90']}  (samples={fps['samples']}, draws/frame p50={fps['draws_per_frame_p50']})")
        print(f"   interval ms (median of window p50/p95/p99)={interval['median_p50']}/"
              f"{interval['p95_p50']}/{interval['p99_p50']} worst={interval['longest_worst']}"
              f"  1%low~{interval['one_percent_low_fps_estimate']} fps (estimated)")
        hitches = item["hitches"]
        print(f"   hitches={hitches['count']} ({hitches['per_minute']}/min)"
              f" dt p50={hitches['dt_p50']} p99={hitches['dt_p99']} max={hitches['dt_max']}"
              f"  dominant={hitches['dominant']}")
        top = sorted(
            ((name, stats) for name, stats in hitches["components"].items() if stats["count"]),
            key=lambda pair: -pair[1]["ms"],
        )
        print("   hitch cost: " + ", ".join(
            f"{name} {stats['ms']:.0f}ms/{stats['count']}" for name, stats in top[:5]))
        for name in ("thin_wait_ms", "prep_ms", "gpu_wait_ms"):
            stats = hitches["components"][name]
            print(f"   {name}: present={stats['count']}/{hitches['count']}"
                  f" mean_present={stats['mean_ms_when_present']} p50={stats['p50_ms']}"
                  f" p95={stats['p95_ms']} max={stats['max_ms']} sum={stats['ms']:.0f}ms")
        memory, streaming = item["memory"], item["streaming"]
        print(f"   ram ws={memory['working_set_mb_p50']}MB"
              f" free={memory['free_system_ram_mb_min']}..{memory['free_system_ram_mb_p50']}MB"
              f"  card={memory['card_used_mb_max']}/{memory['card_budget_mb_p50']}MB"
              f"  stream pool={streaming['pool_mb_p50']}/{streaming['pool_budget_mb_p50']}MB"
              f" level={streaming['level_p50']} pressure={streaming['pressure_events']}")
        print(f"   reflex mean={item['reflex']['mean_ms_p50']}ms"
              f" worst={item['reflex']['longest_ms_worst']}ms"
              f"  sendprep busy={item['sendprep']['busy_fraction']}"
              f" gained={item['sendprep']['gained_ms_per_frame']}ms/frame"
              f"  heap moved={item['heap']['moved_mb_p50']}MB")
    if len(summaries) > 1:
        print(f"-- sessions={len(summaries)}"
              f"  total hitches={sum(item['hitches']['count'] for item in summaries)}")
    system = report.get("system")
    if system and system.get("samples"):
        print("== system monitor")
        print(f"   samples={system['samples']}"
              f"  avail RAM MB mean={system['available_ram_mb'].get('mean')}"
              f" min={system['available_ram_mb'].get('min')}"
              f"  commit MB mean={system['committed_mb'].get('mean')}"
              f" max={system['committed_mb'].get('max')}"
              f" limit={system['commit_limit_mb']}")
        print(f"   pages input/s mean={system['pages_input_per_sec'].get('mean')}"
              f" p95={system['pages_input_per_sec'].get('p95')}"
              f"  page reads/s mean={system['page_reads_per_sec'].get('mean')}"
              f"  pagefile% mean={system['pagefile_pct'].get('mean')}")
        print(f"   cpu% mean={system['cpu_total_pct'].get('mean')}"
              f" p95={system['cpu_total_pct'].get('p95')}"
              f" busiest_core={system['busiest_core']}")
        print(f"   cpu cores mean%: {system['cpu_per_core_mean_pct']}")
        print(f"   disk read ms p95={system['disk_read_latency_ms'].get('p95')}"
              f" max={system['disk_read_latency_ms'].get('max')}")
    gpu = report.get("gpu")
    if gpu and gpu.get("samples"):
        print("== gpu monitor")
        print(f"   samples={gpu['samples']}"
              f"  gpu% mean={gpu['gpu_util_pct'].get('mean')}"
              f" p95={gpu['gpu_util_pct'].get('p95')}"
              f"  vram MB mean={gpu['vram_used_mb'].get('mean')}"
              f" max={gpu['vram_used_mb'].get('max')}"
              f"  pulse ws MB mean={gpu['pulse_working_set_mb'].get('mean')}"
              f" max={gpu['pulse_working_set_mb'].get('max')}"
              f" private max={gpu['pulse_private_mb'].get('max')}")


if __name__ == "__main__":
    main()
