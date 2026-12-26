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
        .map((x) => ({ cells: [when(x.at), x.source, x.session, x.tool, x.commands.join(' ; '), x.actions.join(', '), badge(x.decision),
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

async function show(name) {
  [...$('tabs').children].forEach((b) => b.classList.toggle('on', b.textContent === name));
  const view = clear($('view'));
  try { await views[name](view); } catch (error) { view.appendChild(el('p', 'Could not read: ' + error, 'err')); }
}

Object.keys(views).forEach((name) => {
  const b = el('button', name); b.addEventListener('click', () => show(name)); $('tabs').appendChild(b);
});
show('Overview');
