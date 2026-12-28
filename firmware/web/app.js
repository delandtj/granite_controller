// Granite controller setup page. Plain ES2020, no framework, no build step,
// no external resource: the board is on an isolated network and this file is
// served gzipped from the firmware image.
'use strict';

const $ = (id) => document.getElementById(id);
const show = (el, on) => { el.hidden = !on; };
// The version is the crate version and stays the same for many builds, so
// the commit goes with it.
const fwName = (version, commit) => text(version) + (commit ? ' (' + commit + ')' : '');
const text = (v) => (v === null || v === undefined ? '-' : String(v));

let ident = {};         // last /id payload
let status = null;      // last /api/v1/status payload
let config = null;      // last /api/v1/config document
let poll = null;        // status poll timer

// --- transport --------------------------------------------------------

async function api(method, path, body, opts) {
  const o = opts || {};
  const init = { method, headers: {}, credentials: 'same-origin' };
  if (body !== undefined && body !== null) {
    init.body = typeof body === 'string' ? body : JSON.stringify(body);
    init.headers['Content-Type'] = 'application/json';
  }
  const res = await fetch(path, init);
  const raw = await res.text();
  let data = null;
  if (raw) {
    try { data = JSON.parse(raw); } catch (e) { data = { text: raw }; }
  }
  if (res.status === 401 && !o.quiet) { toLogin('Session expired, log in again.'); }
  if (!res.ok && !o.quiet) {
    banner((data && data.error) || `${method} ${path} failed with ${res.status}`, 'err');
  }
  return { ok: res.ok, status: res.status, data, raw };
}

let bannerTimer = null;

// One-off messages. A staged configuration change has a bar of its own
// (renderStaged), so neither can hide the other.
function banner(message, kind) {
  clearTimeout(bannerTimer);
  const el = $('banner');
  el.textContent = message;
  el.className = 'banner' + (kind ? ' ' + kind : '');
  show(el, true);
  if (kind === 'ok') { bannerTimer = setTimeout(clearBanner, 4000); }
}

function clearBanner() { show($('banner'), false); }

// --- boot -------------------------------------------------------------

async function boot() {
  const r = await api('GET', '/id', null, { quiet: true });
  if (!r.ok) { banner('Cannot reach the controller.', 'err'); return; }
  ident = r.data;
  $('id-device').textContent = text(ident.device);
  $('id-mac').textContent = text(ident.mac);
  $('id-fw').textContent = 'fw ' + fwName(ident.fw, ident.fw_commit);
  document.title = 'Granite ' + text(ident.device);
  if (!ident.password_set) { toSetup(); return; }
  const s = await api('GET', '/api/v1/session', null, { quiet: true });
  if (s.ok && s.data && s.data.authenticated) { toApp(); } else { toLogin(); }
}

function toSetup() {
  show($('setup'), true); show($('login'), false); show($('app'), false);
  show($('logout'), false);
  stopPoll();
}

function toLogin(message) {
  show($('setup'), false); show($('login'), true); show($('app'), false);
  show($('logout'), false);
  stopPoll();
  if (message) { banner(message, 'err'); }
  $('login-pw').focus();
}

async function toApp() {
  show($('setup'), false); show($('login'), false); show($('app'), true);
  show($('logout'), true);
  clearBanner();
  // State first: the Nodes page lists the nodes that are present next to
  // the configured entries, so the editor needs the snapshot.
  dirty.clear();
  await refreshStatus();
  await loadConfig();
  startPoll();
}

function startPoll() {
  clearInterval(poll);
  poll = setInterval(() => { if (!document.hidden) { refreshStatus(); } }, 3000);
}
function stopPoll() { clearInterval(poll); poll = null; show($('staged'), false); }

// --- first setup ------------------------------------------------------

$('setup-form').onsubmit = async (e) => {
  e.preventDefault();
  const pw = $('setup-pw').value, pw2 = $('setup-pw2').value;
  if (pw !== pw2) { banner('The two passwords differ.', 'err'); return; }
  const r = await api('POST', '/api/v1/security/password', { password: pw });
  if (!r.ok) { return; }
  clearBanner();
  if (r.data && r.data.recovery_token) {
    $('token-value').textContent = r.data.recovery_token;
    show($('token-card'), true);
    show($('setup-form'), false);
  } else {
    toLogin('Password set. Log in.');
  }
};

$('token-ack').onclick = () => {
  show($('token-card'), false);
  toLogin('Password set. Log in.');
};

$('login-form').onsubmit = async (e) => {
  e.preventDefault();
  const r = await api('POST', '/api/v1/session', { password: $('login-pw').value },
    { quiet: true });
  $('login-pw').value = '';
  if (r.ok) { toApp(); return; }
  banner((r.data && r.data.error) || 'Login failed.', 'err');
};

$('logout').onclick = async () => {
  await api('DELETE', '/api/v1/session', null, { quiet: true });
  toLogin('Logged out.');
};

// --- tabs -------------------------------------------------------------

for (const b of $('tabs').querySelectorAll('button')) {
  b.onclick = () => {
    for (const other of $('tabs').querySelectorAll('button')) {
      other.classList.toggle('active', other === b);
    }
    for (const tab of document.querySelectorAll('.tab')) {
      show(tab, tab.id === 'tab-' + b.dataset.tab);
    }
    if (b.dataset.tab === 'switch') { if (!dirty.has('switch')) { fill('switch'); } }
    if (b.dataset.tab === 'security') { loadTokens(); }
    if (b.dataset.tab === 'firmware') { loadFirmware(); }
    if (b.dataset.tab === 'maint') { loadLog(); }
  };
}

// --- status -----------------------------------------------------------

function row(table, label, value, cls) {
  const tr = document.createElement('tr');
  const th = document.createElement('th');
  th.textContent = label;
  const td = document.createElement('td');
  td.textContent = text(value);
  if (cls) { td.className = cls; }
  tr.append(th, td);
  table.appendChild(tr);
}

// A table the page did not declare in the HTML, head and all: the live
// switch cards are one table per switch, so they are built here.
function headedTable(labels) {
  const table = document.createElement('table');
  const head = document.createElement('thead');
  const tr = document.createElement('tr');
  for (const label of labels) {
    const th = document.createElement('th');
    th.textContent = label;
    tr.appendChild(th);
  }
  head.appendChild(tr);
  const body = document.createElement('tbody');
  table.append(head, body);
  return [table, body];
}

async function refreshStatus() {
  const r = await api('GET', '/api/v1/status', null, { quiet: true });
  if (r.status === 401) { toLogin('Session expired, log in again.'); return; }
  if (!r.ok) { return; }
  status = r.data;
  renderNodes();
  renderPlanes();
  renderSwitchLive();
  renderSensors();
  renderNet();
  renderMqtt();
  renderFwSummary();
  renderFirmware(status.ota);
  renderCrash();
  renderStaged();
}

// --- the crash record (ADR 0007) -------------------------------------

// Unix seconds as something readable, UTC: the board has no timezone.
function stamp(unix) {
  if (!unix) { return null; }
  return new Date(unix * 1000).toISOString().replace('T', ' ').slice(0, 19) + ' UTC';
}

// The one-line "why" of a record, used by the banner and the table.
function crashWhy(last) {
  if (last.panic) { return last.panic; }
  const bits = [];
  if (last.task) { bits.push('task ' + last.task); }
  if (last.pc) { bits.push('pc 0x' + last.pc.toString(16)); }
  return bits.length ? bits.join(', ') : 'no detail: no dump and no panic message';
}

function renderCrash() {
  const c = status.crash;
  const on = !!(c && c.unacked > 0 && c.last);
  show($('crash-banner'), on);
  if (!on) { return; }
  const last = c.last;
  $('crash-head').textContent =
    `Unplanned restart: ${last.reason}` +
    (c.unacked > 1 ? ` (${c.unacked} unacknowledged of ${c.count})` : '');
  const when = stamp(last.boot_unix) || 'time unknown (no sntp sync in that boot)';
  const up = last.uptime_s === null || last.uptime_s === undefined
    ? 'uptime before it unknown' : `up ${last.uptime_s} s before it`;
  $('crash-detail').textContent =
    `${crashWhy(last)} - fw ${text(last.fw)}, ${when}, ${up}, boot ${last.boot_count}`;
  show($('crash-dump'), !!last.dump);
}

async function crashAck(clear) {
  const r = await api('POST', '/api/v1/crash/ack', clear ? { clear: true } : {});
  if (!r.ok) { return; }
  banner(clear ? 'The crash counter is cleared.' : 'Crash record acknowledged.', 'ok');
  await refreshStatus();
  if (!$('tab-firmware').hidden) { loadFirmware(); }
}

$('crash-ack').onclick = () => crashAck(false);
$('crash-ack2').onclick = () => crashAck(false);
$('crash-clear').onclick = () => {
  if (confirm('Zero the counter and drop the record of the last crash?')) { crashAck(true); }
};

// The node verbs of the API. The everyday ones are buttons in the row, the
// rest are in one menu. `panel` marks a verb that needs a front panel:
// the controller refuses it on a node without one. `force_power_off` is
// `power_off` under another name, so the menu has it once.
const NODE_BUTTONS = [['on'], ['off'], ['cycle'], ['reset', true]];
const NODE_MENU = [
  { verb: 'press', label: 'Press PWR', hint: 'one 300 ms press', panel: true },
  { verb: 'force_button_off', label: 'Hold PWR 5 s', hint: 'host off, slot power stays on',
    panel: true, ask: 'The host stops without a shutdown.' },
  { verb: 'power_on', label: 'Slot power on', hint: 'no button press' },
  { verb: 'clear_latch', label: 'Clear trip latch', hint: 'after a short or overload' },
  { verb: 'force_off', label: 'Force off', hint: 'hold PWR 5 s, then cut slot power',
    danger: true, ask: 'The host stops without a shutdown.' },
  { verb: 'power_off', label: 'Cut slot power now', hint: 'no button, no shutdown',
    danger: true, ask: 'The host loses power at once.' },
];

const POWER_CLASS = {
  on: 'state-on', off: 'state-off', starting: 'state-starting',
  fault: 'state-fault', absent: 'state-absent', unknown: 'state-unknown',
};
const HOST_CLASS = {
  on: 'state-on', off: 'state-off', sleep: 'state-sleep',
  unknown: 'state-unknown',
};

function cell(tr, value, cls) {
  const td = document.createElement('td');
  td.textContent = text(value);
  if (cls) { td.className = cls; }
  tr.appendChild(td);
  return td;
}

function emptyRow(table, columns, message) {
  const body = table.querySelector('tbody');
  const tr = document.createElement('tr');
  const td = document.createElement('td');
  td.colSpan = columns;
  td.className = 'dim';
  td.textContent = message;
  tr.appendChild(td);
  body.appendChild(tr);
}

// What the plane said about the last verb this node was given. A verb is
// accepted and finishes later, so `last_job` without `finished_ms` is a
// job that is still running.
function jobText(job) {
  if (!job) { return '-'; }
  if (job.finished_ms === undefined || job.finished_ms === null) {
    return job.verb + ': running';
  }
  return job.verb + ': ' + (job.result || 'done');
}

function badOutcome(result) {
  return /^(failed|absent|timed_out|link_lost|refused|slot latched)/.test(result);
}

// The rows stay in place and only their contents change: a poll that
// rebuilt them would drop a click or the focus halfway.
let nodeRows = null;    // Map node -> row, null before the first status

function renderNodes() {
  const nodes = (status.state && status.state.nodes) || [];
  if (!nodeRows || nodes.length !== nodeRows.size || nodes.some((n) => !nodeRows.has(n.node))) {
    const table = $('node-table');
    table.querySelector('tbody').textContent = '';
    nodeRows = new Map(nodes.map((n) => [n.node, nodeRow(table, n.node)]));
    if (!nodes.length) {
      emptyRow(table, 9, 'No node is present: no plane answers, or no slot ' +
        'holds a module. Settings for absent nodes are kept on the Nodes page.');
    }
  }
  for (const n of nodes) { fillNodeRow(nodeRows.get(n.node), n); }
  fillNodeMenu();
}

function nodeRow(table, node) {
  const tr = document.createElement('tr');
  for (let i = 0; i < 8; i++) { cell(tr, ''); }
  const acts = document.createElement('div');
  acts.className = 'row';
  for (const [verb] of NODE_BUTTONS) {
    const b = document.createElement('button');
    b.className = 'small';
    b.textContent = verb;
    b.onclick = () => nodeAction(node, verb);
    acts.appendChild(b);
  }
  const more = document.createElement('button');
  more.className = 'small more';
  more.textContent = '...';
  more.setAttribute('aria-label', `More actions for node ${node}`);
  more.popoverTargetElement = $('node-menu');
  more.onclick = () => placeNodeMenu(node, more);
  acts.appendChild(more);
  cell(tr, '').appendChild(acts);
  table.querySelector('tbody').appendChild(tr);
  return tr;
}

function fillNodeRow(tr, n) {
  const faults = (n.faults || []).slice();
  if (n.id_fault) { faults.push('module_id'); }
  const bad = n.last_job && n.last_job.result && badOutcome(n.last_job.result);
  [
    [n.node], [n.name],
    [n.busy ? n.power + ' (busy)' : n.power,
      n.busy ? 'state-busy' : POWER_CLASS[n.power]],
    n.front_panel === false ? ['not connected', 'dim'] : [n.host, HOST_CLASS[n.host]],
    [n.w],
    [n.temp_c === null || n.temp_c === undefined ? '-' : n.temp_c + ' C'],
    [faults.length ? faults.join(', ') : '-', faults.length ? 'state-fault' : 'dim'],
    [jobText(n.last_job), bad ? 'state-fault' : ''],
  ].forEach(([value, cls], i) => {
    const td = tr.cells[i];
    if (td.textContent !== text(value)) { td.textContent = text(value); }
    td.className = cls || '';
  });
  const buttons = tr.cells[8].querySelectorAll('button');
  buttons.forEach((b, i) => {
    b.disabled = !!n.busy;
    show(b, !(NODE_BUTTONS[i] && NODE_BUTTONS[i][1]) || n.front_panel);
  });
}

// One menu for all rows, outside the table. The browser opens it, and
// closes it on Escape or a click elsewhere (`popover`).
let menuNode = null;

function menuTarget() {
  return ((status.state && status.state.nodes) || []).find((n) => n.node === menuNode);
}

function placeNodeMenu(node, opener) {
  menuNode = node;
  fillNodeMenu();
  const at = opener.getBoundingClientRect();
  const up = at.bottom > window.innerHeight / 2;
  const s = $('node-menu').style;
  s.right = Math.max(8, document.documentElement.clientWidth - at.right) + 'px';
  s.top = up ? 'auto' : at.bottom + 4 + 'px';
  s.bottom = up ? window.innerHeight - at.top + 4 + 'px' : 'auto';
}

function fillNodeMenu() {
  const n = menuTarget();
  if (menuNode !== null) {
    $('node-menu-head').textContent = `Node ${menuNode}` +
      (n ? ` - ${n.name}${n.busy ? ' (busy)' : ''}` : ' is gone');
  }
  for (const b of $('node-menu').querySelectorAll('button')) {
    b.disabled = !n || !!n.busy;
    show(b, !b.dataset.panel || !!(n && n.front_panel));
  }
}

for (const item of NODE_MENU) {
  const b = document.createElement('button');
  if (item.panel) { b.dataset.panel = '1'; }
  if (item.danger) { b.className = 'danger-item'; }
  const hint = document.createElement('small');
  hint.textContent = item.hint;
  b.append(item.label, hint);
  b.onclick = () => {
    const n = menuTarget();
    $('node-menu').hidePopover();
    if (!n) { return; }
    if (item.ask && !window.confirm(
      `${item.label} on node ${n.node} (${n.name})? ${item.ask}`)) { return; }
    nodeAction(n.node, item.verb);
  };
  $('node-menu').appendChild(b);
}
window.addEventListener('scroll', () => $('node-menu').hidePopover(), { passive: true });

// A node verb becomes a plane job, so the reply is `accepted` with the
// job id and the outcome lands in state.nodes[i].last_job once the plane
// reports (an `off` can take t_soft_off_s, two minutes by default). Poll
// that instead of pretending the ack was the result. `?wait=1` would
// hold the reply, but the controller runs one HTTP server task and would
// answer nothing else while it waits, so it is for scripts, not a page.
const ACTION_POLL_MS = 1000;
const ACTION_POLL_MAX_MS = 150000;

async function nodeAction(node, action) {
  const r = await api('POST', `/api/v1/nodes/${node}/${action}`, {});
  if (!r.ok) { return; }
  const d = r.data || {};
  // Anything that did not become a job is already finished: `done` for a
  // verb with nothing to do, `cleared` for a rail-on verb that only took
  // an absent node out of the intended-off set.
  if (d.result !== 'accepted' || !d.id) {
    banner(`node ${node}: ${action} -> ${d.result || 'ok'}`, 'ok');
    refreshStatus();
    return;
  }
  banner(`node ${node}: ${action} accepted as job ${text(d.job)}, ` +
    'waiting for the plane', '');
  refreshStatus();
  const until = Date.now() + ACTION_POLL_MAX_MS;
  while (Date.now() < until) {
    await new Promise((done) => setTimeout(done, ACTION_POLL_MS));
    const s = await api('GET', '/api/v1/state', null, { quiet: true });
    if (s.status === 401) { return; }
    if (!s.ok) { continue; }
    const n = (s.data.nodes || []).find((x) => x.node === node);
    const job = n && n.last_job;
    if (!job || job.id !== d.id) { continue; }
    if (job.finished_ms === undefined || job.finished_ms === null) { continue; }
    const outcome = job.result || 'done';
    banner(`node ${node}: ${action} -> ${outcome}`,
      badOutcome(outcome) ? 'err' : 'ok');
    refreshStatus();
    return;
  }
  banner(`node ${node}: ${action} has not finished yet; see the node table`, 'err');
}

$('on-all').onclick = async () => {
  const r = await api('POST', '/api/v1/nodes/all/on_all', {});
  if (!r.ok) { return; }
  const d = r.data || {};
  banner(d.result === 'accepted'
    ? `staggered power-on accepted as job ${text(d.job)}`
    : `staggered power-on -> ${d.result || 'ok'}`, 'ok');
  refreshStatus();
};

function renderPlanes() {
  const table = $('plane-table');
  const body = table.querySelector('tbody');
  body.textContent = '';
  const planes = (status.state && status.state.planes) || [];
  if (!planes.length) {
    emptyRow(table, 11, 'No plane answers. Check the address straps, the ' +
      'link ribbons and the termination on the last unit board.');
    $('plane-note').textContent = '';
    return;
  }
  let lost = 0;
  for (const p of planes) {
    const tr = document.createElement('tr');
    cell(tr, p.plane);
    cell(tr, '0x' + Number(p.address).toString(16));
    cell(tr, p.type);
    cell(tr, p.firmware);
    cell(tr, p.bus_v === null || p.bus_v === undefined ? '-' : p.bus_v.toFixed(1) + ' V');
    cell(tr, p.temp_c === null || p.temp_c === undefined ? '-' : p.temp_c + ' C');
    cell(tr, p.boot_count);
    cell(tr, p.uptime_s + ' s');
    const flags = [p.image_state];
    if (p.sequence_running) { flags.push('sequence running'); }
    if (p.intended_state_lost) { flags.push('intent lost'); lost += 1; }
    cell(tr, flags.join(', '), p.intended_state_lost ? 'state-busy' : '');
    const units = (p.units || []).filter((u) => u.present)
      .map((u) => u.unit + (u.latched_off ? ' (latched off)' : ''));
    cell(tr, units.length ? units.join(', ') : 'none',
      units.length ? '' : 'state-fault');
    const tools = document.createElement('td');
    const log = document.createElement('button');
    log.className = 'small';
    log.textContent = 'log';
    log.title = "read this plane's own log ring now";
    log.onclick = () => planeLog(p.plane);
    tools.appendChild(log);
    tr.appendChild(tools);
    body.appendChild(tr);
  }
  $('plane-note').textContent = lost
    ? 'A plane that says its intended state is lost came up without the ' +
      'record of which slots were off; the controller re-applies the nodes ' +
      'it last commanded off.'
    : '';
}

// GET /api/v1/planes/<n>/log: the plane's own ring, read for this
// request (the controller sends the plane a plane_log command and waits),
// so what it shows is what the plane has just written. `stale` means the
// plane did not answer and the lines are the controller's cache.
// The plane has three levels of its own; anything else it may add later
// is shown as the number.
const PLANE_LEVELS = { 1: 'error', 2: 'warn', 3: 'info' };

async function planeLog(plane) {
  const head = $('plane-log-head');
  const view = $('plane-log');
  head.textContent = `plane ${plane}: reading the log ring...`;
  view.textContent = '';
  show(head, true);
  show(view, true);
  const r = await api('GET', `/api/v1/planes/${plane}/log`);
  if (!r.ok) {
    head.textContent = `plane ${plane}: the log could not be read.`;
    return;
  }
  const lines = r.data.lines || [];
  head.textContent = `plane ${plane}: ${lines.length} line(s)` +
    (r.data.stale
      ? ', stale: the plane did not answer, so these are the lines the ' +
        'controller already had'
      : '');
  view.textContent = lines.length
    ? lines.map((l) => `${(l.uptime_ms / 1000).toFixed(3)} ` +
      `${PLANE_LEVELS[l.level] || l.level} ${l.text}`).join('\n')
    : '(the ring is empty)';
}

// --- the block switch on the Status page (ADR 0006) -------------------

// The two switch sections, and what to call them on the page. A section
// that is not enabled is not in the state payload at all.
const SWITCHES = [['switch', 'switch - the first block'],
  ['switch2', 'switch2 - the second block']];

function renderSwitchLive() {
  const host = $('switch-live');
  const state = status.state || {};
  const live = SWITCHES.filter(([key]) => state[key]);
  show($('switch-card'), live.length > 0);
  host.textContent = '';
  for (const [key, label] of live) {
    const obs = state[key];
    const head = document.createElement('h3');
    head.textContent = label;
    host.appendChild(head);
    const summary = document.createElement('table');
    const sbody = document.createElement('tbody');
    summary.appendChild(sbody);
    row(sbody, 'reachable', obs.reachable ? 'yes' : 'no',
      obs.reachable ? 'state-on' : 'state-fault');
    row(sbody, 'firmware', obs.fw || '-');
    row(sbody, 'mac', obs.mac || '-');
    row(sbody, 'uptime', obs.uptime_s + ' s');
    const flags = [];
    if (obs.managed) { flags.push('managed: the controller may write'); }
    if (obs.mismatch) {
      flags.push('MAC mismatch: nothing past info.cgi is read');
    }
    if (obs.fw_unknown) {
      flags.push('no verified profile for this model and firmware: ' +
        'polled, never written');
    }
    row(sbody, 'flags', flags.length ? flags.join('; ') : 'read-only',
      obs.mismatch || obs.fw_unknown ? 'state-fault' : 'dim');
    const drift = obs.drift || [];
    row(sbody, 'drift', drift.length ? drift.join('; ') : 'none',
      drift.length ? 'state-busy' : 'dim');
    const exposed = obs.mgmt_exposed || [];
    row(sbody, 'VLAN 1 on', exposed.length
      ? exposed.join(', ') + ' (neither the uplink nor the controller: ' +
        "whatever hangs there reaches the switch's web UI)"
      : 'none reported', exposed.length ? 'state-fault' : 'dim');
    host.appendChild(summary);
    const [ports, pbody] = headedTable(['Port', 'Admin', 'Link', 'Speed',
      'VLAN mode', 'VLAN', 'Node', 'MACs seen']);
    for (const p of obs.ports || []) {
      const tr = document.createElement('tr');
      cell(tr, p.port);
      cell(tr, p.enabled ? 'enabled' : 'disabled',
        p.enabled ? '' : 'state-off');
      cell(tr, p.link ? 'up' : 'down', p.link ? 'state-on' : 'state-off');
      cell(tr, p.speed);
      cell(tr, p.vlan_mode);
      cell(tr, p.vlan);
      cell(tr, p.node);
      cell(tr, (p.macs || []).join(' ') || '-', 'mono');
      pbody.appendChild(tr);
    }
    if (!(obs.ports || []).length) {
      emptyRow(ports, 8, 'No port page was read yet.');
    }
    host.appendChild(ports);
  }
}

function renderSensors() {
  const t = $('sensor-table').querySelector('tbody');
  t.textContent = '';
  const s = status.state;
  row(t, 'board', s.board_temp_c === null ? '-' : s.board_temp_c.toFixed(2) + ' C');
  row(t, 'VIN', s.vin_v === null ? '-' : s.vin_v.toFixed(2) + ' V');
  for (const p of s.probes) {
    row(t, 'probe ' + p.slot + (p.name ? ' ' + p.name : ''),
      p.temp_c === null ? 'missing' : p.temp_c.toFixed(2) + ' C');
  }
  if (s.dry_in) {
    s.dry_in.forEach((v, i) => row(t, 'dry in ' + (i + 1), v ? 'closed' : 'open'));
  }
  row(t, 'uptime', s.uptime_s + ' s');
  row(t, 'free heap', status.free_heap + ' B');
  row(t, 'boot reason', status.boot_reason);
}

function renderNet() {
  const t = $('net-table').querySelector('tbody');
  t.textContent = '';
  const n = status.net;
  row(t, 'link', n.link_up ? 'up' : 'down', n.link_up ? 'state-on' : 'state-unknown');
  row(t, 'mode', n.ip_mode + (n.dhcp_fallback ? ' + dhcp fallback' : ''));
  row(t, 'address', n.ip);
  row(t, 'netmask', n.netmask);
  row(t, 'gateway', n.gateway);
  row(t, 'dns', (n.dns || []).join(', '));
  row(t, 'hostname', n.hostname);
  row(t, 'clock', n.sntp_synced ? 'sntp' : 'build time');
  row(t, 'modbus', status.modbus && status.modbus.enabled
    ? 'on, port ' + status.modbus.port : 'off');
}

function renderMqtt() {
  const t = $('mqtt-table').querySelector('tbody');
  t.textContent = '';
  const m = status.mqtt;
  row(t, 'enabled', m.enabled ? 'yes' : 'no');
  row(t, 'connected', m.connected ? 'yes' : 'no',
    m.connected ? 'state-on' : 'state-off');
  row(t, 'broker', m.broker);
  if (m.last_error) { row(t, 'last error', m.last_error, 'state-unknown'); }
}

function renderFwSummary() {
  const t = $('fw-table').querySelector('tbody');
  t.textContent = '';
  const o = status.ota;
  $('id-fw').textContent = 'fw ' + fwName(status.fw, status.fw_commit);
  row(t, 'running', o.running);
  row(t, 'state', o.state, o.pending_verify ? 'state-busy' : 'state-on');
  if (o.validate_left_s !== null && o.validate_left_s !== undefined) {
    row(t, 'validate in', o.validate_left_s + ' s');
  }
  row(t, 'version', fwName(status.fw, status.fw_commit));
  row(t, 'built', status.fw_built);
  row(t, 'cert sha256', ident.cert_sha256);
}

let wasStaged = false;

function renderStaged() {
  const s = status.staged;
  show($('staged'), !!s);
  if (s) {
    $('staged-text').textContent = `Changed, not confirmed: ${s.sections.join(', ')}. ` +
      `Goes back to what it was in ${s.seconds_left} s.`;
  } else if (wasStaged) {
    loadConfig();   // confirmed or reverted: show what the controller has now
  }
  wasStaged = !!s;
}

$('staged-confirm').onclick = confirmStaged;

async function confirmStaged() {
  const r = await api('POST', '/api/v1/config/confirm', {});
  if (r.ok) { banner('Configuration confirmed.', 'ok'); }
  refreshStatus();
}

// --- configuration forms ---------------------------------------------

// The forms: where each one lives and what fills it from `config`. A form
// with unsaved edits is `dirty` and only its own save or reload refills it.
const FORMS = {
  net: ['net-form', fillNet],
  mqtt: ['mqtt-form', fillMqtt],
  switch: ['tab-switch', fillSwitch],
  nodes: ['tab-nodes', fillNodes],
  rules: ['tab-rules', fillRules],
  sec: ['login-policy-form', fillSecurity],
  modbus: ['modbus-form', fillModbus],
  sys: ['sys-form', fillSys],
  fleet: ['fleet-form', () => val('fleet-pem', config.sec.fleet_recovery_pubkey_pem)],
};
const dirty = new Set();

function touched(e) {
  if (e.type === 'click' && !e.target.matches('[id$="-add"], .danger')) { return; }
  for (const name in FORMS) {
    if ($(FORMS[name][0]).contains(e.target)) { dirty.add(name); }
  }
}
// Capture: a delete button takes its row out of the page when it runs.
document.addEventListener('input', touched, true);
document.addEventListener('click', touched, true);

function fill(name) {
  dirty.delete(name);
  FORMS[name][1]();
}

// After a save: the form again, and the bar if it has to be confirmed.
function saved(name) { loadConfig(name); refreshStatus(); }

async function loadConfig(saved) {
  const r = await api('GET', '/api/v1/config');
  if (!r.ok) { return; }
  config = r.data;
  if (saved) { dirty.delete(saved); }
  for (const name in FORMS) { if (!dirty.has(name)) { fill(name); } }
}

function val(id, v) {
  const el = $(id);
  if (el.type === 'checkbox') { el.checked = !!v; } else { el.value = v === null || v === undefined ? '' : v; }
}
function num(id) {
  const v = $(id).value.trim();
  return v === '' ? 0 : Number(v);
}
function list(id) {
  return $(id).value.split(',').map((s) => s.trim()).filter((s) => s.length);
}

function fillNet() {
  const n = config.net;
  for (const k of ['ip_mode', 'address', 'gateway', 'hostname', 'sntp',
    't_confirm_s', 't_deadman_s']) { val('net-' + k, n[k]); }
  val('net-dns', (n.dns || []).join(', '));
  val('net-vlan', n.vlan);
  val('net-mdns', n.mdns);
}

$('net-form').onsubmit = async (e) => {
  e.preventDefault();
  const vlan = $('net-vlan').value.trim();
  const section = {
    ip_mode: $('net-ip_mode').value,
    address: $('net-address').value.trim(),
    gateway: $('net-gateway').value.trim(),
    dns: list('net-dns'),
    hostname: $('net-hostname').value.trim(),
    mdns: $('net-mdns').checked,
    vlan: vlan === '' ? null : Number(vlan),
    sntp: $('net-sntp').value.trim(),
    t_confirm_s: num('net-t_confirm_s'),
    t_deadman_s: num('net-t_deadman_s'),
  };
  const r = await api('PUT', '/api/v1/config/net', section);
  if (r.ok) {
    banner(`Reconnect at the new address and confirm within ${r.data.confirm_s} s.`, '');
    saved('net');
  }
};

function fillMqtt() {
  const m = config.mqtt;
  for (const k of ['enabled', 'host', 'port', 'tls', 'username', 'client_id', 'site',
    'topic_root', 'qos', 'keepalive_s', 't_state_s', 'auto_confirm_on_connect',
    'ca_pem']) { val('mqtt-' + k, m[k]); }
  const base = `${m.topic_root}/${m.site}/${ident.device}`;
  $('mqtt-topics').textContent =
    `Topics: ${base}/{status,state,event,log}, commands on ${base}/cmd, ` +
    `acks on ${base}/ack/<id>.`;
  $('mqttcred-username').placeholder = m.username || '(none)';
}

$('mqtt-form').onsubmit = async (e) => {
  e.preventDefault();
  const section = {
    enabled: $('mqtt-enabled').checked,
    host: $('mqtt-host').value.trim(),
    port: num('mqtt-port'),
    tls: $('mqtt-tls').checked,
    ca_pem: $('mqtt-ca_pem').value,
    username: $('mqtt-username').value.trim(),
    client_id: $('mqtt-client_id').value.trim(),
    site: $('mqtt-site').value.trim(),
    topic_root: $('mqtt-topic_root').value.trim(),
    qos: num('mqtt-qos'),
    keepalive_s: num('mqtt-keepalive_s'),
    t_state_s: num('mqtt-t_state_s'),
    auto_confirm_on_connect: $('mqtt-auto_confirm_on_connect').checked,
  };
  const r = await api('PUT', '/api/v1/config/mqtt', section);
  if (r.ok) {
    banner('The controller connects with the new broker settings within a few seconds.', 'ok');
    saved('mqtt');
  }
};

// PUT /api/v1/security/mqtt-credentials: the broker password and the
// client key are secrets, kept apart from the configuration and never
// read back, so a field that is left empty means "leave it as it is" and
// an empty string clears what is stored. The username is public and also
// lives in the `mqtt` section.
$('mqttcred-form').onsubmit = async (e) => {
  e.preventDefault();
  const body = {};
  const user = $('mqttcred-username').value.trim();
  if (user) { body.username = user; }
  if ($('mqttcred-clear-password').checked) { body.password = ''; }
  else if ($('mqttcred-password').value) { body.password = $('mqttcred-password').value; }
  if ($('mqttcred-clear-pair').checked) {
    body.client_cert_pem = '';
    body.client_key_pem = '';
  } else {
    const cert = $('mqttcred-cert').value.trim();
    const key = $('mqttcred-key').value.trim();
    if (cert) { body.client_cert_pem = cert; }
    if (key) { body.client_key_pem = key; }
  }
  if (!Object.keys(body).length) {
    banner('Nothing to change: fill a field, or tick a clear box.', 'err');
    return;
  }
  const r = await api('PUT', '/api/v1/security/mqtt-credentials', body);
  if (!r.ok) { return; }
  for (const id of ['mqttcred-username', 'mqttcred-password', 'mqttcred-cert',
    'mqttcred-key']) { $(id).value = ''; }
  $('mqttcred-clear-password').checked = false;
  $('mqttcred-clear-pair').checked = false;
  banner('Broker credentials saved. The broker worker uses them on its ' +
    'next connection attempt.', 'ok');
  loadConfig();
};

// --- the block switch sections (ADR 0006) -----------------------------

// Both sections have the same shape, so the page has one form and the
// select at the top says which of the two it is editing.
function swSection() { return $('sw-which').value; }

const SW_POLL = ['stats_s', 'info_s', 'mac_s', 'drift_s', 'counters_s'];
const SW_STORM = ['bcast_kbps', 'mcast_kbps', 'unknown_ucast_kbps',
  'unknown_mcast_kbps'];
// `-` is "not managed": the key is left out of `desired` and the switch
// keeps whatever it has.
const PORT_MODES = [['', '-'], ['access', 'access'], ['trunk', 'trunk']];
const PORT_ADMIN = [['', '-'], ['up', 'enabled'], ['down', 'disabled']];
const PORT_SPEEDS = [['', '-'], ['auto', 'auto'], ['10m', '10m'],
  ['100m', '100m'], ['1g', '1g'], ['2.5g', '2.5g'], ['10g', '10g']];

function pairSelect(pairs, value, cls) {
  const s = document.createElement('select');
  s.className = cls;
  for (const [v, label] of pairs) {
    const o = document.createElement('option');
    o.value = v; o.textContent = label; o.selected = v === value;
    s.appendChild(o);
  }
  return s;
}

function inputCell(tr, cls, value, type, min, max) {
  const td = document.createElement('td');
  const i = document.createElement('input');
  i.className = cls;
  if (type) { i.type = type; }
  if (min !== undefined) { i.min = min; i.max = max; }
  i.value = value === null || value === undefined ? '' : value;
  td.appendChild(i);
  tr.appendChild(td);
  return i;
}

function selectCell(tr, pairs, value, cls) {
  const td = document.createElement('td');
  td.appendChild(pairSelect(pairs, value, cls));
  tr.appendChild(td);
}

// One `desired.ports` entry. Only `port` is required; every other
// control left at `-` or empty means that key is not written at all.
function swPortRow(p) {
  const tr = document.createElement('tr');
  inputCell(tr, 'p-port', p.port, 'number', 1, 9);
  selectCell(tr, PORT_MODES, p.mode || '', 'p-mode');
  inputCell(tr, 'p-vlan', p.vlan, 'number', 1, 4094);
  inputCell(tr, 'p-native', p.native, 'number', 1, 4094);
  inputCell(tr, 'p-allowed', (p.allowed || []).join(', '));
  selectCell(tr, PORT_ADMIN,
    p.enabled === true ? 'up' : (p.enabled === false ? 'down' : ''), 'p-admin');
  selectCell(tr, PORT_SPEEDS, p.speed || '', 'p-speed');
  inputCell(tr, 'p-node', p.node, 'number', 1, 64);
  const tools = document.createElement('td');
  const del = document.createElement('button');
  del.type = 'button';
  del.className = 'small danger';
  del.textContent = 'x';
  del.title = 'stop managing this port; the switch keeps what it has';
  del.onclick = () => tr.remove();
  tools.appendChild(del);
  tr.appendChild(tools);
  return tr;
}

function fillSwitch() {
  if (!config) { return; }
  const c = config[swSection()] || {};
  for (const k of ['enabled', 'manage', 'enforce', 'host', 'mac', 'user',
    'uplink_port']) { val('sw-' + k, c[k]); }
  const poll = c.poll || {};
  for (const k of SW_POLL) { val('sw-poll-' + k, poll[k]); }
  const d = c.desired || {};
  const vlans = Array.isArray(d.vlans);
  val('sw-vlans-on', vlans);
  val('sw-vlans', vlans
    ? d.vlans.map((v) => (v.name ? v.id + ':' + v.name : String(v.id))).join(', ')
    : '');
  val('sw-jumbo', d.jumbo === null || d.jumbo === undefined ? '' : String(d.jumbo));
  val('sw-loop', d.loop || '');
  const storm = d.storm || {};
  val('sw-storm-on', !!d.storm);
  val('sw-storm-ports', storm.ports);
  for (const k of SW_STORM) { val('sw-storm-' + k, storm[k]); }
  const ip = d.ip || {};
  val('sw-ip-on', !!d.ip);
  val('sw-ip-mode', ip.mode || 'dhcp');
  val('sw-ip-addr', ip.addr);
  val('sw-ip-gw', ip.gw);
  const body = $('sw-port-table').querySelector('tbody');
  body.textContent = '';
  for (const p of d.ports || []) { body.appendChild(swPortRow(p)); }
}

$('sw-which').onchange = () => fill('switch');
$('sw-reload').onclick = () => loadConfig('switch');

$('sw-port-add').onclick = () => {
  const port = Number($('sw-port-add-n').value);
  if (!(port >= 1 && port <= 9)) { banner('A port is 1..9.', 'err'); return; }
  const body = $('sw-port-table').querySelector('tbody');
  const rows = [...body.querySelectorAll('tr')];
  if (rows.some((tr) => Number(tr.querySelector('.p-port').value) === port)) {
    banner(`Port ${port} is already in the table.`, 'err');
    return;
  }
  const after = rows.find((tr) => Number(tr.querySelector('.p-port').value) > port);
  body.insertBefore(swPortRow({ port }), after || null);
  $('sw-port-add-n').value = '';
  clearBanner();
};

// PUT /api/v1/config/switch (or /switch2) replaces the whole section, so
// every key goes out; inside `desired` the opposite holds, a key that is
// left out is not managed. The section is staged like a network change,
// and the switch is really reconfigured while it is staged.
$('sw-form').onsubmit = async (e) => {
  e.preventDefault();
  const section = swSection();
  const desired = {};
  if ($('sw-vlans-on').checked) {
    desired.vlans = $('sw-vlans').value.split(',')
      .map((s) => s.trim()).filter((s) => s.length)
      .map((s) => {
        const colon = s.indexOf(':');
        const id = Number((colon < 0 ? s : s.slice(0, colon)).trim());
        const name = colon < 0 ? '' : s.slice(colon + 1).trim();
        return name ? { id, name } : { id };
      });
  }
  const ports = [...$('sw-port-table').querySelectorAll('tbody tr')].map((tr) => {
    const g = (cls) => tr.querySelector('.' + cls);
    const p = { port: Number(g('p-port').value) || 0 };
    if (g('p-mode').value) { p.mode = g('p-mode').value; }
    if (g('p-vlan').value.trim()) { p.vlan = Number(g('p-vlan').value); }
    if (g('p-native').value.trim()) { p.native = Number(g('p-native').value); }
    const allowed = g('p-allowed').value.split(',')
      .map((s) => Number(s.trim())).filter((n) => n > 0);
    if (allowed.length) { p.allowed = allowed; }
    if (g('p-admin').value) { p.enabled = g('p-admin').value === 'up'; }
    if (g('p-speed').value) { p.speed = g('p-speed').value; }
    if (g('p-node').value.trim()) { p.node = Number(g('p-node').value); }
    return p;
  });
  if (ports.length) { desired.ports = ports; }
  if ($('sw-jumbo').value !== '') { desired.jumbo = Number($('sw-jumbo').value); }
  if ($('sw-loop').value !== '') { desired.loop = $('sw-loop').value; }
  if ($('sw-storm-on').checked) {
    const storm = { ports: $('sw-storm-ports').value.trim() };
    for (const k of SW_STORM) {
      const v = $('sw-storm-' + k).value.trim();
      if (v !== '') { storm[k] = Number(v); }
    }
    desired.storm = storm;
  }
  if ($('sw-ip-on').checked) {
    desired.ip = {
      mode: $('sw-ip-mode').value,
      addr: $('sw-ip-addr').value.trim(),
      gw: $('sw-ip-gw').value.trim(),
    };
  }
  const poll = {};
  for (const k of SW_POLL) { poll[k] = num('sw-poll-' + k); }
  const r = await api('PUT', '/api/v1/config/' + section, {
    enabled: $('sw-enabled').checked,
    manage: $('sw-manage').checked,
    host: $('sw-host').value.trim(),
    mac: $('sw-mac').value.trim(),
    user: $('sw-user').value.trim(),
    uplink_port: num('sw-uplink_port'),
    enforce: $('sw-enforce').checked,
    poll,
    desired,
  });
  if (!r.ok) { return; }
  banner(`${section} applied to the switch, not saved to it until you confirm.`, 'ok');
  saved('switch');
};

const POLICIES = ['leave', 'on', 'off'];
const ESCALATIONS = ['none', 'hold', 'hold_then_cut'];

// What a node with no entry in the `nodes` list behaves like
// (NodeSettings::default). An entry is written for every row of the
// table, so these are also the values a freshly added row carries.
const NODE_DEFAULTS = {
  name: '',
  boot_policy: 'leave',
  led_sense: true,
  front_panel: true,
  t_soft_off_s: 120,
  escalation: 'hold_then_cut',
};

function select(options, value) {
  const s = document.createElement('select');
  for (const o of options) {
    const opt = document.createElement('option');
    opt.value = o; opt.textContent = o; opt.selected = o === value;
    s.appendChild(opt);
  }
  return s;
}

// One row of the per-node editor. The node id is the key of the entry
// and is not editable: it comes from the plane's address and the slot.
function nodeCfgRow(settings, present) {
  const tr = document.createElement('tr');
  tr.dataset.node = settings.node;
  cell(tr, settings.node);
  cell(tr, present ? 'yes' : 'no', present ? 'state-on' : 'dim');

  const name = document.createElement('td');
  const nameIn = document.createElement('input');
  nameIn.className = 'n-name';
  nameIn.value = settings.name || '';
  nameIn.placeholder = 'node' + settings.node;
  name.appendChild(nameIn);
  tr.appendChild(name);

  const pol = document.createElement('td');
  const polSel = select(POLICIES, settings.boot_policy);
  polSel.className = 'n-policy';
  pol.appendChild(polSel);
  tr.appendChild(pol);

  for (const [cls, on] of [['n-led', settings.led_sense],
    ['n-panel', settings.front_panel]]) {
    const td = document.createElement('td');
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.className = cls;
    box.checked = !!on;
    td.appendChild(box);
    tr.appendChild(td);
  }

  const soft = document.createElement('td');
  const softIn = document.createElement('input');
  softIn.type = 'number'; softIn.min = 0; softIn.max = 3600;
  softIn.className = 'n-soft';
  softIn.value = settings.t_soft_off_s;
  soft.appendChild(softIn);
  tr.appendChild(soft);

  const esc = document.createElement('td');
  const escSel = select(ESCALATIONS, settings.escalation);
  escSel.className = 'n-esc';
  esc.appendChild(escSel);
  tr.appendChild(esc);

  const tools = document.createElement('td');
  const del = document.createElement('button');
  del.className = 'small danger';
  del.textContent = 'x';
  del.title = 'drop this entry; the node falls back to the defaults';
  del.onclick = () => tr.remove();
  tools.appendChild(del);
  tr.appendChild(tools);
  return tr;
}

function fillNodes() {
  const table = $('nodecfg-table');
  const body = table.querySelector('tbody');
  body.textContent = '';
  const entries = new Map();
  for (const n of config.nodes.nodes || []) { entries.set(n.node, n); }
  const present = new Set();
  if (status && status.state) {
    for (const n of status.state.nodes) { present.add(n.node); }
  }
  const ids = [...new Set([...entries.keys(), ...present])].sort((a, b) => a - b);
  for (const id of ids) {
    const settings = Object.assign({ node: id }, NODE_DEFAULTS, entries.get(id) || {});
    body.appendChild(nodeCfgRow(settings, present.has(id)));
  }
  if (!ids.length) {
    emptyRow(table, 9, 'No node is present and nothing is configured. Add ' +
      'an entry below, or wait for a plane to answer.');
  }
  val('nodes-plane_update', config.nodes.plane_update);
  val('nodes-t_probe_s', config.nodes.t_probe_s);
  val('nodes-vin_trim', config.nodes.vin_trim);
  val('nodes-vin_min_mv', config.nodes.vin_min_mv);
  val('nodes-vin_max_mv', config.nodes.vin_max_mv);
  val('nodes-host_detect_w', config.nodes.host_detect_w);
  val('nodes-host_running_w', config.nodes.host_running_w);
  renderProbes();
}

$('nodecfg-add').onclick = () => {
  const id = Number($('nodecfg-add-id').value);
  if (!(id >= 1 && id <= 64)) { banner('A node id is 1..64.', 'err'); return; }
  const body = $('nodecfg-table').querySelector('tbody');
  if (body.querySelector(`tr[data-node="${id}"]`)) {
    banner(`Node ${id} already has an entry.`, 'err');
    return;
  }
  const row = nodeCfgRow(Object.assign({ node: id }, NODE_DEFAULTS), false);
  const after = [...body.querySelectorAll('tr[data-node]')]
    .find((tr) => Number(tr.dataset.node) > id);
  body.insertBefore(row, after || null);
  $('nodecfg-add-id').value = '';
  clearBanner();
};

$('nodes-reload').onclick = () => loadConfig('nodes');

function renderProbes() {
  const body = $('probe-table').querySelector('tbody');
  body.textContent = '';
  const live = status ? status.state.probes : [];
  const rows = config.nodes.probes.length ? config.nodes.probes : live;
  rows.forEach((p, i) => {
    const tr = document.createElement('tr');
    const slot = document.createElement('td'); slot.textContent = i + 1;
    const rom = document.createElement('td');
    const romIn = document.createElement('input');
    romIn.value = p.rom || ''; romIn.className = 'probe-rom';
    rom.appendChild(romIn);
    const name = document.createElement('td');
    const nameIn = document.createElement('input');
    nameIn.value = p.name || ''; nameIn.className = 'probe-name';
    name.appendChild(nameIn);
    const reading = document.createElement('td');
    const l = live[i];
    reading.textContent = l && l.temp_c !== null && l.temp_c !== undefined
      ? l.temp_c.toFixed(2) + ' C' : '-';
    tr.append(slot, rom, name, reading);
    body.appendChild(tr);
  });
}

$('probe-scan').onclick = async () => {
  const r = await api('POST', '/api/v1/probes/scan', {});
  if (r.ok) { banner('Scan queued.', 'ok'); setTimeout(refreshStatus, 2000); }
};

// PUT /api/v1/config/nodes takes the whole `nodes` section and replaces
// it, so every field goes out: a key left out would fall back to its
// default rather than keeping what is stored.
$('nodes-save').onclick = async () => {
  const rows = [...$('nodecfg-table').querySelectorAll('tbody tr[data-node]')];
  const nodes = rows.map((tr) => {
    const g = (cls) => tr.querySelector('.' + cls);
    return {
      node: Number(tr.dataset.node),
      name: g('n-name').value.trim(),
      boot_policy: g('n-policy').value,
      led_sense: g('n-led').checked,
      front_panel: g('n-panel').checked,
      t_soft_off_s: Number(g('n-soft').value) || 0,
      escalation: g('n-esc').value,
    };
  });
  const roms = [...document.querySelectorAll('.probe-rom')].map((i) => i.value.trim());
  const pnames = [...document.querySelectorAll('.probe-name')].map((i) => i.value.trim());
  const section = {
    nodes,
    plane_update: $('nodes-plane_update').value,
    probes: roms.map((rom, i) => ({ rom, name: pnames[i] })).filter((p) => p.rom),
    t_probe_s: num('nodes-t_probe_s'),
    vin_trim: Number($('nodes-vin_trim').value),
    vin_min_mv: num('nodes-vin_min_mv'),
    vin_max_mv: num('nodes-vin_max_mv'),
    host_detect_w: Number($('nodes-host_detect_w').value),
    host_running_w: Number($('nodes-host_running_w').value),
  };
  const r = await api('PUT', '/api/v1/config/nodes', section);
  if (r.ok) { banner('Nodes saved.', 'ok'); loadConfig('nodes'); }
};

// --- rules ------------------------------------------------------------

// Every rule source, with the id it needs ('' none, 'n' a probe, dry
// input or node, 'p' a plane, 'pu' a plane and a unit) and the unit its
// threshold is in. Both come from granite_core::rules::Source.
const SOURCES = [
  ['probe', 'n', 'centi-degrees C'],
  ['probe_max', '', 'centi-degrees C'],
  ['board_temp', '', 'centi-degrees C'],
  ['vin', '', 'mV'],
  ['dry_in', 'n', '0/1'],
  ['node_on', 'n', '0/1'],
  ['node_host_on', 'n', '0/1'],
  ['node_power', 'n', '0 unknown, 1 off, 2 on, 3 starting, 4 fault, 5 absent'],
  ['node_host', 'n', '0 unknown, 1 off, 2 on, 3 sleep'],
  ['node_volts', 'n', 'mV'],
  ['node_amps', 'n', 'mA'],
  ['node_watts', 'n', '0.1 W'],
  ['node_temp', 'n', 'centi-degrees C'],
  ['plane_bus_volts', 'p', 'mV'],
  ['unit_amps', 'pu', 'mA'],
  ['unit_watts', 'pu', '0.1 W'],
  ['mqtt_connected', '', '0/1'],
  ['link_up', '', '0/1'],
  ['uptime_s', '', 's'],
];
const SOURCE_NAMES = SOURCES.map((s) => s[0]);
const SOURCE_ID = {};
const SOURCE_UNIT = {};
for (const [name, kind, unit] of SOURCES) {
  SOURCE_ID[name] = kind;
  SOURCE_UNIT[name] = unit;
}
const OPS = ['>', '<', '==', 'changed'];
// `event` plus the fourteen plane verbs: a rule may run any of them
// (CommandKind::PLANE_VERBS). `unit_reset` wants a planeN.unitU target
// and `plane_reboot` a planeN one.
const RULE_ACTIONS = ['event', 'on', 'off', 'force_off', 'force_button_off',
  'force_power_off', 'reset', 'cycle', 'press', 'on_all', 'power_on',
  'power_off', 'clear_latch', 'unit_reset', 'plane_reboot'];
const REARM = ['auto', 'manual'];
const MISSING = ['ignore', 'trip'];

// Enable the id boxes the selected source uses and show its unit.
function syncRuleSource(tr) {
  const source = tr.querySelector('.r-source').value;
  const kind = SOURCE_ID[source] || '';
  const np = tr.querySelector('.r-np');
  const u = tr.querySelector('.r-u');
  np.disabled = kind === '';
  np.title = kind === 'p' ? 'plane 0..7' : 'probe, dry input or node id';
  u.disabled = kind !== 'pu';
  tr.querySelector('.r-unit').textContent = SOURCE_UNIT[source] || '';
}

function ruleRow(rule) {
  const tr = document.createElement('tr');
  // One cell per control, in the order of the table head.
  const put = (el) => { const td = document.createElement('td'); td.appendChild(el); tr.appendChild(td); return el; };
  const enabled = document.createElement('input');
  enabled.type = 'checkbox'; enabled.checked = rule.enabled; enabled.className = 'r-enabled';
  put(enabled);
  const id = document.createElement('input');
  id.type = 'number'; id.min = 1; id.max = 255; id.value = rule.id; id.className = 'r-id';
  put(id);
  const name = document.createElement('input');
  name.value = rule.name || ''; name.className = 'r-name';
  put(name);
  const src = select(SOURCE_NAMES, rule.source); src.className = 'r-source'; put(src);
  const unit = document.createElement('span');
  unit.className = 'r-unit dim';
  put(unit);
  const np = document.createElement('input');
  np.type = 'number'; np.min = 0; np.max = 64; np.className = 'r-np';
  np.value = rule.n !== undefined && rule.n !== null ? rule.n
    : (rule.p !== undefined && rule.p !== null ? rule.p : '');
  put(np);
  const u = document.createElement('input');
  u.type = 'number'; u.min = 0; u.max = 3; u.className = 'r-u';
  u.value = rule.u !== undefined && rule.u !== null ? rule.u : '';
  put(u);
  const op = select(OPS, rule.op); op.className = 'r-op'; put(op);
  for (const [k, cls] of [['threshold', 'r-threshold'], ['hysteresis', 'r-hysteresis'],
    ['hold_s', 'r-hold']]) {
    const i = document.createElement('input');
    i.type = 'number'; i.value = rule[k] || 0; i.className = cls;
    put(i);
  }
  const missing = select(MISSING, rule.missing || 'ignore');
  missing.className = 'r-missing'; put(missing);
  const action = select(RULE_ACTIONS,
    rule.action === 'act' ? rule.kind : rule.action);
  action.className = 'r-action'; put(action);
  const target = document.createElement('input');
  target.value = rule.target === null || rule.target === undefined ? 'all' : rule.target;
  target.className = 'r-target';
  put(target);
  const rearm = select(REARM, rule.rearm); rearm.className = 'r-rearm'; put(rearm);
  src.onchange = () => syncRuleSource(tr);
  const tools = document.createElement('td');
  const ack = document.createElement('button');
  ack.className = 'small'; ack.textContent = 'ack';
  ack.title = 'let a manual rule that has fired arm again';
  ack.onclick = async () => {
    const r = await api('POST', `/api/v1/rules/${Number(id.value)}/ack`, {});
    if (r.ok) { banner('Rule acknowledged.', 'ok'); }
  };
  const del = document.createElement('button');
  del.className = 'small danger'; del.textContent = 'x';
  del.onclick = () => tr.remove();
  tools.append(ack, del);
  tr.appendChild(tools);
  syncRuleSource(tr);
  return tr;
}

function fillRules() {
  const body = $('rule-table').querySelector('tbody');
  body.textContent = '';
  for (const rule of config.rules.rules) { body.appendChild(ruleRow(rule)); }
}

$('rule-add').onclick = () => {
  const used = [...document.querySelectorAll('.r-id')].map((i) => Number(i.value));
  let id = 1;
  while (used.includes(id)) { id += 1; }
  $('rule-table').querySelector('tbody').appendChild(ruleRow({
    id, enabled: false, name: '', source: 'probe_max', op: '>', threshold: 7000,
    hysteresis: 500, hold_s: 30, action: 'event', target: 'all', rearm: 'auto',
    missing: 'ignore',
  }));
};

$('rules-save').onclick = async () => {
  const rules = [...$('rule-table').querySelectorAll('tbody tr')].map((tr) => {
    const g = (cls) => tr.querySelector('.' + cls);
    const source = g('r-source').value;
    const action = g('r-action').value;
    const rule = {
      id: Number(g('r-id').value),
      enabled: g('r-enabled').checked,
      name: g('r-name').value,
      source,
      op: g('r-op').value,
      threshold: Number(g('r-threshold').value),
      hysteresis: Number(g('r-hysteresis').value),
      hold_s: Number(g('r-hold').value),
      missing: g('r-missing').value,
      target: g('r-target').value.trim() || 'all',
      rearm: g('r-rearm').value,
    };
    // The source carries its own id field: `n` for a probe, a dry input
    // or a node, `p` for a plane, `p` and `u` for a unit board.
    const kind = SOURCE_ID[source] || '';
    if (kind === 'n') { rule.n = Number(g('r-np').value) || 1; }
    if (kind === 'p' || kind === 'pu') { rule.p = Number(g('r-np').value) || 0; }
    if (kind === 'pu') { rule.u = Number(g('r-u').value) || 0; }
    if (action === 'event') { rule.action = 'event'; }
    else { rule.action = 'act'; rule.kind = action; }
    return rule;
  });
  const r = await api('PUT', '/api/v1/rules', rules);
  if (r.ok) { banner('Rules saved.', 'ok'); loadConfig('rules'); }
};

// --- security ---------------------------------------------------------

function fillSecurity() {
  $('cert-sha').textContent = text(ident.cert_sha256);
  val('sec-session_hours', config.sec.session_hours);
  val('sec-max_login_fails', config.sec.max_login_fails);
  val('sec-lockout_s', config.sec.lockout_s);
  val('sec-id_on_plain_http', config.sec.id_on_plain_http);
}

function fillModbus() {
  const m = config.sec.modbus;
  val('modbus-enabled', m.enabled);
  val('modbus-port', m.port);
  val('modbus-unit_id', m.unit_id);
  val('modbus-max_conn', m.max_conn);
  val('modbus-allow', (m.allow || []).join(', '));
}

// The login policy is part of the `sec` section and there is no route of
// its own for it, so this is a PUT of the whole section: start from what
// was loaded, because a key left out of the body falls back to its
// default (which would drop the fleet key, the device certificate and
// the Modbus settings). `sec` is staged like a network change.
$('login-policy-form').onsubmit = async (e) => {
  e.preventDefault();
  const sec = Object.assign({}, config.sec, {
    session_hours: num('sec-session_hours'),
    max_login_fails: num('sec-max_login_fails'),
    lockout_s: num('sec-lockout_s'),
    id_on_plain_http: $('sec-id_on_plain_http').checked,
  });
  const r = await api('PUT', '/api/v1/config/sec', sec);
  if (!r.ok) { return; }
  banner('Login policy applied.', 'ok');
  saved('sec');
};

$('pw-form').onsubmit = async (e) => {
  e.preventDefault();
  const body = { password: $('pw-new').value };
  if ($('pw-current').value) { body.current = $('pw-current').value; }
  const r = await api('POST', '/api/v1/security/password', body);
  $('pw-current').value = ''; $('pw-new').value = '';
  if (r.ok) { toLogin('Password changed. Log in again.'); }
};

async function loadTokens() {
  const r = await api('GET', '/api/v1/security/tokens');
  if (!r.ok) { return; }
  const body = $('token-table').querySelector('tbody');
  body.textContent = '';
  for (const t of r.data.tokens) {
    const tr = document.createElement('tr');
    const name = document.createElement('td'); name.textContent = t.name;
    const created = document.createElement('td'); created.textContent = t.created_s;
    const tools = document.createElement('td');
    const del = document.createElement('button');
    del.className = 'small danger'; del.textContent = 'revoke';
    del.onclick = async () => {
      const d = await api('DELETE', '/api/v1/security/tokens/' + encodeURIComponent(t.name));
      if (d.ok) { loadTokens(); }
    };
    tools.appendChild(del);
    tr.append(name, created, tools);
    body.appendChild(tr);
  }
}

$('token-form').onsubmit = async (e) => {
  e.preventDefault();
  const r = await api('POST', '/api/v1/security/tokens', { name: $('token-name').value });
  if (!r.ok) { return; }
  $('token-new').textContent =
    'Authorization: Bearer ' + r.data.token + '\n(shown once)';
  show($('token-new'), true);
  $('token-name').value = '';
  loadTokens();
};

$('cert-form').onsubmit = async (e) => {
  e.preventDefault();
  const r = await api('PUT', '/api/v1/security/cert', {
    cert_pem: $('cert-pem').value, key_pem: $('cert-key').value,
  });
  if (r.ok) {
    banner('Certificate stored. The HTTPS server cannot swap its TLS ' +
      'configuration while it runs, so reboot the controller and reconnect ' +
      'to start using it. Fingerprint ' + r.data.cert_sha256, 'ok');
  }
};

$('fleet-form').onsubmit = async (e) => {
  e.preventDefault();
  const r = await api('PUT', '/api/v1/security/fleet-key', { pem: $('fleet-pem').value });
  if (r.ok) { banner('Fleet recovery key set.', 'ok'); }
};

// The allow-list is part of the `sec` section, which is one of the
// sections a mistake can cut the session with, so the controller stages
// it and waits for a confirmation like a network change.
$('modbus-form').onsubmit = async (e) => {
  e.preventDefault();
  const r = await api('PUT', '/api/v1/security/modbus-allowlist', {
    enabled: $('modbus-enabled').checked,
    port: num('modbus-port'),
    unit_id: num('modbus-unit_id'),
    max_conn: num('modbus-max_conn'),
    allow: list('modbus-allow'),
  });
  if (!r.ok) { return; }
  banner('Modbus settings applied.', 'ok');
  saved('modbus');
};

// --- firmware ---------------------------------------------------------

const SLOT_TEXT = {
  running: 'running', valid: 'previous, can roll back', new: 'boots at next restart',
  pending_verify: 'not confirmed', invalid: 'failed, rolled back',
  aborted: 'failed, reset before confirmed', unknown: 'never booted by OTA', empty: 'empty',
};

async function loadFirmware() {
  const r = await api('GET', '/api/v1/firmware');
  if (r.ok) { renderFirmware(r.data); }
  loadCrash();
}

// Also from every status poll, so the countdown runs.
function renderFirmware(fw) {
  const body = $('slot-table').querySelector('tbody');
  body.textContent = '';
  for (const s of fw.slots) {
    const tr = document.createElement('tr');
    const running = s.state === 'running';
    cell(tr, s.label);
    cell(tr, (SLOT_TEXT[s.state] || s.state) + (running ? `, ${fw.state}` : ''),
      running ? 'state-on' : '');
    cell(tr, s.version || '-');
    cell(tr, s.commit, 'mono');
    cell(tr, s.built ? s.built.replace('T', ' ').replace('Z', ' UTC') : '-');
    cell(tr, s.image || '-', 'mono');
    body.appendChild(tr);
  }
  $('fw-validate').textContent =
    fw.validate_left_s === null || fw.validate_left_s === undefined
      ? '' : ` for another ${fw.validate_left_s} s`;
  show($('fw-pending'), !!fw.pending_verify);
  $('fw-rollback').disabled = !fw.rollback_available;
  $('fw-mark-valid').disabled = !fw.pending_verify;
}

// The crash record on the Firmware page: the whole record and the
// counter, with the two buttons (ADR 0007 component 4).
async function loadCrash() {
  const r = await api('GET', '/api/v1/crash');
  if (!r.ok) { return; }
  const c = r.data;
  const t = $('crash-table').querySelector('tbody');
  t.textContent = '';
  row(t, 'unplanned restarts', c.count);
  row(t, 'unacknowledged', c.unacked, c.unacked > 0 ? 'state-fault' : 'state-off');
  const last = c.last;
  if (!last) {
    row(t, 'last', 'none on the record');
  } else {
    row(t, 'reason', last.reason, 'state-fault');
    row(t, 'why', crashWhy(last));
    row(t, 'task', text(last.task));
    row(t, 'pc / ra', '0x' + last.pc.toString(16) + ' / 0x' + last.ra.toString(16));
    row(t, 'cause / mtval', last.cause + ' / 0x' + last.mtval.toString(16));
    row(t, 'firmware', text(last.fw));
    row(t, 'image', text(last.image_sha));
    row(t, 'when', stamp(last.boot_unix) || 'unknown (no sntp sync in that boot)');
    row(t, 'uptime before', last.uptime_s === null || last.uptime_s === undefined
      ? 'unknown (the RTC memory did not survive)' : last.uptime_s + ' s');
    row(t, 'boot count', last.boot_count);
    row(t, 'coredump', last.dump ? 'in flash' : 'none');
  }
  $('crash-ack2').disabled = c.unacked === 0;
  $('crash-clear').disabled = c.count === 0 && !last;
  show($('crash-dump2'), !!(last && last.dump));
}

$('upload-form').onsubmit = (e) => {
  e.preventDefault();
  const file = $('upload-file').files[0];
  if (!file) { banner('Pick an image first.', 'err'); return; }
  const bar = $('upload-progress');
  const go = e.target.querySelector('button');
  const busy = (on) => { go.disabled = on; show(bar, on); };
  bar.value = 0; busy(true);
  const xhr = new XMLHttpRequest();
  xhr.open('POST', '/api/v1/firmware/upload');
  xhr.setRequestHeader('Content-Type', 'application/octet-stream');
  xhr.upload.onprogress = (ev) => {
    if (ev.lengthComputable) { bar.value = Math.round((ev.loaded / ev.total) * 100); }
  };
  xhr.onload = () => {
    busy(false);
    let data = null;
    try { data = JSON.parse(xhr.responseText); } catch (err) { data = null; }
    if (xhr.status >= 200 && xhr.status < 300) {
      banner('Image accepted into ' + ((data && data.slot) || 'the spare slot') +
        '. Reboot to run it, then mark it valid.', 'ok');
      loadFirmware();
    } else {
      banner((data && data.error) || 'Upload failed with ' + xhr.status, 'err');
    }
  };
  xhr.onerror = () => { busy(false); banner('Upload failed.', 'err'); };
  xhr.send(file);
};

$('fw-rollback').onclick = async () => {
  if (!window.confirm('Boot the previous image?')) { return; }
  const r = await api('POST', '/api/v1/firmware/rollback', {});
  if (r.ok) { banner('Rollback scheduled.', 'ok'); loadFirmware(); }
};

$('fw-mark-valid').onclick = async () => {
  const r = await api('POST', '/api/v1/firmware/mark-valid', {});
  if (r.ok) { banner('Running image marked valid.', 'ok'); loadFirmware(); }
};

// --- maintenance ------------------------------------------------------

// The `sys` section. Not one of the sections a mistake can cut the
// session with, so the controller writes it straight through: no staging
// and no confirm. The log level takes effect at once; the device id and
// the validation window are read at boot.
function fillSys() {
  const s = config.sys;
  val('sys-device_id', s.device_id);
  val('sys-log_level', s.log_level);
  val('sys-t_validate_s', s.t_validate_s);
  val('sys-timezone', s.timezone);
  val('sys-coredump_report', s.coredump_report);
  $('sys-device_id').placeholder = text(ident.device);
}

$('sys-form').onsubmit = async (e) => {
  e.preventDefault();
  const r = await api('PUT', '/api/v1/config/sys', {
    device_id: $('sys-device_id').value.trim(),
    log_level: $('sys-log_level').value,
    t_validate_s: num('sys-t_validate_s'),
    coredump_report: $('sys-coredump_report').checked,
    timezone: $('sys-timezone').value.trim(),
  });
  if (!r.ok) { return; }
  banner('System settings saved. A changed device id or validation ' +
    'window needs a reboot; the log level is live.', 'ok');
  loadConfig('sys');
};

$('cfg-export').onclick = async () => {
  const r = await api('GET', '/api/v1/config/export');
  if (!r.ok) { return; }
  const blob = new Blob([r.raw], { type: 'application/json' });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = (ident.device || 'granite') + '-config.json';
  a.click();
  URL.revokeObjectURL(a.href);
};

$('cfg-import').onchange = async (e) => {
  const file = e.target.files[0];
  if (!file) { return; }
  const body = await file.text();
  const r = await api('POST', '/api/v1/config/import', body);
  e.target.value = '';
  if (r.ok) {
    banner('Imported.', 'ok');
    dirty.clear();
    saved();
  }
};

async function loadLog() {
  const lines = Number($('log-lines').value) || 100;
  const r = await api('GET', '/api/v1/log/tail?lines=' + lines);
  if (!r.ok) { return; }
  $('log-view').textContent = r.raw || '(empty)';
}

$('log-refresh').onclick = loadLog;

$('reboot').onclick = async () => {
  if (!window.confirm('Reboot the controller? Node power is not affected.')) { return; }
  const r = await api('POST', '/api/v1/reboot', {});
  if (r.ok) { banner('Rebooting. This page reconnects by itself.', 'ok'); }
};

$('reset-form').onsubmit = async (e) => {
  e.preventDefault();
  const confirmText = $('reset-confirm').value.trim();
  if (confirmText !== ident.device) {
    banner('Type the device id exactly: ' + ident.device, 'err');
    return;
  }
  if (!window.confirm('Erase the configuration and the admin password?')) { return; }
  const r = await api('POST', '/api/v1/factory-reset', { confirm: confirmText });
  if (r.ok) { banner('Factory reset. The controller reboots into first setup.', 'ok'); }
};

boot();
