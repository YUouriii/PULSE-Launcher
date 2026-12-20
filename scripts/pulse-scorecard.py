"""Summarise PULSE / VODKA launcher.log runs into the performance scorecard.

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
medians across reports. Compare legs on the same build, scene and capture window.

Usage:
    python scripts/pulse-scorecard.py LOG [LOG ...] [--json OUT] [--split-gap S]
"""

from __future__ import annotations

import argparse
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
        components = {name: {"count": 0, "ms": 0.0} for name in HITCH_COMPONENTS}
        dominant = {name: 0 for name in HITCH_COMPONENTS}
        dominant["other"] = 0
        for hitch in self.hitches:
            best, best_ms = "other", 0.0
            for name in HITCH_COMPONENTS:
                ms = hitch.get(name, 0.0)
                if ms > 0.05:
                    components[name]["count"] += 1
                    components[name]["ms"] += ms
                if ms > best_ms:
                    best, best_ms = name, ms
            if best_ms < 1.0:
                best = "other"
            dominant[best] += 1
        for entry in components.values():
            entry["mean_ms_when_present"] = _round(
                entry["ms"] / entry["count"], 2) if entry["count"] else None
            entry["ms"] = round(entry["ms"], 1)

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
                    elif current.fps and "vodka build version=" in line:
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
                    current.sendprep["frames"] += int(match.group(1))
                    current.sendprep["calls"] += int(match.group(2))
                    current.sendprep["busy_calls"] += int(match.group(5))
                    current.sendprep["sent_early"] += float(match.group(7))
                    current.sendprep["gained_ms"] += float(match.group(8))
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path)
    parser.add_argument("--json", type=Path, default=None)
    parser.add_argument("--split-gap", type=float, default=300.0,
                        help="seconds between lines that start a new session (0 = never)")
    args = parser.parse_args()

    sessions = parse(args.logs, args.split_gap)
    summaries = [session.summary() for session in sessions]
    report = {"logs": [str(path) for path in args.logs], "sessions": summaries}
    if args.json:
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    for item in summaries:
        fps, interval = item["fps"], item["frame_interval_ms"]
        print(f"== {item['session']}  ({item['minutes']} min)")
        print(f"   fps p50={fps['p50']} p10={fps['p10']} p90={fps['p90']}"
              f"  draws/frame p50={fps['draws_per_frame_p50']}")
        print(f"   interval ms median={interval['median_p50']} p95={interval['p95_p50']}"
              f" p99={interval['p99_p50']} worst={interval['longest_worst']}"
              f"  1%low~{interval['one_percent_low_fps_estimate']} fps")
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


if __name__ == "__main__":
    main()
