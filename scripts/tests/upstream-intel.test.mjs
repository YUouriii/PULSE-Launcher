import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { execFileSync } from 'node:child_process'

const repo = path.resolve(import.meta.dirname, '../..')
const script = path.join(repo, 'scripts/upstream-intel.mjs')

test('upstream-intel reports configured upstream and structured decisions without applying changes', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'pulse-upstream-intel-'))
  const json = path.join(tmp, 'report.json')
  const md = path.join(tmp, 'report.md')
  const out = execFileSync(process.execPath, [script, '--config', 'scripts/upstream-intel.json', '--json', json, '--md', md], { cwd: repo, encoding: 'utf8' })
  const payload = JSON.parse(out)
  assert.equal(payload.ok, true)
  const report = JSON.parse(fs.readFileSync(json, 'utf8'))
  assert.equal(report.summary.upstreamRemote, 'origin')
  assert.ok(typeof report.summary.upstreamRepo === 'string' && report.summary.upstreamRepo.length > 0)
  assert.equal(report.summary.targetBranch, 'pulse/launcher-v1')
  assert.equal(typeof report.summary.aheadLocalOnly, 'number')
  assert.equal(typeof report.summary.behindUpstream, 'number')
  assert.ok(Array.isArray(report.newUpstreamCommits))
  for (const c of report.newUpstreamCommits) {
    assert.match(c.decision, /^(ACCEPT|ADAPT|REJECT|REVIEW)$/)
    assert.ok(c.reason)
    assert.ok('impact' in c)
  }
  const mdText = fs.readFileSync(md, 'utf8')
  assert.match(mdText, /# PULSE Upstream Intelligence Report/)
  assert.match(mdText, /No merge\/cherry-pick\/apply performed|No upstream changes were merged or applied/)
})
