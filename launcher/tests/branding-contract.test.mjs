import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'

const root = path.resolve(import.meta.dirname, '..')
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8')

test('diagnostics issue URL points to PULSE repo, not legacy PULSE repo', () => {
  const src = read('src-tauri/src/diagnostics.rs')
  assert.match(src, /https:\/\/github\.com\/YUouriii\/PULSE-Launcher\/issues\/new\?template=bug_report\.yml/)
  assert.doesNotMatch(src, /github\.com\/skuza-oss\/pulse\/issues/)
})

test('public support copy uses PULSE community naming', () => {
  const system = read('src/pages/system.ts')
  assert.match(system, /PULSE community/)
})

test('locale update/check strings do not mention removed git.gtahub.st mirror', () => {
  const dir = path.join(root, 'src/locales')
  for (const name of fs.readdirSync(dir).filter(f => f.endsWith('.ts'))) {
    const s = read(`src/locales/${name}`)
    assert.doesNotMatch(s, /git\.gtahub\.st/, `${name} still mentions git.gtahub.st`)
    assert.doesNotMatch(s, /"PULSE community"/, `${name} still has PULSE community key`)
  }
})

test('release contract stays PULSE-named in updater/build scripts', () => {
  const updater = read('src-tauri/src/updater.rs')
  assert.match(updater, /ASSET_NAME: &str = "pulse-win64.zip"/)
  assert.match(updater, /REPO: &str = "YUouriii\/PULSE-Launcher"/)
  const build = fs.readFileSync(path.resolve(root, '../scripts/build-release.ps1'), 'utf8')
  assert.match(build, /\$package = 'pulse-win64'/)
  assert.match(build, /\$setupName = 'PULSE-Setup.exe'/)
})
