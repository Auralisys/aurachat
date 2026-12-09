// Super agents (v3:ui-a): sidebar «Super agents», agent chat header and message authors, the «Tutti i Super
// agents» page with its settings panel and the org chart. Every action calls the backend commands of
// contracts §4.2 and every validation error comes back as a code shown through `errors.<code>`. Layout and
// copy follow the approved prototype (super-agent-anteprima.html); the chat itself stays the common view.
(() => {
  const NS = 'http://www.w3.org/2000/svg';
  const SIDEBAR_COUNT = 3;
  const ME_GRADIENT = 'linear-gradient(160deg,#5a5870,#2e2d3a)';
  const call = (cmd, args = {}) => window.__TAURI__.core.invoke(cmd, args);
  const tx = (key, values = {}) => agentTranslate(key, key, values);
  const has = key => typeof t === 'function' && t(key) !== key;
  const count = (key, n, values = {}) => tx(n === 0 && has(`${key}_zero`) ? `${key}_zero` : `${key}_${n === 1 ? 'one' : 'other'}`, {n, ...values});
  const app = () => {try {return state;} catch {return null;}};
  const $id = id => document.getElementById(id);
  const reducedMotion = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

  function errMsg(error) {
    const raw = typeof errText === 'function' ? errText(error) : String(error?.message ?? error);
    if (raw === 'agent_not_found') return tx('agents.error.not_found');
    return typeof localizeError === 'function' ? localizeError(raw) : raw;
  }

  function h(tag, props = {}, ...kids) {
    const el = document.createElement(tag);
    for (const [key, value] of Object.entries(props || {})) {
      if (value == null || value === false) continue;
      if (key === 'class') el.className = value;
      else if (key === 'text') el.textContent = value;
      else if (key === 'style') for (const [name, v] of Object.entries(value)) el.style.setProperty(name, v);
      else if (key === 'dataset') Object.assign(el.dataset, value);
      else if (key.startsWith('on') && typeof value === 'function') el.addEventListener(key.slice(2), value);
      else if (key === 'value') el.value = value;
      else el.setAttribute(key, value === true ? '' : String(value));
    }
    el.append(...kids.flat().filter(kid => kid != null && kid !== false));
    return el;
  }

  function ic(name) {
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('class', 'ui-icon sa-i');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    svg.innerHTML = (typeof agentIcons !== 'undefined' && agentIcons[name]) || '';
    return svg;
  }

  const dots = agentDots;
  const meAvatar = size => h('span', {class:`agent-avatar ${size} is-me`, 'aria-hidden':'true', style:{'--av':ME_GRADIENT}}, ic('user'));
  const uuid = () => globalThis.crypto?.randomUUID?.() || `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  const vtName = id => `sa-n-${String(id).replace(/[^a-zA-Z0-9_-]/g, '_')}`;

  // ===== Time =====
  const loc = () => document.documentElement.lang || 'it';
  const hm = ms => new Intl.DateTimeFormat(loc(), {hour:'2-digit', minute:'2-digit', hourCycle:'h23'}).format(ms);
  const dayKey = ms => {const d = new Date(ms);return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;};
  const isToday = ms => dayKey(ms) === dayKey(Date.now());
  const isYesterday = ms => {const d = new Date();d.setDate(d.getDate() - 1);return dayKey(ms) === dayKey(d);};
  const shortDay = ms => new Intl.DateTimeFormat(loc(), {day:'numeric', month:'short'}).format(ms).replace(/\.$/, '');
  const longDay = ms => new Intl.DateTimeFormat(loc(), {day:'numeric', month:'long'}).format(ms);
  function shortTime(ms) {
    if (!ms) return '';
    if (isToday(ms)) return hm(ms);
    if (isYesterday(ms)) return tx('agents.time.yesterday');
    return shortDay(ms);
  }
  function atTime(ms) {
    if (isToday(ms)) return tx('agents.time.at', {time:hm(ms)});
    if (isYesterday(ms)) return tx('agents.time.yesterday_at', {time:hm(ms)});
    return tx('agents.time.day_at', {day:shortDay(ms), time:hm(ms)});
  }
  function dayLabel(ms) {
    if (isToday(ms)) return tx('agents.day.today');
    const sameYear = new Date(ms).getFullYear() === new Date().getFullYear();
    return sameYear ? longDay(ms) : new Intl.DateTimeFormat(loc(), {day:'numeric', month:'long', year:'numeric'}).format(ms);
  }

  function listJoin(names) {
    if (names.length < 2) return names.join('');
    let text = new Intl.ListFormat(loc(), {style:'long', type:'conjunction'}).format(names);
    const last = names[names.length - 1];
    if (loc().startsWith('it') && /^[EÈ]/i.test(last)) text = text.replace(new RegExp(` e ${last.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`), ` ed ${last}`);
    return text;
  }

  // ===== State =====
  const S = {
    agents:[], loaded:false, loading:false, error:'', owner:undefined, seq:0, listening:false, reloadTimer:0, frame:0,
    page:null, filter:'all', query:'', settings:null, orgSel:null, activeKey:undefined, clientSel:null, clientNew:false, clientsSeen:0,
    details:new Map(), routes:new Map(), bossOpts:new Map(), misc:new Map(), clients:new Map(),
    sessionOpen:null, sessionCards:new Map(), sessionCardsFor:null, sessionBar:null, sessionFocus:null, closingSession:false,
    notesOpen:new Set(),
    checks:new Map(), checkTimer:0, checksBusy:false,
  };
  const byId = id => S.agents.find(agent => agent.id === id) || null;
  const lastAt = agent => Math.max(agent.last_used_at || 0, agent.last_message?.at || 0);
  const isPaused = agent => agent.state !== 'active' || agent.activity?.kind === 'paused';
  const byPosition = (a, b) => (a.position ?? 0) - (b.position ?? 0) || String(a.name).localeCompare(String(b.name));
  const recent = n => [...S.agents].sort((a, b) => lastAt(b) - lastAt(a) || byPosition(a, b)).slice(0, n);
  const children = bossId => S.agents.filter(agent => bossId === null
    ? !agent.reports_to || !byId(agent.reports_to)
    : agent.reports_to === bossId).sort(byPosition);

  function invalidate(ids) {
    if (!ids?.length) S.details.clear(); else ids.forEach(id => S.details.delete(id));
    S.routes.clear();S.bossOpts.clear();S.misc.clear();
  }

  // Cached backend reads: undefined while loading, null on failure; the page re-renders when they land.
  function need(map, key, fetcher) {
    const hit = map.get(key);
    if (hit) return hit.value;
    const entry = {value:undefined};
    map.set(key, entry);
    Promise.resolve().then(fetcher).then(value => {entry.value = value ?? null;}, () => {entry.value = null;})
      .finally(() => {if (map.get(key) === entry) queueRender();});
    return undefined;
  }
  const detail = id => need(S.details, id, () => call('agent_get', {id}));

  function queueRender() {
    if (S.frame) return;
    S.frame = requestAnimationFrame(() => {S.frame = 0;renderAll();});
  }

  async function load() {
    const seq = ++S.seq;
    S.loading = true;
    try {
      const list = await call('agents_list');
      if (seq !== S.seq) return;
      S.agents = Array.isArray(list) ? list : [];
      S.loaded = true;S.error = '';
    } catch (error) {
      if (seq !== S.seq) return;
      if (!S.loaded) S.error = errMsg(error);
    } finally {
      if (seq === S.seq) S.loading = false;
    }
    if (seq === S.seq) renderAll();
  }

  function scheduleReload() {
    clearTimeout(S.reloadTimer);
    S.reloadTimer = setTimeout(load, 80);
  }

  function listen() {
    if (S.listening) return;
    S.listening = true;
    let win = null;
    try {win = window.__TAURI__?.window?.getCurrentWindow?.();} catch {}
    if (!win?.listen) return;
    const on = (name, handler) => {try {Promise.resolve(win.listen(name, handler)).catch(() => {});} catch {}};
    on('agents-changed', ({payload}) => {invalidate(payload?.ids);scheduleReload();});
    on('super-agent-activity', ({payload}) => {
      const agent = byId(payload?.id);
      if (!agent) {scheduleReload();return;}
      const before = agent.activity?.kind;
      agent.activity = payload.activity || {kind:'idle'};
      // A turn that starts or ends moves tasks between queued/running/done: reread them.
      if ((before === 'working') !== (agent.activity.kind === 'working')) {S.details.delete(agent.id);S.misc.delete('org');}
      queueRender();
    });
    on('agent-message', ({payload}) => {invalidate(payload?.id ? [payload.id] : null);scheduleReload();});
    on('agent-tasks-changed', scheduleReload);
    // External sessions count among a PM's followed chats.
    on('ext-sessions-changed', scheduleReload);
    on('clients-changed', reloadClients);
  }

  // ===== Status line (sidebar row, «Tutti» member, org node) =====
  function line(agent, surface) {
    const act = agent.activity || {kind:'idle'};
    const msg = agent.last_message;
    const node = surface === 'node', member = surface === 'member';
    if (agent.state === 'paused' || act.kind === 'paused') {
      return {glyph:'pause', text:member && act.since ? tx('agents.line.paused_since', {date:longDay(act.since)}) : tx('agents.status.paused')};
    }
    if (agent.state === 'stopped') return {glyph:'ban', text:tx('agents.status.stopped')};
    if (act.kind === 'typing') return {tone:'sa-st-typing', dots:true, text:tx('agents.status.typing')};
    if (act.kind === 'waiting') {
      const reason = msg && msg.from !== 'user' && msg.text ? msg.text : act.reason ? tx(`agents.reason.${act.reason}`) : '';
      return {tone:'sa-st-wait', glyph:'alert', text:!node && reason ? tx('agents.status.waiting_for', {reason}) : tx('agents.status.waiting')};
    }
    if (act.kind === 'blocked') {
      const reason = act.reason ? tx(`agents.reason.${act.reason}`) : '';
      return {tone:'sa-st-stop', glyph:'ban', text:!node && reason ? tx('agents.status.blocked_for', {reason}) : tx('agents.status.blocked')};
    }
    if (!node && msg?.from === 'user' && msg.text) {
      return {ticks:msg.ticks || 'sent', text:member ? tx('agents.line.you', {text:msg.text}) : msg.text};
    }
    if (act.kind === 'working') {
      const steps = act.steps ? act : null;
      return {tone:'sa-st-work', dots:true, text:steps
        ? tx('agents.line.step', {step:act.step ?? 1, steps:act.steps})
        : tx('agents.status.working')};
    }
    if (act.kind === 'queued') return {glyph:'clock', text:node ? tx('agents.line.queued_short') : tx('agents.status.queued', {queued:act.queued ?? 1})};
    const daily = /^daily@(\d{1,2}):(\d{2})$/.exec(agent.report_cadence || '');
    const dailyLine = () => {
      if (!daily) return null;
      if (!node) return {glyph:'clock', text:tx('agents.line.daily', {time:`${daily[1].padStart(2, '0')}:${daily[2]}`})};
      return {glyph:'clock', text:tx('agents.line.daily_short', {time:daily[2] === '00' ? String(Number(daily[1])) : `${daily[1]}:${daily[2]}`})};
    };
    if (node) return dailyLine() || {text:tx('agents.line.idle')};
    if (member) return dailyLine() || (msg?.text ? {text:msg.text} : {text:tx('agents.line.idle')});
    return msg?.text ? {text:msg.text} : dailyLine() || {text:agent.role || tx('agents.line.idle')};
  }

  const ticksEl = state => h('span', {class:`sa-ticks${state === 'done' ? ' is-done' : ''}`, role:'img', 'aria-label':tx(`agents.ticks.${state}`)},
    ic(state === 'sent' ? 'check' : 'checks'));

  function statusEl(tag, cls, st) {
    const el = h(tag, {class:[cls, st.tone].filter(Boolean).join(' ')});
    if (st.ticks) el.append(ticksEl(st.ticks));
    else if (st.glyph) el.append(ic(st.glyph));
    const text = h('span', {class:'sa-txt', text:st.text});
    if (st.dots) text.append(dots());
    el.append(text);
    return el;
  }

  // Keeps keyboard focus on the same logical control when a region is rebuilt.
  function withFocus(container, rebuild) {
    const key = container.contains(document.activeElement) ? document.activeElement.closest('[data-sa-key]')?.dataset.saKey : null;
    rebuild();
    if (key) container.querySelector(`[data-sa-key="${CSS.escape(key)}"]`)?.focus({preventScroll:true});
  }

  // ===== Mount (runs before app.js initialises: data-i18n attributes are translated by init) =====
  function mount() {
    document.querySelector('.sidebar__actions')?.remove();
    const plus = $id('btn-new-recent-chat');
    if (plus) plus.id = 'btn-new-chat';
    const scroll = document.querySelector('.sidebar__scroll');
    if (scroll && !$id('sa-sidebar')) {
      scroll.prepend(h('details', {id:'sa-sidebar', class:'sidebar-section sa-section', open:true},
        h('summary', {class:'sidebar__section-head', 'aria-labelledby':'sa-sidebar-label'},
          h('span', {class:'section-label'}, h('span', {id:'sa-sidebar-label', 'data-i18n':'agents.title'}), ic('down')),
          h('span', {class:'section-actions'},
            h('button', {type:'button', class:'sa-link-btn', id:'sa-all', 'aria-pressed':'false', 'data-i18n':'agents.all', onclick:() => openPage(S.page || 'list')}),
            h('button', {type:'button', class:'sa-icon-btn', id:'sa-hire', 'data-i18n-aria-label':'agents.hire', 'data-i18n-title':'agents.hire', onclick:() => openCreate()}, ic('plus')))),
        h('div', {class:'sa-agents', id:'sa-agent-list', 'aria-busy':'true'})));
    }
    const main = document.querySelector('main.main');
    if (main && !$id('view-agents')) {
      main.append(h('section', {id:'view-agents', class:'view sa-page', hidden:true, 'aria-labelledby':'sa-page-title'},
        h('div', {class:'sa-roster'},
          h('div', {class:'sa-roster__head'},
            h('div', {class:'sa-roster__title'}, h('h3', {id:'sa-page-title', tabindex:'-1', 'data-i18n':'agents.title'}), h('span', {id:'sa-page-count'})),
            h('label', {class:'sa-input sa-search'}, ic('search'),
              h('input', {id:'sa-search', type:'search', autocomplete:'off', spellcheck:'false',
                oninput:event => {S.query = event.target.value;renderPage();},
                onkeydown:event => {if (event.key === 'Escape' && event.target.value) {event.stopPropagation();event.target.value = '';S.query = '';renderPage();}}})),
            h('button', {type:'button', class:'sa-btn ghost', id:'sa-team', 'data-i18n-title':'agents.team', 'data-i18n-aria-label':'agents.team', onclick:() => openTeamChat()}, ic('users'), h('span', {'data-i18n':'agents.team'})),
            h('button', {type:'button', class:'sa-btn primary', id:'sa-create', onclick:() => S.page === 'clients' ? openClientCreate() : openCreate()}, ic('plus'), h('span', {'data-i18n':'agents.new'}))),
          h('div', {class:'sa-roster__bar', id:'sa-bar'}),
          h('div', {class:'sa-roster__body', id:'sa-body'})),
        h('aside', {class:'sa-side', id:'sa-side', hidden:true, onkeydown:sideKeys})));
    }
  }

  // ===== Sidebar =====
  function renderSidebar() {
    const st = app();
    if (!st) return;
    const owner = st.config?.firebase_email ?? '';
    if (S.owner !== undefined && owner !== S.owner) {
      S.seq++;S.agents = [];S.loaded = false;S.loading = false;S.error = '';S.settings = null;S.orgSel = null;invalidate();
    }
    S.owner = owner;
    listen();
    if (!S.loaded && !S.loading && !S.error) load();
    renderSidebarSection();
    renderLegacyProjectCards(chatAgent(activeConv()));
    refreshCards();
    window.saTasks?.sync();
  }

  function isOpenChatOf(agent) {
    if (S.page || $id('view-chat')?.hidden) return false;
    const conv = activeConv();
    return !!conv && (conv.agent_id === agent.id && !followed(conv) || conv.id === agent.direct_chat_id || conv.id === agent.training_chat_id);
  }

  function agentRow(agent) {
    const st = line(agent, 'row');
    const active = isOpenChatOf(agent);
    const when = lastAt(agent);
    const label = [agent.name, agent.role, st.text, agent.unread ? count('agents.unread', agent.unread) : ''].filter(Boolean).join(', ');
    return h('button', {type:'button', class:['sa-agent', active && 'is-active', agent.unread && 'has-unread', isPaused(agent) && 'is-paused'].filter(Boolean).join(' '),
      'aria-current':active ? 'page' : null, 'aria-label':label, dataset:{saKey:`row-${agent.id}`, agentId:agent.id}, onclick:() => openAgentChat(agent.id, 'direct')},
    agentAvatar(agent),
    h('span', {class:'sa-agent__body'},
      h('span', {class:'sa-agent__row'},
        h('span', {class:'sa-agent__name', text:agent.name}),
        h('span', {class:'sa-agent__role', text:agent.role || ''}),
        when ? h('time', {class:'sa-agent__time', datetime:new Date(when).toISOString(), text:shortTime(when)}) : null),
      withBadge(statusEl('span', 'sa-agent__sub', st), agent.unread)));
  }

  function withBadge(el, unread) {
    if (unread) el.append(h('span', {class:'sa-badge', 'aria-hidden':'true', text:unread > 99 ? '99+' : String(unread)}));
    return el;
  }

  function renderSidebarSection() {
    const list = $id('sa-agent-list');
    if (!list) return;
    const all = $id('sa-all');
    all.classList.toggle('is-on', !!S.page);
    all.setAttribute('aria-pressed', String(!!S.page));
    let kids;
    if (!S.loaded && S.error) {
      kids = [h('div', {class:'sa-sidebar-note is-error', role:'alert'}, `${tx('agents.error.load')} `,
        h('button', {type:'button', text:tx('agents.retry'), dataset:{saKey:'retry'}, onclick:() => {S.error = '';renderSidebarSection();load();}}))];
    } else if (!S.loaded) {
      kids = Array.from({length:SIDEBAR_COUNT}, () => h('div', {class:'sa-skeleton', 'aria-hidden':'true'}));
    } else if (!S.agents.length) {
      kids = [h('p', {class:'sa-sidebar-note'}, `${tx('agents.sidebar.empty')} `,
        h('button', {type:'button', text:tx('agents.sidebar.hire_first'), dataset:{saKey:'hire-first'}, onclick:() => openCreate()}))];
    } else kids = recent(SIDEBAR_COUNT).flatMap(agent => {
      const rows = [agentRow(agent)];
      for (const id of agent.active_chat_ids || []) {
        const found = findConversation(id);
        if (found?.conversation.origin !== 'agent' || found.conversation.agent_id !== agent.id) continue;
        const title = found.conversation.title || tx('sidebar.new_chat');
        rows.push(h('button', {type:'button', class:'sa-child', dataset:{saKey:`child-${id}`, conversationId:id},
          'aria-current':!S.page && !$id('view-chat').hidden && app()?.activeConversationId === id ? 'page' : null,
          title, onclick:() => openConversationById(id).catch(error => notify(errMsg(error)))}, ic('msg'), h('span', {text:title})));
      }
      return rows;
    });
    list.setAttribute('aria-busy', String(!S.loaded && !S.error));
    withFocus(list, () => list.replaceChildren(...kids));
  }

  // ===== Agent chats =====
  function activeConv() {
    const st = app();
    if (!st || st.activeConversationId == null || typeof findConversation !== 'function') return null;
    return findConversation(st.activeConversationId)?.conversation || null;
  }

  // A project chat an agent follows after your `@` (assign.rs `followed`): direct, training and team chats live outside projects.
  const followed = conv => !!conv?.agent_id && (conv.type || 'chat') === 'chat' && conv.id !== `${conv.agent_id}-direct`
    && !!findConversation(conv.id)?.project;

  function chatAgent(conv) {
    if (!conv) return null;
    const agent = (conv.agent_id && byId(conv.agent_id)) || S.agents.find(a => a.direct_chat_id === conv.id || a.training_chat_id === conv.id);
    if (!agent) return null;
    if (conv.type === 'training' || agent.training_chat_id === conv.id) return {agent, kind:'training'};
    return {agent, kind:followed(conv) && agent.direct_chat_id !== conv.id ? 'assigned' : 'direct'};
  }

  // «Rilascia»: the chat is yours again; the agent's open tasks there are cancelled and reported to its bosses.
  async function releaseChat(cid) {
    if (!cid || S.releasing) return;
    const refocus = !!document.activeElement?.closest('.sa-follow');
    S.releasing = cid;
    afterRender();
    try {
      await call('agent_release_chat', {conversation_id:cid});
      const conv = findConversation(cid)?.conversation;
      if (conv) conv.agent_id = null;
      window.renderSidebar?.();
    } catch (error) {
      notify(errMsg(error));
    } finally {
      S.releasing = null;
      afterRender();
      if (refocus && !document.querySelector('.sa-follow')) $id('composer-input')?.focus({preventScroll:true});
    }
  }

  async function ensureConversation(cid) {
    if (findConversation(cid)) return;
    const data = await call('get_data');
    if (data && typeof data === 'object') {applyChatData(data);window.renderSidebar?.();}
    if (!findConversation(cid)) throw 'conversation_not_found';
  }

  function notify(message) {
    if (typeof showError === 'function') showError(message);
  }

  async function openConversationById(cid) {
    await ensureConversation(cid);
    closePage();
    showView('chat');
    await openConversation(cid);
  }

  function acknowledgeRead() {
    const id = app()?.activeConversationId;
    const agent = S.agents.find(item => item.direct_chat_id === id);
    const messages = app()?.messages;
    if (!agent?.unread) {S.readKey = null;return;}
    if (!messages?.length || S.sessionOpen || !isViewingConversation(id)) return;
    const last_at = messages.at(-1).created_at ?? null;
    const key = JSON.stringify([S.owner, id, messages.length, last_at, agent.unread]);
    if (S.readKey === key) return;
    S.readKey = key;
    call('agent_mark_read', {conversation_id:id, message_count:messages.length, last_at}).catch(error => {
      if (S.readKey === key) {S.readKey = null;notify(errMsg(error));}
    });
  }

  async function openAgentChat(id, kind = 'direct') {
    try {
      const cid = await call('agent_open_chat', {id, kind});
      if (cid) await openConversationById(cid);
    } catch (error) {
      if (S.page) pageError(errMsg(error)); else notify(errMsg(error));
    }
  }

  async function openTeamChat() {
    const button = $id('sa-team');
    button?.classList.add('is-busy');
    try {
      const cid = await call('team_chat_open');
      if (cid) await openConversationById(cid);
    } catch (error) {
      pageError(errMsg(error));
    } finally {
      button?.classList.remove('is-busy');
    }
  }

  function afterRender() {
    const view = $id('view-chat');
    if (!view) return;
    const conv = activeConv();
    const owner = chatAgent(conv);
    view.classList.toggle('sa-agent-chat', !!owner && owner.kind !== 'assigned');
    foldSessions(owner, conv);
    renderLegacyProjectCards(owner);
    renderChatHead(owner);
    decorateMessages(owner);
    decorateTimeline(owner, conv);
    typingRow(owner, conv);
    workRow();
    checksRow(owner, conv);
    acknowledgeRead();
    syncPlaceholder();
    const key = conv?.id ?? null;
    if (key !== S.activeKey) {S.activeKey = key;renderSidebarSection();}
  }

  function renderChatHead(owner) {
    const header = document.querySelector('#view-chat .chat-header');
    if (!header) return;
    const current = header.querySelector('.sa-chat-head');
    if (!owner) {current?.remove();return;}
    const {agent, kind} = owner;
    if (kind === 'assigned') {renderFollowHead(header, current, agent);return;}
    const info = kind === 'direct' ? detail(agent.id) : null;
    const queued = info ? (info.tasks || []).filter(task => task.state === 'queued').length
      : agent.activity?.kind === 'queued' ? agent.activity.queued || 0 : 0;
    const parts = kind === 'training'
      ? [agent.role, agent.profile_version ? tx('agents.chat.profile', {v:agent.profile_version}) : '', count('agents.meta.rules', agent.rules || 0)].filter(Boolean)
      : [agent.role, agent.follows ? count('agents.chat.follows', agent.follows) : '', queued ? count('agents.chat.queued', queued) : ''].filter(Boolean);
    const heading = kind === 'training' ? tx('agents.chat.training_title', {name:agent.name}) : agent.name;
    const messages = app()?.messages || [];
    // «Chiudi sessione» ends the current session of the direct chat; hidden while a turn runs or an earlier one is open.
    const closable = kind === 'direct' && !app()?.busy && messages.length > 0 && !closesSession(messages.at(-1)) && !S.sessionOpen;
    const sig = JSON.stringify([agent.id, kind, heading, agent.avatar_text, agent.avatar_color, agent.avatar_url, agent.state, parts, closable]);
    const anchor = $id('conversation-link') || $id('conversation-title');
    if (current?.dataset.sig === sig) {
      if (anchor && current.previousElementSibling !== anchor) anchor.after(current);
      return;
    }
    const chip = kind === 'training'
      ? h('button', {type:'button', class:'sa-chip ghost', dataset:{saKey:'head-chip'}, onclick:() => openAgentChat(agent.id, 'direct')}, ic('msg'), tx('agents.chat.back'))
      : h('button', {type:'button', class:'sa-chip ghost', dataset:{saKey:'head-chip'}, onclick:() => openAgentChat(agent.id, 'training')}, ic('cap'), tx('agents.training'));
    const next = h('div', {class:'sa-chat-head', dataset:{sig}},
      agentAvatar(agent, {size:'md', presence:false}),
      h('div', {class:'sa-who'}, h('strong', {role:'heading', 'aria-level':'1', text:heading}), h('span', {text:parts.join(' · ')})),
      closable ? h('button', {type:'button', class:'sa-chip ghost', dataset:{saKey:'session-close'}, title:tx('agents.session.close_hint'),
        'aria-label':tx('agents.session.close'), onclick:() => closeCurrentSession()}, ic('check'), h('span', {class:'sa-chip__label', text:tx('agents.session.close')})) : null,
      chip);
    if (current) {
      const focused = current.contains(document.activeElement);
      current.replaceWith(next);
      if (focused) next.querySelector('button')?.focus({preventScroll:true});
    } else if (anchor) anchor.after(next);
    else header.prepend(next);
  }

  // A followed project chat keeps its title: a compact «Seguita da Patrizio · Rilascia» sits beside it.
  function renderFollowHead(header, current, agent) {
    const cid = activeConv()?.id;
    const busy = S.releasing === cid;
    const text = tx('agents.follow.by', {name:agent.name});
    const sig = JSON.stringify(['assigned', cid, busy, text, tx('agents.follow.release'), agent.id, agent.avatar_text, agent.avatar_color, agent.avatar_url, agent.state]);
    const anchor = $id('conversation-link') || $id('conversation-title');
    if (current?.dataset.sig === sig) {
      if (anchor && current.previousElementSibling !== anchor) anchor.after(current);
      return;
    }
    const next = h('div', {class:'sa-chat-head sa-follow', dataset:{sig}},
      agentAvatar(agent, {size:'xs', presence:false}),
      h('span', {class:'sa-follow__who', text}),
      h('button', {type:'button', class:`sa-chip ghost${busy ? ' is-busy' : ''}`, dataset:{saKey:'head-chip'}, disabled:busy, 'aria-busy':busy ? 'true' : null,
        title:tx('agents.follow.release_hint', {name:agent.name}), onclick:() => releaseChat(cid)}, ic('undo'), tx('agents.follow.release')));
    if (current) {
      const focused = current.contains(document.activeElement);
      current.replaceWith(next);
      if (focused) next.querySelector('button')?.focus({preventScroll:true});
    } else if (anchor) anchor.after(next);
    else header.prepend(next);
  }

  // Messages show who wrote them: the chat's agent in its own chats, `author` elsewhere (also a boss's
  // request for changes, which reaches a followed chat as a user message).
  function decorateMessages(owner) {
    const box = $id('messages');
    const st = app();
    if (!box || !st) return;
    const messages = st.messages || [];
    for (const article of box.querySelectorAll(':scope > article.msg--assistant, :scope > article.msg--user')) {
      const user = article.classList.contains('msg--user');
      const index = Number(article.dataset.messageIndex);
      const message = messages[index];
      const authorId = message?.author?.agent_id || (user || owner?.kind === 'assigned' ? null : owner?.agent.id) || null;
      const agent = authorId ? byId(authorId) : null;
      const head = article.querySelector(':scope > .sa-mhead');
      const key = `${st.activeConversationId}:${index}`;
      const note = user && agent && message.author ? agentNote(message.content) : null;
      paintNote(article, note, key);
      paintReported(article, user ? null : reportedTo(messages, index, st), message, key);
      if (!agent) {
        head?.remove();
        if (article.dataset.saAuthor) {article.setAttribute('aria-label', t(user ? 'chat.you' : 'chat.assistant'));delete article.dataset.saAuthor;}
        continue;
      }
      const via = (message?.author?.via || []).map(id => byId(id)?.name).filter(Boolean);
      const at = user && !note ? 0 : message?.created_at || 0; // your messages already show their time underneath
      const kind = note && noteKind(note);
      const to = note?.to ? byId(note.to)?.name : '';
      const sig = JSON.stringify([agent.id, agent.name, agent.avatar_text, agent.avatar_color, agent.avatar_url, agent.state, via, at, kind, to]);
      if (head?.dataset.sig !== sig) {
        const next = h('div', {class:'sa-mhead', dataset:{sig}},
          agentAvatar(agent, {size:'sm', presence:false}),
          h('strong', {text:agent.name}),
          kind ? h('span', {class:`sa-pill ${kind.tone}`, text:kind.label}) : null,
          to ? h('small', {text:tx('agents.note.to', {name:to})}) : null,
          via.length ? h('small', {text:tx('agents.msg.via', {names:listJoin(via)})}) : null,
          at ? h('time', {datetime:new Date(at).toISOString(), text:hm(at)}) : null);
        if (head) head.replaceWith(next); else article.prepend(next);
      }
      const noteBox = article.querySelector(':scope > .sa-note');
      if (noteBox && noteBox.previousElementSibling?.classList.contains('sa-mhead') !== true) article.querySelector(':scope > .sa-mhead').after(noteBox);
      article.setAttribute('aria-label', agent.name);
      article.dataset.saAuthor = agent.id;
    }
  }

  // ===== Messages written by an agent (messages.rs `framed`, review.rs, tools.rs, checks.rs) =====
  // They reach the chat as user messages: the header and the note meant for the model stay out of sight, the
  // rest becomes a compact card instead of your bubble. An unknown shape keeps its whole text.
  function agentNote(content) {
    const text = String(content || '').replace(/\r\n/g, '\n').trim();
    let m = /^\[Messaggio da .+? · (\w+) · passaggio \d+\/\d+\]\n([\s\S]*)$/.exec(text);
    if (m) {
      const cut = m[2].lastIndexOf('\n\n(This comes from the Super agent ');
      const tail = cut < 0 ? '' : m[2].slice(cut);
      const note = {kind:m[1], body:(cut < 0 ? m[2] : m[2].slice(0, cut)).trim()};
      const to = / It is addressed to .+? \(id ([^)\s]+)\): forward it/.exec(tail);
      if (to) note.to = to[1];
      else if (/ It is task \S+ delegated by your boss/.test(tail)) note.kind = 'task';
      return reportNote(note);
    }
    if ((m = /^\[Revisione di .+? · giro (\d+\/\d+)\] Da rivedere\.\n([\s\S]*?)(?:\n\nCorreggi quanto richiesto, poi chiama di nuovo request_review\.)?$/.exec(text))) return {kind:'review', round:m[1], body:m[2].trim()};
    if ((m = /^\[Compito aperto da .+? dalla sua chat diretta, non scritto dall'utente\]\n\n([\s\S]*)$/.exec(text))) return {kind:'opened', body:m[1].trim()};
    if ((m = /^\[Controllo programmato[^\]]*, impostato su richiesta dell'utente, non scritto dall'utente\]\n\n([\s\S]*?)(?:\n\nFai il controllo adesso[^\n]*)?$/.exec(text))) return {kind:'check', body:m[1].trim()};
    return {kind:'', body:text};
  }

  // messages.rs report body: «Compito «title» completato|non completato.» then the reply.
  function reportNote(note) {
    const done = note.kind === 'report' && /^Compito «([\s\S]+?)» (completato|non completato)\.(?:\n\n([\s\S]*))?$/.exec(note.body);
    return done ? Object.assign(note, {title:done[1], failed:done[2] !== 'completato', body:(done[3] || '').trim()}) : note;
  }

  const NOTE_TONES = {task:'acc', request:'acc', opened:'acc', permission:'wait', review:'wait', report:'ok'};
  function noteKind(note, taskId) {
    let kind = note.kind;
    if (taskId && (kind === 'message' || kind === 'request')) kind = 'task';
    if (!['request', 'task', 'report', 'answer', 'permission', 'review', 'opened', 'check'].includes(kind)) return null;
    if (kind === 'report' && note.failed) return {label:tx('agents.note.kind.report_failed'), tone:'err'};
    return {label:tx(`agents.note.kind.${kind}`, {round:note.round || ''}), tone:NOTE_TONES[kind] || 'mute'};
  }

  // Agent-to-agent text opens on request after about six lines (notes here, agent_thread cards too).
  function clampedText(text, open, toggle, key = 'note-more', moreKey = 'agents.note.more') {
    if (!text) return [];
    const body = h('div', {class:'sa-note__body markdown'});
    renderMarkdown(body, text);
    if (text.length <= 420 && text.split('\n').length <= 6) return [body];
    body.classList.toggle('is-clamped', !open);
    return [body, h('button', {type:'button', class:'sa-note__more', 'aria-expanded':String(open), dataset:{saKey:key}, onclick:toggle, text:tx(open ? 'agents.note.less' : moreKey)})];
  }

  function toggleNote(key) {
    if (!S.notesOpen.delete(key)) S.notesOpen.add(key);
    queueRender();
  }

  function paintNote(article, note, key) {
    article.classList.toggle('msg--agent-note', !!note);
    const current = article.querySelector(':scope > .sa-note');
    if (!note) {current?.remove();return;}
    const open = S.notesOpen.has(key);
    const sig = JSON.stringify([note, open, loc()]);
    if (current?._sig === sig) return;
    const next = h('div', {class:'sa-note'},
      note.title ? h('p', {class:'sa-note__title', text:note.title}) : null,
      ...clampedText(note.body, open, () => toggleNote(key)));
    next._sig = sig;
    const focused = current?.contains(document.activeElement);
    if (current) current.replaceWith(next); else article.append(next);
    if (focused) next.querySelector('.sa-note__more')?.focus({preventScroll:true});
  }

  // The reply that closes a turn opened by another agent's message, task or request is for that agent, not for
  // you: a delegated task's goes back to the boss by itself. Say who it is for and keep a long one folded.
  // After reports, answers, reviews, checks and chats an agent opened for its work, the reply is for you again.
  const FOR_SENDER = ['message', 'request', 'task', 'permission'];
  function reportedTo(messages, index, st) {
    if (messages[index + 1]?.role === 'assistant' || (st.busy && index === messages.length - 1)) return null;
    for (let i = index - 1; i >= 0; i--) {
      const m = messages[i];
      if (m?.role !== 'user') continue;
      const kind = m.author ? agentNote(m.content).kind : '';
      const agent = FOR_SENDER.includes(kind) ? byId(m.author.agent_id) : null;
      return agent && {agent, task:kind === 'task'};
    }
    return null;
  }

  function paintReported(article, to, message, key) {
    const current = article.querySelector(':scope > .sa-reported');
    const text = article.querySelector(':scope > .msg__text');
    const long = String(message?.content || '').length > 700;
    const open = S.notesOpen.has(key);
    article.classList.toggle('sa-folded-reply', !!to && !!text && long && !open);
    if (!to || !text) {current?.remove();return;}
    const sig = JSON.stringify([to.agent.id, to.agent.name, to.task, long, open, loc()]);
    if (current?._sig === sig) return;
    const next = h('div', {class:'sa-reported'}, h('span', {text:tx(to.task ? 'agents.note.reported' : 'agents.note.reply_to', {name:to.agent.name})}),
      long ? h('button', {type:'button', class:'sa-note__more', 'aria-expanded':String(open), dataset:{saKey:'note-more'}, onclick:() => toggleNote(key),
        text:tx(open ? 'agents.note.less' : 'agents.note.reply_more')}) : null);
    next._sig = sig;
    const focused = current?.contains(document.activeElement);
    if (current) current.replaceWith(next); else text.after(next);
    if (focused) next.querySelector('button')?.focus({preventScroll:true});
  }

  // ===== Sessions of a direct chat (super_agents/sessions.rs) =====
  // One chat, split where the local day changes or where you closed a session. Earlier sessions fold into cards
  // that scroll with the text; a card opens only its session, and the usage chip follows the session on screen.
  const TURN_GAP_MS = 30 * 60 * 1000;
  const closesSession = message => (message?.activity || []).some(event => event?.kind === 'session' && event.action === 'close');
  // A full session closes by itself (`sessions::close_if_full`): its last reply stays in view until the next message.
  const closedByHand = message => (message?.activity || []).some(event => event?.kind === 'session' && event.action === 'close' && !event.auto);
  const typedAt = message => typeof message?.created_at === 'number' ? message.created_at : null;
  const ownMessages = messages => messages.filter(message => message?.role === 'user' && !message.author).length;
  const runSince = conv => {const run = app()?.runs?.get(conv?.id);return run?.pending ? run.since || 0 : 0;};
  const usageText = usage => !usage ? ''
    : usage.cost_usd != null ? `${formatTokens(usage.total_tokens)} · ${formatUsd(usage.cost_usd)}` : `${formatTokens(usage.total_tokens)} ${tx('chat.tokens')}`;

  // Same split as `sessions::starts`; a closed last session adds an empty current one, so the closed one folds too.
  function sessionStarts(messages) {
    const out = [];
    let day = null, last = 0, closed = false;
    messages.forEach((message, index) => {
      const at = typedAt(message), date = at == null ? null : dayKey(at);
      const newDay = day != null && date != null && date !== day && (message.role === 'user' || at - last >= TURN_GAP_MS);
      if (!index || closed || newDay) {out.push(index);day = date;} else if (day == null) day = date;
      if (at != null) last = at;
      closed = closesSession(message);
    });
    if (closed && closedByHand(messages.at(-1))) out.push(messages.length);
    return out;
  }

  // The sessions of the chat on screen and the one shown. An open session is dropped when it no longer exists,
  // belongs to another chat or a new message of yours left it behind.
  function sessionView(owner, conv) {
    const messages = app()?.messages || [];
    const starts = owner?.kind === 'direct' ? sessionStarts(messages) : [];
    const sessions = starts.length < 2 ? [] : starts.map((start, i) => ({start, end:starts[i + 1] ?? messages.length}));
    let open = S.sessionOpen && sessions.slice(0, -1).find(session => session.start === S.sessionOpen.start) || null;
    if (S.sessionOpen && (!open || S.sessionOpen.conv !== conv?.id || ownMessages(messages) > S.sessionOpen.users)) {S.sessionOpen = null;open = null;}
    return {messages, sessions, open, shown:open || sessions.at(-1) || null};
  }

  // What a session cost: the `usage` events its turns saved (`sessions::usage_event`). Events of the turn still
  // running can already be saved: they are skipped, its live usage covers them.
  function sessionUsage(slice, since) {
    let sum = null;
    for (const message of slice) for (const event of message?.activity || []) {
      if (event?.kind !== 'usage' || since && event.at >= since) continue;
      sum = addUsage(sum, usageTotals({...event, models:[]}));
    }
    return sum;
  }

  function describeSessions(messages, sessions, since) {
    const firsts = sessions.map(session => messages.slice(session.start, session.end).map(typedAt).find(at => at != null) ?? null);
    return sessions.map((session, i) => {
      const slice = messages.slice(session.start, session.end);
      const at = firsts[i];
      let title = at == null ? tx(session.start >= messages.length ? 'agents.session.new' : 'agents.session.earlier') : dayLabel(at);
      // Several sessions on one day tell themselves apart by their hours.
      if (at != null && firsts.filter(other => other != null && dayKey(other) === dayKey(at)).length > 1) {
        const end = slice.map(typedAt).filter(value => value != null).at(-1);
        title += ` · ${hm(at) === hm(end) ? hm(at) : `${hm(at)}–${hm(end)}`}`;
      }
      const first = slice.find(message => message?.role === 'user' && !message.author && typeof message.content === 'string' && message.content.trim());
      return {title, count:slice.length, usage:sessionUsage(slice, since), snippet:first ? first.content.replace(/\s+/g, ' ').trim().slice(0, 160) : ''};
    });
  }

  const sessionMeta = info => [count('agents.session.messages', info.count), usageText(info.usage)].filter(Boolean).join(' · ');

  // renderMessages reconciles #messages by position: cards and bar leave first, so no message node moves.
  function beforeRender() {
    const box = $id('messages');
    if (!box) return;
    const focused = document.activeElement?.closest?.('#messages > .sa-session, #messages > .sa-session-bar');
    S.sessionFocus = focused ? focused.dataset.start ?? 'bar' : null;
    box.querySelectorAll(':scope > .sa-session, :scope > .sa-session-bar, :scope > .sa-project-links').forEach(node => node.remove());
  }

  // Chats created before link cards shipped still need a route after leaving the project index.
  function renderLegacyProjectCards(owner) {
    const box = $id('messages');
    let group = box?.querySelector(':scope > .sa-project-links');
    const chats = owner?.kind === 'direct' && !S.sessionOpen ? (app()?.data.projects || [])
      .flatMap(p => p.conversations.filter(c => c.origin === 'agent' && c.agent_id === owner.agent.id)) : [];
    if (chats.length) {
      const linked = new Set((app()?.messages || []).flatMap(m => (m.activity || [])
        .filter(e => e.card?.type === 'agent_project_chat').map(e => e.card.conversation_id)));
      const missing = chats.filter(c => !linked.has(c.id));
      if (missing.length && box) {
        group ||= h('div', {class:'sa-project-links'});
        const sig = JSON.stringify(missing.map(c => [c.id, c.title]));
        if (group.dataset.sig !== sig) {
          group.dataset.sig = sig;
          group.replaceChildren(...missing.map(c => agentCards.render({kind:'card', id:`project-chat:${c.id}`,
            card:{type:'agent_project_chat', title:c.title, conversation_id:c.id}})));
        }
        if (!group.isConnected) box.append(group);
        return;
      }
    }
    group?.remove();
  }

  function foldSessions(owner, conv) {
    const box = $id('messages');
    if (!box) return;
    const {messages, sessions, open, shown} = sessionView(owner, conv);
    box.classList.toggle('sa-sessions', !!shown);
    box.classList.toggle('sa-session-open', !!open);
    if (S.sessionCardsFor !== conv?.id) {S.sessionCards = new Map();S.sessionCardsFor = conv?.id;}
    if (!shown) {
      box.querySelectorAll(':scope > .sa-folded').forEach(node => node.classList.remove('sa-folded'));
      box.querySelectorAll(':scope > .sa-session, :scope > .sa-session-bar').forEach(node => node.remove());
      return;
    }
    for (const article of box.querySelectorAll(':scope > article.msg[data-message-index]')) {
      const index = Number(article.dataset.messageIndex);
      const folded = !article.classList.contains('msg--queued') && (index < shown.start || !!open && index >= shown.end);
      if (article.classList.contains('sa-folded') !== folded) article.classList.toggle('sa-folded', folded);
    }
    const info = describeSessions(messages, sessions, runSince(conv));
    const keep = new Set();
    // Earlier sessions are not in the DOM at all, so the cards stack, in their order, above the session on screen.
    let previous = null;
    if (!open) sessions.slice(0, -1).forEach((session, i) => {
      const meta = sessionMeta(info[i]);
      const sig = JSON.stringify([session.end, info[i].title, meta, info[i].snippet, loc()]);
      let card = S.sessionCards.get(session.start);
      if (card?.dataset.sig !== sig) {
        const next = h('button', {type:'button', class:'sa-session', title:tx('agents.session.open_hint'), dataset:{start:String(session.start), sig},
          onclick:() => openSession(session.start)},
          h('span', {class:'sa-session__head'}, h('strong', {text:info[i].title}), h('span', {class:'sa-session__meta', text:meta})),
          info[i].snippet ? h('span', {class:'sa-session__text', text:info[i].snippet}) : null,
          ic('right'));
        if (card?.isConnected) card.replaceWith(next);
        card = next;
        S.sessionCards.set(session.start, card);
      }
      keep.add(card);
      const where = previous ? previous.nextSibling : box.firstChild;
      if (card !== where) box.insertBefore(card, where);
      previous = card;
    });
    box.querySelectorAll(':scope > .sa-session').forEach(node => {if (!keep.has(node)) node.remove();});
    let bar = box.querySelector(':scope > .sa-session-bar');
    if (!open) bar?.remove();
    else {
      const current = info[sessions.indexOf(open)];
      const sig = JSON.stringify([open.start, current.title, sessionMeta(current), loc()]);
      if (bar?.dataset.sig !== sig) {
        bar?.remove();
        bar = S.sessionBar?.dataset.sig === sig ? S.sessionBar : h('div', {class:'sa-session-bar', role:'group', 'aria-label':current.title, dataset:{sig}},
          h('button', {type:'button', class:'sa-chip ghost', onclick:() => closeSessionView()}, ic('left'), tx('agents.session.back')),
          h('div', {class:'sa-session-bar__who'}, h('strong', {text:current.title}), h('span', {text:sessionMeta(current)})));
        S.sessionBar = bar;
      }
      if (box.firstElementChild !== bar) box.prepend(bar);
    }
    if (S.sessionFocus != null) {
      const target = S.sessionFocus === 'bar' ? bar?.querySelector('button') : S.sessionCards.get(Number(S.sessionFocus));
      S.sessionFocus = null;
      if (target?.isConnected) target.focus({preventScroll:true});
    }
  }

  function sessionsChanged() {
    // The session on screen decides which messages exist in the DOM: opening or closing one rebuilds them.
    if (typeof renderMessages === 'function') renderMessages(); else afterRender();
    if (typeof chatRail === 'object') chatRail.refresh();
    if (typeof updateContextInfo === 'function') updateContextInfo();
  }

  // Only that session stays in the chat, read from its start; the usage chip shows what it cost.
  function openSession(start) {
    const conv = activeConv();
    S.sessionOpen = {conv:conv?.id, start, users:ownMessages(app()?.messages || [])};
    sessionsChanged();
    if (typeof chatScroll === 'object') chatScroll.follower?.restore(false, 0);
    $id('messages')?.querySelector(':scope > .sa-session-bar button')?.focus({preventScroll:true});
  }

  function closeSessionView() {
    const start = S.sessionOpen?.start;
    S.sessionOpen = null;
    sessionsChanged();
    const box = $id('messages');
    const card = S.sessionCards?.get(start);
    if (!box || !card?.isConnected) return;
    const top = box.scrollTop + card.getBoundingClientRect().top - box.getBoundingClientRect().top - 24;
    if (typeof chatScroll === 'object') chatScroll.follower?.restore(false, Math.max(0, top));
    card.focus({preventScroll:true});
  }

  // «Chiudi sessione»: the next message starts a new session (`agent_close_session`).
  async function closeCurrentSession() {
    const conv = activeConv();
    if (!conv || S.closingSession) return;
    S.closingSession = true;
    try {
      await call('agent_close_session', {conversation_id:conv.id});
      const event = {kind:'session', action:'close', at:Date.now()};
      for (const list of new Set([app()?.messages, findConversation(conv.id)?.conversation?.messages])) {
        const last = list?.at(-1);
        if (last && !closesSession(last)) (last.activity ||= []).push(event);
      }
      if (typeof renderMessages === 'function') renderMessages();
      if (typeof updateContextInfo === 'function') updateContextInfo();
    } catch (error) {
      notify(errMsg(error));
    } finally {
      S.closingSession = false;
    }
  }

  // For the usage chip (app.js `conversationUsage`): the session on screen, or null outside split direct chats.
  function sessionScope() {
    const conv = activeConv();
    const {messages, sessions, open, shown} = sessionView(chatAgent(conv), conv);
    if (!shown) return null;
    const info = describeSessions(messages, sessions, runSince(conv))[sessions.indexOf(shown)];
    return {start:shown.start, end:shown.end, title:info.title, current:!open, usage:info.usage};
  }

  // Which messages renderMessages builds at all (app.js): only the session on screen. A direct chat grows for
  // months, and its earlier sessions are folded cards; building their bubbles — Markdown, reasoning, tool output,
  // screenshots — only to hide them cost seconds on every open. Null means «the whole chat», as everywhere else.
  function renderRange() {
    const conv = activeConv();
    const {shown} = sessionView(chatAgent(conv), conv);
    return shown ? {start:shown.start, end:shown.end} : null;
  }

  // Index of the first message of the current session of the chat on screen (0 outside direct chats).
  function sessionStart() {
    const conv = activeConv();
    return chatAgent(conv)?.kind === 'direct' ? sessionStarts(app()?.messages || []).at(-1) || 0 : 0;
  }

  // Your unanswered messages in an agent's direct chat: ✓ queued, ✓✓ grey taken, ✓✓ violet done.
  function tailTicks(agent, conv, messages) {
    const out = new Map();
    const reply = messages.findLastIndex(message => message.role === 'assistant');
    const tail = [];
    for (let index = reply + 1; index < messages.length; index++) if (messages[index].role === 'user') tail.push(index);
    if (!tail.length) return out;
    const act = agent.activity || {};
    const here = !act.conversation_id || act.conversation_id === conv?.id;
    const last = agent.last_message;
    let state = last?.from === 'user' && last.ticks ? last.ticks
      : app()?.busy || here && (act.kind === 'typing' || act.kind === 'working') ? 'taken' : 'sent';
    for (let k = tail.length - 1; k >= 0; k--) {
      out.set(tail[k], state);
      if (state !== 'sent') state = 'done';
    }
    return out;
  }

  // Every chat: a day pill where a new day starts and the time (plus ticks) under your messages.
  function decorateTimeline(owner, conv) {
    const box = $id('messages');
    const st = app();
    if (!box || !st) return;
    const messages = st.messages || [];
    const ticks = owner?.kind === 'direct' ? tailTicks(owner.agent, conv, messages) : new Map();
    let previous = null;
    for (const article of box.querySelectorAll(':scope > article.msg[data-message-index]:not(.msg--queued):not(.sa-folded)')) {
      const index = Number(article.dataset.messageIndex);
      const at = typeof messages[index]?.created_at === 'number' ? messages[index].created_at : 0;
      const label = at && dayKey(at) !== previous ? dayLabel(at) : '';
      if (at) previous = dayKey(at);
      let pill = article.querySelector(':scope > .sa-day');
      if (!label) pill?.remove();
      else {
        pill ||= h('span', {class:'sa-day'});
        if (pill.textContent !== label) pill.textContent = label;
        if (article.firstElementChild !== pill) article.prepend(pill);
      }
      if (!article.classList.contains('msg--user')) continue;
      const row = article.querySelector(':scope > .msg-actions');
      const meta = row?.querySelector(':scope > .sa-umeta');
      if (!at || !row) {meta?.remove();continue;}
      const tick = ticks.get(index) || '';
      const sig = JSON.stringify([at, tick, loc()]);
      if (meta?.dataset.sig === sig) {if (row.lastElementChild !== meta) row.append(meta);continue;}
      const next = h('span', {class:'sa-umeta', dataset:{sig}},
        h('time', {datetime:new Date(at).toISOString(), text:hm(at)}), tick ? ticksEl(tick) : null);
      if (meta) meta.replaceWith(next); else row.append(next);
    }
  }

  // «Rodrigo sta scrivendo» under the last message while the agent composes in this very chat; in a followed
  // chat also a boss writing its review there.
  function typingRow(owner, conv) {
    const box = $id('messages');
    if (!box) return;
    const typist = owner?.kind === 'assigned'
      ? [owner.agent, ...S.agents].find(agent => agent.activity?.kind === 'typing' && agent.activity.conversation_id === conv?.id)
      : owner?.agent;
    const act = typist?.activity;
    const show = act?.kind === 'typing' && (!act.conversation_id || act.conversation_id === conv?.id)
      && !app()?.busy && !box.querySelector(':scope > .empty');
    let row = box.querySelector(':scope > .sa-typing');
    if (!show) {if (row) {row.remove();S.typingMoved = true;}return;}
    const text = tx('agents.chat.typing', {name:typist.name});
    const sig = JSON.stringify([typist.id, text, typist.avatar_text, typist.avatar_color, typist.avatar_url]);
    if (row?.dataset.sig !== sig) {
      row?.remove();
      row = h('div', {class:'sa-typing', role:'status', dataset:{sig}}, agentAvatar(typist, {size:'sm', presence:false}), h('span', {text}), dots());
    }
    if (box.lastElementChild !== row) {box.append(row);S.typingMoved = true;}
  }

  // «Controllo programmato · oggi alle 18:42» at the end of the chat: what is already set to happen
  // here later, read from the scheduler itself (`agent_checks`), so the user sees it without having
  // to ask the agent — and sees it go when the check runs or is cancelled.
  const CHECKS_MS = 30_000;

  function checkWhen(ms) {
    if (!Number.isFinite(ms)) return '';
    const at = new Date(ms), now = new Date();
    const midnight = d => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    const days = Math.round((midnight(at) - midnight(now)) / 86400000);
    const time = at.toLocaleTimeString([], {hour:'2-digit', minute:'2-digit'});
    if (days === 0) return tx('agents.checks.today', {time});
    if (days === 1) return tx('agents.checks.tomorrow', {time});
    return tx('agents.checks.date', {date:at.toLocaleDateString([], {day:'numeric', month:'short'}), time});
  }

  function loadChecks(id) {
    const entry = S.checks.get(id);
    if (entry && Date.now() - entry.at < CHECKS_MS) return;
    S.checks.set(id, {at:Date.now(), list:entry?.list || []});
    call('agent_checks', {conversation_id:id}).then(list => {
      const held = S.checks.get(id);
      if (!held) return;
      held.list = Array.isArray(list) ? list : [];
      const conv = activeConv();
      if (conv?.id === id) checksRow(chatAgent(conv), conv);
    }).catch(() => {});
  }

  function checkCard(check) {
    const every = Number(check.every_minutes) || 0;
    const head = every ? tx('agents.checks.every', {n:every}) : tx('agents.checks.once');
    const parts = [tx('agents.checks.next', {when:checkWhen(check.next_at)})];
    if (every) parts.push(tx('agents.checks.until', {when:checkWhen(check.until)}));
    if (every && check.max_runs) parts.push(tx('agents.checks.runs', {runs:check.runs || 0, max:check.max_runs}));
    const instruction = String(check.instruction || '');
    return h('div', {class:'sa-check'},
      ic('clock'),
      h('span', {class:'sa-check__text'},
        h('strong', {text:head}),
        h('span', {class:'sa-check__meta', text:` · ${parts.join(' · ')}`}),
        instruction ? h('span', {class:'sa-check__note', text:instruction, title:instruction}) : null));
  }

  function checksRow(owner, conv) {
    const box = $id('messages');
    if (!box) return;
    const id = conv?.id || null;
    const show = !!owner && !!id && !S.sessionOpen && !box.querySelector(':scope > .empty');
    let row = box.querySelector(':scope > .sa-checks');
    if (!show) {
      if (S.checkTimer) {clearInterval(S.checkTimer);S.checkTimer = 0;}
      row?.remove();
      return;
    }
    // A turn can schedule or cancel a check: read again as soon as it ends, then every half minute.
    const busy = !!app()?.busy;
    if (busy !== S.checksBusy) {S.checksBusy = busy;S.checks.delete(id);}
    S.checkTimer ||= setInterval(() => {const open = activeConv();checksRow(chatAgent(open), open);}, CHECKS_MS);
    loadChecks(id);
    const list = S.checks.get(id)?.list || [];
    if (!list.length) {row?.remove();return;}
    const sig = JSON.stringify(list);
    if (row?.dataset.sig !== sig) {
      const next = h('div', {class:'sa-checks', role:'status', dataset:{sig}}, ...list.map(checkCard));
      if (row) row.replaceWith(next); else box.append(next);
      row = next;
    }
    if (box.lastElementChild !== row) box.append(row);
  }

  // «Spalletta e ganci · passo 3 di 7: rileggo le foto dal telefono   2:14» while work runs in the open chat:
  // the agent's running task in its direct or followed chat, or the running turn of a chat that keeps a plan.
  function workInfo() {
    const st = app();
    const conv = activeConv();
    if (!st || !conv) return null;
    const owner = chatAgent(conv);
    if (owner?.kind === 'training') return null;
    const plan = typeof planItems === 'function' ? planItems() : [];
    const current = plan.find(item => item.status === 'in_progress') || plan.find(item => item.status !== 'done') || null;
    let title, since, step = 0, steps = 0, note = '';
    if (current) {steps = plan.length;step = Math.min(plan.filter(item => item.status === 'done').length + 1, steps);}
    const task = owner && (detail(owner.agent.id)?.tasks || [])
      .filter(item => item.state === 'running' && (item.conversation_id === conv.id || !item.conversation_id && owner.kind === 'direct'))
      .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0))[0];
    if (task) {
      title = task.title || '';since = task.updated_at || task.created_at || 0;note = task.note || '';
      const act = owner.agent.activity || {};
      if (act.kind === 'working' && act.conversation_id === conv.id && act.steps) {step = act.step || 1;steps = act.steps;}
    } else if (owner?.kind === 'direct') {
      return null;
    } else {
      const run = st.runs?.get(conv.id);
      if (!run?.pending || !current) return null;
      title = conv.title || '';since = run.since || 0;
    }
    const label = current?.title || note;
    let text = steps ? tx('agents.line.step', {step, steps}) : '';
    if (label) text = text ? `${text}: ${label}` : label;
    return {title, text, since};
  }

  function elapsed(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    const hours = Math.floor(s / 3600), minutes = Math.floor(s / 60) % 60, seconds = String(s % 60).padStart(2, '0');
    return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${seconds}` : `${minutes}:${seconds}`;
  }

  function workRow() {
    const box = $id('messages');
    if (!box) return;
    const info = workInfo();
    let row = box.querySelector(':scope > .sa-work');
    // While a turn runs the plan can arrive without a full render: keep checking every second.
    if (!info && !app()?.busy) {if (S.workTimer) {clearInterval(S.workTimer);S.workTimer = 0;}}
    else S.workTimer ||= setInterval(() => {
      S.typingMoved = false;
      workRow();
      if (S.typingMoved && typeof chatScroll === 'object') chatScroll.sync();
      S.typingMoved = false;
    }, 1000);
    if (!info) {
      if (row) {row.remove();S.typingMoved = true;}
      return;
    }
    const sig = JSON.stringify([info.title, info.text]);
    if (row?.dataset.sig !== sig) {
      const next = h('div', {class:'sa-work', dataset:{sig}},
        dots(),
        h('span', {class:'sa-work__text'}, h('strong', {text:info.title}), info.text ? ` · ${info.text}` : null),
        h('time'));
      if (row) row.replaceWith(next);
      row = next;
    }
    const time = row.querySelector(':scope > time');
    const value = elapsed(Date.now() - info.since);
    if (time.textContent !== value) time.textContent = value;
    // Right after your message that started the work; later messages and «sta scrivendo» follow it.
    const messages = app()?.messages || [];
    let anchor = null;
    for (const article of box.querySelectorAll(':scope > article.msg--user[data-message-index]:not(.msg--queued)')) {
      const at = messages[Number(article.dataset.messageIndex)]?.created_at;
      if (typeof at === 'number' && at <= info.since + 1000) anchor = article;
    }
    const typing = box.querySelector(':scope > .sa-typing');
    if (anchor) {if (anchor.nextElementSibling !== row) {anchor.after(row);S.typingMoved = true;}}
    else if (typing) {if (typing.previousElementSibling !== row) {typing.before(row);S.typingMoved = true;}}
    else if (box.lastElementChild !== row) {box.append(row);S.typingMoved = true;}
  }

  // The composer addresses the agent: «Scrivi a Rodrigo…», «Insegna qualcosa a Rodrigo…».
  function placeholder() {
    const owner = chatAgent(activeConv());
    if (!owner) return null;
    return tx(owner.kind === 'training' ? 'agents.chat.placeholder_training' : 'agents.chat.placeholder', {name:owner.agent.name});
  }

  function syncPlaceholder() {
    const input = $id('composer-input');
    if (!input || app()?.busy) return;
    const text = placeholder() || t(input.dataset.i18nPlaceholder || 'chat.placeholder');
    if (input.dataset.placeholder === text) return;
    input.dataset.placeholder = text;
    input.setAttribute('aria-placeholder', text);
  }

  // ===== «Tutti i Super agents» page =====
  const CLIENTS_SEEN = 'aurachat.clientsSeenAt';
  // Traits observed after the user last left «Clienti» are marked new until they leave it again.
  function switchPage(next) {
    try {
      if (S.page === 'clients' && next !== 'clients') localStorage.setItem(CLIENTS_SEEN, String(Date.now()));
      if (next === 'clients' && S.page !== 'clients') S.clientsSeen = Number(localStorage.getItem(CLIENTS_SEEN)) || 0;
    } catch {}
    if (next === 'clients') S.settings = null; else S.clientNew = false;
    S.page = next;
  }

  function openPage(view = 'list') {
    window.dashboard?.close();
    window.saTasks?.close();
    const page = $id('view-agents');
    if (!page) return;
    const wasOpen = !!S.page;
    switchPage(['org', 'clients'].includes(view) ? view : 'list');
    if (typeof closeTreeMenu === 'function') closeTreeMenu();
    $id('view-chat').hidden = true;
    page.hidden = false;
    renderAll();
    if (!wasOpen) $id('sa-page-title')?.focus({preventScroll:true});
  }

  function closePage() {
    window.saTasks?.close();
    if (!S.page) return;
    switchPage(null);S.settings = null;S.clientSel = null;S.clientNew = false;
    const page = $id('view-agents');
    if (page) page.hidden = true;
    if ($id('view-onboarding')?.hidden) $id('view-chat').hidden = false;
    const side = $id('sa-side');
    if (side) {side.hidden = true;side._key = '';side._sig = '';side.replaceChildren();}
    renderSidebarSection();
  }

  function openCreate() {
    S.settings = {create:true, key:uuid()};
    openPage(S.page === 'clients' ? 'list' : S.page || 'list');
    requestAnimationFrame(() => $id('sa-set-name')?.focus());
  }

  function openSettings(id) {
    S.settings = S.settings?.id === id ? null : {id};
    renderPage();
  }

  function closeSettings() {
    const id = S.settings?.id;
    S.settings = null;
    renderPage();
    const target = id && document.querySelector(`[data-sa-key="gear-${CSS.escape(id)}"]`) || $id('sa-create');
    target?.focus({preventScroll:true});
  }

  function sideKeys(event) {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    if (S.settings) {event.preventDefault();closeSettings();}
    else if (S.page === 'clients' && (S.clientSel || S.clientNew)) {event.preventDefault();closeClient();}
  }

  function pageError(message) {
    const bar = $id('sa-bar');
    if (!bar) return notify(message);
    bar.querySelector('.sa-page-error')?.remove();
    bar.after(h('p', {class:'sa-field-err sa-page-error', role:'alert', text:message}));
    setTimeout(() => document.querySelector('.sa-page-error')?.remove(), 6000);
  }

  const counts = () => ({
    all:S.agents.length,
    active:S.agents.filter(agent => !isPaused(agent)).length,
    waiting:S.agents.filter(agent => !isPaused(agent) && agent.activity?.kind === 'waiting').length,
    paused:S.agents.filter(isPaused).length,
  });

  function matches(agent) {
    const q = S.query.trim().toLocaleLowerCase();
    return !q || `${agent.name} ${agent.role || ''} ${(agent.tags || []).join(' ')}`.toLocaleLowerCase().includes(q);
  }

  function visibleAgents() {
    const keep = {all:() => true, active:agent => !isPaused(agent), waiting:agent => !isPaused(agent) && agent.activity?.kind === 'waiting', paused:isPaused}[S.filter] || (() => true);
    return [...S.agents].sort(byPosition).filter(agent => keep(agent) && matches(agent));
  }

  const orgSnapshot = () => need(S.misc, 'org', () => call('agents_org'));
  function orgLevels() {
    const org = orgSnapshot();
    const depth = new Map((org?.nodes || []).map(node => [node.id, node.depth]));
    return {depth, max:org?.max_depth || 4, levels:org ? Math.max(0, ...depth.values()) : null};
  }

  function renderPage() {
    const page = $id('view-agents');
    if (!page || page.hidden || !S.page) return;
    const c = counts();
    const search = $id('sa-search');
    if (S.page === 'org') {
      const {levels} = orgLevels();
      $id('sa-page-count').textContent = S.loaded ? [count('agents.count.agents', c.all), levels != null && count('agents.count.levels', levels)].filter(Boolean).join(' · ') : '';
      search.setAttribute('aria-label', tx('agents.search.org_label'));
    } else if (S.page === 'clients') {
      const list = clientList();
      $id('sa-page-count').textContent = Array.isArray(list) ? count('agents.clients.count', list.length) : '';
      search.setAttribute('aria-label', tx('agents.clients.search_label'));
    } else {
      $id('sa-page-count').textContent = S.loaded ? `${count('agents.count.agents', c.all)} · ${count('agents.count.active', c.active)}` : '';
      search.setAttribute('aria-label', tx('agents.search.label'));
    }
    search.placeholder = tx(S.page === 'clients' ? 'agents.clients.search_placeholder' : 'agents.search.placeholder');
    if (search.value !== S.query) search.value = S.query;
    // On «Clienti» the primary action adds a client by hand instead of an agent.
    const createLabel = $id('sa-create').querySelector('span');
    const createKey = S.page === 'clients' ? 'agents.clients.add' : 'agents.new';
    if (createLabel.dataset.i18n !== createKey) {createLabel.dataset.i18n = createKey;createLabel.textContent = tx(createKey);}
    renderBar(c);
    const body = $id('sa-body');
    withFocus(body, () => body.replaceChildren(S.page === 'org' ? orgBody() : S.page === 'clients' ? clientsBody() : listBody()));
    renderSide();
  }

  function rove(event, container, activate) {
    const tabs = [...container.querySelectorAll('[role="tab"]')];
    const index = tabs.indexOf(document.activeElement);
    if (index < 0) return;
    const next = {ArrowLeft:index - 1, ArrowRight:index + 1, Home:0, End:tabs.length - 1}[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const target = tabs[(next + tabs.length) % tabs.length];
    target.focus();
    activate(target);
  }

  function renderBar(c) {
    const bar = $id('sa-bar');
    const kids = [];
    if (S.page === 'org') {
      const org = orgSnapshot();
      const legend = h('div', {class:'sa-org-legend'});
      if (org) {
        const latest = org.nodes.reduce((at, node) => Math.max(at, node.last_report_at || 0), 0);
        const open = org.nodes.reduce((sum, node) => sum + node.open_tasks, 0);
        legend.append(
          h('span', {}, h('span', {class:'sa-flow up static', title:latest ? atTime(latest) : null}, ic('up'), latest ? shortTime(latest) : tx('agents.legend.none')), tx('agents.legend.up')),
          h('span', {}, h('span', {class:'sa-flow down static'}, ic('arrowDown'), String(open)), tx('agents.legend.down')));
      } else if (org === null) {
        legend.append(h('span', {role:'alert', text:tx('agents.legend.unavailable')}),
          h('button', {type:'button', class:'sa-link', text:tx('agents.retry'), onclick:() => {S.misc.delete('org');renderPage();}}));
      }
      kids.push(legend);
    } else if (S.page === 'clients') {
      kids.push(h('p', {class:'sa-bar-note', text:tx('agents.clients.note')}));
    } else {
      const filters = h('div', {class:'sa-filters', role:'tablist', 'aria-label':tx('agents.filter.label'), onkeydown:event => rove(event, filters, tab => setFilter(tab.dataset.filter))});
      for (const key of ['all', 'active', 'waiting', 'paused']) {
        const on = S.filter === key;
        filters.append(h('button', {type:'button', role:'tab', class:`sa-chip${on ? ' is-on' : ''}`, 'aria-selected':String(on), tabindex:on ? '0' : '-1',
          dataset:{saKey:`filter-${key}`, filter:key}, onclick:() => setFilter(key)}, tx(`agents.filter.${key}`), S.loaded ? h('span', {class:'sa-num', text:String(c[key])}) : null));
      }
      kids.push(filters);
    }
    const seg = h('div', {class:'sa-seg', role:'tablist', 'aria-label':tx('agents.view.label'), onkeydown:event => rove(event, seg, tab => setView(tab.dataset.view))});
    for (const [view, glyph] of [['list', 'list'], ['org', 'org'], ['clients', 'contact']]) {
      const on = S.page === view;
      seg.append(h('button', {type:'button', role:'tab', 'aria-selected':String(on), tabindex:on ? '0' : '-1', 'aria-label':tx(`agents.view.${view}`), title:tx(`agents.view.${view}`),
        dataset:{saKey:`view-${view}`, view}, onclick:() => setView(view)}, ic(glyph)));
    }
    kids.push(seg);
    withFocus(bar, () => bar.replaceChildren(...kids));
  }

  function setFilter(key) {S.filter = key;renderPage();}
  function setView(view) {
    if (S.page === view) return;
    switchPage(view);
    if (view === 'org' && S.settings?.create) S.settings = null;
    renderPage();
    renderSidebarSection();
  }

  function stateBox() {
    if (!S.loaded && S.error) {
      return h('div', {class:'sa-empty is-error', role:'alert'}, h('b', {text:tx('agents.error.load')}), h('span', {text:S.error}),
        h('button', {type:'button', class:'sa-btn secondary sm', dataset:{saKey:'page-retry'}, text:tx('agents.retry'), onclick:() => {S.error = '';renderAll();load();}}));
    }
    if (!S.loaded) return h('div', {class:'sa-loading', 'aria-busy':'true', 'aria-label':tx('agents.loading')}, h('i'), h('i'), h('i'), h('i'));
    if (!S.agents.length) {
      return h('div', {class:'sa-empty'}, h('b', {text:tx('agents.empty.title')}), h('span', {text:tx('agents.empty.text')}),
        h('button', {type:'button', class:'sa-btn primary sm', dataset:{saKey:'empty-create'}, onclick:() => openCreate()}, ic('plus'), tx('agents.new')));
    }
    return null;
  }

  function listBody() {
    const box = stateBox();
    if (box) return box;
    const shown = visibleAgents();
    if (!shown.length) {
      return h('div', {class:'sa-empty'}, h('b', {text:tx('agents.empty.no_results')}),
        h('button', {type:'button', class:'sa-btn ghost sm', dataset:{saKey:'show-all'}, text:tx('agents.empty.show_all'),
          onclick:() => {S.filter = 'all';S.query = '';renderPage();$id('sa-search')?.focus();}}));
    }
    return h('div', {class:'sa-roster__list', role:'list'}, ...shown.map(memberRow));
  }

  function memberMeta(agent) {
    const boss = agent.reports_to ? byId(agent.reports_to) : null;
    return [boss ? tx('agents.meta.reports_to', {name:boss.name}) : tx('agents.meta.reports_to_you'),
      count('agents.meta.chats', agent.follows || 0), count('agents.meta.rules', agent.rules || 0)].join(' · ');
  }

  function memberRow(agent) {
    const selected = S.settings?.id === agent.id;
    const paused = isPaused(agent);
    return h('div', {class:['sa-member', selected && 'is-sel', paused && 'is-paused'].filter(Boolean).join(' '), role:'listitem', dataset:{agentId:agent.id}},
      agentAvatar(agent, {size:'lg'}),
      h('div', {class:'sa-member__body'},
        h('div', {class:'sa-member__name'}, h('b', {text:agent.name}), h('span', {text:agent.role || ''})),
        statusEl('div', 'sa-member__status', line(agent, 'member')),
        h('div', {class:'sa-member__meta', text:memberMeta(agent)})),
      h('div', {class:'sa-member__actions'},
        paused
          ? h('button', {type:'button', class:'sa-chip ghost', dataset:{saKey:`open-${agent.id}`}, onclick:event => setState(agent.id, 'active', event.currentTarget)}, tx('agents.reactivate'))
          : h('button', {type:'button', class:'sa-chip ghost', dataset:{saKey:`open-${agent.id}`}, onclick:() => openAgentChat(agent.id, 'direct')}, tx('agents.open_chat')),
        h('button', {type:'button', class:'sa-chip ghost', dataset:{saKey:`train-${agent.id}`}, onclick:() => openAgentChat(agent.id, 'training')}, ic('cap'), tx('agents.training')),
        h('button', {type:'button', class:'sa-icon-btn', 'aria-pressed':String(selected), 'aria-label':tx('agents.settings.of', {name:agent.name}), title:tx('agents.settings.of', {name:agent.name}),
          dataset:{saKey:`gear-${agent.id}`}, onclick:() => openSettings(agent.id)}, ic('gear'))));
  }

  async function setState(id, next, button) {
    button?.setAttribute('disabled', '');
    try {
      const updated = await call('agent_set_state', {id, state:next});
      merge(id, updated, {state:next});
      renderAll();
      return true;
    } catch (error) {
      pageError(errMsg(error));
      return false;
    } finally {
      button?.removeAttribute('disabled');
    }
  }

  function merge(id, updated, patch) {
    const index = S.agents.findIndex(agent => agent.id === id);
    if (index < 0) return;
    S.agents[index] = updated && typeof updated === 'object' && updated.id === id ? updated : {...S.agents[index], ...patch};
  }

  async function update(id, patch, {transition = false} = {}) {
    const updated = await call('agent_update', {id, patch});
    const apply = () => {
      merge(id, updated, patch);
      if ('reports_to' in patch) invalidate();
      renderAll();
    };
    if (transition && document.startViewTransition && !reducedMotion()) {
      // The timing rules in agents.css apply only while .sa-vt is set, so other view transitions keep theirs.
      const root = document.documentElement;
      root.classList.add('sa-vt');
      document.startViewTransition(apply).finished.finally(() => root.classList.remove('sa-vt'));
    } else apply();
    flashSaved();
    return updated;
  }

  function flashSaved() {
    const saved = document.querySelector('#sa-side .sa-saved');
    if (!saved) return;
    saved.textContent = tx('agents.settings.saved');
    clearTimeout(saved._timer);
    saved._timer = setTimeout(() => {saved.textContent = '';}, 1800);
  }

  // ===== Clienti: the client registry the agents keep (the user inspects, corrects and may add to it) =====
  const CLIENT_ASPECTS = ['decisions', 'communication', 'convinces', 'irritates'];
  // Kept apart from S.misc: agent events clear that cache and the list would flash its skeleton.
  const clientList = () => need(S.clients, 'all', () => call('clients_list'));
  function reloadClients() {
    if (!S.clients.has('all')) return Promise.resolve();
    return call('clients_list').then(list => {S.clients.set('all', {value:Array.isArray(list) ? list : []});queueRender();}, () => {});
  }
  const clientById = id => (clientList() || []).find(client => client.id === id) || null;
  const projectName = id => app()?.data?.projects?.find(project => project.id === id)?.name || '';
  const clientProjects = client => (client.projects || []).map(id => ({id, name:projectName(id)})).filter(project => project.name);
  const isNewTrait = item => (item.observed_at || 0) > S.clientsSeen;
  const initials = name => String(name || '').trim().split(/\s+/).slice(0, 2).map(word => agentGraphemes(word)[0] || '').join('').toLocaleUpperCase() || '?';

  function clientMatches(client) {
    const q = S.query.trim().toLocaleLowerCase();
    return !q || [client.name, client.role, ...clientProjects(client).map(project => project.name)].join(' ').toLocaleLowerCase().includes(q);
  }

  function clientsBody() {
    const list = clientList();
    if (list === undefined) return h('div', {class:'sa-loading', 'aria-busy':'true', 'aria-label':tx('agents.clients.loading')}, h('i'), h('i'), h('i'));
    if (list === null) {
      return h('div', {class:'sa-empty is-error', role:'alert'}, h('b', {text:tx('agents.clients.load_error')}),
        h('button', {type:'button', class:'sa-btn secondary sm', dataset:{saKey:'clients-retry'}, text:tx('agents.retry'), onclick:() => {S.clients.clear();renderPage();}}));
    }
    if (!list.length) return h('div', {class:'sa-empty'}, h('b', {text:tx('agents.clients.empty_title')}), h('span', {text:tx('agents.clients.empty_text')}));
    const shown = list.filter(clientMatches);
    if (!shown.length) {
      return h('div', {class:'sa-empty'}, h('b', {text:tx('agents.clients.no_results')}),
        h('button', {type:'button', class:'sa-btn ghost sm', dataset:{saKey:'clients-show-all'}, text:tx('agents.empty.show_all'),
          onclick:() => {S.query = '';renderPage();$id('sa-search')?.focus();}}));
    }
    return h('div', {class:'sa-roster__list', role:'list'}, ...shown.map(clientRow));
  }

  function clientRow(client) {
    const selected = S.clientSel === client.id;
    const traits = client.traits || [];
    const fresh = traits.filter(isNewTrait).length;
    const projects = clientProjects(client);
    const meta = [projects.length ? listJoin(projects.map(project => project.name)) : tx('agents.clients.no_projects_short'),
      count('agents.clients.traits', traits.length), client.updated_at ? tx('agents.clients.updated', {when:shortTime(client.updated_at)}) : ''].filter(Boolean).join(' · ');
    return h('div', {role:'listitem'},
      h('button', {type:'button', class:['sa-member sa-client', selected && 'is-sel'].filter(Boolean).join(' '), 'aria-pressed':String(selected),
        dataset:{saKey:`client-${client.id}`, clientId:client.id}, onclick:() => selectClient(client.id)},
      h('span', {class:'agent-avatar lg sa-client-av', 'aria-hidden':'true', text:initials(client.name)}),
      h('span', {class:'sa-member__body'},
        h('span', {class:'sa-member__name'}, h('b', {text:client.name}), client.role ? h('span', {text:client.role}) : null,
          fresh ? h('em', {class:'sa-client-new', text:count('agents.clients.new', fresh)}) : null),
        h('span', {class:'sa-member__status'}, h('span', {class:'sa-txt', text:traits[0]?.body || tx('agents.clients.no_traits')})),
        h('span', {class:'sa-member__meta', text:meta}))));
  }

  function selectClient(id) {
    S.clientSel = S.clientSel === id ? null : id;
    S.clientNew = false;
    renderPage();
  }

  function openClientCreate() {
    S.clientNew = true;S.clientSel = null;
    renderPage();
    $id('sa-cl-name')?.focus();
  }

  function closeClient() {
    const id = S.clientSel, draft = S.clientNew;
    S.clientSel = null;S.clientNew = false;
    renderPage();
    (draft ? $id('sa-create') : id && document.querySelector(`[data-sa-key="client-${CSS.escape(id)}"]`) || $id('sa-page-title'))?.focus({preventScroll:true});
  }

  // «Nuovo cliente»: name and role only; the agents link the projects and record how the client behaves.
  function buildClientCreate(side) {
    if (side._key === 'client:new') return;
    side._key = 'client:new';side._sig = '';side._sync = null;
    side.className = 'sa-side is-client';
    side.hidden = false;
    side.setAttribute('aria-labelledby', 'sa-cl-title');
    const nameIn = h('input', {id:'sa-cl-name', autocomplete:'off', dataset:{saKey:'cl-name'}});
    const roleIn = h('input', {id:'sa-cl-role', autocomplete:'off', placeholder:tx('agents.clients.role_placeholder'), dataset:{saKey:'cl-role'}});
    const nameWrap = h('div', {class:'sa-input'}, nameIn), roleWrap = h('div', {class:'sa-input'}, roleIn);
    const nameErr = fieldError('sa-cl-name-err'), generalErr = fieldError('sa-cl-err');
    const createBtn = h('button', {type:'button', class:'sa-btn primary', dataset:{saKey:'cl-create'}}, ic('plus'), tx('agents.clients.create'));
    const cancelBtn = h('button', {type:'button', class:'sa-btn ghost', dataset:{saKey:'cl-cancel'}, text:tx('agents.settings.cancel'), onclick:closeClient});
    const submit = async () => {
      if (createBtn.classList.contains('is-busy')) return;
      setFieldError(nameErr, nameWrap, null);setFieldError(generalErr, null, null);
      createBtn.classList.add('is-busy');createBtn.setAttribute('aria-busy', 'true');
      try {
        const id = await call('client_create', {name:nameIn.value.trim(), role:roleIn.value.trim()});
        await reloadClients();
        if (S.page !== 'clients' || !S.clientNew) return;
        S.clientNew = false;S.clientSel = id;
        renderPage();
        document.querySelector(`[data-sa-key="client-${CSS.escape(id)}"]`)?.focus({preventScroll:true});
      } catch (e) {
        if (['invalid_name', 'client_exists'].includes(String(e?.message ?? e))) {setFieldError(nameErr, nameWrap, e);nameIn.focus();} else setFieldError(generalErr, null, e);
      } finally {
        createBtn.classList.remove('is-busy');createBtn.removeAttribute('aria-busy');
      }
    };
    createBtn.addEventListener('click', submit);
    for (const input of [nameIn, roleIn]) input.addEventListener('keydown', event => {if (event.key === 'Enter') {event.preventDefault();submit();}});
    const field = (label, forId, wrap, error) => h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:forId, text:label}), wrap, error);
    side.replaceChildren(
      h('h3', {}, h('span', {class:'sa-grow', id:'sa-cl-title', text:tx('agents.clients.create_title')}),
        h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.clients.create_close'), title:tx('agents.clients.create_close'), dataset:{saKey:'cl-close'}, onclick:closeClient}, ic('x'))),
      h('div', {class:'sa-form'}, field(tx('agents.clients.name'), 'sa-cl-name', nameWrap, nameErr), field(tx('agents.clients.role'), 'sa-cl-role', roleWrap, null)),
      h('p', {class:'sa-note-s', text:tx('agents.clients.create_note')}),
      h('div', {class:'sa-danger-zone'}, generalErr, h('div', {class:'sa-danger-zone__row'}, h('span', {class:'sa-grow'}), cancelBtn, createBtn)));
  }

  function buildClientSide(side, client) {
    const key = `client:${client.id}`;
    const sig = JSON.stringify([client, clientProjects(client), S.clientsSeen, S.agents.map(agent => [agent.id, agent.name])]);
    if (side._key === key && side._sig === sig) return;
    // A rebuild from a background update keeps what the user is typing.
    const typing = side._key === key && side.contains(document.activeElement) && document.activeElement.matches('input') ? document.activeElement : null;
    side._key = key;side._sig = sig;side._sync = null;
    side.className = 'sa-side is-client';
    side.hidden = false;
    side.setAttribute('aria-labelledby', 'sa-cl-title');
    const id = client.id;
    const saved = side._saved ||= h('span', {class:'sa-saved', role:'status', 'aria-live':'polite'});
    const generalErr = fieldError('sa-cl-err');
    const act = async (cmd, args, errorEl = generalErr, wrap = null) => {
      setFieldError(errorEl, wrap, null);
      try {await call(cmd, args);} catch (e) {setFieldError(errorEl, wrap, e);return false;}
      await reloadClients();
      renderPage();
      flashSaved();
      return true;
    };
    const focusKey = name => $id('sa-side')?.querySelector(`[data-sa-key="${CSS.escape(name)}"]`)?.focus({preventScroll:true});

    const nameIn = h('input', {id:'sa-cl-name', autocomplete:'off', value:client.name, dataset:{saKey:'cl-name'}});
    const roleIn = h('input', {id:'sa-cl-role', autocomplete:'off', value:client.role || '', placeholder:tx('agents.clients.role_placeholder'), dataset:{saKey:'cl-role'}});
    if (typing?.id === 'sa-cl-name') nameIn.value = typing.value;
    if (typing?.id === 'sa-cl-role') roleIn.value = typing.value;
    const nameWrap = h('div', {class:'sa-input'}, nameIn), roleWrap = h('div', {class:'sa-input'}, roleIn);
    const nameErr = fieldError('sa-cl-name-err'), roleErr = fieldError('sa-cl-role-err');
    nameIn.addEventListener('change', () => {const name = nameIn.value.trim();if (name !== client.name) act('client_update', {id, name}, nameErr, nameWrap);});
    roleIn.addEventListener('change', () => {const role = roleIn.value.trim();if (role !== (client.role || '')) act('client_update', {id, role}, roleErr, roleWrap);});

    const traits = client.traits || [];
    const traitItem = (item, index, list) => {
      const fresh = isNewTrait(item);
      const meta = [byId(item.agent_id)?.name, item.observed_at ? shortTime(item.observed_at) : ''].filter(Boolean).join(' · ');
      const del = h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.clients.trait_delete', {text:item.body}), title:tx('agents.clients.trait_delete_title'),
        dataset:{saKey:`trait-${item.id}`}}, ic('trash'));
      del.addEventListener('click', async () => {
        const next = list[index + 1] || list[index - 1];
        del.disabled = true;
        if (await act('client_trait_delete', {id:item.id})) focusKey(next ? `trait-${next.id}` : 'cl-close'); else del.disabled = false;
      });
      return h('li', {class:['sa-trait', fresh && 'is-new'].filter(Boolean).join(' ')},
        h('div', {class:'sa-trait__body'},
          h('p', {text:item.body}),
          item.example ? h('p', {class:'sa-trait__ex', text:tx('agents.clients.example', {text:item.example})}) : null,
          h('small', {}, fresh ? h('em', {class:'sa-client-new', text:tx('agents.clients.new_mark')}) : null, meta)),
        del);
    };
    const aspects = CLIENT_ASPECTS.map(aspect => [aspect, traits.filter(item => item.aspect === aspect)]).filter(([, list]) => list.length)
      .map(([aspect, list]) => h('section', {class:'sa-aspect'}, h('h4', {}, tx(`agents.clients.aspect.${aspect}`), h('span', {text:String(list.length)})),
        h('ul', {class:'sa-traits'}, ...list.map(traitItem))));

    const projects = clientProjects(client);
    const projectRows = projects.map((project, index) => {
      const unlink = h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.clients.unlink', {project:project.name}), title:tx('agents.clients.unlink', {project:project.name}),
        dataset:{saKey:`unlink-${project.id}`}}, ic('x'));
      unlink.addEventListener('click', async () => {
        const next = projects[index + 1] || projects[index - 1];
        unlink.disabled = true;
        if (await act('client_unlink', {id, project_id:project.id})) focusKey(next ? `unlink-${next.id}` : 'cl-close'); else unlink.disabled = false;
      });
      return h('div', {class:'sa-row'}, h('span', {class:'sa-grow', text:project.name}), unlink);
    });

    const delBtn = h('button', {type:'button', class:'sa-btn danger', dataset:{saKey:'cl-delete'}}, ic('trash'), tx('agents.clients.delete', {name:client.name}));
    const row = h('div', {class:'sa-danger-zone__row'}, delBtn);
    const cancelBtn = h('button', {type:'button', class:'sa-btn ghost', dataset:{saKey:'cl-cancel'}, text:tx('agents.settings.cancel')});
    const yesBtn = h('button', {type:'button', class:'sa-btn danger is-confirm', dataset:{saKey:'cl-yes'}, text:tx('agents.settings.delete_yes')});
    const confirmRow = h('div', {class:'sa-danger-zone__row', hidden:true}, h('span', {class:'sa-grow', text:tx('agents.clients.delete_confirm', {name:client.name})}), cancelBtn, yesBtn);
    const cancel = () => {confirmRow.hidden = true;row.hidden = false;delBtn.focus();};
    delBtn.addEventListener('click', () => {row.hidden = true;confirmRow.hidden = false;cancelBtn.focus();});
    cancelBtn.addEventListener('click', cancel);
    confirmRow.addEventListener('keydown', event => {if (event.key === 'Escape') {event.preventDefault();event.stopPropagation();cancel();}});
    yesBtn.addEventListener('click', async () => {
      yesBtn.disabled = true;
      if (await act('client_delete', {id})) {S.clientSel = null;renderPage();$id('sa-page-title')?.focus({preventScroll:true});} else yesBtn.disabled = false;
    });

    const author = byId(client.created_by)?.name;
    const since = [author ? tx('agents.clients.created_by', {name:author}) : '', client.updated_at ? tx('agents.clients.updated', {when:shortTime(client.updated_at)}) : ''].filter(Boolean).join(' · ');
    const field = (label, forId, wrap, error) => h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:forId, text:label}), wrap, error);
    withFocus(side, () => side.replaceChildren(
      h('h3', {}, h('span', {class:'sa-grow', id:'sa-cl-title', text:tx('agents.clients.side_title')}), saved,
        h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.clients.close'), title:tx('agents.clients.close'), dataset:{saKey:'cl-close'}, onclick:closeClient}, ic('x'))),
      h('div', {class:'sa-org-who'}, h('span', {class:'agent-avatar lg sa-client-av', 'aria-hidden':'true', text:initials(client.name)}),
        h('div', {}, h('b', {text:client.name}), client.role ? h('span', {text:client.role}) : null, since ? h('span', {text:since}) : null)),
      h('div', {class:'sa-form'}, field(tx('agents.clients.name'), 'sa-cl-name', nameWrap, nameErr), field(tx('agents.clients.role'), 'sa-cl-role', roleWrap, roleErr)),
      ...(aspects.length ? aspects : [h('p', {class:'sa-note-s', text:tx('agents.clients.no_traits')})]),
      h('section', {}, h('h4', {}, tx('agents.clients.projects'), h('span', {text:String(projects.length)})),
        projects.length ? h('div', {class:'sa-rows'}, ...projectRows) : h('p', {class:'sa-note-s', text:tx('agents.clients.no_projects')})),
      h('p', {class:'sa-note-s', text:tx('agents.clients.side_note')}),
      h('div', {class:'sa-danger-zone'}, generalErr, row, confirmRow)));
  }

  // ===== Org chart =====
  function orgBody() {
    const box = stateBox();
    if (box) return box;
    const selected = orgSelected();
    const flows = new Map((orgSnapshot()?.nodes || []).map(node => [node.id, node]));
    const item = agent => {
      const li = h('li', {dataset:{id:agent.id}});
      const flow = flowFor(agent, flows.get(agent.id));
      if (flow) li.append(flow);
      const node = h('button', {type:'button', class:['sa-onode', isPaused(agent) && 'is-paused', !matches(agent) && 'is-dim'].filter(Boolean).join(' '),
        'aria-pressed':String(selected?.id === agent.id), dataset:{saKey:`node-${agent.id}`},
        onclick:() => {S.orgSel = agent.id;if (S.settings) S.settings = null;renderPage();},
        ondblclick:() => openAgentChat(agent.id, 'direct')},
      agentAvatar(agent), h('b', {text:agent.name}), h('span', {class:'sa-r', text:agent.role || ''}), statusEl('span', 'sa-st', line(agent, 'node')));
      node.style.viewTransitionName = vtName(agent.id);
      li.append(node);
      const kids = children(agent.id);
      if (kids.length) li.append(h('ul', {}, ...kids.map(item)));
      return li;
    };
    const roots = children(null);
    return h('div', {class:'sa-org-wrap'},
      h('ul', {class:'sa-org', 'aria-label':tx('agents.org.label')},
        h('li', {}, h('div', {class:'sa-onode me'}, meAvatar('md'), h('b', {text:tx('agents.you')})),
          roots.length ? h('ul', {}, ...roots.map(item)) : null)));
  }

  function orgSelected() {
    return byId(S.orgSel) || recent(1)[0] || null;
  }

  // ↓ open tasks handed down by the boss take precedence over ↑ the last report sent to the boss.
  function flowFor(agent, node) {
    if (!node) return null;
    const boss = agent.reports_to ? byId(agent.reports_to) : null;
    const open = node.open_tasks;
    if (open) {
      const title = count('agents.flow.down_title', open, {boss:boss ? boss.name : tx('agents.you_lower')});
      return h('span', {class:'sa-flow down', role:'img', title, 'aria-label':title}, ic('arrowDown'), String(open));
    }
    const last = node.last_report_at;
    if (!last) return null;
    const title = boss ? tx('agents.flow.up_title', {boss:boss.name, when:atTime(last)}) : tx('agents.flow.up_title_you', {when:atTime(last)});
    return h('span', {class:'sa-flow up', role:'img', title, 'aria-label':title}, ic('up'), shortTime(last));
  }

  function renderSide() {
    const side = $id('sa-side');
    if (!side) return;
    if (S.settings && !S.settings.create && !byId(S.settings.id) && S.loaded) S.settings = null;
    if (S.settings) {
      const key = S.settings.create ? `create:${S.settings.key}` : `edit:${S.settings.id}`;
      if (side._key !== key) {side._key = key;side._sig = '';buildSettings(side);} else side._sync?.();
      return;
    }
    if (S.page === 'clients' && S.clientNew) {buildClientCreate(side);return;}
    const client = S.page === 'clients' && S.clientSel ? clientById(S.clientSel) : null;
    if (client) {buildClientSide(side, client);return;}
    const agent = S.page === 'org' && S.loaded ? orgSelected() : null;
    if (!agent) {side.hidden = true;side._key = '';side._sig = '';side._sync = null;side.replaceChildren();return;}
    if (side._key !== `org:${agent.id}`) {side._key = `org:${agent.id}`;side._sig = '';}
    side._sync = null;
    buildOrgSide(side, agent);
  }

  function peerChip(agent, title) {
    return h('span', {class:'sa-peer', title}, agentAvatar(agent, {size:'sm', presence:false}), agent.name);
  }

  function buildOrgSide(side, agent) {
    const boss = agent.reports_to ? byId(agent.reports_to) : null;
    const team = children(agent.id);
    const {depth, max} = orgLevels();
    const others = S.agents.filter(other => other.id !== agent.id);
    const routes = others.map(other => [other, need(S.routes, `${agent.id}>${other.id}`, () => call('agent_route', {from:agent.id, to:other.id}))]);
    const options = need(S.bossOpts, agent.id, () => call('agent_boss_options', {id:agent.id}));
    const sig = JSON.stringify([agent.id, S.agents.map(a => [a.id, a.name, a.role, a.reports_to, a.report_cadence, a.avatar_text, a.avatar_color, a.avatar_url, a.state]),
      agent.tags, (agent.projects || []).map(p => [p.id, p.name]),
      routes.map(([, route]) => route === undefined ? 0 : route?.via || null), options === undefined ? 0 : options, [...depth]]);
    if (side._sig === sig) return;
    side._sig = sig;
    side.className = 'sa-side';
    side.hidden = false;
    side.setAttribute('aria-labelledby', 'sa-org-side-title');

    const level = depth.get(agent.id);
    const place = [level ? tx('agents.org.level', {n:level}) : '', team.length ? count('agents.org.reports', team.length) : tx('agents.org.no_reports')].filter(Boolean).join(' · ');

    const peers = [];
    const groups = new Map();
    if (!boss) peers.push(h('span', {class:'sa-peer', title:tx('agents.peer.boss')}, meAvatar('sm'), tx('agents.you')));
    for (const [other, route] of routes) {
      if (!route) continue;
      const via = route.via || [];
      if (!via.length) {
        const title = other.id === boss?.id ? tx('agents.peer.boss') : other.reports_to === agent.id ? tx('agents.peer.team')
          : (other.reports_to || null) === (agent.reports_to || null) ? tx('agents.peer.colleague') : '';
        peers.push(peerChip(other, title));
      } else {
        const hop = byId(via[0]);
        if (hop) groups.set(hop, [...(groups.get(hop) || []), other.name]);
      }
    }
    const loadingRoutes = routes.some(([, route]) => route === undefined);
    const viaText = loadingRoutes ? '' : groups.size
      ? [...groups].map(([hop, names]) => tx('agents.org.via', {names:listJoin(names), hop:hop.name})).join(' ')
      : tx('agents.org.direct_all');

    withFocus(side, () => side.replaceChildren(
      h('h3', {}, h('span', {class:'sa-grow', id:'sa-org-side-title', text:tx('agents.org.side_title')}),
        h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.org.close'), title:tx('agents.org.close'), dataset:{saKey:'org-close'},
          onclick:() => {S.orgSel = null;S.page = 'list';renderAll();$id('sa-page-title')?.focus();}}, ic('x'))),
      h('div', {class:'sa-org-who'}, agentAvatar(agent, {size:'lg', presence:false}),
        h('div', {}, h('b', {text:agent.name}), h('span', {text:agent.role || ''}), h('span', {text:place}))),
      agent.tags?.length ? h('ul', {class:'sa-tags', 'aria-label':tx('agents.field.tags')}, ...agent.tags.map(tag => h('li', {text:tag}))) : null,
      h('div', {}, h('h4', {}, tx('agents.org.known_projects')),
        agent.projects?.length
          ? h('div', {class:'sa-rows', dataset:{saKnown:''}}, ...agent.projects.map(project => h('div', {class:'sa-row'}, h('span', {class:'sa-grow', text:project.name}), h('small', {text:shortTime(project.at)}))))
          : h('p', {class:'sa-note-s', text:tx('agents.org.known_projects_none')})),
      h('div', {class:'sa-form'}, bossField(agent, 'sa-org', options, max), cadenceField(agent, 'sa-org')),
      h('div', {}, h('h4', {}, tx('agents.org.manages'), h('span', {text:String(team.length)})),
        team.length
          ? h('div', {class:'sa-rows'}, ...team.map(member => h('div', {class:'sa-row'}, agentAvatar(member, {size:'sm', presence:false}), h('span', {class:'sa-grow', text:member.name}), h('small', {text:member.role || ''}))))
          : h('p', {class:'sa-note-s', text:tx('agents.org.manages_none')})),
      h('div', {}, h('h4', {}, tx('agents.org.writes_to')),
        h('div', {class:'sa-peers'}, ...peers),
        h('p', {class:'sa-note-s', text:viaText})),
      h('div', {class:'sa-box'}, h('strong', {}, ic('shield'), tx('agents.org.perm_title')),
        h('span', {text:boss ? tx('agents.org.perm_via', {name:agent.name, boss:boss.name}) : tx('agents.org.perm_direct', {name:agent.name})}))));
  }

  function fieldError(id) {
    return h('p', {class:'sa-field-err', id, role:'alert', hidden:true});
  }

  function setFieldError(errorEl, wrap, error) {
    errorEl.hidden = !error;
    errorEl.textContent = error ? errMsg(error) : '';
    const more = error && errorEl.closest('details.sa-more');
    if (more) more.open = true;
    wrap?.classList.toggle('is-bad', !!error);
    wrap?.querySelector('input,select,textarea,.sa-pick')?.setAttribute('aria-invalid', String(!!error));
  }

  // Custom dropdown over a native <select>: the select keeps value, options and change events for the callers,
  // the trigger takes its id (so labels and tests address it) and the list opens in the top layer, inside the window.
  let pickSeq = 0;
  function picker(select, decorate = null, icon = null) {
    const id = select.id, menuId = `sa-pick-${++pickSeq}`;
    const label = h('span', {class:'sa-pick__label'});
    const trigger = h('button', {type:'button', id, class:icon ? 'sa-icon-btn' : 'sa-pick', role:'combobox', 'aria-haspopup':'listbox', 'aria-expanded':'false',
      'aria-controls':menuId, 'aria-describedby':select.getAttribute('aria-describedby'),
      'aria-label':select.getAttribute('aria-label'), 'aria-labelledby':select.getAttribute('aria-labelledby'), dataset:{...select.dataset}}, icon ? ic(icon) : label);
    const menu = h('div', {id:menuId, class:'sa-pick-menu', role:'listbox', popover:'manual', onmousedown:event => event.preventDefault()});
    select.id = `${id}-native`;
    select.hidden = true;
    select.tabIndex = -1;
    delete select.dataset.saKey;
    const content = option => {
      const [main, ...rest] = option.text.split(' · ');
      return [decorate?.(option.value), h('span', {class:'sa-pick__main', text:main}), rest.length ? h('small', {text:rest.join(' · ')}) : null].filter(Boolean);
    };
    const paint = () => {
      const option = select.selectedOptions[0];
      label.replaceChildren(...(option ? content(option) : []));
      trigger.disabled = select.disabled;
    };
    // Callers set select.value (rollbacks) and select.disabled (async loads) directly: repaint the trigger on both.
    for (const key of ['value', 'disabled']) {
      const {get, set} = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, key);
      Object.defineProperty(select, key, {configurable:true, get() {return get.call(this);}, set(value) {set.call(this, value);paint();}});
    }
    let active = -1, typed = '', typedAt = 0;
    const isOpen = () => trigger.getAttribute('aria-expanded') === 'true';
    const step = (from, dir) => {
      for (let i = from + dir; i >= 0 && i < select.options.length; i += dir) if (!select.options[i].disabled) return i;
      return from;
    };
    const setActive = index => {
      active = index;
      [...menu.children].forEach((item, i) => item.classList.toggle('is-active', i === index));
      const item = menu.children[index];
      if (item) {trigger.setAttribute('aria-activedescendant', item.id);item.scrollIntoView({block:'nearest'});}
    };
    const seek = key => {
      const now = Date.now();
      typed = now - typedAt > 700 ? key.toLowerCase() : typed + key.toLowerCase();
      typedAt = now;
      const list = [...select.options], start = typed.length === 1 ? active + 1 : Math.max(active, 0);
      for (let n = 0; n < list.length; n++) {
        const i = (start + n) % list.length;
        if (!list[i].disabled && list[i].text.toLowerCase().startsWith(typed)) return setActive(i);
      }
    };
    const place = () => {
      const r = (icon ? trigger : trigger.closest('.sa-input')).getBoundingClientRect(), gap = 6, pad = 8;
      const below = innerHeight - r.bottom - gap - pad, above = r.top - gap - pad;
      const down = Math.min(menu.scrollHeight, 320) <= below || below >= above;
      Object.assign(menu.style, {minWidth:`${Math.max(r.width, icon ? 180 : 0)}px`, maxHeight:`${Math.max(96, Math.min(320, down ? below : above))}px`, transformOrigin:down ? '50% 0' : '50% 100%'});
      menu.style.left = `${Math.max(pad, Math.min(r.left, innerWidth - menu.offsetWidth - pad))}px`;
      menu.style.top = `${down ? r.bottom + gap : Math.max(pad, r.top - gap - menu.offsetHeight)}px`;
    };
    const outside = event => {if (!trigger.contains(event.target) && !menu.contains(event.target)) close();};
    const scrolled = event => {if (!menu.contains(event.target)) (trigger.isConnected ? place() : close());};
    const close = () => {
      removeEventListener('pointerdown', outside, true);
      removeEventListener('scroll', scrolled, true);
      removeEventListener('resize', close);
      if (!isOpen()) return;
      trigger.setAttribute('aria-expanded', 'false');
      trigger.removeAttribute('aria-activedescendant');
      if (menu.matches(':popover-open')) menu.hidePopover();
    };
    const choose = index => {
      close();
      trigger.focus({preventScroll:true});
      if (index < 0 || index === select.selectedIndex || select.options[index].disabled) return;
      select.value = select.options[index].value;
      select.dispatchEvent(new Event('change', {bubbles:true}));
    };
    const open = () => {
      if (isOpen() || select.disabled) return;
      menu.replaceChildren(...[...select.options].map((option, i) => h('div', {id:`${menuId}-${i}`, class:'sa-pick__opt', role:'option',
        dataset:{value:option.value}, 'aria-selected':String(option.selected), 'aria-disabled':option.disabled ? 'true' : null,
        onclick:() => {if (!option.disabled) choose(i);}, onpointermove:() => {if (!option.disabled && active !== i) setActive(i);}},
      ...content(option), ic('check'))));
      menu.showPopover();
      trigger.setAttribute('aria-expanded', 'true');
      place();
      const current = select.selectedIndex;
      setActive(current >= 0 && !select.options[current].disabled ? current : step(-1, 1));
      addEventListener('pointerdown', outside, true);
      addEventListener('scroll', scrolled, true);
      addEventListener('resize', close);
    };
    trigger.addEventListener('click', () => (isOpen() ? close() : open()));
    trigger.addEventListener('blur', close);
    trigger.addEventListener('keydown', event => {
      const {key} = event, printable = key.length === 1 && key !== ' ' && !event.ctrlKey && !event.metaKey && !event.altKey;
      if (!isOpen()) {
        if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(key)) {event.preventDefault();open();}
        else if (printable) {open();seek(key);}
        return;
      }
      if (key === 'Escape') {event.preventDefault();event.stopPropagation();close();}
      else if (key === 'Tab') close();
      else if (key === 'ArrowDown' || key === 'ArrowUp') {event.preventDefault();setActive(step(active, key === 'ArrowDown' ? 1 : -1));}
      else if (key === 'Home' || key === 'End') {event.preventDefault();setActive(key === 'Home' ? step(-1, 1) : step(select.options.length, -1));}
      else if (key === 'Enter' || key === ' ') {event.preventDefault();choose(active);}
      else if (printable) seek(key);
    });
    paint();
    return h('div', {class:icon ? 'sa-pick-action' : 'sa-input sa-select'}, trigger, select, icon ? null : ic('down'), menu);
  }

  function bossLabel(option, max) {
    if (option.id == null) return tx('agents.boss.none');
    const other = byId(option.id);
    const base = [other?.name ?? option.name, other?.role].filter(Boolean).join(' · ');
    if (option.disabled === 'own_branch') return `${base}${tx('agents.boss.own_branch')}`;
    if (option.disabled === 'too_deep') return `${base}${tx('agents.boss.too_deep', {max})}`;
    return base;
  }

  // «Riporta a»: options and disabled reasons come from agent_boss_options; the backend validates the move.
  function bossField(agent, prefix, options, max, onDraft) {
    const id = `${prefix}-boss`;
    const select = h('select', {id, dataset:{saKey:id}, 'aria-describedby':`${id}-note`});
    const list = Array.isArray(options) ? options
      : onDraft ? [{id:null, disabled:null}, ...[...S.agents].sort(byPosition).map(other => ({id:other.id, name:other.name, disabled:null}))] : [{id:agent.reports_to ?? null, name:byId(agent.reports_to)?.name, disabled:null}];
    if (!onDraft && Array.isArray(options) && !options.some(option => option.id == null)) list.unshift({id:null, disabled:null});
    for (const option of list) {
      const opt = new Option(bossLabel(option, max), option.id ?? '', false, (option.id ?? null) === (agent.reports_to ?? null));
      opt.disabled = !!option.disabled;
      select.add(opt);
    }
    select.disabled = !onDraft && !Array.isArray(options);
    const wrap = picker(select, value => {
      if (!value) return meAvatar('xs');
      const other = byId(value);
      return other ? agentAvatar(other, {size:'xs', presence:false}) : null;
    });
    const error = fieldError(`${id}-err`);
    select.addEventListener('change', async () => {
      const value = select.value || null;
      if (onDraft) {onDraft(value);return;}
      const previous = agent.reports_to ?? '';
      setFieldError(error, wrap, null);
      try {await update(agent.id, {reports_to:value}, {transition:true});} catch (e) {select.value = previous;setFieldError(error, wrap, e);}
    });
    return h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:id, text:tx('agents.field.boss')}), wrap, error,
      h('p', {class:'sa-note-s', id:`${id}-note`, text:tx('agents.boss.note')}));
  }

  function cadenceField(agent, prefix, onDraft) {
    const id = `${prefix}-cadence`;
    const current = agent.report_cadence || 'on_task';
    const daily = /^daily@/.test(current) ? current : 'daily@18:00';
    const select = h('select', {id, dataset:{saKey:id}});
    for (const [value, label] of [['on_task', tx('agents.cadence.on_task')], [daily, tx('agents.cadence.daily', {time:daily.slice(6)})], ['on_decision', tx('agents.cadence.on_decision')]]) {
      select.add(new Option(label, value, false, value === current));
    }
    const wrap = picker(select);
    const error = fieldError(`${id}-err`);
    select.addEventListener('change', async () => {
      if (onDraft) {onDraft(select.value);return;}
      setFieldError(error, wrap, null);
      try {await update(agent.id, {report_cadence:select.value});} catch (e) {select.value = current;setFieldError(error, wrap, e);}
    });
    const boss = agent.reports_to ? byId(agent.reports_to) : null;
    const to = h('span', {class:'sa-cadence-to', text:boss ? tx('agents.cadence.to', {name:boss.name}) : tx('agents.cadence.to_you')});
    return h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:id}, tx('agents.field.reports'), to), wrap, error);
  }

  // ===== Settings panel (edit and create) =====
  const hexToHsv = hex => {
    const [r, g, b] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    let hue = 0;
    if (d) hue = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return {h:Math.round((hue * 60 + 360) % 360), s:max ? d / max : 0, v:max};
  };
  const hsvToHex = ({h: hue, s, v}) => {
    const f = n => {const k = (n + hue / 60) % 6;return v - v * s * Math.max(0, Math.min(k, 4 - k, 1));};
    return '#' + [f(5), f(3), f(1)].map(x => Math.round(x * 255).toString(16).padStart(2, '0')).join('').toUpperCase();
  };

  function firstFreeColor() {
    const used = new Set(S.agents.map(agent => parseAgentColor(agent.avatar_color)));
    return (AGENT_SWATCHES.find(([, hex]) => !used.has(hex)) || AGENT_SWATCHES[0])[1];
  }

  function buildSettings(side) {
    const create = !!S.settings.create;
    const createKey = S.settings.key;
    const id = S.settings.id;
    const source = create
      ? {id:null, name:'', role:'', avatar_text:'', avatar_color:firstFreeColor(), intro:'', model:null, reports_to:null, report_cadence:'on_task', state:'active', budget:{}}
      : byId(id);
    if (!source) {S.settings = null;renderSide();return;}
    const draft = {reports_to:null, report_cadence:'on_task'};
    let lastGood = parseAgentColor(source.avatar_color) || AGENT_DEFAULT_COLOR;
    let current = lastGood;
    let hsv = hexToHsv(current);
    const agentNow = () => (create ? null : byId(id)) || source;

    side.className = 'sa-side is-settings';
    side.hidden = false;
    side.setAttribute('aria-labelledby', 'sa-set-title');

    const title = h('span', {class:'sa-grow', id:'sa-set-title'});
    const saved = h('span', {class:'sa-saved', role:'status', 'aria-live':'polite'});
    const closeBtn = h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.settings.close'), title:tx('agents.settings.close'), onclick:closeSettings}, ic('x'));

    const save = async (patch, errorEl, wrap) => {
      if (create) return true;
      if (errorEl) setFieldError(errorEl, wrap, null);
      try {await update(id, patch);return true;} catch (e) {if (errorEl) setFieldError(errorEl, wrap, e); else setFieldError(generalErr, null, e);return false;}
    };

    // Avatar preview, monogram (max 2 visible characters) and colour.
    let avatar = agentAvatar(source, {size:'xl', presence:false});
    const nameIn = h('input', {id:'sa-set-name', autocomplete:'off', value:source.name || ''});
    const roleIn = h('input', {id:'sa-set-role', autocomplete:'off', value:source.role || ''});
    const tagsText = agent => (Array.isArray(agent?.tags) ? agent.tags : []).join(', ');
    const tagsIn = h('input', {id:'sa-set-tags', autocomplete:'off', value:tagsText(source), placeholder:tx('agents.field.tags_placeholder'), 'aria-describedby':'sa-set-tags-note'});
    const monoIn = h('input', {id:'sa-set-mono', autocomplete:'off', spellcheck:'false', value:source.avatar_text ? agentMonogram(source.avatar_text) : ''});
    const monoCount = h('span');
    const urlIn = h('input', {id:'sa-set-url', type:'url', autocomplete:'off', spellcheck:'false', value:source.avatar_url || '', placeholder:tx('agents.field.avatar_url_placeholder')});
    const urlWrap = h('div', {class:'sa-input'}, urlIn);
    const urlErr = fieldError('sa-set-url-err');
    const preview = () => {
      const next = agentAvatar({name:nameIn.value || source.name || '?', avatar_text:monoIn.value, avatar_color:current, avatar_url:urlIn.value.trim(), state:'active'}, {size:'xl', presence:false});
      avatar.replaceWith(next);avatar = next;
      monoIn.placeholder = agentDefaultMonogram(nameIn.value || source.name);
      monoCount.textContent = `${agentGraphemes(monoIn.value).length}/${AGENT_MONOGRAM_MAX}`;
      pick.style.background = current;
      sv.style.setProperty('--c', current);
      swatches.forEach(button => {const on = button.dataset.hex === current;button.classList.toggle('is-on', on);button.setAttribute('aria-pressed', String(on));});
    };
    monoIn.addEventListener('input', () => {
      const parts = agentGraphemes(monoIn.value);
      if (parts.length > AGENT_MONOGRAM_MAX) monoIn.value = parts.slice(0, AGENT_MONOGRAM_MAX).join('');
      preview();
    });
    const monoWrap = h('div', {class:'sa-input'}, monoIn);
    const monoErr = fieldError('sa-set-mono-err');
    monoIn.addEventListener('change', () => save({avatar_text:monoIn.value.trim() || null}, monoErr, monoWrap));
    urlIn.addEventListener('change', async () => {
      const value = urlIn.value.trim();
      if (value && !/^https?:\/\/\S+$/i.test(value)) {setFieldError(urlErr, urlWrap, new Error('invalid_avatar_url'));return;}
      if (await save({avatar_url:value || null}, urlErr, urlWrap)) preview();
    });

    const hexIn = h('input', {id:'sa-set-hex', class:'sa-hex', maxlength:'7', autocomplete:'off', spellcheck:'false', value:current, 'aria-describedby':'sa-set-hex-err'});
    const hexErr = fieldError('sa-set-hex-err');
    hexErr.removeAttribute('role');
    hexErr.setAttribute('aria-live', 'polite');
    const pick = h('span', {class:'sa-swatch-pick', 'aria-hidden':'true', onclick:() => togglePop()});
    const paletteBtn = h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.color.open_picker'), title:tx('agents.color.picker'),
      'aria-expanded':'false', 'aria-controls':'sa-set-pop', onclick:() => togglePop()}, ic('palette'));
    const hexWrap = h('div', {class:'sa-input'}, pick, hexIn, paletteBtn);
    const colorBad = bad => {
      hexWrap.classList.toggle('is-bad', bad);
      hexIn.setAttribute('aria-invalid', String(bad));
      hexErr.hidden = !bad;
      hexErr.textContent = bad ? tx('errors.invalid_color') : '';
    };
    const persistColor = async hex => {
      if (create) {lastGood = hex;return;}
      if (hex === parseAgentColor(agentNow().avatar_color)) {lastGood = hex;return;}
      try {await update(id, {avatar_color:hex});lastGood = hex;} catch (e) {
        current = lastGood;preview();
        colorBad(true);hexErr.textContent = errMsg(e);
      }
    };
    const setColor = (hex, persist) => {
      current = hex;hexIn.value = hex;colorBad(false);preview();
      if (persist) persistColor(hex);
    };
    hexIn.addEventListener('input', () => {
      const hex = parseAgentColor(hexIn.value);
      if (hex) {current = hex;colorBad(false);preview();}
    });
    hexIn.addEventListener('change', () => {
      const hex = parseAgentColor(hexIn.value);
      if (!hex) {colorBad(true);current = lastGood;preview();return;}
      setColor(hex, true);
    });
    hexIn.addEventListener('keydown', event => {if (event.key === 'Enter') hexIn.dispatchEvent(new Event('change'));});

    // In-app colour picker: saturation/value area, hue range and (where WebView2 has it) the eyedropper.
    const svDot = h('i');
    const sv = h('div', {class:'sa-sv', tabindex:'0', role:'slider', 'aria-label':tx('agents.color.sv'), 'aria-valuemin':'0', 'aria-valuemax':'100'}, svDot);
    const hue = h('input', {type:'range', class:'sa-hue', min:'0', max:'359', step:'1', 'aria-label':tx('agents.color.hue')});
    const dropper = h('button', {type:'button', class:'sa-icon-btn', 'aria-label':tx('agents.color.eyedropper'), title:tx('agents.color.eyedropper_title'), hidden:!('EyeDropper' in window)}, ic('pipette'));
    const pop = h('div', {class:'sa-color-pop', id:'sa-set-pop', role:'dialog', 'aria-label':tx('agents.color.picker'), hidden:true},
      sv, h('div', {class:'sa-hue-row'}, dropper, hue), h('small', {text:tx('agents.color.hint')}));
    let saveTimer = 0;
    const paintPicker = () => {
      pop.style.setProperty('--hue', hsv.h);
      sv.style.setProperty('--hue', hsv.h);
      sv.style.setProperty('--s', hsv.s);
      sv.style.setProperty('--v', hsv.v);
      hue.style.setProperty('--hue', hsv.h);
      hue.value = String(hsv.h);
      sv.setAttribute('aria-valuenow', String(Math.round(hsv.s * 100)));
      sv.setAttribute('aria-valuetext', tx('agents.color.sv_value', {s:Math.round(hsv.s * 100), v:Math.round(hsv.v * 100)}));
    };
    const fromPicker = () => {
      paintPicker();
      setColor(hsvToHex(hsv), false);
      clearTimeout(saveTimer);
      saveTimer = setTimeout(() => persistColor(current), 400);
    };
    const onOutside = event => {if (!colorField.contains(event.target)) closePop(false);};
    function openPop() {
      hsv = hexToHsv(current);paintPicker();
      pop.hidden = false;paletteBtn.setAttribute('aria-expanded', 'true');
      document.addEventListener('pointerdown', onOutside, true);
      sv.focus();
    }
    function closePop(focus = true) {
      if (pop.hidden) return;
      pop.hidden = true;paletteBtn.setAttribute('aria-expanded', 'false');
      document.removeEventListener('pointerdown', onOutside, true);
      if (saveTimer) {clearTimeout(saveTimer);saveTimer = 0;persistColor(current);}
      if (focus) paletteBtn.focus();
    }
    function togglePop() {if (pop.hidden) openPop(); else closePop();}
    const svAt = event => {
      const box = sv.getBoundingClientRect();
      hsv.s = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
      hsv.v = Math.min(1, Math.max(0, 1 - (event.clientY - box.top) / box.height));
      fromPicker();
    };
    sv.addEventListener('pointerdown', event => {sv.setPointerCapture?.(event.pointerId);sv.focus();svAt(event);});
    sv.addEventListener('pointermove', event => {if (sv.hasPointerCapture?.(event.pointerId)) svAt(event);});
    sv.addEventListener('keydown', event => {
      const step = event.shiftKey ? 0.1 : 0.02;
      const delta = {ArrowLeft:['s', -step], ArrowRight:['s', step], ArrowDown:['v', -step], ArrowUp:['v', step]}[event.key];
      if (!delta) return;
      event.preventDefault();
      hsv[delta[0]] = Math.min(1, Math.max(0, hsv[delta[0]] + delta[1]));
      fromPicker();
    });
    hue.addEventListener('input', () => {hsv.h = Number(hue.value);fromPicker();});
    hue.addEventListener('keydown', event => {
      if (!event.shiftKey || !['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) return;
      event.preventDefault();
      hsv.h = (hsv.h + (event.key === 'ArrowLeft' || event.key === 'ArrowDown' ? -10 : 10) + 360) % 360;
      fromPicker();
    });
    pop.addEventListener('keydown', event => {if (event.key === 'Escape') {event.preventDefault();event.stopPropagation();closePop();}});
    dropper.addEventListener('click', async () => {
      try {
        const result = await new window.EyeDropper().open();
        const hex = parseAgentColor(result?.sRGBHex);
        if (hex) {hsv = hexToHsv(hex);paintPicker();setColor(hex, true);}
      } catch {}
    });
    const colorField = h('div', {class:'sa-color-field'}, hexWrap, pop);

    const swatches = AGENT_SWATCHES.map(([key, hex]) => h('button', {type:'button', style:{'--sw':hex}, dataset:{hex, swatch:key},
      onclick:() => {hsv = hexToHsv(hex);paintPicker();setColor(hex, true);}}));
    const swatchMeta = () => swatches.forEach(button => {
      const hex = button.dataset.hex, name = tx(`agents.color.${button.dataset.swatch}`);
      const users = S.agents.filter(agent => parseAgentColor(agent.avatar_color) === hex).map(agent => agent.name);
      button.setAttribute('aria-label', users.length ? tx('agents.color.label_used', {name, hex, who:listJoin(users)}) : tx('agents.color.label', {name, hex}));
      button.title = users.length ? tx('agents.color.title_used', {name, hex, who:listJoin(users)}) : tx('agents.color.title', {name, hex});
    });

    const nameWrap = h('div', {class:'sa-input'}, nameIn);
    const nameErr = fieldError('sa-set-name-err');
    nameIn.addEventListener('input', preview);
    nameIn.addEventListener('change', () => save({name:nameIn.value.trim()}, nameErr, nameWrap));
    const roleWrap = h('div', {class:'sa-input'}, roleIn);
    const roleErr = fieldError('sa-set-role-err');
    roleIn.addEventListener('change', () => save({role:roleIn.value.trim()}, roleErr, roleWrap));
    const tagsWrap = h('div', {class:'sa-input'}, tagsIn);
    const tagsErr = fieldError('sa-set-tags-err');
    tagsIn.addEventListener('change', () => save({tags:tagsIn.value}, tagsErr, tagsWrap));

    const field = (label, forId, wrap, error, extra) => h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:forId}, label, extra || null), wrap, error || null);

    const profileText = document.createTextNode('');
    const profileBox = create ? null : h('div', {class:'sa-box'}, h('strong', {}, ic('cap'), profileText),
      h('span', {}, `${tx('agents.settings.profile_note')} `,
        h('button', {type:'button', class:'sa-link', text:tx('agents.settings.profile_open'), onclick:() => openAgentChat(id, 'training')})));

    // Fields that the prototype leaves to the chat but the backend exposes (declared default: after the profile box).
    const introIn = h('textarea', {id:'sa-set-intro', rows:'3', value:source.intro || '', placeholder:tx('agents.field.intro_placeholder')});
    const introWrap = h('div', {class:'sa-input sa-textarea'}, introIn);
    const introErr = fieldError('sa-set-intro-err');
    introIn.addEventListener('change', () => save({intro:introIn.value.trim()}, introErr, introWrap));

    const modelSel = h('select', {id:'sa-set-model'});
    const st = app();
    const providers = new Map((st?.config?.providers || []).flatMap(provider => (provider.models || []).map(model => [model.id, `${provider.name} · ${model.model}`])));
    modelSel.add(new Option(tx('agents.field.model_default'), '', false, !source.model));
    for (const model of new Set([...(st?.config?.models || []), ...(source.model ? [source.model] : [])])) modelSel.add(new Option(providers.get(model) || model, model, false, model === source.model));
    const modelWrap = picker(modelSel);
    const modelErr = fieldError('sa-set-model-err');
    modelSel.addEventListener('change', () => save({model:modelSel.value || null}, modelErr, modelWrap));

    const budget = source.budget || {};
    const dailyIn = h('input', {id:'sa-set-tokens', type:'number', min:'0', step:'1000', inputmode:'numeric', value:budget.daily_tokens ?? '', placeholder:tx('agents.field.no_limit')});
    const costIn = h('input', {id:'sa-set-cost', type:'number', min:'0', step:'1', inputmode:'decimal', value:budget.monthly_cost ?? '', placeholder:tx('agents.field.no_limit')});
    const dailyWrap = h('div', {class:'sa-input'}, dailyIn);
    const costWrap = h('div', {class:'sa-input'}, costIn);
    const budgetErr = fieldError('sa-set-budget-err');
    const budgetUsed = h('p', {class:'sa-note-s'});
    const saveBudget = () => {
      const num = input => input.value === '' || !Number.isFinite(Number(input.value)) ? null : Number(input.value);
      save({budget:{daily_tokens:num(dailyIn), monthly_cost:num(costIn)}}, budgetErr, null);
    };
    dailyIn.addEventListener('change', saveBudget);
    costIn.addEventListener('change', saveBudget);

    const permSel = h('select', {id:'sa-set-perm', disabled:true});
    for (const mode of ['ask', 'auto', 'full']) permSel.add(new Option(t(`permissions.${mode}`), mode));
    const permWrap = picker(permSel);
    const permNote = h('p', {class:'sa-note-s'});
    const permErr = fieldError('sa-set-perm-err');
    let permMode = 'full';
    const paintPerm = () => {permSel.value = permMode;permNote.textContent = `${t(`permissions.${permMode}_description`)} ${tx('agents.perm_ceiling')}`;};
    if (!create) {
      call('agent_permission_mode', {id}).then(mode => {if (['ask', 'auto', 'full'].includes(mode)) permMode = mode;}).catch(() => {})
        .finally(() => {permSel.disabled = false;paintPerm();});
    }
    permSel.addEventListener('change', async () => {
      setFieldError(permErr, permWrap, null);
      try {await call('set_agent_permission_mode', {id, mode:permSel.value});permMode = permSel.value;flashSaved();} catch (e) {setFieldError(permErr, permWrap, e);}
      paintPerm();
    });

    const bossSlot = h('div', {class:'sa-field-slot'});
    const cadenceSlot = h('div', {class:'sa-field-slot'});
    const paintRelations = () => {
      const agent = create ? {...source, ...draft} : agentNow();
      const options = create ? null : need(S.bossOpts, id, () => call('agent_boss_options', {id}));
      bossSlot.replaceChildren(bossField(agent, 'sa-set', options, orgLevels().max, create ? value => {draft.reports_to = value;paintRelations();} : null));
      cadenceSlot.replaceChildren(cadenceField(agent, 'sa-set', create ? value => {draft.report_cadence = value;} : null));
      bossSlot._sig = relationSig();
    };
    const relationSig = () => JSON.stringify([create ? draft : agentNow().reports_to, create ? '' : agentNow().report_cadence,
      create ? 0 : need(S.bossOpts, id, () => call('agent_boss_options', {id})) === undefined ? 0 : 1, S.agents.map(a => [a.id, a.name, a.role])]);

    const generalErr = fieldError('sa-set-err');

    // Pause / stop / resume and delete with an inline confirmation.
    let footer;
    if (create) {
      const createBtn = h('button', {type:'button', class:'sa-btn primary', id:'sa-set-create'}, ic('plus'), tx('agents.settings.create'));
      const cancelBtn = h('button', {type:'button', class:'sa-btn ghost', text:tx('agents.settings.cancel'), onclick:closeSettings});
      createBtn.addEventListener('click', async () => {
        if (createBtn.classList.contains('is-busy')) return;
        const hex = parseAgentColor(hexIn.value) || lastGood;
        const payload = {name:nameIn.value.trim(), role:roleIn.value.trim(), avatar_color:hex, reports_to:draft.reports_to, report_cadence:draft.report_cadence};
        if (monoIn.value.trim()) payload.avatar_text = monoIn.value.trim();
        if (urlIn.value.trim()) payload.avatar_url = urlIn.value.trim();
        if (introIn.value.trim()) payload.intro = introIn.value.trim();
        if (tagsIn.value.trim()) payload.tags = tagsIn.value;
        if (modelSel.value) payload.model = modelSel.value;
        setFieldError(nameErr, nameWrap, null);setFieldError(generalErr, null, null);
        createBtn.classList.add('is-busy');createBtn.setAttribute('aria-busy', 'true');
        try {
          const made = await call('agent_create', {draft:payload, idempotency_key:createKey});
          if (S.settings?.key === createKey) S.settings = null;
          await load();
          if (made?.id) await openAgentChat(made.id, 'training');
        } catch (e) {
          if (String(e?.message ?? e) === 'name_required') {setFieldError(nameErr, nameWrap, e);nameIn.focus();}
          else if (String(e?.message ?? e) === 'invalid_tags') {setFieldError(tagsErr, tagsWrap, e);tagsIn.focus();} else setFieldError(generalErr, null, e);
        } finally {
          createBtn.classList.remove('is-busy');createBtn.removeAttribute('aria-busy');
        }
      });
      footer = h('div', {class:'sa-danger-zone'}, generalErr, h('div', {class:'sa-danger-zone__row'}, h('span', {class:'sa-grow'}), cancelBtn, createBtn));
    } else {
      const pauseBtn = h('button', {type:'button', class:'sa-btn secondary', dataset:{saKey:'set-pause'}});
      const stopBtn = h('button', {type:'button', class:'sa-btn ghost', dataset:{saKey:'set-stop'}}, ic('ban'), tx('agents.settings.stop'));
      const deleteLabel = document.createTextNode('');
      const deleteBtn = h('button', {type:'button', class:'sa-btn danger', dataset:{saKey:'set-delete'}}, ic('trash'), deleteLabel);
      const row = h('div', {class:'sa-danger-zone__row'}, pauseBtn, stopBtn, deleteBtn);
      const confirmText = h('span', {class:'sa-grow'});
      const cancelBtn = h('button', {type:'button', class:'sa-btn ghost', text:tx('agents.settings.cancel')});
      const yesBtn = h('button', {type:'button', class:'sa-btn danger is-confirm', text:tx('agents.settings.delete_yes')});
      const confirmRow = h('div', {class:'sa-danger-zone__row', hidden:true}, confirmText, cancelBtn, yesBtn);
      const moveNote = h('p', {class:'sa-move-note', hidden:true});
      const note = h('p');
      pauseBtn.addEventListener('click', async () => {
        const next = agentNow().state === 'active' ? 'paused' : 'active';
        setFieldError(generalErr, null, null);
        if (!await setStateQuiet(next, pauseBtn)) return;
        pauseBtn.focus();
      });
      stopBtn.addEventListener('click', () => setStateQuiet('stopped', stopBtn));
      async function setStateQuiet(next, button) {
        button.setAttribute('disabled', '');
        try {const updated = await call('agent_set_state', {id, state:next});merge(id, updated, {state:next});renderAll();flashSaved();return true;}
        catch (e) {setFieldError(generalErr, null, e);return false;}
        finally {button.removeAttribute('disabled');}
      }
      deleteBtn.addEventListener('click', async () => {
        setFieldError(generalErr, null, null);
        deleteBtn.setAttribute('disabled', '');
        try {
          const preview = await call('agent_delete_preview', {id});
          const moved = (preview?.reassigned || []).map(item => byId(item.id)?.name || item.name).filter(Boolean);
          confirmText.textContent = tx('agents.settings.delete_confirm', {name:agentNow().name});
          moveNote.hidden = !moved.length;
          moveNote.textContent = moved.length ? count('agents.settings.delete_moves', moved.length, {names:listJoin(moved), boss:preview?.new_boss?.name || tx('agents.you_lower')}) : '';
          row.hidden = true;confirmRow.hidden = false;cancelBtn.focus();
        } catch (e) {setFieldError(generalErr, null, e);} finally {deleteBtn.removeAttribute('disabled');}
      });
      const cancelDelete = () => {confirmRow.hidden = true;row.hidden = false;moveNote.hidden = true;deleteBtn.focus();};
      cancelBtn.addEventListener('click', cancelDelete);
      confirmRow.addEventListener('keydown', event => {if (event.key === 'Escape') {event.preventDefault();event.stopPropagation();cancelDelete();}});
      yesBtn.addEventListener('click', async () => {
        yesBtn.setAttribute('disabled', '');
        try {
          await call('agent_delete', {id});
          S.settings = null;
          S.agents = S.agents.filter(agent => agent.id !== id);
          invalidate();
          renderAll();
          $id('sa-create')?.focus();
          load();
          call('get_data').then(data => {if (data && typeof data === 'object') {applyChatData(data);window.renderSidebar?.();}}).catch(() => {});
        } catch (e) {setFieldError(generalErr, null, e);yesBtn.removeAttribute('disabled');}
      });
      footer = h('div', {class:'sa-danger-zone'}, generalErr, row, confirmRow, moveNote, note);
      footer._paint = agent => {
        const active = agent.state === 'active';
        pauseBtn.replaceChildren(ic(active ? 'pause' : 'undo'), active ? tx('agents.settings.pause') : tx('agents.reactivate'));
        stopBtn.hidden = agent.state !== 'paused';
        deleteLabel.data = tx('agents.settings.delete', {name:agent.name});
        note.textContent = count('agents.settings.delete_note', agent.follows || 0);
      };
    }

    const sync = () => {
      const agent = agentNow();
      title.textContent = create ? tx('agents.settings.create_title') : tx('agents.settings.of', {name:agent.name});
      if (profileBox) {
        profileText.data = agent.profile_version
          ? `${tx('agents.settings.profile', {v:agent.profile_version})} · ${count('agents.meta.rules', agent.rules || 0)}`
          : tx('agents.settings.profile_none');
      }
      if (!create) {
        const keep = input => document.activeElement === input;
        if (!keep(nameIn) && nameIn.value !== agent.name && !nameWrap.classList.contains('is-bad')) nameIn.value = agent.name;
        if (!keep(roleIn) && roleIn.value !== (agent.role || '') && !roleWrap.classList.contains('is-bad')) roleIn.value = agent.role || '';
        if (!keep(tagsIn) && tagsIn.value !== tagsText(agent) && !tagsWrap.classList.contains('is-bad')) tagsIn.value = tagsText(agent);
        if (!keep(urlIn) && urlIn.value !== (agent.avatar_url || '') && !urlWrap.classList.contains('is-bad')) urlIn.value = agent.avatar_url || '';
        const good = parseAgentColor(agent.avatar_color);
        if (good && good !== lastGood && pop.hidden && !keep(hexIn)) {lastGood = good;current = good;hexIn.value = good;}
        budgetUsed.textContent = tx('agents.field.used_today', {n:new Intl.NumberFormat(loc()).format(agent.budget?.used_today_tokens || 0)});
        footer._paint(agent);
      }
      preview();
      swatchMeta();
      if (bossSlot._sig !== relationSig() && !bossSlot.contains(document.activeElement) && !cadenceSlot.contains(document.activeElement)) paintRelations();
    };

    const extras = [
      field(tx('agents.field.intro'), 'sa-set-intro', introWrap, introErr),
      field(tx('agents.field.model'), 'sa-set-model', modelWrap, modelErr),
      bossSlot, cadenceSlot,
    ];
    if (!create) {
      extras.push(h('div', {class:'sa-field'}, h('span', {class:'sa-lab', text:tx('agents.field.budget')}),
        h('div', {class:'sa-budget'},
          h('div', {class:'sa-field fill'}, h('label', {class:'sa-lab', for:'sa-set-tokens', text:tx('agents.field.daily_tokens')}), dailyWrap),
          h('div', {class:'sa-field fill'}, h('label', {class:'sa-lab', for:'sa-set-cost', text:tx('agents.field.monthly_cost')}), costWrap)),
        budgetErr, budgetUsed));
      extras.push(h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:'sa-set-perm', text:tx('agents.field.permissions')}), permWrap, permErr, permNote));
    }

    // Screen 02 shows only sigla, colour, image URL, name, role and profile above the footer: the other settings stay one click away.
    const more = create ? h('div', {class:'sa-form'}, ...extras)
      : h('details', {class:'sa-more', id:'sa-set-more', open:!!S.settingsMore, ontoggle:event => {S.settingsMore = event.currentTarget.open;}},
        h('summary', {}, ic('right'), h('span', {text:tx('agents.settings.more')})),
        h('div', {class:'sa-form'}, ...extras));
    side.replaceChildren(
      h('h3', {}, title, saved, closeBtn),
      h('div', {class:'sa-form'},
        h('div', {class:'sa-avatar-edit'}, avatar,
          h('div', {class:'sa-field fill'}, h('label', {class:'sa-lab', for:'sa-set-mono'}, tx('agents.field.monogram'), monoCount), monoWrap)),
        monoErr,
        h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:'sa-set-hex', text:tx('agents.field.color')}), colorField, hexErr,
          h('div', {class:'sa-used'}, h('span', {class:'sa-lab', text:tx('agents.color.used')}), h('div', {class:'sa-swatches'}, ...swatches))),
        field(tx('agents.field.avatar_url'), 'sa-set-url', urlWrap, urlErr),
        field(tx('agents.field.name'), 'sa-set-name', nameWrap, nameErr),
        field(tx('agents.field.role'), 'sa-set-role', roleWrap, roleErr),
        h('div', {class:'sa-field'}, h('label', {class:'sa-lab', for:'sa-set-tags', text:tx('agents.field.tags')}), tagsWrap, tagsErr,
          h('p', {class:'sa-note-s', id:'sa-set-tags-note', text:tx('agents.field.tags_note')})),
        profileBox),
      more,
      footer);
    paintRelations();
    side._sync = sync;
    sync();
    paintPerm();
  }

  // Cards show agent names and avatars: repaint them when the agents change.
  function refreshCards() {
    if (typeof agentCards === 'undefined') return;
    document.querySelectorAll('#messages .sa-card').forEach(node => {
      if (node._cardEvent) agentCards.render(node._cardEvent, node);
    });
  }

  function renderAll() {
    renderSidebarSection();
    renderPage();
    if (!S.page) {
      afterRender();
      // Outside renderMessages the chat keeps following the bottom when the typing row appears or leaves.
      if (S.typingMoved && typeof chatScroll === 'object') chatScroll.sync();
    }
    S.typingMoved = false;
    refreshCards();
    window.saTasks?.render();
  }

  function refresh() {
    invalidate();
    return load();
  }

  // The tabbed panel (grill-panel.js) asks for the agents page: «Nuovo agente», «Vedi tutti», «Modifica tutto».
  window.addEventListener('aurachat:agents-open', event => {
    const {view, id} = event.detail || {};
    if (view === 'new') {openCreate();return;}
    openPage(['org', 'clients'].includes(view) ? view : view === 'edit' && S.page === 'clients' ? 'list' : S.page || 'list');
    if (view === 'edit' && id && byId(id)) {S.settings = {id};renderPage();}
  });
  window.addEventListener('aurachat:agent-chat', event => {
    const cid = event.detail?.conversation_id;
    if (cid) openConversationById(cid).catch(error => notify(errMsg(error)));
  });

  mount();
  window.saAgents = {
    renderSidebar, afterRender, beforeRender, sessionScope, sessionStart, renderRange, closePage, openPage, openAgentChat, openCreate, refresh, placeholder, acknowledgeRead,
    // Followed project chats stay in their project and in Recenti; the agent's own chats live in its section.
    isAgentChat:conv => !!conv && (conv.type === 'training' || conv.type === 'team_management' || !!conv.agent_id && (conv.origin === 'agent' || !followed(conv))),
    // Shared helpers for agent-cards.js.
    ui:{
      h, ic, tx, count, call, errMsg, byId, isPaused, listJoin, loc, hm, shortTime, longDay, openAgentChat, openConversationById, line,
      reportNote, noteKind, clampedText, picker, withFocus,
      packageById:id => need(S.misc, `package:${id}`, () => call('agent_package_get', {package_id:id})),
      refreshPackage:id => {S.misc.delete(`package:${id}`);queueRender();},
      // `@` mentions (mentions.js): the roster the sidebar already shows, deleted agents excluded by agents_list.
      list:() => S.agents.slice().sort(byPosition),
      activeConversationId:() => app()?.activeConversationId ?? null,
      projectName:id => app()?.data?.projects?.find(project => project.id === id)?.name || '',
    },
  };
})();
