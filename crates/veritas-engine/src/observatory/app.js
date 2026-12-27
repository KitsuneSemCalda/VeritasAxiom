// Everything the page shows was written by an agent or a program, so every string goes in with
// textContent. Nothing here builds markup from text, evaluates text or runs an inline script, and the
// policy of the page would refuse it if it did.
'use strict';

const $ = (id) => document.getElementById(id);
const el = (tag, text, cls) => {
  const node = document.createElement(tag);
  if (text !== undefined && text !== null) node.textContent = String(text);
  if (cls) node.className = cls;
  return node;
};
const badge = (text, cls) => el('span', text, 'badge ' + String(cls || text).replace(/[^a-z_]/g, ''));
const api = (path) =>
  fetch('api/' + path, { credentials: 'omit', cache: 'no-store' }).then((r) => r.json());
const when = (s) => new Date(s * 1000).toLocaleString();
const clear = (node) => { while (node.firstChild) node.removeChild(node.firstChild); return node; };

function table(headers, rows, onclick) {
  const t = el('table');
  const head = el('tr');
  headers.forEach((h) => head.appendChild(el('th', h)));
  t.appendChild(head);
  rows.forEach((row) => {
    const tr = el('tr', null, onclick ? 'click' : '');
    row.cells.forEach((c) => {
      const td = el('td');
      td.appendChild(c instanceof Node ? c : document.createTextNode(c === null || c === undefined ? '' : String(c)));
      tr.appendChild(td);
    });
    if (onclick) tr.addEventListener('click', () => onclick(row));
    t.appendChild(tr);
  });
  return t;
}

function fail(view, data) {
  if (data && data.error) { view.appendChild(el('p', data.error, 'err')); return true; }
  return false;
}

// What a person was looking at, kept while they open a decision and come back.
const kept = { timeline: { offset: 0 }, inventory: { offset: 0 } };
const query = (state) => Object.entries(state)
  .filter(([, v]) => v !== '' && v !== null && v !== undefined)
  .map(([k, v]) => encodeURIComponent(k) + '=' + encodeURIComponent(v)).join('&');
const spent = (us) => (us >= 1000 ? (us / 1000).toFixed(1) + ' ms' : us + ' µs');
const instant = (ms) => new Date(ms).toLocaleString();
const button = (text, onclick) => { const b = el('button', text); b.addEventListener('click', onclick); return b; };

function chooser(filters, state, key, values, redraw) {
  const s = el('select'); s.setAttribute('aria-label', key);
  const any = el('option', 'any ' + key); any.value = ''; s.appendChild(any);
  values.forEach((v) => { const o = el('option', v); o.value = v; s.appendChild(o); });
  s.value = state[key] || '';
  s.addEventListener('change', () => { state[key] = s.value; restart(state); redraw(); });
  filters.appendChild(s);
}
// A changed filter starts again at the first page, read now.
function restart(state) { state.offset = 0; delete state.until; }

function pager(holder, data, state, redraw) {
  const p = el('p');
  if (data.offset > 0) p.appendChild(button('newer', () => { state.offset = Math.max(0, state.offset - 100); redraw(); }));
  if (data.next !== null && data.next !== undefined) p.appendChild(button('older', () => { state.offset = data.next; redraw(); }));
  holder.appendChild(p);
}

const CRATES = ['calc', 'classify', 'constitution', 'docs', 'engine', 'infer', 'knowledge', 'learn', 'library', 'proof'].map((c) => 'veritas-' + c);
const OPERATIONS = ['start', 'command', 'hook_pre_tool_use', 'hook_post_tool_use', 'hook_user_prompt_submit', 'hook_stop', 'infer', 'infer_explain', 'route', 'decide', 'knowledge', 'calc', 'constitution_get', 'constitution_load', 'tree_check', 'confined_write', 'library_open', 'library_query', 'skill_get', 'library_write', 'solve', 'explain', 'verify', 'classify', 'learn', 'decision_hook', 'decision_decide'];
const OUTCOMES = ['ok', 'refused', 'error', 'allow', 'allow_with_checks', 'ask_human', 'ask_owner', 'blocked_pending', 'deny'];
const RISKS = ['low', 'medium', 'high', 'critical', 'unknown', 'unrecorded', 'none'];

const views = {
  async Overview(view) {
    const o = await api('overview');
    view.appendChild(el('p', 'Constitution ' + o.constitution + '. This page only reads files; nothing here changes anything.', 'muted'));
    const cards = el('div', null, 'cards');
    const card = (title, value) => { const c = el('div', null, 'card'); c.appendChild(el('b', value)); c.appendChild(el('span', title, 'muted')); cards.appendChild(c); };
    if (o.ledger && !o.ledger.error) { card('entities', o.ledger.entities); card('ledger records', o.ledger.records); }
    card('decisions shown', o.decisions.shown); card('program profiles', o.profiles); card('promotion candidates', o.promotion_candidates);
    view.appendChild(cards);
    if (o.ledger && o.ledger.error) { view.appendChild(el('h2', 'Ledger')); view.appendChild(el('p', o.ledger.error, 'err')); }
    else if (o.ledger) {
      view.appendChild(el('h2', 'Entities by label'));
      const row = el('p');
      Object.entries(o.ledger.by_label).forEach(([k, v]) => { row.appendChild(badge(k + ' ' + v, k)); row.appendChild(document.createTextNode(' ')); });
      view.appendChild(row);
      view.appendChild(el('p', 'Chain: ' + o.ledger.chain, 'muted'));
    }
    view.appendChild(el('h2', 'Decisions by outcome'));
    const d = el('p');
    Object.entries(o.decisions.by_decision).forEach(([k, v]) => { d.appendChild(badge(k + ' ' + v, k)); d.appendChild(document.createTextNode(' ')); });
    view.appendChild(d);
  },

  async Timeline(view) {
    const state = kept.timeline;
    const filters = el('div', null, 'filters'); view.appendChild(filters);
    const holder = el('div'); view.appendChild(holder);
    const draw = async () => {
      const t = await api('timeline?' + query(state));
      clear(holder);
      if (fail(holder, t)) return;
      state.until = t.until;
      if (t.log_error) holder.appendChild(el('p', 'Activity log: ' + t.log_error + '. Only the record of decisions is shown.', 'err'));
      if (t.log_lines_skipped) holder.appendChild(el('p', t.log_lines_skipped + ' log lines are not events and are not shown.', 'err'));
      holder.appendChild(el('p', t.shown ? (t.offset + 1) + ' to ' + (t.offset + t.shown) + ' of ' + t.total : 'nothing matches', 'muted'));
      const rows = t.rows.map((r) => ({ cells: [instant(r.at), r.crate, r.operation, badge(r.outcome),
        r.code || '', r.risk, r.duration_us === undefined ? '' : spent(r.duration_us) + (r.calls > 1 ? ' in ' + r.calls + ' calls' : ''),
        r.decision ? button(r.decision, () => showDecision(r.decision, 'Timeline')) : '', r.id || ''] }));
      holder.appendChild(table(['when', 'crate', 'operation', 'outcome', 'code', 'risk', 'time', 'decision', 'request'], rows));
      pager(holder, t, state, draw);
    };
    chooser(filters, state, 'crate', CRATES, draw); chooser(filters, state, 'operation', OPERATIONS, draw);
    chooser(filters, state, 'risk', RISKS, draw); chooser(filters, state, 'outcome', OUTCOMES, draw);
    ['from', 'to'].forEach((key) => {
      const i = el('input'); i.type = 'datetime-local'; i.setAttribute('aria-label', key);
      if (state[key]) i.value = new Date(state[key] - new Date(state[key]).getTimezoneOffset() * 60000).toISOString().slice(0, 16);
      i.addEventListener('change', () => { state[key] = i.value ? new Date(i.value).getTime() : ''; restart(state); draw(); });
      filters.appendChild(i);
    });
    filters.appendChild(button('now', () => { restart(state); draw(); }));
    await draw();
  },

  async Inventory(view) {
    const state = kept.inventory;
    const filters = el('div', null, 'filters'); view.appendChild(filters);
    const holder = el('div'); view.appendChild(holder);
    const detail = el('div'); view.appendChild(detail);
    const draw = async () => {
      const d = await api('inventory?' + query(state));
      clear(holder);
      if (fail(holder, d)) return;
      Object.entries(d.unavailable).forEach(([k, v]) => holder.appendChild(el('p', k + ' unavailable: ' + v, 'err')));
      holder.appendChild(el('p', d.total + ' found', 'muted'));
      holder.appendChild(table(['kind', 'name', 'about', 'entities', 'decisions that used it'], d.items.map((x) => {
        const links = el('span');
        x.entities.forEach((n) => links.appendChild(button(n, () => showEntity(detail, n))));
        return { cells: [x.kind, x.name, x.detail, links, x.decisions || ''] };
      })));
      pager(holder, d, state, draw);
    };
    chooser(filters, state, 'kind', ['crate', 'rule', 'skill', 'library', 'capability', 'learned'], draw);
    const text = el('input'); text.placeholder = 'search'; text.value = state.q || '';
    text.addEventListener('change', () => { state.q = text.value; restart(state); draw(); });
    filters.appendChild(text);
    await draw();
  },

  async Health(view) {
    const h = await api('health');
    if (fail(view, h)) return;
    view.appendChild(el('p', h.meaning + '.', 'muted'));
    if (h.silent.length) view.appendChild(el('p', 'No line yet from: ' + h.silent.join(', '), 'muted'));
    if (h.lines_skipped) view.appendChild(el('p', h.lines_skipped + ' lines are not events and are not counted.', 'err'));
    view.appendChild(table(['crate', 'operation', 'ok', 'refused', 'errors', 'median', '95%', 'slowest', 'last'],
      h.rows.map((r) => ({ cells: [r.crate, r.operation, r.ok, r.refused, r.errors, spent(r.median_us), spent(r.p95_us), spent(r.max_us), instant(r.last)] }))));
  },

  async Interventions(view) {
    const d = await api('interventions');
    if (fail(view, d)) return;
    const u = d.only_not_in_the_lists;
    view.appendChild(el('p', d.meaning + '.', 'muted'));
    view.appendChild(table(['tool calls', 'passed in silence', 'required approval', 'check the agent can meet', 'only not in the lists', 'of these: asked again in the session', 'ran afterwards', 'nothing seen afterwards', 'cannot be linked'],
      [{ cells: [d.calls, d.passed_in_silence, d.required_approval, d.check_the_agent_can_meet, u.total, u.same_tool_and_shape_again_in_the_session, u.ran_afterwards, u.nothing_seen_afterwards, u.cannot_be_linked] }]));
    [['By reason', u.by_reason], ['By tool', u.by_tool], ['By shape', u.by_shape]].forEach(([title, list]) => {
      view.appendChild(el('h2', title));
      view.appendChild(table(['', 'questions'], list.map((x) => ({ cells: [x.name, x.times] }))));
    });
  },

  async Replays(view) {
    const d = await api('replays');
    if (fail(view, d)) return;
    view.appendChild(el('p', d.meaning + '.', 'muted'));
    const cases = (list) => { const c = el('span'); (list || []).forEach((x) => c.appendChild(button(x.decision + ' (' + (x.recorded_outcome || 'outcome not recorded') + ')', () => showDecision(x.decision, 'Replays')))); return c; };
    view.appendChild(table(['report', 'cases from', 'errors corrected', 'regressions', 'unchanged (wrong/right)', 'insufficient evidence', 'corrected cases', 'regression cases'],
      d.replays.map((r) => ({ cells: [String(r.report).slice(0, 12), r.partition, r.corrected, r.regressions,
        r.unchanged ? r.unchanged.still_wrong + '/' + r.unchanged.still_right : '', r.cases ? r.cases.insufficient_evidence : '',
        r.cases_hidden ? 'hidden: test partition' : cases(r.corrected_cases), r.cases_hidden ? 'hidden: test partition' : cases(r.regression_cases)] }))));
  },

  async Entities(view) {
    const data = await api('entities');
    if (fail(view, data)) return;
    const filters = el('div', null, 'filters');
    const label = el('select'); ['all', 'verified', 'supported', 'unverified', 'unknown', 'stale', 'contradicted', 'refuted'].forEach((l) => label.appendChild(el('option', l)));
    const text = el('input'); text.placeholder = 'filter by name';
    filters.appendChild(label); filters.appendChild(text);
    view.appendChild(filters);
    view.appendChild(el('p', data.shown + ' of ' + data.total + ' entities', 'muted'));
    const holder = el('div'); const detail = el('div');
    view.appendChild(holder); view.appendChild(detail);
    const draw = () => {
      const rows = data.entities
        .filter((e) => (label.value === 'all' || e.label === label.value) && e.name.includes(text.value))
        .map((e) => ({ name: e.name, cells: [e.name, e.kind, badge(e.label), e.verification + ' / ' + e.standing + ' / ' + e.freshness, e.statement || ''] }));
      clear(holder).appendChild(table(['entity', 'kind', 'label', 'verification / standing / freshness', 'statement'], rows, (r) => showEntity(detail, r.name)));
    };
    label.addEventListener('change', draw); text.addEventListener('input', draw); draw();
  },

  async Graph(view) {
    const g = await api('graph');
    if (fail(view, g)) return;
    view.appendChild(el('p', g.shown + ' of ' + g.total + ' entities. An arrow runs from a premise to what it supports; a dashed red line is a conflict.', 'muted'));
    const layer = {}; const into = {};
    g.edges.forEach((e) => { (into[e.to] = into[e.to] || []).push(e.from); });
    const depth = (id, seen) => { if (layer[id] !== undefined) return layer[id]; if (seen[id]) return 0; seen[id] = true;
      layer[id] = Math.max(-1, ...(into[id] || []).map((p) => depth(p, seen))) + 1; return layer[id]; };
    g.nodes.forEach((n) => depth(n.id, {}));
    const cols = {}; g.nodes.forEach((n) => { (cols[layer[n.id]] = cols[layer[n.id]] || []).push(n); });
    const pos = {}; let height = 80;
    Object.entries(cols).forEach(([l, list]) => list.forEach((n, i) => { pos[n.id] = [60 + l * 220, 30 + i * 38]; height = Math.max(height, 60 + i * 38); }));
    const NS = 'http://www.w3.org/2000/svg'; const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 ' + (120 + Object.keys(cols).length * 220) + ' ' + height);
    const line = (a, b, dashed) => { if (!pos[a] || !pos[b]) return; const l = document.createElementNS(NS, 'line');
      l.setAttribute('x1', pos[a][0]); l.setAttribute('y1', pos[a][1]); l.setAttribute('x2', pos[b][0]); l.setAttribute('y2', pos[b][1]);
      l.setAttribute('stroke', dashed ? '#cf222e' : '#8c959f'); if (dashed) l.setAttribute('stroke-dasharray', '4'); svg.appendChild(l); };
    g.edges.forEach((e) => line(e.from, e.to, false)); g.conflicts.forEach((c) => line(c.a, c.b, true));
    const colors = { verified: '#1a7f37', supported: '#0969da', unverified: '#6e7781', unknown: '#8c959f', stale: '#9a6700', contradicted: '#cf222e', refuted: '#82071e' };
    const detail = el('div');
    g.nodes.forEach((n) => { const grp = document.createElementNS(NS, 'g'); grp.setAttribute('class', 'node');
      const c = document.createElementNS(NS, 'circle'); c.setAttribute('cx', pos[n.id][0]); c.setAttribute('cy', pos[n.id][1]); c.setAttribute('r', 7);
      c.setAttribute('fill', colors[n.label] || '#8c959f');
      const t = document.createElementNS(NS, 'text'); t.setAttribute('x', pos[n.id][0] + 11); t.setAttribute('y', pos[n.id][1] + 4); t.textContent = n.id;
      grp.appendChild(c); grp.appendChild(t); grp.addEventListener('click', () => showEntity(detail, n.id)); svg.appendChild(grp); });
    view.appendChild(svg); view.appendChild(detail);
  },

  async Ledger(view) {
    const l = await api('ledger?limit=300');
    if (fail(view, l)) return;
    view.appendChild(el('p', l.total + ' records (' + l.omitted_older + ' older not shown). ' + l.chain + '.', 'muted'));
    const rows = l.records.slice().reverse().map((r) => ({ cells: [r.seq, r.entity, r.axis, r.from + ' → ' + r.to, r.rule,
      badge(r.origin, r.origin === 'agent_declared' ? 'agent' : 'verified'), r.justification, r.hash] }));
    view.appendChild(table(['#', 'entity', 'axis', 'step', 'rule', 'origin', 'why', 'hash'], rows));
  },

  async Decisions(view) {
    const d = await api('decisions?limit=1000');
    if (fail(view, d)) return;
    const filters = el('div', null, 'filters');
    const outcome = el('select'); ['all', 'allow', 'allow_with_checks', 'ask_human', 'ask_owner', 'blocked_pending', 'deny'].forEach((l) => outcome.appendChild(el('option', l)));
    const session = el('select'); session.appendChild(el('option', 'all sessions'));
    [...new Set(d.decisions.map((x) => x.session))].forEach((s) => session.appendChild(el('option', s)));
    filters.appendChild(outcome); filters.appendChild(session); view.appendChild(filters);
    view.appendChild(el('p', 'What the hook and decide decided, newest first. Command words are never recorded, only their shape.', 'muted'));
    const holder = el('div'); view.appendChild(holder);
    const detail = el('div'); view.appendChild(detail);
    const draw = () => {
      const rows = d.decisions.slice().reverse()
        .filter((x) => (outcome.value === 'all' || x.decision === outcome.value) && (session.value === 'all sessions' || x.session === session.value))
        .map((x) => ({ cells: [button(when(x.at), () => showDecision(x.id, 'Decisions')), x.source, x.session, x.tool, x.commands.join(' ; '), x.actions.join(', '), badge(x.decision),
          x.per_action.map((p) => p[0] + ':' + p[1]).join(', '), x.owed.map((o) => o[0] + ' (' + o[1] + ')').join(', '),
          consultedCell(d.entities, x.consulted || [], detail)] }));
      clear(holder).appendChild(table(['when', 'by', 'session', 'tool', 'command', 'actions', 'decision', 'per action', 'owed', 'consulted'], rows));
    };
    outcome.addEventListener('change', draw); session.addEventListener('change', draw); draw();
  },

  async Profiles(view) {
    const p = await api('profiles');
    if (fail(view, p)) return;
    view.appendChild(el('p', 'What each program printed for --help, read in a sandbox. A profile allows nothing.', 'muted'));
    view.appendChild(table(['program', 'path', 'digest', 'subcommands', 'flags', 'names that suggest risk', 'authority'],
      p.profiles.map((x) => ({ cells: [x.name, x.path, x.digest, x.subcommands, x.flags, x.suspected.map((s) => s.word + ' (' + s.class + ')').join(', '), x.authority] }))));
  },

  async Promotions(view) {
    const p = await api('promotions');
    if (fail(view, p)) return;
    view.appendChild(el('p', p.meaning + '. Nothing is added to the constitution for you.', 'muted'));
    view.appendChild(table(['shape', 'asked', 'first', 'last'], p.candidates.map((c) => ({ cells: [c.shape, c.asked, when(c.first), when(c.last)] }))));
  },

  async Learned(view) {
    const l = await api('learned');
    if (fail(view, l)) return;
    view.appendChild(el('p', l.meaning + '. Nothing is added to the constitution for you.', 'muted'));
    view.appendChild(table(['report', 'checked', 'rules', 'train (tp/fp/fn/tn)', 'held out (tp/fp/fn/tn)', 'search stopped early', 'limits (candidates/solves/steps)', 'dropped (support/false pos.)', 'not judged', 'sources (label: pos/neg)'],
      l.reports.map((r) => {
        if (!r.valid) return { cells: [r.file, badge('invalid', 'agent'), r.why, '', '', '', '', '', '', ''] };
        const s = r.summary;
        const m = (x) => [x.true_positives, x.false_positives, x.false_negatives, x.true_negatives].join('/');
        // Reports written before format v2 do not have these fields: say so, do not show zeros.
        const old = 'not recorded (older report)';
        const b = s.budget ? [s.budget.max_candidates, s.budget.max_evaluations, s.budget.max_steps].join('/') : old;
        const d = s.rejected ? s.rejected.below_min_support + '/' + s.rejected.over_max_false_positives : old;
        const n = s.rejected ? String(s.rejected.not_judged_out_of_steps) : old;
        const src = s.sources ? s.sources.map((x) => x.source + ': ' + x.positives + '/' + x.negatives).join('; ') : old;
        return { cells: [r.id.slice(0, 12), badge('id matches text', 'verified'), s.hypothesis.map((h) => h.clause).join(' ; '), m(s.train), m(s.holdout) + (s.holdout_warning ? ' (' + s.holdout_warning + ')' : ''), s.exhausted ? 'yes' : 'no', b, d, n, src] };
      })));
  },
};

// The entities a decision consulted: a button for each one the ledger still holds, plain text for a
// name whose entity is gone.
function consultedCell(entities, names, detail) {
  const cell = el('span');
  names.forEach((name, i) => {
    if (i) cell.appendChild(document.createTextNode(' '));
    const info = (entities || {})[name];
    if (info && info.found) {
      const b = el('button', name + ' · ' + (info.label || info.kind));
      b.addEventListener('click', () => showEntity(detail, name));
      cell.appendChild(b);
    } else {
      cell.appendChild(el('span', name + ' (not in the ledger)', 'muted'));
    }
  });
  return cell;
}

async function showEntity(target, name) {
  clear(target);
  const e = await api('entity?name=' + encodeURIComponent(name));
  if (fail(target, e)) return;
  target.appendChild(el('h2', e.entity));
  const dl = el('dl');
  const add = (k, v) => { dl.appendChild(el('dt', k)); const dd = el('dd'); dd.appendChild(v instanceof Node ? v : document.createTextNode(v === null || v === undefined ? '' : String(v))); dl.appendChild(dd); };
  add('kind', e.kind); add('label', badge(e.label || 'unknown')); add('statement', e.statement || '');
  add('verification / standing / freshness', e.verification + ' / ' + e.standing + ' / ' + e.freshness);
  add('support', e.support);
  add('justified by', e.justifications.map((j) => j.id + ' ← ' + j.premises.join(', ') + ' [' + j.rule + ']').join('; '));
  add('supports', e.used_by.join(', ')); add('conflicts', e.conflicts.map((c) => c.a + ' ≠ ' + c.b).join(', '));
  target.appendChild(dl);
  if (e.evidence_links.length) {
    target.appendChild(el('h2', 'Evidence'));
    target.appendChild(table(['evidence', 'origin', 'relevance'], e.evidence_links.map((x) => ({ cells: [x.evidence, badge(x.origin, x.origin === 'agent_declared' ? 'agent' : 'verified'), x.relevance] }))));
  }
  const by = await api('decisions?limit=1000');
  const used = by.decisions ? by.decisions.filter((x) => (x.consulted || []).includes(name)) : [];
  if (used.length) {
    target.appendChild(el('h2', 'Decisions that consulted this (' + used.length + ')'));
    target.appendChild(table(['when', 'by', 'tool', 'command', 'decision'],
      used.slice(-30).reverse().map((x) => ({ cells: [when(x.at), x.source, x.tool, x.commands.join(' ; '), badge(x.decision)] }))));
  }
  target.appendChild(el('h2', 'History'));
  target.appendChild(table(['#', 'axis', 'step', 'rule', 'origin', 'why'],
    e.history.map((h) => ({ cells: [h.seq, h.axis, h.from + ' → ' + h.to, h.rule, badge(h.origin, h.origin === 'agent_declared' ? 'agent' : 'verified'), h.justification] }))));
}

// One decision: what was recorded about it when it was made, and what is not known.
async function showDecision(id, back) {
  const view = clear($('view'));
  view.appendChild(button('back to ' + back, () => show(back)));
  const d = await api('decision?id=' + encodeURIComponent(id));
  view.appendChild(el('h2', 'Decision ' + id));
  if (fail(view, d)) return;
  const e = d.entry; const w = d.explanation;
  const dl = el('dl');
  const add = (k, v) => { dl.appendChild(el('dt', k)); const dd = el('dd'); dd.appendChild(v instanceof Node ? v : document.createTextNode(v === null || v === undefined ? '' : String(v))); dl.appendChild(dd); };
  add('when', when(e.at)); add('by', e.source + ', ' + e.tool); add('command', e.commands.join(' ; '));
  add('outcome', badge(e.decision)); add('per action', e.per_action.map((p) => p[0] + ': ' + p[1]).join(', '));
  add('risk', d.risk);
  add('owed before running', e.owed.map((o) => o[0] + ' (' + o[1] + ')').join(', '));
  add('what ran', d.after.found ? d.after.ran : 'not known: ' + d.after.why);
  add('what the person answered', d.human_answer);
  view.appendChild(dl);
  view.appendChild(el('h2', 'Why'));
  if (!w) view.appendChild(el('p', d.explanation_missing, 'err'));
  else {
    const x = el('dl');
    const put = (k, v) => { x.appendChild(el('dt', k)); x.appendChild(el('dd', v)); };
    put('constitution', w.constitution + (d.same_constitution_as_today ? '' : ' (not the one loaded now)'));
    put('proof', d.proof);
    put('absences it assumes', w.assumed_absent.join(', ') || 'none');
    put('hints from the words', w.text_risk ? 'risk ' + w.text_risk + (w.risk_defaulted ? ' (default)' : '') + ', skill ' + (w.skill || 'none') : 'no text was given');
    put('risk of each action', w.action_risk.map((a) => a[0] + ': ' + a[1]).join(', '));
    put('reasons', w.reasons.join(', ')); put('checks missing', w.missing.map((m) => m[0] + ' (' + m[1] + ')').join(', ') || 'none');
    view.appendChild(x);
    view.appendChild(el('h2', 'Rules in the proof'));
    const ul = el('ul'); w.rules.forEach((r) => ul.appendChild(el('li', r))); view.appendChild(ul);
    view.appendChild(el('h2', 'Steps of the proof'));
    if (w.omitted) view.appendChild(el('p', w.omitted + ' more steps were not kept', 'muted'));
    view.appendChild(table(['#', 'conclusion', 'from', 'premises'], w.proof.map((n) => ({ cells: [n.id + (n.id === w.root ? ' (the decision)' : ''), n.pred, n.basis, n.premises.join(', ')] }))));
  }
  const detail = el('div');
  if (d.consulted.length) {
    view.appendChild(el('h2', 'Evidence and profiles'));
    view.appendChild(table(['name', 'part it played', ''], d.consulted.map((c) => ({ cells: [c.name,
      c.role === 'premise' ? 'a premise the rules used' : 'only shown to the person; the rules did not read it',
      c.in_ledger ? button('open', () => showEntity(detail, c.name)) : 'not in the ledger'] }))));
  }
  view.appendChild(detail);
  view.appendChild(el('h2', 'What ran inside this request'));
  if (d.log_error) view.appendChild(el('p', d.log_error, 'muted'));
  view.appendChild(table(['crate', 'operation', 'outcome', 'time', 'calls'], d.events.map((v) => ({ cells: [v.crate, v.operation, badge(v.outcome), spent(v.duration_us), v.calls] }))));
}

async function show(name) {
  [...$('tabs').children].forEach((b) => b.classList.toggle('on', b.textContent === name));
  const view = clear($('view'));
  try { await views[name](view); } catch (error) { view.appendChild(el('p', 'Could not read: ' + error, 'err')); }
}

Object.keys(views).forEach((name) => {
  const b = el('button', name); b.addEventListener('click', () => show(name)); $('tabs').appendChild(b);
});
show('Overview');
