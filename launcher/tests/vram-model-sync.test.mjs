import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import m from '../src/vram-model.json' with { type: 'json' }

// Single-source guard: the launcher fit model (vram-model.json, embedded
// by the Rust advisor via include_str) mirrors the engine constants named
// in pager.rs / mips.rs. This test pins the JSON fields to those const
// definitions; crates/larp-gpu/src/vram.rs tests pin the same consts from
// the Rust side. Constants with no engine twin — the measured base
// estimates (series_s/series_x, pro, amd), the native pool sizes (read
// from the title at runtime), the launcher's deliberately more
// conservative reserve and margins, and the RAM costs — are launcher
// policy by design and are not covered here.
const pager = readFileSync(new URL('../../crates/larp-gpu/src/pager.rs', import.meta.url), 'utf8')
const mips = readFileSync(new URL('../../crates/larp-gpu/src/mips.rs', import.meta.url), 'utf8')

const grab = (src, pattern, what) => {
  const match = src.match(pattern)
  assert.ok(match, `sync pattern not found for ${what}; update the pattern or the model`)
  return match
}

test('vram-model stream constants match pager.rs consts', () => {
  const split = grab(pager, /const STREAM_SPLIT_GIB: u64 = (\d+);/, 'split')
  assert.equal(m.split, Number(split[1]) * 1024, 'split (MiB) = STREAM_SPLIT_GIB in pager.rs')
  const divisor = grab(pager, /const STREAM_DIVISOR: u64 = (\d+);/, 'stream divisor')
  assert.equal(m.stream_divisor, Number(divisor[1]))
  const cap = grab(pager, /const STREAM_CAP: u64 = (\d+) << 20;/, 'stream cap')
  assert.equal(m.stream_cap_mib, Number(cap[1]))
  const wineDivisor = grab(pager, /const STREAM_WINE_DIVISOR: u64 = (\d+);/, 'wine divisor')
  assert.equal(m.stream_wine_divisor, Number(wineDivisor[1]))
  const wineCap = grab(pager, /const NVIDIA_WINE_MOST: u64 = (\d+) << 20/, 'wine cap')
  assert.equal(m.stream_wine_cap_mib, Number(wineCap[1]))
})

test('vram-model kept-mips constants match mips.rs consts', () => {
  const divisor = grab(mips, /const KEPT_DIVISOR: u64 = (\d+);/, 'kept divisor')
  assert.equal(m.kept_divisor, Number(divisor[1]))
  const min = grab(mips, /const KEPT_MIN: u64 = (\d+) << 20;/, 'kept min')
  assert.equal(m.kept_min, Number(min[1]))
  const max = grab(mips, /const KEPT_MAX: u64 = (\d+) << 20;/, 'kept max')
  assert.equal(m.kept_max, Number(max[1]))
})
