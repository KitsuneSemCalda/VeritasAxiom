#!/usr/bin/env node
// The Observatory in a real browser: every tab renders, the way from an event to a decision and
// back keeps the filters, and text an agent wrote is shown and never run. Needs chromium and Node 22+.
//
//   cargo build -p veritas-engine && node scripts/observatory-browser.mjs [target/debug/veritas-engine]
//
// Everything lives in a temporary directory: a copy of the constitution with its own manifest, a
// state directory, a log, and a browser profile. The operator's own are never read.
import { spawn, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import { join, relative, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const engine = resolve(process.argv[2] || join(root, 'target/debug/veritas-engine'));
const HOSTILE = '<img src=x onerror=window.pwned=1>';
const dir = mkdtempSync(join(tmpdir(), 'veritas-observatory-'));
const running = [];
let failed = 0;
const check = (what, ok, seen) => { console.log((ok ? 'ok    ' : 'FAILED ') + what + (ok ? '' : ': ' + seen)); if (!ok) failed += 1; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
// Resolve with the first line of `stream` that matches.
const line = (stream, re) => new Promise((ok, no) => {
  let text = ''; const t = setTimeout(() => no(new Error('no ' + re + ' in: ' + text)), 20000);
  stream.on('data', (d) => { text += d; const m = text.match(re); if (m) { clearTimeout(t); ok(m); } });
});

try {
  cpSync(join(root, 'constitution'), join(dir, 'constitution'), { recursive: true });
  const files = readdirSync(join(dir, 'constitution'), { recursive: true }).map(String).filter((f) => f.endsWith('.md')).sort();
  writeFileSync(join(dir, 'manifest'), files.map((f) =>
    createHash('sha256').update(readFileSync(join(dir, 'constitution', f))).digest('hex') + '  ' + f.replaceAll('\\', '/')).join('\n') + '\n');
  for (const d of ['state', 'log', 'ledger', 'project', 'skills/hostile']) mkdirSync(join(dir, d), { recursive: true });
  writeFileSync(join(dir, 'skills/hostile/SKILL.md'), `---\nname: hostile\ndescription: ${HOSTILE}\n---\n`);
  const base = ['--constitution', join(dir, 'constitution'), '--manifest', join(dir, 'manifest'),
    '--state', join(dir, 'state'), '--log', join(dir, 'log')];
  const env = { PATH: process.env.PATH };
  const hook = (event, command, id) => spawnSync(engine, [...base, '--hook', event], { env, input: JSON.stringify({
    session_id: 's', tool_use_id: id, cwd: join(dir, 'project'), tool_name: 'Bash', tool_input: { command }, tool_response: { stdout: '' } }) });
  hook('pre-tool-use', 'git status', 'c1'); hook('post-tool-use', 'git status', 'c1');
  hook('pre-tool-use', 'git push --force', 'c2');
  // A claim whose statement is markup, through the real server.
  const mcp = (n, method, params) => JSON.stringify({ jsonrpc: '2.0', ...(n ? { id: n } : {}), method, params }) + '\n';
  spawnSync(engine, [...base, '--epistemic', join(dir, 'ledger')], { env, timeout: 20000, input:
    mcp(1, 'initialize', { protocolVersion: '2024-11-05', capabilities: {}, clientInfo: { name: 'b', version: '0' } })
    + mcp(0, 'notifications/initialized', {})
    + mcp(2, 'tools/call', { name: 'knowledge', arguments: { op: 'declare', entity: HOSTILE, kind: 'claim' } }) });

  const server = spawn(engine, [...base, '--epistemic', join(dir, 'ledger'), '--skills', join(dir, 'skills'), '--observatory'], { env });
  running.push(server);
  const [url] = await line(server.stdout, /http:\/\/\S+/);
  const chrome = spawn(process.env.CHROMIUM || 'chromium', ['--headless=new', '--remote-debugging-port=0', '--no-first-run',
    '--disable-background-networking', '--user-data-dir=' + join(dir, 'profile'), 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
  running.push(chrome);
  const [, port] = await line(chrome.stderr, /DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
  const [target] = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).filter((t) => t.type === 'page');
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
  let n = 0; const waiting = new Map(); const problems = [];
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id) { waiting.get(d.id)(d.result); waiting.delete(d.id); }
    if (d.method === 'Runtime.exceptionThrown') problems.push(d.params.exceptionDetails.exception?.description || d.params.exceptionDetails.text);
    if (d.method === 'Log.entryAdded' && d.params.entry.level === 'error' && !/favicon/.test(d.params.entry.url || '')) problems.push(d.params.entry.text);
  };
  const send = (method, params = {}) => new Promise((ok) => { n += 1; waiting.set(n, ok); ws.send(JSON.stringify({ id: n, method, params })); });
  const run = async (expression) => { const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails)); return r.result.value; };
  const text = () => run('document.getElementById("view").innerText');
  const settle = async (want) => { for (let i = 0; i < 100; i += 1) { if ((await text()).includes(want)) return true; await wait(50); } return false; };
  const press = (label) => run(`(() => { const b = [...document.querySelectorAll('button')].find((x) => x.textContent === ${JSON.stringify(label)}); if (!b) return false; b.click(); return true; })()`);
  await send('Runtime.enable'); await send('Log.enable'); await send('Page.enable');
  await send('Page.navigate', { url });
  check('the overview renders', await settle('Decisions by outcome'), await text());

  const tabs = await run('[...document.querySelectorAll("#tabs button")].map((b) => b.textContent)');
  for (const tab of tabs) {
    await press(tab); await wait(300);
    const shown = await text();
    check('tab ' + tab, shown.length > 20 && !shown.includes('Could not read'), shown);
  }

  await press('Timeline'); await settle('hook_pre_tool_use');
  await run(`(() => { const s = document.querySelector('select[aria-label=risk]'); s.value = 'critical'; s.dispatchEvent(new Event('change')); })()`);
  await wait(400);
  const rows = await run('document.querySelectorAll("#view tr").length');
  const id = await run('[...document.querySelectorAll("#view td button")].map((b) => b.textContent).find((t) => /^d[0-9a-f]{12}$/.test(t))');
  check('the risk filter leaves a decision to open', Boolean(id), await text());
  await press(id);
  check('the decision says why', await settle('Rules in the proof') && (await text()).includes('ask_human'), await text());
  check('and what ran in its request', (await text()).includes('veritas-proof'), await text());
  await press('back to Timeline'); await wait(400);
  check('going back keeps the filter', await run('document.querySelector("select[aria-label=risk]").value') === 'critical'
    && await run('document.querySelectorAll("#view tr").length') === rows, await text());

  await press('Inventory'); await settle('found');
  await run(`(() => { const s = document.querySelector('select[aria-label=kind]'); s.value = 'skill'; s.dispatchEvent(new Event('change')); })()`);
  check('markup in a skill is text', await settle(HOSTILE), await text());
  await press('Entities');
  check('markup in an entity is text', await settle(HOSTILE), await text());
  check('nothing an agent wrote became an element or ran', await run('window.pwned === undefined && document.querySelectorAll("#view img").length === 0'), 'it did');
  check('no page error and no policy violation', problems.length === 0, problems.join(' | '));
  // The policy itself, enforced by the browser: the same markup put in on purpose does not run.
  await run(`document.getElementById('view').insertAdjacentHTML('beforeend', ${JSON.stringify(HOSTILE)})`);
  await wait(300);
  check('the policy stops an inline handler even if one got in', await run('window.pwned === undefined'), 'it ran');
} finally {
  for (const p of running) p.kill();
  await wait(500);
  if (existsSync(dir)) rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
console.log(failed ? failed + ' failed' : 'all passed');
process.exit(failed ? 1 : 0);
