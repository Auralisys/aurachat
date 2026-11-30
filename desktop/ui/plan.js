// The chat plan is the newest update_plan list the model saved in this chat's tool events.
const PLAN_STATUSES = ['pending', 'in_progress', 'done', 'blocked'];
const PLAN_DOCK_ROWS = 3;

function planFromEvent(event) {
  if (event?.kind !== 'tool' || event.action !== 'update_plan' || !Array.isArray(event.plan)) return null;
  return event.plan.filter(item => typeof item?.id === 'string' && typeof item.title === 'string').map(item => ({
    id: item.id,
    title: item.title,
    status: PLAN_STATUSES.includes(item.status) ? item.status : 'pending',
    depends_on: Array.isArray(item.depends_on) ? item.depends_on.filter(id => typeof id === 'string') : [],
  }));
}

function planItems() {
  const newest = entries => {
    for (let i = entries.length - 1; i >= 0; i--) {const plan = planFromEvent(entries[i]);if (plan) return plan;}
    return null;
  };
  const live = newest(activityLiveTools());
  if (live) return live;
  for (let i = state.messages.length - 1; i >= 0; i--) {
    const plan = state.messages[i].role === 'assistant' ? newest(state.messages[i].activity || []) : null;
    if (plan) return plan;
  }
  return [];
}

function planDoneCount(plan) { return plan.filter(item => item.status === 'done').length; }

function planMark(status) {
  const mark = activityText('span', '', 'plan-mark');
  mark.dataset.status = status;
  mark.setAttribute('role', 'img');mark.setAttribute('aria-label', t(`plan.status_${status}`));
  if (status === 'done') mark.append(icon('check'));
  if (status === 'blocked') mark.append(icon('alert'));
  return mark;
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

// A line joins a node to the next one when that one waits for it. Each box border crossed adds 11px (padding + border + margin).
function planLink(node, next) {
  if (!next || !next.items.some(item => item.depends_on.some(id => node.items.some(member => member.id === id)))) return null;
  return {done: node.items.every(item => item.status === 'done'), cross: (node.boxed ? 1 : 0) + (next.boxed ? 1 : 0)};
}

function planRow(item, titles) {
  const row = activityText('div', '', 'plan-row');
  row.setAttribute('role', 'listitem');row.dataset.status = item.status;
  const after = item.depends_on.map(id => titles.get(id)).filter(Boolean);
  if (after.length) row.title = `${t('plan.after')} ${after.join(', ')}`;
  row.append(planMark(item.status), activityText('span', item.title, 'plan-title'));
  return row;
}

function planList(plan) {
  const titles = new Map(plan.map(item => [item.id, item.title]));
  const nodes = planNodes(plan);
  const list = activityText('div', '', 'plan-list');list.setAttribute('role', 'list');
  nodes.forEach((node, index) => {
    const host = node.boxed ? activityText('div', '', 'plan-group') : list;
    const link = planLink(node, nodes[index + 1]);
    node.items.forEach((item, position) => {
      const row = planRow(item, titles);
      if (link && position === node.items.length - 1) {
        row.classList.add('is-linked');row.classList.toggle('is-linked-done', link.done);
        row.style.setProperty('--plan-cross', link.cross);
      }
      host.append(row);
    });
    if (node.boxed) list.append(host);
  });
  return list;
}

function renderPlanPanel(content, plan) {
  const signature = JSON.stringify([t('plan.status_done'), plan]);
  if (content._plan === signature && content.firstElementChild?.classList.contains('plan-panel')) return;
  content._plan = signature;
  const panel = activityText('div', '', 'plan-panel');
  if (!plan.length) panel.append(activityText('p', t('plan.empty'), 'activity-empty'));
  else panel.append(activityText('p', t('panel.plan_done').replace('{done}', planDoneCount(plan)).replace('{total}', plan.length), 'plan-summary'), planList(plan));
  content.replaceChildren(panel);
}

// The dock shows what needs attention first: running, blocked, waiting, then finished.
function planGroup(plan) {
  const group = activityText('section', '', 'activity-group');
  group.dataset.activityGroup = 'plan';
  const header = activityText('div', '', 'activity-group__header');
  const title = activityText('button', '', 'activity-group__title');title.type = 'button';
  title.dataset.activityFocus = 'group:plan';
  title.append(activityText('span', t('activity.plan')), activityText('span', `${planDoneCount(plan)}/${plan.length}`, 'plan-count'));
  title.onclick = () => openActivity('plan');header.append(title);group.append(header);
  const rank = {in_progress:0, blocked:1, pending:2, done:3};
  for (const item of [...plan].sort((a, b) => rank[a.status] - rank[b.status]).slice(0, PLAN_DOCK_ROWS)) {
    const row = activityRowBase('plan', item);
    row.classList.add('activity-row--plan');row.title = item.title;row.onclick = () => openActivity('plan');
    const text = activityText('span', '', 'activity-row__text');
    text.append(activityText('span', item.title, 'activity-row__title'));
    row.append(planMark(item.status), text);group.append(row);
  }
  if (plan.length > PLAN_DOCK_ROWS) {
    const all = activityText('button', t('activity.view_all'), 'activity-view-all');all.type = 'button';all.onclick = () => openActivity('plan');
    all.dataset.activityFocus = 'all:plan';group.append(all);
  }
  return group;
}
