#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const cwd = process.cwd();
const args = new Map();
for (let i = 2; i < process.argv.length; i++) {
  const a = process.argv[i];
  if (a.startsWith('--')) {
    const [k, v] = a.slice(2).split('=');
    args.set(k, v ?? process.argv[i + 1]?.startsWith('--') ? 'true' : process.argv[++i] ?? 'true');
  }
}
if (args.has('help')) {
  console.log(`Usage: node scripts/upstream-intel.mjs [--config scripts/upstream-intel.json] [--fetch] [--json out.json] [--md out.md]\n\nFetches upstream metadata (optional), compares commit ranges, and emits a structured PULSE review report. Never merges/applies changes.`);
  process.exit(0);
}

const configPath = path.resolve(cwd, args.get('config') ?? 'scripts/upstream-intel.json');
const cfg = JSON.parse(fs.readFileSync(configPath, 'utf8'));
const remote = args.get('remote') ?? cfg.upstreamRemote ?? 'origin';
const upstreamBranch = args.get('upstream-branch') ?? cfg.upstreamBranch ?? 'main';
const targetBranch = args.get('target-branch') ?? cfg.targetBranch ?? 'HEAD';
const doFetch = args.has('fetch');

function git(gitArgs, opts = {}) {
  return execFileSync('git', gitArgs, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], ...opts }).trim();
}
function gitTry(gitArgs) { try { return { ok: true, out: git(gitArgs) }; } catch (e) { return { ok: false, out: (e.stderr || e.message || String(e)).trim() }; } }

const remotes = git(['remote', '-v']).split(/\r?\n/).filter(Boolean);
const remoteLine = remotes.find(l => l.startsWith(remote + '\t') && l.includes('(fetch)'));
if (!remoteLine) {
  console.error(JSON.stringify({ error: `Configured upstream remote '${remote}' not found`, remotes }, null, 2));
  process.exit(2);
}
const upstreamRepo = cfg.upstreamRepo || (remoteLine.match(/\t(\S+)\s+\(fetch\)/)?.[1] ?? 'unknown');

let fetchResult = { attempted: false };
if (doFetch) {
  const r = gitTry(['fetch', '--no-tags', remote, upstreamBranch]);
  fetchResult = { attempted: true, ok: r.ok, command: `git fetch --no-tags ${remote} ${upstreamBranch}`, message: r.out || 'ok' };
  if (!r.ok) {
    console.error(JSON.stringify({ error: 'Upstream fetch failed', fetchResult, note: 'Working tree was not modified by this tool; fetch updates remote-tracking refs only when successful.' }, null, 2));
    process.exit(3);
  }
}

const upstreamRef = `${remote}/${upstreamBranch}`;
const head = git(['rev-parse', '--short', 'HEAD']);
const targetRef = targetBranch === 'HEAD' ? 'HEAD' : targetBranch;
const targetHead = git(['rev-parse', '--short', targetRef]);
const upstreamHeadRes = gitTry(['rev-parse', '--short', upstreamRef]);
if (!upstreamHeadRes.ok) {
  console.error(JSON.stringify({ error: `Cannot resolve upstream ref ${upstreamRef}`, hint: 'Run with --fetch or ensure remote-tracking ref exists.', details: upstreamHeadRes.out }, null, 2));
  process.exit(4);
}
const upstreamHead = upstreamHeadRes.out;

const countsRaw = git(['rev-list', '--left-right', '--count', `${targetRef}...${upstreamRef}`]);
const [aheadStr, behindStr] = countsRaw.split(/\s+/);
const ahead = Number(aheadStr || 0); // commits only in target
const behind = Number(behindStr || 0); // commits only in upstream

function parseCommits(range, limit = 200) {
  const fmt = '%H%x1f%h%x1f%an%x1f%ad%x1f%s%x1e';
  const out = gitTry(['log', '--date=short', `--max-count=${limit}`, `--pretty=format:${fmt}`, range]);
  if (!out.ok || !out.out) return [];
  return out.out.split('\x1e').map(s => s.trim()).filter(Boolean).map(rec => {
    const [sha, short, author, date, subject] = rec.split('\x1f');
    return { sha, short, author, date, subject };
  });
}
const newUpstreamCommits = parseCommits(`${targetRef}..${upstreamRef}`);
const localOnlyCommits = parseCommits(`${upstreamRef}..${targetRef}`);

function filesForCommit(sha) {
  const out = gitTry(['diff-tree', '--no-commit-id', '--name-only', '-r', sha]);
  return out.ok && out.out ? out.out.split(/\r?\n/).filter(Boolean) : [];
}

function classify(commit, files) {
  const rules = cfg.componentRules ?? [];
  const rejectPatterns = cfg.rejectPatterns ?? [];
  const hay = `${commit.subject}\n${files.join('\n')}`.toLowerCase();
  for (const rp of rejectPatterns) {
    if (new RegExp(rp.match, 'i').test(hay)) {
      return { decision: 'REJECT', component: 'policy', reason: rp.reason, impact: 'Do not import; conflicts with PULSE direction/policy.' };
    }
  }
  const matched = rules.filter(r => files.some(f => new RegExp(r.match).test(f)));
  if (matched.length === 0) {
    return { decision: 'REVIEW', component: 'unknown', reason: 'No component rule matched; manual review required.', impact: 'Potentially relevant but unclassified for PULSE.' };
  }
  // if touches multiple components, be conservative
  const components = [...new Set(matched.map(m => m.component))];
  const defaults = matched.map(m => m.default || 'REVIEW');
  let decision = 'REVIEW';
  if (defaults.every(d => d === 'ACCEPT')) decision = 'ACCEPT';
  else if (defaults.every(d => d === 'REJECT')) decision = 'REJECT';
  else if (defaults.includes('REVIEW') || new Set(defaults).size > 1) decision = 'REVIEW';
  else decision = defaults[0];
  // launcher/runtime touching PULSE-specific areas should never be auto-accepted
  if (components.includes('launcher') || components.includes('release')) decision = decision === 'REJECT' ? 'REJECT' : (decision === 'ACCEPT' ? 'ADAPT' : decision);
  const reason = `Matched component rule(s): ${components.join(', ')}. Heuristic classification only; inspect diff before action.`;
  const impact = matched.map(m => m.impact).filter(Boolean).join(' ');
  return { decision, component: components.join(','), reason, impact };
}

const classified = newUpstreamCommits.map(c => {
  const files = filesForCommit(c.sha);
  const cls = classify(c, files);
  return { ...c, files, ...cls };
});

const summary = {
  generatedAt: new Date().toISOString(),
  upstreamRepo,
  upstreamRemote: remote,
  upstreamBranch,
  upstreamRef,
  upstreamHead,
  targetBranch: targetRef,
  targetHead,
  aheadLocalOnly: ahead,
  behindUpstream: behind,
  newUpstreamCommitCount: classified.length,
  localOnlyCommitCount: localOnlyCommits.length,
  decisions: classified.reduce((acc, c) => { acc[c.decision] = (acc[c.decision]||0)+1; return acc; }, {}),
  fetch: fetchResult,
  note: 'Report is heuristic. No merge/cherry-pick/apply performed.'
};

function toMarkdown(report) {
  const lines = [];
  lines.push('# PULSE Upstream Intelligence Report');
  lines.push('');
  lines.push(`- Generated: ${report.summary.generatedAt}`);
  lines.push(`- Upstream: ${report.summary.upstreamRepo} (${report.summary.upstreamRef} @ ${report.summary.upstreamHead})`);
  lines.push(`- Target: ${report.summary.targetBranch} @ ${report.summary.targetHead}`);
  lines.push(`- Ahead (local-only): ${report.summary.aheadLocalOnly}`);
  lines.push(`- Behind (new upstream): ${report.summary.behindUpstream}`);
  lines.push(`- Fetch: ${report.summary.fetch.attempted ? (report.summary.fetch.ok ? 'ok' : 'failed') : 'not requested'}`);
  lines.push('');
  lines.push('## Decision summary');
  lines.push('');
  for (const k of ['ACCEPT','ADAPT','REJECT','REVIEW']) lines.push(`- ${k}: ${report.summary.decisions[k] || 0}`);
  lines.push('');
  lines.push('## New upstream commits');
  lines.push('');
  if (!report.newUpstreamCommits.length) lines.push('_No new upstream commits detected._');
  for (const c of report.newUpstreamCommits) {
    lines.push(`### ${c.short} — ${c.subject}`);
    lines.push(`- Decision: **${c.decision}**`);
    lines.push(`- Component: ${c.component}`);
    lines.push(`- Author/Date: ${c.author} / ${c.date}`);
    lines.push(`- Reason: ${c.reason}`);
    lines.push(`- PULSE impact: ${c.impact}`);
    lines.push(`- Files: ${c.files.length ? c.files.map(f=>`\`${f}\``).join(', ') : '(none)'}`);
    lines.push('');
  }
  lines.push('## Local-only commits (context)');
  lines.push('');
  if (!report.localOnlyCommits.length) lines.push('_None._');
  for (const c of report.localOnlyCommits.slice(0,20)) lines.push(`- ${c.short} ${c.subject}`);
  if (report.localOnlyCommits.length > 20) lines.push(`- ... (${report.localOnlyCommits.length - 20} more)`);
  lines.push('');
  lines.push('> Heuristic report only. Review diffs before accepting/adapting. No upstream changes were merged or applied.');
  return lines.join('\n');
}

const report = { summary, newUpstreamCommits: classified, localOnlyCommits };
const jsonOut = args.get('json');
const mdOut = args.get('md');
if (jsonOut) fs.writeFileSync(path.resolve(cwd, jsonOut), JSON.stringify(report, null, 2));
if (mdOut) fs.writeFileSync(path.resolve(cwd, mdOut), toMarkdown(report));

if (!jsonOut && !mdOut) {
  console.log(toMarkdown(report));
} else {
  console.log(JSON.stringify({ ok: true, json: jsonOut || null, md: mdOut || null, summary }, null, 2));
}
