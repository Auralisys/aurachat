// The chat plan is the newest update_plan list the model saved in this chat's tool events.
// v3:grill — drawn as in the approved prototype: a flat list in normal chats, a map grouped by assignee in
// Super agent and team chats (piano §9). The backend owns the list; this file only shows it.
const PLAN_STATUSES = ['pending', 'in_progress', 'done', 'blocked'];
const PLAN_DOCK_ROWS = 3;
const PLAN_NOTE_MAX = 48;
const PLAN_GLYPHS = {done:['ok', 's-ok'], blocked:['alert', 's-warn'], pending:['todo', 's-todo'], waiting:['blocked', 's-blocked']};
// Live lists carry no time: remember when each version was first seen.
const planSeenAt = new Map();
const planTeam = {agents:null, loading:false, queues:new Map(), open:new Map()};
let planStamp = null;

function planFromEvent(event) {
  if (event?.kind !== 'tool' || event.action !== 'update_plan' || !Array.isArray(event.plan)) return null;
  return event.plan.filter(item => typeof item?.id === 'string' && typeof item.title === 'string').map(item => ({
    id: item.id,
    title: item.title,
    status: PLAN_STATUSES.includes(item.status) ? item.status : 'pending',
    depends_on: Array.isArray(item.depends_on) ? item.depends_on.filter(id => typeof id === 'string') : [],
    note: typeof item.note === 'string' ? item.note.trim().slice(0, PLAN_NOTE_MAX) : '',
    assignee: typeof item.assignee === 'string' && item.assignee ? item.assignee : null,
  }));
}

function planSeen(plan) {
  const key = `${state.activeConversationId}:${JSON.stringify(plan)}`;
  if (!planSeenAt.has(key)) {
    planSeenAt.set(key, Date.now());
    if (planSeenAt.size > 40) planSeenAt.delete(planSeenAt.keys().next().value);
  }
  return planSeenAt.get(key);
}

function planItems() {
  const newest = entries => {
    for (let i = entries.length - 1; i >= 0; i--) {const plan = planFromEvent(entries[i]);if (plan) return plan;}
    return null;
  };
  const live = newest(activityLiveTools());
  if (live) {planStamp = live.length ? planSeen(live) : null;return live;}
  // A Super agent's direct chat shows only the plan of its current session: a closed one keeps its own.
  const from = window.saAgents?.sessionStart?.() || 0;
  for (let i = state.messages.length - 1; i >= from; i--) {
    const message = state.messages[i];
    const plan = message.role === 'assistant' ? newest(message.activity || []) : null;
    if (plan) {planStamp = !plan.length ? null : typeof message.created_at === 'number' ? message.created_at : planSeen(plan);return plan;}
  }
  planStamp = null;
  return [];
}

function planDoneCount(plan) { return plan.filter(item => item.status === 'done').length; }

function planText(key, values = {}) {
  return Object.entries(values).reduce((text, [name, value]) => text.replaceAll(`{${name}}`, String(value)), t(key));
}

function planQuote(titles) { return titles.map(title => `«${title}»`).join(', '); }

// «aspetta un'altra»: still to do, but something it depends on is not done yet.
function planKind(item, byId) {
  if (item.status === 'pending' && item.depends_on.some(id => byId?.has(id) && byId.get(id).status !== 'done')) return 'waiting';
  return item.status;
}

function planMark(item, byId = null, small = false) {
  const kind = typeof item === 'string' ? item : planKind(item, byId);
  const status = kind === 'waiting' ? 'pending' : kind;
  const mark = activityText('span', '', status === 'in_progress' ? `plan-mark ring${small ? ' sm' : ''}` : 'plan-mark');
  mark.dataset.status = status;
  if (kind === 'waiting') mark.dataset.waiting = 'true';
  mark.setAttribute('role', 'img');mark.setAttribute('aria-label', t(kind === 'waiting' ? 'plan.status_waiting' : `plan.status_${status}`));
  if (PLAN_GLYPHS[kind]) mark.append(grillIcon(PLAN_GLYPHS[kind][0], `gi ${PLAN_GLYPHS[kind][1]}`));
  return mark;
}

// One segment per item, coloured by state.
function planBar(plan, mini = false) {
  const bar = activityText('span', '', mini ? 'pbar mini' : 'pbar');bar.setAttribute('aria-hidden', 'true');
  for (const item of plan) {
    const segment = document.createElement('i');
    const kind = {done:'ok', in_progress:'now', blocked:'warn'}[item.status];
    if (kind) segment.className = kind;
    bar.append(segment);
  }
  return bar;
}

function planNote(item, kind, byId, inBox = false, now = false) {
  if (item.note) return item.note;
  if (kind === 'in_progress' && now) return t('plan.now');
  if (kind !== 'waiting' || inBox) return '';
  const waits = item.depends_on.filter(id => byId.has(id) && byId.get(id).status !== 'done').map(id => byId.get(id).title);
  return planText('plan.waits_for', {items:planQuote(waits)});
}

function planRowState(row, kind) {
  row.classList.toggle('is-done', kind === 'done');
  row.classList.toggle('is-now', kind === 'in_progress');
  row.classList.toggle('is-warn', kind === 'blocked');
}

// Consecutive items that wait for the same things run in parallel; they share a box when a later item waits for all of them.
function planNodes(plan) {
  const same = (a, b) => a.depends_on.length === b.depends_on.length && a.depends_on.every(id => b.depends_on.includes(id));
  const nodes = [];
  for (let start = 0, end; start < plan.length; start = end) {
    for (end = start + 1; end < plan.length && same(plan[start], plan[end]); end++);
    const run = plan.slice(start, end);
    const boxed = run.length > 1 && plan.slice(end).some(item => run.every(member => item.depends_on.includes(member.id)));
    for (const items of boxed ? [run] : run.map(item => [item])) nodes.push({items, boxed});
  }
  return nodes;
}

// A line joins a node to the next one when that one waits for it; it turns green once the node is done.
function planLink(node, next) {
  if (!next || !next.items.some(item => item.depends_on.some(id => node.items.some(member => member.id === id)))) return null;
  return {done: node.items.every(item => item.status === 'done'), toBox: next.boxed};
}

function planRow(item, titles, byId = new Map(), inBox = false, now = false) {
  const kind = planKind(item, byId);
  const row = activityText('div', '', 'plan-row prow');
  row.setAttribute('role', 'listitem');row.dataset.status = item.status;
  planRowState(row, kind);
  const after = item.depends_on.map(id => titles.get(id)).filter(Boolean);
  if (after.length) row.title = `${t('plan.after')} ${after.join(', ')}`;
  row.append(planMark(item, byId), activityText('span', item.title, 'plan-title grow'));
  const note = planNote(item, kind, byId, inBox, now);
  if (note) row.append(activityText('small', note, 'plan-note'));
  return row;
}

function planList(plan, now = false) {
  const titles = new Map(plan.map(item => [item.id, item.title]));
  const byId = new Map(plan.map(item => [item.id, item]));
  const nodes = planNodes(plan);
  const list = activityText('div', '', 'plan-list plist');list.setAttribute('role', 'list');
  nodes.forEach((node, index) => {
    const link = planLink(node, nodes[index + 1]);
    let host = list;
    if (node.boxed) {
      host = activityText('div', '', 'plan-group pgroup');
      const waits = node.items[0].depends_on.map(id => titles.get(id)).filter(Boolean);
      host.append(activityText('small', waits.length ? planText('plan.parallel_after', {items:planQuote(waits)}) : t('plan.parallel'), 'plan-group__label'));
      if (link) {host.classList.add('link');host.classList.toggle('ok', link.done);}
      list.append(host);
    }
    for (const item of node.items) {
      const row = planRow(item, titles, byId, node.boxed, now);
      if (link && !node.boxed) {
        row.classList.add('is-linked', 'link');
        row.classList.toggle('is-linked-done', link.done);row.classList.toggle('ok', link.done);
        row.classList.toggle('to-box', link.toBox);
      }
      host.append(row);
    }
  });
  return list;
}

function planHead(plan) {
  const head = activityText('div', '', 'plan-head');
  const sum = activityText('div', '', 'sum');
  const done = activityText('span', '', 'plan-summary');
  const [before, after = ''] = t('panel.plan_done').replace('{total}', plan.length).split('{done}');
  done.append(before, activityText('b', String(planDoneCount(plan))), after);
  sum.append(done);
  const count = (key, n) => planText(`${key}_${n === 1 ? 'one' : 'many'}`, {count:n});
  const now = plan.filter(item => item.status === 'in_progress').length, blocked = plan.filter(item => item.status === 'blocked').length;
  const states = [now && count('plan.sum_now', now), blocked && count('plan.sum_blocked', blocked)].filter(Boolean);
  if (states.length) sum.append(activityText('span', states.join(' · '), 'plan-states'));
  head.append(sum, planBar(plan));
  return head;
}

function planLegend() {
  const legend = activityText('div', '', 'legend plan-legend');
  for (const [kind, key] of [['done', 'plan.legend_done'], ['in_progress', 'plan.legend_now'], ['pending', 'plan.legend_todo'], ['waiting', 'plan.legend_waiting'], ['blocked', 'plan.legend_blocked']]) {
    const entry = activityText('span', '');
    if (kind === 'in_progress') entry.append(activityText('span', '', 'ring sm'));
    else entry.append(grillIcon(PLAN_GLYPHS[kind][0], `gi${kind === 'done' || kind === 'blocked' ? ` ${PLAN_GLYPHS[kind][1]}` : ''}`));
    entry.append(t(key));legend.append(entry);
  }
  return legend;
}

function planBox(grouped) {
  const box = activityText('div', '', 'box plan-box');
  const time = new Date(planStamp).toLocaleTimeString(lang, {hour:'2-digit', minute:'2-digit'});
  box.append(activityText('strong', planText('plan.updated_at', {time})), activityText('span', t(grouped ? 'plan.explain_map' : 'plan.explain_list')));
  return box;
}

// --- Super agent and team chats: the map grouped by who does each item ---

function planContext() {
  const found = typeof findConversation === 'function' ? findConversation(state.activeConversationId) : null;
  const conversation = found?.conversation;
  const agentId = typeof conversation?.agent_id === 'string' ? conversation.agent_id : null;
  const team = conversation?.type === 'team_management';
  // A project chat an agent follows groups its plan too, without the agent's whole queue.
  return {grouped: !!agentId || team, agentId, team, direct: !!agentId && (conversation.type || 'chat') === 'chat' && !found.project};
}

async function planLoadAgents() {
  planTeam.loading = true;
  try {planTeam.agents = await invoke('agents_list');} catch {planTeam.agents = [];}
  planTeam.loading = false;
  renderActivity();
}

function planAgentName(id) {
  if (!planTeam.agents && !planTeam.loading) planLoadAgents();
  return planTeam.agents?.find(agent => agent.id === id)?.name || id;
}

// «Piano» in a direct chat also lists the agent's queue, so «Contesto» can point there (coordinator default).
async function planLoadQueue(agentId) {
  planTeam.queues.set(agentId, planTeam.queues.get(agentId) || null);
  try {
    const detail = await invoke('agent_get', {id:agentId});
    planTeam.queues.set(agentId, (detail?.tasks || []).filter(task => ['queued', 'running'].includes(task.state)));
  } catch {planTeam.queues.set(agentId, []);}
  renderActivity();
}

function planQueue(agentId) {
  if (!planTeam.queues.has(agentId)) planLoadQueue(agentId);
  return planTeam.queues.get(agentId) || [];
}

function planGroups(plan, context) {
  const groups = new Map();
  for (const item of plan) {
    const key = item.assignee || context.agentId || '';
    if (!groups.has(key)) groups.set(key, {key, title:key ? planAgentName(key) : t('plan.group_unassigned'), items:[]});
    groups.get(key).items.push(item);
  }
  const list = [...groups.values()];
  if (context.direct) {
    const queue = planQueue(context.agentId).map(task => ({id:`task:${task.id}`, title:task.title, depends_on:[], note:task.note || '',
      status:task.state === 'running' ? 'in_progress' : 'pending'}));
    if (queue.length) list.push({key:'queue', title:t('plan.group_queue'), items:queue});
  }
  return list;
}

function planMap(plan, context) {
  const byId = new Map(plan.map(item => [item.id, item]));
  const map = activityText('div', '', 'plan-map map');
  const groups = planGroups(plan, context);
  groups.forEach((group, index) => {
    const done = planDoneCount(group.items), openKey = `${state.activeConversationId}:${group.key}`;
    const open = planTeam.open.get(openKey) ?? done < group.items.length;
    const branch = activityText('section', '', 'plan-branch');branch.dataset.group = group.key;
    const parent = activityText('button', '', 'node parent');parent.type = 'button';
    const items = activityText('div', '', 'plan-branch__items');items.setAttribute('role', 'list');
    items.id = `plan-branch-${index}`;parent.setAttribute('aria-controls', items.id);
    const chevron = activityText('span', '', 'plan-chev');
    const count = activityText('small', planText('plan.count', {done, total:group.items.length}), 'plan-branch__count');
    const check = grillIcon('ok', 'gi s-ok plan-branch__done');
    parent.append(chevron, activityText('span', group.title, 'grow'), count, check);
    const sync = isOpen => {
      parent.setAttribute('aria-expanded', String(isOpen));parent.classList.toggle('is-closed', !isOpen);
      chevron.replaceChildren(grillIcon(isOpen ? 'down' : 'right', 'gi chev'));
      check.style.display = !isOpen && done === group.items.length ? '' : 'none';
      items.hidden = !isOpen;
    };
    parent.onclick = () => {const next = parent.getAttribute('aria-expanded') !== 'true';planTeam.open.set(openKey, next);sync(next);};
    for (const item of group.items) {
      const kind = planKind(item, byId);
      const row = activityText('div', '', 'plan-row node child');
      row.setAttribute('role', 'listitem');row.dataset.status = item.status;
      row.classList.toggle('is-now', kind === 'in_progress');row.classList.toggle('is-done', kind === 'done');row.classList.toggle('is-warn', kind === 'blocked');
      row.append(planMark(item, byId), activityText('span', item.title, 'plan-title grow'));
      const note = planNote(item, kind, byId, false, true);
      if (note) row.append(activityText('small', note, 'plan-note'));
      items.append(row);
    }
    sync(open);
    branch.append(parent, items);map.append(branch);
  });
  return map;
}

function renderPlanPanel(content, plan) {
  const context = planContext();
  // A single group (the agent's own plan, nothing queued) reads better flat, as the prototype draws it.
  const all = context.grouped ? planGroups(plan, context) : null;
  const groups = all && all.length > 1 ? all : null;
  const signature = JSON.stringify([t('plan.status_done'), plan, planStamp, context, all && all.map(group => [group.key, group.title, group.items])]);
  if (content._plan === signature && content.firstElementChild?.classList.contains('plan-panel')) return;
  content._plan = signature;
  const panel = activityText('div', '', 'plan-panel grill-ui');
  const rows = all ? all.flatMap(group => group.items) : plan;
  if (!rows.length) panel.append(activityText('p', t('plan.empty'), 'activity-empty'));
  else {
    panel.append(planHead(rows), groups ? planMap(plan, context) : planList(rows, context.grouped), planLegend());
    if (planStamp && rows.length) panel.append(planBox(!!groups));
  }
  content.replaceChildren(panel);
}

// The dock shows what needs attention first: running, blocked, waiting, then finished.
function planGroup(plan) {
  const byId = new Map(plan.map(item => [item.id, item]));
  const group = activityText('section', '', 'activity-group plan-dock grill-ui');
  group.dataset.activityGroup = 'plan';
  const header = activityText('div', '', 'activity-group__header plan-dock__head');
  const title = activityText('button', '', 'activity-group__title');title.type = 'button';
  title.dataset.activityFocus = 'group:plan';
  title.append(activityText('b', t('activity.plan')), activityText('span', planText('plan.count', {done:planDoneCount(plan), total:plan.length}), 'plan-count'), planBar(plan, true));
  title.onclick = () => openActivity('plan');header.append(title);
  if (plan.length > PLAN_DOCK_ROWS) {
    const all = activityText('button', t('plan.view_all'), 'link-btn plan-view-all');all.type = 'button';all.onclick = () => openActivity('plan');
    all.dataset.activityFocus = 'all:plan';header.append(all);
  }
  group.append(header);
  const rank = {in_progress:0, blocked:1, pending:2, done:3};
  for (const item of [...plan].sort((a, b) => rank[a.status] - rank[b.status]).slice(0, PLAN_DOCK_ROWS)) {
    const kind = planKind(item, byId);
    const row = activityRowBase('plan', item);
    row.classList.add('activity-row--plan', 'prow');planRowState(row, kind);
    row.title = item.title;row.onclick = () => openActivity('plan');
    row.append(planMark(item, byId, true), activityText('span', item.title, 'activity-row__title grow'));
    const note = planNote(item, kind, byId);
    if (note) row.append(activityText('small', note, 'plan-note'));
    group.append(row);
  }
  return group;
}

// v3:grill — names and queues follow the Super agents data.
async function setupPlanTeam() {
  const listen = (name, fn) => window.__TAURI__.window.getCurrentWindow().listen(name, fn).catch(() => {});
  await listen('agents-changed', ({payload}) => {
    planTeam.agents = null;
    for (const id of payload?.ids || [...planTeam.queues.keys()]) planTeam.queues.delete(id);
    renderActivity();
  });
  await listen('super-agent-activity', ({payload}) => {if (payload?.id && planTeam.queues.has(payload.id)) {planTeam.queues.delete(payload.id);renderActivity();}});
}
