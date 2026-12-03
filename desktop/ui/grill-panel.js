// v3:grill — Super agents panes of the tabbed side panel (piano §11): «Super agents» (`team`), «Contesto di X»
// (`ctx:<id>`) and «Decisioni di X» (`dec:<id>`). Agent tabs belong to the agent, not to the chat, so they stay
// open when the chat changes. Every value comes from the backend (contracts §4.2); this file reads and draws.
const GRILL_PANEL_CLOSED_MAX = 10;
const grillPanel = {cache:new Map(), team:{filter:'all', view:'list', settings:null}, closed:[], visited:new Set(), chat:null, dismissed:new Set(), restore:null, open:new Map(), lastCtx:null, busy:new Set(), notice:null};

function isGrillPanelSection(section) { return section === 'team' || /^(ctx|dec):./.test(section || ''); }

function grillPanelAgentId(section) { return /^(ctx|dec):./.test(section || '') ? section.slice(4) : null; }

// One cached read per key; a stale entry keeps its value on screen while it reloads.
function grillPanelData(key, cmd, args = {}) {
  let entry = grillPanel.cache.get(key);
  if (!entry) grillPanel.cache.set(key, entry = {value:null, error:null, ready:false, loading:false, stale:true});
  if (entry.stale && !entry.loading) {
    entry.loading = true;entry.stale = false;
    Promise.resolve().then(() => invoke(cmd, args))
      .then(value => {entry.value = value ?? null;entry.ready = true;entry.error = null;})
      .catch(error => {entry.error = typeof localizeError === 'function' ? localizeError(error) : String(error);})
      .finally(() => {entry.loading = false;if (grillPanel.cache.get(key) === entry) renderActivity();});
  }
  return entry;
}

function grillPanelInvalidate(test) {
  for (const [key, entry] of grillPanel.cache) if (test(key)) entry.stale = true;
}

function grillPanelRetry() {
  for (const entry of grillPanel.cache.values()) if (entry.error) {entry.error = null;entry.stale = true;}
  renderActivity();
}

function grillPanelAgents() {
  const value = grillPanelData('agents', 'agents_list').value;
  return Array.isArray(value) ? value : [];
}

function grillPanelAgent(id) { return id ? grillPanelAgents().find(agent => agent.id === id) || null : null; }

function grillPanelName(id) { return grillPanelAgent(id)?.name || ''; }

function grillPanelEl(tag, cls = '', text = '') {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text) el.textContent = text;
  return el;
}

function grillPanelButton(cls, label, action, focus) {
  const button = grillPanelEl('button', cls);button.type = 'button';
  if (label) button.append(label);
  if (focus) button.dataset.activityFocus = focus;
  button.onclick = action;
  return button;
}

function grillPanelIconButton(glyph, label, title, action, focus) {
  const button = grillPanelButton('icon-btn', null, action, focus);
  button.setAttribute('aria-label', label);button.title = title;
  button.append(grillIcon(glyph));
  return button;
}

function grillPanelTime(at) { return new Date(at).toLocaleTimeString(lang, {hour:'2-digit', minute:'2-digit'}); }

// --- Tabs: titles, avatars, defaults per chat type, last closed ---

function grillPanelFullTitle(tab) {
  if (tab.section === 'team') return t('panel.team.title');
  const name = grillPanelName(grillPanelAgentId(tab.section)) || t('panel.ctx.unknown');
  return planText(tab.section.startsWith('dec:') ? 'panel.dec.title' : 'panel.ctx.title', {name});
}

function grillPanelLabel(tab) {
  if (tab.section === 'team') return t('panel.team.title');
  if (tab.section.startsWith('dec:')) return t('panel.dec.tab');
  return grillPanelName(grillPanelAgentId(tab.section)) || t('panel.ctx.unknown');
}

function grillPanelTabGlyph(glyph, tab) {
  const agent = grillPanelAgent(grillPanelAgentId(tab.section));
  const key = tab.section === 'team' ? 'grill:team' : `grill:${agent ? [agent.id, agent.avatar_color, agent.avatar_url, agent.avatar_text, agent.name, agent.state].join('|') : 'none'}`;
  if (glyph.dataset.icon === key) return;
  glyph.dataset.icon = key;
  glyph.replaceChildren(agent ? agentAvatar(agent, {size:'xs', presence:false}) : grillIcon(tab.section === 'team' ? 'users' : 'user', 'ui-icon'));
}

// `auto` is the chat a tab was opened for on the user's behalf; it stays set until the user uses the tab.
// Called without it (the user opened the tab), an automatic tab becomes the user's.
function grillPanelEnsureTab(section, auto = null) {
  let tab = browserPage.tabs.find(tab => tab.section === section);
  if (!tab) {
    tab = {id:crypto.randomUUID(), oauth:false, section, page:false, capture:false, url:'', address:'', title:'', loading:false, busy:false, opening:false, closing:false, stateVersion:0, shown:null, selected:null, filter:'all', scroll:0, auto};
    browserPage.tabs.push(tab);
  } else if (tab.auto) tab.auto = auto;
  return tab;
}

// The tabs a Super agent chat opens (piano §11): its context, the decisions first in training, «Super agents» for the team chat.
function grillPanelSections(conversation) {
  const agentId = typeof conversation.agent_id === 'string' && conversation.agent_id ? conversation.agent_id : null;
  const type = conversation.type || 'chat';
  if (type === 'team_management') return ['team'];
  if (agentId && type === 'training') return [`dec:${agentId}`, `ctx:${agentId}`];
  return agentId ? [`ctx:${agentId}`] : [];
}

// Tabs opened for a chat follow it: left untouched, they close when you move to another chat; a tab you open or use stays.
// Closing one (or the panel) in a chat stops it from reopening there.
function grillPanelChatChanged() {
  const id = state.activeConversationId || null;
  if (id === grillPanel.chat || $('#view-chat').hidden) return;
  const conversation = id ? findConversation(id)?.conversation : null;
  if (id && !conversation) return;
  grillPanel.chat = id;
  const first = !!id && !grillPanel.visited.has(id);
  if (id) grillPanel.visited.add(id);
  const sections = conversation && !grillPanel.dismissed.has(`${id} *`)
    ? grillPanelSections(conversation).filter(section => !grillPanel.dismissed.has(`${id} ${section}`)) : [];
  grillPanelDropAuto(sections);
  if (!sections.length) return;
  if (first && sections[0] === 'team') {grillPanel.team.view = 'org';grillPanel.team.settings = null;}
  if (!browserPage.tabs.some(tab => tab.auto)) grillPanel.restore = {open:browserPage.open, active:browserPage.active};
  selectPanelTab(sections.map(section => grillPanelEnsureTab(section, id))[0]);
}

function grillPanelDropAuto(keep) {
  const drop = browserPage.tabs.filter(tab => tab.auto && !keep.includes(tab.section));
  if (!drop.length) return;
  const wasActive = drop.includes(activePanelTab()), back = grillPanel.restore;
  browserPage.tabs = browserPage.tabs.filter(tab => !drop.includes(tab));
  if (!browserPage.tabs.some(tab => tab.auto)) grillPanel.restore = null;
  if (wasActive) {
    // Untouched, the panel goes back to the tab and the open state the user left it in.
    const next = browserPage.tabs.find(tab => tab.id === back?.active) || browserPage.tabs.at(-1);
    browserPage.active = null;
    if (next && browserPage.open && back?.open !== false) selectPanelTab(next);
    else {browserPage.active = next?.id ?? null;browserPage.open = false;browserPage.expanded = false;}
  }
  renderActivity();
}

// Clicking, typing or scrolling in an automatic tab, or picking it in the tab bar, makes it the user's.
function grillPanelKeep(event) {
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;
  const node = event.type === 'pointerdown' && event.button === 0 && !target.closest('.panel-tab__close') ? target.closest('#panel-tabs .panel-tab') : null;
  const tab = node ? browserPage.tabs.find(tab => tab.id === node.dataset.tabId) : target.closest('#activity-panel') ? activePanelTab() : null;
  if (tab?.auto) tab.auto = null;
}
for (const type of ['pointerdown', 'keydown', 'wheel']) document.addEventListener(type, grillPanelKeep, {capture:true, passive:true});

// The user closed the panel: this chat stops opening its tabs.
function grillPanelDeclined() {
  if (state.activeConversationId) grillPanel.dismissed.add(`${state.activeConversationId} *`);
}

function grillPanelRecordClosed(tab) {
  if (!tab?.section) return;
  if (tab.auto) grillPanel.dismissed.add(`${tab.auto} ${tab.section}`);
  grillPanel.closed = grillPanel.closed.filter(section => section !== tab.section);
  grillPanel.closed.push(tab.section);
  if (grillPanel.closed.length > GRILL_PANEL_CLOSED_MAX) grillPanel.closed.shift();
}

function grillPanelReopen() {
  while (grillPanel.closed.length) {
    const section = grillPanel.closed.pop();
    if (section === 'git' && !gitProject()?.source_folders?.length) continue;
    openPanelSection(section);return true;
  }
  return false;
}

// «Apri chat» and «Apri l'addestramento»: the main area shows the chat, the panel gains its «Contesto» tab.
async function grillPanelOpenChat(id, kind = 'direct') {
  let conversationId;
  try {conversationId = await invoke('agent_open_chat', {id, kind});}
  catch (error) {grillPanelFail(error);return;}
  if (!conversationId) return;
  const known = !!findConversation(conversationId), load = window.saAgents?.ui?.openConversationById;
  if (!known && !load) {
    window.dispatchEvent(new CustomEvent('aurachat:agent-chat', {detail:{id, kind, conversation_id:conversationId}}));
    return;
  }
  // A chat created just now is not in the sidebar data yet: agents.js reloads it before opening.
  try {await (known ? openConversation(conversationId) : load(conversationId));}
  catch (error) {grillPanelFail(error);return;}
  grillPanel.chat = conversationId;
  const tab = grillPanelEnsureTab(`ctx:${id}`, conversationId);
  selectPanelTab(kind === 'training' ? grillPanelEnsureTab(`dec:${id}`, conversationId) : tab);
}

function grillPanelAgentsPage(view, id = null) {
  window.dispatchEvent(new CustomEvent('aurachat:agents-open', {detail:id ? {view, id} : {view}}));
}

function grillPanelFail(error) {
  grillPanel.notice = {section:activePanelTab()?.section || null, text:typeof localizeError === 'function' ? localizeError(error) : String(error)};
  renderActivity();
}

// --- Pane ---

function grillPanelView(entry) { return {value:entry.value ?? null, error:entry.error, ready:entry.ready}; }

function grillPanelInputs(section) {
  const agents = grillPanelData('agents', 'agents_list');
  const id = grillPanelAgentId(section), agent = grillPanelAgent(id);
  const conversation = findConversation(state.activeConversationId)?.conversation;
  const inputs = {section, lang:document.documentElement.lang, chat:[state.activeConversationId, conversation?.type, conversation?.agent_id],
    team:{...grillPanel.team}, lastCtx:grillPanel.lastCtx, busy:[...grillPanel.busy], notice:grillPanel.notice?.section === section ? grillPanel.notice.text : null,
    agents:grillPanelView(agents)};
  if (!agent) return inputs;
  if (section.startsWith('ctx:')) {
    inputs.detail = grillPanelView(grillPanelData(`agent:${id}`, 'agent_get', {id}));
    inputs.phone = Number(inputs.detail.value?.phone_watch?.until) > Date.now(); // the box leaves when the window closes
    inputs.working = findConversation(agent.activity?.conversation_id)?.conversation?.title || '';
  } else {
    inputs.nodes = grillPanelView(grillPanelData(`nodes:${id}`, 'grill_nodes', {agent_id:id}));
    inputs.examples = grillPanelView(grillPanelData(`examples:${id}`, 'agent_examples', {id}));
    inputs.open = [...grillPanel.open].filter(([key]) => key.startsWith(`${id}:`));
  }
  return inputs;
}

function renderGrillPanel(content, section) {
  if (section.startsWith('ctx:')) grillPanel.lastCtx = grillPanelAgentId(section);
  const inputs = grillPanelInputs(section);
  const signature = JSON.stringify(inputs);
  if (content._grill === signature && content.firstElementChild?.classList.contains('gpane')) return;
  content._grill = signature;
  const pane = grillPanelEl('div', 'gpane grill-ui');pane.dataset.pane = section;
  if (inputs.notice) {const notice = grillPanelEl('p', 'g-error', inputs.notice);notice.setAttribute('role', 'alert');pane.append(notice);}
  if (inputs.agents.error && !inputs.agents.ready) grillPanelError(pane, inputs.agents.error);
  else if (!inputs.agents.ready) pane.append(grillPanelEl('p', 'pane-note', t(section === 'team' ? 'panel.team.loading' : 'panel.ctx.loading')));
  else if (section === 'team') grillTeamPane(pane);
  else {
    const agent = grillPanelAgent(grillPanelAgentId(section));
    if (!agent) grillMissingPane(pane);
    else if (section.startsWith('ctx:')) grillCtxPane(pane, agent, inputs);
    else grillDecPane(pane, agent, inputs);
  }
  content.replaceChildren(pane);
}

function grillPanelError(pane, text) {
  const box = grillPanelEl('div', 'empty');
  const error = grillPanelEl('p', 'g-error');error.setAttribute('role', 'alert');
  error.append(grillIcon('alert'), grillPanelEl('span', '', text));
  box.append(error, grillPanelButton('btn sm secondary', t('panel.team.retry'), grillPanelRetry, 'grill:retry'));
  pane.append(box);
}

function grillMissingPane(pane) {
  const box = grillPanelEl('div', 'empty');
  box.append(grillPanelEl('p', '', t('panel.ctx.missing')), grillPanelButton('btn sm secondary', t('panel.ctx.close'), () => closePanelTab(activePanelTab()), 'grill:close'));
  pane.append(box);
}

function grillWhoCard(agent, presence = true) {
  const card = grillPanelEl('div', 'who-card');
  const text = grillPanelEl('div', 'who-card__t');
  const boss = agent.reports_to ? grillPanelName(agent.reports_to) || agent.reports_to : t('panel.ctx.boss_you');
  const line = [agent.role, planText('panel.ctx.reports_to', {boss}), countLabel('panel.ctx.rules', agent.rules || 0)].filter(Boolean).join(' · ');
  text.append(grillPanelEl('b', '', agent.name), grillPanelEl('span', '', line));
  card.append(agentAvatar(agent, {size:'lg', presence}), text);
  return card;
}

function grillSection(title, count = null) {
  const section = grillPanelEl('div', 'gsec');
  const heading = grillPanelEl('h4', '', title);
  if (count !== null) heading.append(grillPanelEl('span', '', count ? String(count) : t('panel.ctx.none')));
  section.append(heading);
  return section;
}

// Arrow keys move between the tabs of a small tablist (view switch, filters).
function grillPanelTablist(list) {
  list.onkeydown = event => {
    const tabs = [...list.querySelectorAll('[role=tab]')], index = tabs.indexOf(document.activeElement);
    const next = {ArrowLeft:index - 1, ArrowRight:index + 1, Home:0, End:tabs.length - 1}[event.key];
    if (index < 0 || next === undefined) return;
    event.preventDefault();
    const target = tabs[(next + tabs.length) % tabs.length];
    target.click();
    document.querySelector(`#activity-panel-content [data-activity-focus="${target.dataset.activityFocus}"]`)?.focus();
  };
  return list;
}

// --- «Super agents»: the narrow «Tutti» list, filters, list/org chart and settings inside the tab ---

const GRILL_TEAM_FILTERS = {
  all:() => true,
  active:agent => agent.state === 'active',
  wait:agent => agent.state === 'active' && agent.activity?.kind === 'waiting',
  paused:agent => agent.state === 'paused',
};

// The same second line as the sidebar and «Tutti» (agents.js `line(agent, 'member')`), drawn with the panel classes.
function grillSharedStatus(status) {
  const line = grillPanelEl('span', 'cm__st');
  const text = grillPanelEl('span', 'txt');
  line.classList.toggle('st-typing', status.tone === 'sa-st-typing' || status.tone === 'sa-st-work');
  line.classList.toggle('st-wait', status.tone === 'sa-st-wait');
  line.classList.toggle('st-err', status.tone === 'sa-st-stop');
  if (status.ticks) {
    const ticks = grillPanelEl('span', `ticks${status.ticks === 'done' ? ' is-done' : ''}`);
    ticks.append(agentGlyph(status.ticks === 'sent' ? 'check' : 'checks', 'ui-icon gi'));
    line.append(ticks);
  } else if (status.spin) line.append(grillPanelEl('span', 'spin'));
  else if (status.glyph) line.append(agentGlyph(status.glyph, 'gi'));
  text.textContent = status.text;
  if (status.typing) {
    const dots = grillPanelEl('span', 'agent-dots');dots.append(grillPanelEl('i'), grillPanelEl('i'), grillPanelEl('i'));text.append(dots);
  }
  line.append(text);
  return line;
}

function grillTeamStatus(agent) {
  const shared = window.saAgents?.ui?.line?.(agent, 'member');
  if (shared) return grillSharedStatus(shared);
  const status = agentStatus(agent), last = agent.last_message;
  const line = grillPanelEl('span', 'cm__st');
  const text = grillPanelEl('span', 'txt');
  if (last?.from === 'user' && (!status || ['accent', 'muted'].includes(status.tone)) && !status?.typing) {
    const ticks = grillPanelEl('span', `ticks${last.ticks === 'done' ? ' is-done' : ''}`);ticks.append(grillIcon('checks'));
    text.textContent = planText('panel.team.you_said', {text:last.text});
    line.append(ticks, text);
    return line;
  }
  if (!status) {text.textContent = last?.text || '';line.append(text);return line;}
  line.classList.toggle('st-typing', !!status.typing || status.tone === 'accent');
  line.classList.toggle('st-wait', status.tone === 'warning');
  line.classList.toggle('st-err', status.tone === 'danger');
  if (status.spin) line.append(grillPanelEl('span', 'spin'));
  else if (status.glyph) line.append(agentGlyph(status.glyph, 'gi'));
  text.textContent = status.text;
  if (status.typing) {
    const dots = grillPanelEl('span', 'agent-dots');dots.append(grillPanelEl('i'), grillPanelEl('i'), grillPanelEl('i'));text.append(dots);
  }
  line.append(text);
  return line;
}

function grillTeamPane(pane) {
  const agents = grillPanelAgents(), team = grillPanel.team;
  if (team.settings) {
    const agent = agents.find(agent => agent.id === team.settings);
    if (agent) {grillSettingsPane(pane, agent);return;}
    team.settings = null;
  }
  const active = agents.filter(GRILL_TEAM_FILTERS.active).length;
  const head = grillPanelEl('div', 'team-head');
  const title = grillPanelEl('div');
  title.append(grillPanelEl('b', '', t('panel.team.title')), grillPanelEl('span', '', `${countLabel('panel.team.agents', agents.length)} · ${countLabel('panel.team.active', active)}`));
  const seg = grillPanelTablist(grillPanelEl('div', 'seg'));seg.setAttribute('role', 'tablist');seg.setAttribute('aria-label', t('panel.team.view'));
  for (const [view, glyph] of [['list', 'list'], ['org', 'org']]) {
    const button = grillPanelIconButton(glyph, t(`panel.team.view_${view}`), t(`panel.team.view_${view}`), () => {team.view = view;renderActivity();}, `grill:view:${view}`);
    button.setAttribute('role', 'tab');button.dataset.view = view;button.setAttribute('aria-selected', String(team.view === view));button.tabIndex = team.view === view ? 0 : -1;
    seg.append(button);
  }
  head.append(title, seg);
  const filters = grillPanelTablist(grillPanelEl('div', 'filters'));filters.setAttribute('role', 'tablist');filters.setAttribute('aria-label', t('panel.team.filter'));
  for (const [key, test] of Object.entries(GRILL_TEAM_FILTERS)) {
    const on = team.filter === key;
    const chip = grillPanelButton(`chip${on ? ' is-on' : ''}`, t(`panel.team.filter_${key}`), () => {team.filter = key;renderActivity();}, `grill:filter:${key}`);
    chip.append(' ', grillPanelEl('span', 'num', String(agents.filter(test).length)));
    chip.setAttribute('role', 'tab');chip.dataset.f = key;chip.setAttribute('aria-selected', String(on));chip.tabIndex = on ? 0 : -1;
    filters.append(chip);
  }
  pane.append(head, filters);
  if (!agents.length) {
    const empty = grillPanelEl('div', 'empty');
    empty.append(grillPanelEl('p', '', t('panel.team.empty')));
    pane.append(empty);
  } else {
    const org = team.view === 'org';
    const list = grillPanelEl(org ? 'ul' : 'div', `clist${org ? ' is-org' : ''}`);
    const me = grillPanelEl('div', 'cm me');
    const meOpen = grillPanelEl('span', 'cm__open');
    const meAvatar = grillPanelEl('span', 'agent-avatar md is-me');meAvatar.setAttribute('aria-hidden', 'true');meAvatar.append(grillIcon('user'));
    const roots = agents.filter(agent => !agent.reports_to).map(agent => agent.name);
    const meBody = grillPanelEl('span', 'cm__body'), meName = grillPanelEl('span', 'cm__name');
    meName.append(grillPanelEl('b', '', t('panel.team.me')), grillPanelEl('span', '', roots.length ? planText('panel.team.me_reports', {names:roots.join(', ')}) : t('panel.team.me_none')));
    meBody.append(meName);meOpen.append(meAvatar, meBody);me.append(meOpen);
    const shown = agents.filter(GRILL_TEAM_FILTERS[team.filter] || GRILL_TEAM_FILTERS.all);
    const branches = new Map();
    if (org) {
      const root = grillPanelEl('li', 'cm-branch');root.append(me);list.append(root);branches.set(null, root);
    }
    for (const agent of shown) {
      const row = grillPanelEl('div', `cm${agent.state === 'paused' ? ' is-paused' : ''}${grillPanel.lastCtx === agent.id ? ' is-sel' : ''}`);
      row.dataset.id = agent.id;
      const open = grillPanelButton('cm__open', null, () => openPanelSection(`ctx:${agent.id}`), `grill:ctx:${agent.id}`);
      open.title = planText('panel.ctx.title', {name:agent.name});
      const body = grillPanelEl('span', 'cm__body'), name = grillPanelEl('span', 'cm__name');
      name.append(grillPanelEl('b', '', agent.name), grillPanelEl('span', '', agent.role || ''));
      body.append(name, grillTeamStatus(agent));
      open.append(agentAvatar(agent, {size:'md'}), body);
      const actions = grillPanelEl('div', 'cm__act');
      actions.append(
        grillPanelIconButton('msg', planText('panel.team.chat_label', {name:agent.name}), t('panel.team.chat_title'), () => grillPanelOpenChat(agent.id), `grill:chat:${agent.id}`),
        grillPanelIconButton('cap', planText('panel.team.dec_label', {name:agent.name}), t('panel.team.dec_title'), () => openPanelSection(`dec:${agent.id}`), `grill:dec:${agent.id}`),
        grillPanelIconButton('gear', planText('panel.team.settings_label', {name:agent.name}), t('panel.team.settings_title'), () => {
          team.settings = agent.id;grillPanel.notice = null;renderActivity();
          document.querySelector('#activity-panel-content [data-activity-focus="grill:back"]')?.focus();
        }, `grill:set:${agent.id}`));
      row.append(open, actions);
      if (org) {
        const branch = grillPanelEl('li', 'cm-branch');branch.append(row);branches.set(agent.id, branch);
      } else list.append(row);
    }
    if (org) for (const agent of shown) {
      const branch = branches.get(agent.id), boss = branches.get(agent.reports_to ?? null);
      // When a filter hides the manager, keep the match without drawing a false reporting line.
      if (!boss) {list.append(branch);continue;}
      let group = boss.querySelector(':scope > ul');
      if (!group) {group = grillPanelEl('ul', 'cm-children');boss.append(group);}
      group.append(branch);
    }
    if (!shown.length) {const empty = grillPanelEl(org ? 'li' : 'div', 'empty');empty.append(grillPanelEl('p', '', t('panel.team.empty_filter')));list.append(empty);}
    pane.append(list);
  }
  const foot = grillPanelEl('div', 'team-foot');
  const create = grillPanelButton('btn sm ghost', null, () => grillPanelAgentsPage('new'), 'grill:new');create.append(grillIcon('plus'), t('panel.team.new_agent'));
  const all = grillPanelButton('btn sm ghost', null, () => grillPanelAgentsPage('all'), 'grill:all');all.append(grillIcon('expand'), t('panel.team.view_all'));
  foot.append(create, all);pane.append(foot);
}

function grillSettingsPane(pane, agent) {
  const team = grillPanel.team, busy = grillPanel.busy.has(agent.id);
  const back = () => {
    team.settings = null;grillPanel.notice = null;renderActivity();
    document.querySelector(`#activity-panel-content [data-activity-focus="grill:set:${CSS.escape(agent.id)}"]`)?.focus();
  };
  pane.onkeydown = event => {if (event.key === 'Escape' && !event.defaultPrevented) {event.preventDefault();event.stopPropagation();back();}};
  const head = grillPanelEl('div', 'set-back');
  head.append(grillPanelIconButton('back', t('panel.team.back'), t('panel.team.back'), back, 'grill:back'), grillPanelEl('b', '', planText('panel.team.settings_of', {name:agent.name})));
  const fields = grillPanelEl('div', 'set-fields');
  const field = (label, ...value) => {
    const row = grillPanelEl('div');
    const input = grillPanelEl('span', 'inp');input.append(...value);
    row.append(grillPanelEl('span', '', label), input);fields.append(row);
  };
  const swatch = grillPanelEl('i');swatch.style.background = agentGradient(agent.avatar_color);
  const boss = grillPanelEl('span', 'grow', agent.reports_to ? grillPanelName(agent.reports_to) || agent.reports_to : t('panel.team.me'));
  field(t('panel.team.field_name'), agent.name);
  field(t('panel.team.field_role'), agent.role || '');
  field(t('panel.team.field_color'), swatch, parseAgentColor(agent.avatar_color) || '');
  field(t('panel.team.field_monogram'), agent.avatar_text ? agentMonogram(agent.avatar_text) : agentDefaultMonogram(agent.name));
  field(t('panel.team.field_boss'), boss, grillIcon('down'));
  const actions = grillPanelEl('div', 'actions');
  const paused = agent.state !== 'active';
  const toggle = grillPanelButton('btn sm secondary', null, () => grillPanelSetState(agent, paused ? 'active' : 'paused'), `grill:pause:${agent.id}`);
  if (!paused) toggle.append(grillIcon('pause'));
  toggle.append(t(paused ? 'panel.team.resume' : 'panel.team.pause'));toggle.setAttribute('aria-disabled', String(busy));
  const remove = grillPanelButton('btn sm danger', null, () => grillPanelDelete(agent), `grill:delete:${agent.id}`);
  remove.append(grillIcon('trash'), planText('panel.team.delete', {name:agent.name}));remove.setAttribute('aria-disabled', String(busy));
  actions.append(toggle, remove);
  const note = grillPanelEl('p', 'pane-note', `${t('panel.team.settings_note')} `);
  const edit = grillPanelButton('link-btn', t('panel.team.edit_all'), () => grillPanelAgentsPage('edit', agent.id), `grill:edit:${agent.id}`);
  note.append(edit);
  pane.append(head, grillWhoCard(agent), fields, actions, note);
}

async function grillPanelSetState(agent, next) {
  if (grillPanel.busy.has(agent.id)) return;
  grillPanel.busy.add(agent.id);grillPanel.notice = null;renderActivity();
  try {await invoke('agent_set_state', {id:agent.id, state:next});grillPanelInvalidate(key => key === 'agents' || key === `agent:${agent.id}`);}
  catch (error) {grillPanel.notice = {section:'team', text:typeof localizeError === 'function' ? localizeError(error) : String(error)};}
  finally {grillPanel.busy.delete(agent.id);renderActivity();}
}

async function grillPanelDelete(agent) {
  if (grillPanel.busy.has(agent.id)) return;
  grillPanel.notice = null;
  let preview;
  try {preview = await invoke('agent_delete_preview', {id:agent.id});} catch (error) {grillPanelFail(error);return;}
  const moved = (preview?.reassigned || []).map(item => item.name).filter(Boolean);
  const question = [planText('panel.team.delete_confirm', {name:agent.name}),
    moved.length ? planText('panel.team.delete_moves', {names:moved.join(', '), boss:preview?.new_boss?.name || t('panel.ctx.boss_you')}) : ''].filter(Boolean).join('\n\n');
  if (!confirm(question)) return;
  grillPanel.busy.add(agent.id);renderActivity();
  try {
    await invoke('agent_delete', {id:agent.id});
    grillPanel.team.settings = null;grillPanelInvalidate(() => true);
  } catch (error) {grillPanel.notice = {section:'team', text:typeof localizeError === 'function' ? localizeError(error) : String(error)};}
  finally {grillPanel.busy.delete(agent.id);renderActivity();}
}

// --- «Contesto di X»: who it is, what it does now, the chats it follows, its queue and permissions ---

function grillCtxNow(agent, detail, working) {
  const status = agentStatus(agent), last = agent.last_message;
  const strong = grillPanelEl('strong');
  let note = '';
  if (last?.from === 'user' && (!status || ['accent', 'muted'].includes(status.tone)) && !status?.typing) {
    strong.append(grillIcon('checks', 'gi s-open'), planText('panel.team.you_said', {text:last.text}));
    note = planText(last.ticks === 'taken' || last.ticks === 'done' ? 'panel.ctx.note_read' : 'panel.ctx.note_sent', {time:grillPanelTime(last.at)});
  } else if (status) {
    if (status.spin) strong.append(grillPanelEl('span', 'spin'));
    else strong.append((status.glyph ? agentGlyph : grillIcon)(status.glyph || 'msg', `gi ${status.tone === 'warning' ? 's-warn' : status.tone === 'accent' ? 's-open' : status.tone === 'danger' ? 's-err' : 's-todo'}`));
    strong.append(status.text);
    const kind = agent.state !== 'active' ? 'paused' : agent.activity?.kind;
    if (kind === 'waiting') note = t('panel.ctx.note_waiting');
    else if (kind === 'paused') note = t('panel.ctx.note_paused');
    else if (kind === 'queued') note = (detail?.tasks || []).find(task => task.state === 'queued')?.title || '';
    else if (kind === 'typing' || kind === 'working') note = working;
    else if (kind === 'blocked') note = agent.activity?.reason || '';
  } else {
    strong.append(grillIcon('clock', 'gi s-todo'), t('panel.ctx.idle'));
    note = t('panel.ctx.note_idle');
  }
  const box = grillPanelEl('div', 'box');
  box.append(strong);
  if (note) box.append(grillPanelEl('span', '', note));
  return box;
}

const GRILL_FOLLOW_DOTS = {
  running:'run', active:'run', in_progress:'run', done_today:'ok', ok:'ok', failed:'err', error:'err', stopped:'err', blocked:'err', waiting:'wait',
};

function grillFollowDot(stateName) {
  const kind = GRILL_FOLLOW_DOTS[stateName] || '';
  const dot = grillPanelEl('span', kind === 'run' ? 'spin' : `sdot${kind && kind !== 'wait' ? ` ${kind}` : kind === 'wait' ? ' wait' : ''}`);
  dot.title = t(`panel.ctx.follow_${kind || 'done'}`);
  dot.setAttribute('role', 'img');dot.setAttribute('aria-label', dot.title);
  return dot;
}

// The phone box disappears when its window closes, without waiting for another change of the agent.
const grillPhoneTimers = new Map();
function grillPhoneExpiry(id, until) {
  if (grillPhoneTimers.get(id)?.until === until) return;
  clearTimeout(grillPhoneTimers.get(id)?.timer);
  const timer = setTimeout(() => {
    grillPhoneTimers.delete(id);
    grillPanelInvalidate(key => key === `agent:${id}`);
    renderActivity();
  }, Math.min(Math.max(0, until - Date.now()) + 1000, 2 ** 31 - 1));
  grillPhoneTimers.set(id, {until, timer});
}

function grillCtxPane(pane, agent, inputs) {
  const found = findConversation(state.activeConversationId), conversation = found?.conversation;
  // Its direct chat; a project chat it follows still offers «Apri chat».
  const own = conversation?.agent_id === agent.id && (conversation.type || 'chat') === 'chat' && !found.project;
  pane.append(grillWhoCard(agent));
  if (!own) {
    const actions = grillPanelEl('div', 'actions');
    const chat = grillPanelButton('btn sm primary', null, () => grillPanelOpenChat(agent.id), `grill:ctx-chat:${agent.id}`);chat.append(grillIcon('msg'), t('panel.ctx.open_chat'));
    const decisions = grillPanelButton('btn sm secondary', null, () => openPanelSection(`dec:${agent.id}`), `grill:ctx-dec:${agent.id}`);decisions.append(grillIcon('cap'), t('panel.ctx.decisions'));
    actions.append(chat, decisions);pane.append(actions);
  }
  const detail = inputs.detail;
  if (detail.error && !detail.ready) {grillPanelError(pane, detail.error);return;}
  if (!detail.ready) {pane.append(grillPanelEl('p', 'pane-note', t('panel.ctx.loading')));return;}
  const data = detail.value || {};
  if (!own) {const now = grillSection(t('panel.ctx.now'));now.append(grillCtxNow(agent, data, inputs.working));pane.append(now);}
  const follows = Array.isArray(data.follows) ? data.follows : [];
  const followSection = grillSection(t('panel.ctx.follows'), follows.length);
  if (follows.length) {
    const rows = grillPanelEl('div', 'rows');
    for (const follow of follows) {
      const row = grillPanelEl('div', 'row');row.title = follow.title || '';
      if (follow.tool) row.append(grillPanelEl('span', 'tool-tag', follow.tool));
      row.append(grillPanelEl('span', 'grow', follow.title || ''), grillFollowDot(follow.state));
      rows.append(row);
    }
    followSection.append(rows);
  }
  pane.append(followSection);
  // Running work is drawn in the chat as the «passo N di M» row; here only what waits its turn.
  const queue = (Array.isArray(data.tasks) ? data.tasks : []).filter(task => task.state === 'queued');
  const queueSection = grillSection(t('panel.ctx.queue'), queue.length);
  if (queue.length) {
    const rows = grillPanelEl('div', 'rows');
    for (const task of queue) {
      const row = grillPanelEl('div', 'row');row.title = task.title;
      row.append(grillIcon('clock', 'gi s-todo'), grillPanelEl('span', 'grow', task.title));
      if (task.note) row.append(grillPanelEl('small', '', task.note));
      rows.append(row);
    }
    queueSection.append(rows);
  }
  pane.append(queueSection);
  const phone = data.phone_watch;
  if (phone && Number(phone.until) > Date.now()) {
    // The phone window of this agent (piano §9): pushes go to the phone until it closes.
    const watch = grillSection(t('panel.ctx.phone'));
    const box = grillPanelEl('div', 'box'), strong = grillPanelEl('strong');
    strong.append(grillIcon('phone', 'gi s-open'), planText('panel.ctx.phone_until', {time:grillPanelTime(phone.until)}));
    const here = Array.isArray(phone.chats) && phone.chats.includes(state.activeConversationId);
    box.append(strong, grillPanelEl('span', '', planText(here ? 'panel.ctx.phone_here' : 'panel.ctx.phone_opened', {time:grillPanelTime(phone.opened_at)})));
    watch.append(box);pane.append(watch);
    grillPhoneExpiry(agent.id, phone.until);
  }
  if (own) {
    // As in the prototype, only the agent's own chat shows its permission mode; other chats show «Adesso» instead.
    const mode = ['ask', 'auto', 'full'].includes(data.permission_mode) ? data.permission_mode : 'ask';
    const permissions = grillSection(t('panel.ctx.permissions'));
    const box = grillPanelEl('div', 'box'), strong = grillPanelEl('strong');
    strong.append(grillIcon('shield', 'gi s-open'), t(`permissions.${mode}`));
    box.append(strong, grillPanelEl('span', '', t(`panel.ctx.perm_${mode}`)));
    permissions.append(box);pane.append(permissions);
  }
  pane.append(grillPanelEl('p', 'pane-note', planText('panel.ctx.note', {name:agent.name})));
}

// --- «Decisioni di X»: the grilling decisions as a map of topics (piano §8, point 6) ---

function grillDecTopics(nodes) {
  const sorted = [...nodes].sort((a, b) => (a.created_at ?? 0) - (b.created_at ?? 0) || String(a.id).localeCompare(String(b.id)));
  const byId = new Map(sorted.map(node => [node.id, node]));
  const kids = new Map();
  for (const node of sorted) {
    if (!node.parent_id || !byId.has(node.parent_id)) continue;
    if (!kids.has(node.parent_id)) kids.set(node.parent_id, []);
    kids.get(node.parent_id).push(node);
  }
  const below = node => (kids.get(node.id) || []).flatMap(child => [child, ...below(child)]);
  const topics = [], loose = [];
  for (const node of sorted) {
    if (node.parent_id && byId.has(node.parent_id)) continue;
    if (kids.has(node.id) || !node.question) {
      const items = below(node);
      if (items.length) topics.push({key:node.id, title:node.title || node.question, items});
    } else loose.push(node);
  }
  if (loose.length) topics.push({key:'loose', title:t('panel.dec.loose'), items:loose});
  return topics;
}

function grillDecHead(rules, version, decided = null, total = 0, round = null, items = []) {
  const head = grillPanelEl('div', 'plan-head');
  const sum = grillPanelEl('div', 'sum');
  const counted = grillPanelEl('span');
  const [key, values, bold] = decided === null ? [`panel.dec.rules_${rules === 1 ? 'one' : 'many'}`, {}, rules] : ['panel.dec.decided', {total}, decided];
  const [before, after = ''] = planText(key, values).split(decided === null ? '{count}' : '{done}');
  counted.append(before, grillPanelEl('b', '', String(bold)), after);
  sum.append(counted);
  const side = decided === null ? (version ? planText('panel.dec.profile_short', {version}) : t('panel.dec.no_profile'))
    : round ? planText('panel.dec.round', {n:round}) : decided === total ? t('panel.dec.all_done') : '';
  if (side) sum.append(grillPanelEl('span', '', side));
  head.append(sum);
  if (items.length) {
    const bar = grillPanelEl('div', 'pbar');bar.setAttribute('aria-hidden', 'true');
    for (const [, kind] of items) {const segment = grillPanelEl('i', kind);bar.append(segment);}
    head.append(bar);
  }
  return head;
}

function grillDecLegend() {
  const legend = grillPanelEl('div', 'legend');
  for (const [glyph, cls, key] of [['ok', 's-ok', 'decided'], ['open', 's-open', 'open'], ['clock', 's-later', 'deferred'], ['blocked', '', 'waiting']]) {
    const entry = grillPanelEl('span');entry.append(grillIcon(glyph, `gi${cls ? ` ${cls}` : ''}`), t(`panel.dec.legend_${key}`));legend.append(entry);
  }
  return legend;
}

function grillDecPane(pane, agent, inputs) {
  const nodes = inputs.nodes;
  if (nodes.error && !nodes.ready) {grillPanelError(pane, nodes.error);return;}
  if (!nodes.ready) {pane.append(grillPanelEl('p', 'pane-note', t('panel.dec.loading')));return;}
  const topics = grillDecTopics(Array.isArray(nodes.value) ? nodes.value : []);
  if (!topics.length) {
    const empty = grillPanelEl('div', 'empty');
    const training = grillPanelButton('btn sm secondary', null, () => grillPanelOpenChat(agent.id, 'training'), `grill:training:${agent.id}`);
    training.append(grillIcon('cap'), t('panel.dec.open_training'));
    empty.append(grillPanelEl('p', '', planText('panel.dec.empty', {name:agent.name})), training);
    pane.append(grillDecHead(agent.rules || 0, agent.profile_version || 0), empty, grillPanelEl('p', 'pane-note', planText('panel.dec.note', {name:agent.name})));
    return;
  }
  const all = topics.flatMap(topic => topic.items);
  const now = all.find(node => node.state === 'open');
  const marks = new Map();
  for (const topic of topics) {
    let previous = null;
    for (const node of topic.items) {
      let mark;
      if (node.state === 'decided') mark = {glyph:'ok', cls:'s-ok', note:node.answer || '', bar:'ok'};
      else if (node.state === 'deferred') mark = {glyph:'clock', cls:'s-later', note:t('panel.dec.deferred'), bar:'warn'};
      else if (node.state === 'skipped') mark = {glyph:'skip', cls:'s-skip', note:t('panel.dec.skipped'), bar:''};
      else if (node === now) mark = {ring:true, note:t('panel.dec.now'), bar:'now'};
      else if (previous) mark = {glyph:'blocked', cls:'s-blocked', note:planText('panel.dec.after', {title:previous.title || previous.question}), bar:''};
      else mark = {glyph:'open', cls:'s-open', note:node.round ? planText('panel.dec.round_short', {n:node.round}) : '', bar:''};
      if (node.state === 'open') previous = node;
      marks.set(node, mark);
    }
  }
  const decided = all.filter(node => node.state === 'decided').length;
  const round = now?.round || Math.max(0, ...all.filter(node => node.state === 'open').map(node => node.round || 0)) || null;
  pane.append(grillDecLegend(), grillDecHead(0, 0, decided, all.length, round, all.map(node => [node, marks.get(node).bar])));
  const map = grillPanelEl('div', 'map');
  topics.forEach((topic, index) => {
    const done = topic.items.filter(node => node.state === 'decided').length, openKey = `${agent.id}:${topic.key}`;
    const isOpen = grillPanel.open.get(openKey) ?? done < topic.items.length;
    const items = grillPanelEl('div', 'plan-branch__items');items.id = `grill-topic-${index}`;items.setAttribute('role', 'list');items.hidden = !isOpen;
    const parent = grillPanelButton(`node parent${isOpen ? '' : ' is-closed'}`, null, () => {grillPanel.open.set(openKey, !isOpen);renderActivity();}, `grill:topic:${topic.key}`);
    parent.setAttribute('aria-expanded', String(isOpen));parent.setAttribute('aria-controls', items.id);
    const chevron = grillPanelEl('span', 'plan-chev');chevron.append(grillIcon(isOpen ? 'down' : 'right', 'gi chev'));
    parent.append(chevron, grillPanelEl('span', 'grow', topic.title), grillPanelEl('small', '', planText('panel.dec.count', {done, total:topic.items.length})));
    if (!isOpen && done === topic.items.length) parent.append(grillIcon('ok', 'gi s-ok'));
    for (const node of topic.items) {
      const mark = marks.get(node);
      const row = grillPanelEl('div', `node child${node === now ? ' is-now' : ''}`);row.setAttribute('role', 'listitem');row.dataset.state = node.state;
      row.title = [node.question, node.answer].filter(Boolean).join('\n');
      if (mark.ring) {const ring = grillPanelEl('span', 'ring');ring.setAttribute('role', 'img');ring.setAttribute('aria-label', t('panel.dec.now_label'));row.append(ring);}
      else {const icon = grillIcon(mark.glyph, `gi ${mark.cls}`);row.append(icon);}
      row.append(grillPanelEl('span', 'grow', node.title || node.question));
      if (mark.note) row.append(grillPanelEl('small', '', mark.note));
      items.append(row);
    }
    const branch = grillPanelEl('section', 'plan-branch');branch.dataset.topic = topic.key;
    branch.append(parent, items);map.append(branch);
  });
  pane.append(map);
  const examples = Array.isArray(inputs.examples.value) ? inputs.examples.value : [];
  const box = grillPanelEl('div', 'box');
  const profile = agent.profile_version ? planText('panel.dec.profile', {version:agent.profile_version, rules:countLabel('panel.ctx.rules', agent.rules || 0)}) : t('panel.dec.no_profile');
  const ran = examples.map(example => example.run_at).filter(Boolean);
  const passed = examples.filter(example => example.status === 'pass').length;
  const tests = !examples.length ? t('panel.dec.tests_none') : ran.length
    ? planText('panel.dec.tests', {pass:passed, total:examples.length, date:new Date(Math.max(...ran)).toLocaleDateString(lang, {day:'numeric', month:'long'})})
    : planText('panel.dec.tests_new', {pass:passed, total:examples.length});
  box.append(grillPanelEl('strong', '', profile), grillPanelEl('span', '', tests));
  pane.append(box);
}

// --- «Nuova scheda»: the Super agents tool and the row of avatars ---

function renderGrillNewTab() {
  const agents = grillPanelAgents();
  const tools = document.querySelector('#browser-empty .panel-tools');
  let button = document.getElementById('panel-open-team'), section = document.getElementById('panel-team-section');
  if (!tools || !agents.length) {button?.remove();section?.remove();return;}
  const waiting = agents.filter(GRILL_TEAM_FILTERS.wait).length;
  const signature = JSON.stringify([document.documentElement.lang, waiting, agents.map(agent => [agent.id, agent.name, agent.avatar_color, agent.avatar_url, agent.avatar_text, agent.state, agent.activity?.kind])]);
  if (button && section && button._grill === signature) return;
  if (!button) {
    button = grillPanelEl('button', 'is-new');button.type = 'button';button.id = 'panel-open-team';
    button.onclick = () => openPanelSection('team');
    tools.prepend(button);
    // Prototype order: Super agents, Piano, then the standard tools.
    const plan = tools.querySelector('[data-panel-tool="plan"]');
    if (plan) button.after(plan);
  }
  button._grill = signature;
  const text = grillPanelEl('span', 'panel-tool__text'), info = grillPanelEl('span', 'panel-tool__info');
  info.append(`${t('panel.team.new')} · ${countLabel('panel.team.agents', agents.length)}`);
  if (waiting) info.append(' · ', grillPanelEl('b', '', countLabel('panel.team.waiting', waiting)));
  text.append(grillPanelEl('span', 'panel-tool__title', t('panel.team.title')), info);
  button.replaceChildren(grillIcon('users', 'ui-icon'), text, grillPanelEl('kbd', '', 'Ctrl+Shift+U'));
  if (!section) {
    section = grillPanelEl('section', 'newtab-section grill-avatars');section.id = 'panel-team-section';
    section.setAttribute('aria-labelledby', 'panel-team-title');
    tools.closest('.newtab-section').after(section);
  }
  const heading = grillPanelEl('h2', '', t('panel.team.title'));heading.id = 'panel-team-title';
  const row = grillPanelEl('div', 'avrow');
  for (const agent of agents) {
    const open = grillPanelButton('', null, () => openPanelSection(`ctx:${agent.id}`));
    open.title = planText('panel.ctx.title', {name:agent.name});
    open.append(agentAvatar(agent, {size:'md'}), grillPanelEl('span', '', agent.name));
    row.append(open);
  }
  section.replaceChildren(heading, row);
}

// --- Events and shortcuts ---

async function setupGrillPanel() {
  const listen = (name, fn) => window.__TAURI__.window.getCurrentWindow().listen(name, fn).catch(() => {});
  await listen('agents-changed', ({payload}) => {
    const ids = Array.isArray(payload?.ids) ? payload.ids : null;
    grillPanelInvalidate(key => key === 'agents' || (/^(agent|examples):/.test(key) && (!ids || ids.includes(key.slice(key.indexOf(':') + 1)))));
    renderActivity();
  });
  await listen('grill-changed', () => {grillPanelInvalidate(key => key.startsWith('nodes:'));renderActivity();});
  // A registry scan changed external sessions: a PM's context lists them among the followed chats.
  await listen('ext-sessions-changed', () => {grillPanelInvalidate(key => key === 'agents' || key.startsWith('agent:'));renderActivity();});
  await listen('super-agent-activity', ({payload}) => {
    if (!payload?.id) return;
    const agent = grillPanelAgent(payload.id);
    if (agent && payload.activity) agent.activity = payload.activity;
    grillPanelInvalidate(key => key === `agent:${payload.id}`);
    renderActivity();
  });
  document.addEventListener('keydown', event => {
    if (!(event.ctrlKey || event.metaKey) || !event.shiftKey || event.altKey || event.repeat) return;
    const letter = /^Key[A-Z]$/.test(event.code) ? event.code.slice(3) : event.key?.length === 1 ? event.key.toUpperCase() : '';
    if (!['U', 'T'].includes(letter) || $('#view-chat').hidden || !$('#settings-overlay').hidden || $('.main').inert || document.querySelector('dialog[open]')) return;
    if (letter === 'U') {event.preventDefault();openPanelSection('team');return;}
    if (grillPanel.closed.length) {event.preventDefault();grillPanelReopen();}
  });
}
