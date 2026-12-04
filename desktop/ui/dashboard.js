// Daily totals come only from the request-time ledger, never conversation.usage.
(() => {
  const {h, picker} = window.saAgents.ui;
  const $ = id => document.getElementById(id);
  const tx = (key, values = {}) => Object.entries(values).reduce((s, [k, v]) => s.replaceAll(`{${k}}`, v), t(`dashboard.${key}`));
  const S = {open:false, owner:null, epoch:0, loading:false, data:null, error:false, ledgerError:false, days:7, project:'', agent:'', timer:0, dirty:false, signature:'', filtersSignature:''};
  const number = n => new Intl.NumberFormat(document.documentElement.lang).format(n);
  const date = day => new Intl.DateTimeFormat(document.documentElement.lang, {day:'numeric',month:'short'}).format(new Date(`${day}T12:00:00`));
  const money = n => n == null ? tx('unknown') : formatUsd(n);
  const key = day => `${day.getFullYear()}-${String(day.getMonth()+1).padStart(2,'0')}-${String(day.getDate()).padStart(2,'0')}`;
  const matches = row => (!S.project || row.project_id === S.project) && (!S.agent || row.agent_id === S.agent);

  function bins(data, days, project = '', agent = '') {
    const today = new Date(`${data.today}T12:00:00`);
    return Array.from({length:days}, (_, i) => {
      const day = new Date(today);day.setDate(day.getDate() - days + i + 1);
      const id = key(day), observed = !!data.started_on && id >= data.started_on;
      const rows = data.rows.filter(r => r.day === id && (!project || r.project_id === project) && (!agent || r.agent_id === agent));
      const sum = field => rows.reduce((n, r) => n + r[field], 0);
      const known = rows.filter(r => r.cost_usd != null);
      return {day:id, observed, tokens:sum('tokens'), requests:sum('requests'), unpriced_tokens:sum('unpriced_tokens'),
        unpriced_requests:sum('unpriced_requests'), cost:known.length ? known.reduce((n,r) => n+r.cost_usd,0) : rows.length ? null : observed ? 0 : null};
    });
  }

  function close() {
    S.open = false;clearTimeout(S.timer);S.epoch++;S.loading = false;
    $('dashboard-filters').querySelector('[aria-expanded="true"]')?.blur();
    $('view-dashboard').hidden = true;$('btn-dashboard').removeAttribute('aria-current');
    if ($('view-onboarding').hidden) $('view-chat').hidden = false;
    if (typeof renderBrowser === 'function') renderBrowser();
  }

  function reset() {
    close();S.owner = null;S.data = null;S.project = '';S.agent = '';S.error = false;S.ledgerError = false;
    S.signature='';S.filtersSignature='';S.expanded=null;S.dirty=false;
    $('dashboard-filters').replaceChildren();
    $('dashboard-body').replaceChildren();$('dashboard-status').textContent = '';
  }

  function open() {
    const owner = state.config.firebase_auth_set && state.config.firebase_email;
    if (!owner) return;
    if (S.owner !== owner) {reset();S.owner = owner;}
    if (state.activeConversationId != null) clearChat(false);
    else saveChatDraft();
    window.saAgents.closePage();
    S.open = true;
    $('view-chat').hidden = true;$('view-dashboard').hidden = false;
    $('sidebar').hidden = false;$('sidebar-collapse').disabled = false;
    $('btn-dashboard').setAttribute('aria-current', 'page');
    reportViewingChat(null);
    if (typeof renderBrowser === 'function') renderBrowser();
    renderActivity();
    rememberNavigation(null, 'dashboard');
    refresh();$('dashboard-title').focus({preventScroll:true});
  }

  async function refresh() {
    if (!S.open || S.loading) return;
    clearTimeout(S.timer);S.dirty=false;
    const epoch = ++S.epoch, owner = S.owner;
    S.loading = true;renderStatus();
    try {
      const [usage, agents, tasks] = await Promise.all(['dashboard_usage','agents_list','agent_tasks_list'].map(cmd => invoke(cmd)));
      if (epoch !== S.epoch || owner !== state.config.firebase_email || !S.open) return;
      const tree = state.data;
      if (!usage || !Array.isArray(usage.rows) || !Array.isArray(usage.running_chats) || !Array.isArray(agents) || !Array.isArray(tasks) || !Array.isArray(tree?.projects)) throw new Error('invalid_dashboard_response');
      const summary = ({id,title,agent_id}, project_id) => ({id,title,agent_id,project_id});
      const chats = [...(tree.conversations || []).map(c => summary(c,'')),
        ...tree.projects.flatMap(p => p.conversations.map(c => summary(c,p.id)))];
      S.data = {usage,agents,tasks,tree:{projects:tree.projects.map(({id,name}) => ({id,name}))},chats,at:new Date()};S.error = false;
      render();
    } catch (error) {
      if (epoch === S.epoch) {S.error = true;console.error('Dashboard refresh failed', error);}
    } finally {
      if (epoch === S.epoch) {S.loading = false;renderStatus();clearTimeout(S.timer);S.timer = setTimeout(refresh,S.dirty ? 250 : 15000);}
    }
  }

  function renderStatus() {
    $('dashboard-refresh').disabled = S.loading;
    $('dashboard-status').textContent = S.error ? tx('load_failed') : S.loading ? tx('loading') :
      S.data ? tx('updated', {time:S.data.at.toLocaleTimeString(document.documentElement.lang,{hour:'2-digit',minute:'2-digit'})}) : '';
    $('dashboard-status').setAttribute('role', S.error ? 'alert' : 'status');
    $('dashboard-ledger-error').hidden = !S.ledgerError;
    $('dashboard-body').setAttribute('aria-busy', String(S.loading));
  }

  function select(id, label, options, value, change) {
    const native = h('select', {id, 'aria-labelledby':`${id}-label`, onchange:event => change(event.target.value)},
      options.map(([v,text]) => h('option', {value:v, text, selected:v === value})));
    const control = picker(native);
    // Keep the longest option's intrinsic width without exposing a native dropdown.
    native.inert = true;native.hidden = false;
    control.querySelector(':scope > .ui-icon').replaceWith(icon('chevron'));
    control.querySelector('[role="listbox"]').setAttribute('aria-labelledby', `${id}-label`);
    return h('div', {class:'dashboard-filter'}, h('label', {id:`${id}-label`, for:id, text:label}), control);
  }

  function renderFilters() {
    const {usage, tree, agents} = S.data;
    const projects = new Map(tree.projects.map(p => [p.id,p.name]));
    const roster = new Map(agents.map(a => [a.id,a.name]));
    usage.rows.forEach(row => {
      if (row.project_id && !projects.has(row.project_id)) projects.set(row.project_id,tx('deleted_project'));
      if (row.agent_id && !roster.has(row.agent_id)) roster.set(row.agent_id,tx('deleted_agent'));
    });
    const signature = JSON.stringify([[...projects],[...roster]]);
    if (signature === S.filtersSignature) return;
    const filters = $('dashboard-filters'), menu = filters.querySelector(':popover-open');
    if (menu) {
      // The visible list and its option indexes stay together until the picker closes.
      menu.ontoggle = event => {if (event.newState === 'closed') {menu.ontoggle = null;render();}};
      return;
    }
    S.filtersSignature = signature;
    if (!projects.has(S.project)) S.project = '';
    if (!roster.has(S.agent)) S.agent = '';
    const focused = filters.contains(document.activeElement) && document.activeElement.id;
    const set = (field, value) => {S[field] = value;render();};
    filters.replaceChildren(
      select('dashboard-days',tx('period'),[7,30,90].map(n => [String(n),tx('days',{n})]),String(S.days),v => set('days',Number(v))),
      select('dashboard-project',tx('project'),[['',tx('all_projects')],...projects],S.project,v => set('project',v)),
      select('dashboard-agent',tx('agent'),[['',tx('all_agents')],...roster],S.agent,v => set('agent',v)));
    if (focused) $(focused)?.focus({preventScroll:true});
  }

  function list(kind, rows, title, subtitle, action) {
    const expanded = S.expanded === kind;
    return h('section', {class:'dashboard-list', 'aria-labelledby':`dashboard-${kind}-title`},
      h('header', {}, h('h2', {id:`dashboard-${kind}-title`,text:tx(kind)}), h('span', {class:'dashboard-count',text:number(rows.length)})),
      h('div', {class:'dashboard-list__rows'}, ...(rows.length ? rows.slice(0,expanded ? rows.length : 3).map(row =>
        h('button', {type:'button',class:'dashboard-row',dataset:{dashboardKey:`${kind}-${row.id}`},onclick:() => action(row)},
          kind === 'agents' ? agentAvatar(row,{size:'md'}) : null, h('span', {class:'dashboard-row__text'},
          h('strong', {text:title(row)}), h('small', {text:subtitle(row)})), icon('chevron'))) :
        [h('p', {class:'dashboard-empty',text:tx(`empty_${kind}`)})])),
      rows.length > 3 ? h('button', {type:'button',class:'dashboard-more',dataset:{dashboardKey:`${kind}-more`},text:tx(expanded ? 'less' : 'all',{n:rows.length}),
        onclick:() => {S.expanded = expanded ? null : kind;render();}}) : null);
  }

  function chart(kind, values) {
    const isCost = kind === 'cost';
    const amount = b => b.observed ? isCost ? b.cost : b.tokens : null;
    const sum = values.reduce((n,b) => n+(amount(b) || 0),0);
    const unavailable = isCost && values.some(b => b.unpriced_requests);
    const entirelyUnknown = isCost && values.some(b => b.requests) && !values.some(b => b.requests && b.cost != null);
    const format = value => isCost ? money(value) : number(value);
    const label = b => `${date(b.day)}: ${!b.observed ? tx('not_recorded') : format(amount(b))}${isCost && b.unpriced_requests ? ` · ${tx('unpriced',{n:number(b.unpriced_tokens)})}` : ''}`;
    const max = Math.max(0,...values.map(b => amount(b) || 0));
    const step = max ? Math.max(isCost ? 0 : 1,Math.pow(10,Math.floor(Math.log10(max)))/2) : 1;
    let top = max ? (Math.floor(max / step)+1) * step : 0;
    if (!isCost) top=Math.ceil(top/2)*2;
    const axis = h('div', {class:'dashboard-y', 'aria-hidden':'true'},
      ...[1,.5,0].map(part => h('span', {text:top ? format(top*part) : part === 0 ? format(0) : ''})));
    const detail = h('p', {class:'dashboard-chart__detail',role:'status',text:tx('inspect')});
    const bars = h('div', {class:'dashboard-bars',role:'group','aria-label':tx(kind)});
    values.forEach((b,i) => {
      const n = amount(b);
      const bar = h('button', {type:'button',class:`dashboard-bar${n == null ? ' is-missing' : ''}`,dataset:{dashboardKey:`${kind}-${b.day}`},title:label(b),'aria-label':label(b),
        tabindex:i === values.length-1 ? '0' : '-1', onfocus:() => {detail.textContent=label(b);},
        onpointerenter:() => {detail.textContent=label(b);},
        onkeydown:event => {
          let next = i + (event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0);
          if (event.key === 'Home') next=0;else if (event.key === 'End') next=values.length-1;
          else if (!['ArrowRight','ArrowLeft'].includes(event.key)) return;
          event.preventDefault();next=Math.max(0,Math.min(values.length-1,next));
          bars.querySelectorAll('button').forEach((el,j) => {el.tabIndex=j===next ? 0 : -1;});bars.children[next].focus();
        }},h('span', {class:'dashboard-bar__fill',style:{height:`${top && n ? n/top*100 : 0}%`}}));
      bars.append(bar);
    });
    const labels = h('div', {class:'dashboard-x','aria-hidden':'true'}, ...values.filter((_,i) =>
      i === 0 || i === Math.floor((values.length-1)/2) || i === values.length-1).map(b => h('span',{text:date(b.day)})));
    return h('section', {class:'dashboard-chart','aria-labelledby':`dashboard-${kind}-title`},
      h('header',{},h('h2',{id:`dashboard-${kind}-title`,text:tx(kind)}),
        h('span',{class:'dashboard-total',text:entirelyUnknown ? tx('unknown') : format(sum)})),
      h('p',{class:'dashboard-chart__note',text:isCost ? tx(unavailable ? 'partial_cost' : 'estimated_cost') : tx('token_note')}),
      h('div',{class:'dashboard-plot'},axis,bars),labels,detail);
  }

  function render() {
    if (!S.open || !S.data) return;
    renderFilters();
    const {usage,agents,tasks,chats,tree} = S.data;
    const projectName = id => tree.projects.find(p => p.id === id)?.name || tx('no_project');
    const activeChats = chats.filter(c => usage.running_chats.includes(c.id) && matches({...c,agent_id:c.agent_id || ''}));
    const activeTasks = tasks.filter(task => task.stage === 'active' && [task,...(task.children || [])].some(matches));
    const activeAgents = agents.filter(a => a.state === 'active' && ['working','typing','waiting'].includes(a.activity?.kind)
      && (!S.agent || a.id === S.agent) && (!S.project || chats.some(c => c.id === a.activity?.conversation_id && c.project_id === S.project)
        || tasks.some(task => task.project_id === S.project && [task,...(task.children || [])].some(member => member.agent_id === a.id && member.stage === 'active'))));
    const values = bins(usage,S.days,S.project,S.agent);
    const body = $('dashboard-body');
    const signature = JSON.stringify([activeChats,activeTasks.map(({id,title,project_id,agent_id})=>[id,title,project_id,agent_id]),
      activeAgents.map(a=>[a.id,a.name,a.role,a.avatar_text,a.avatar_color,a.avatar_url,agentPresence(a.activity)]),
      values,usage.started_on,tree.projects.map(p=>[p.id,p.name]),agents.map(a=>[a.id,a.name]),S.expanded]);
    if (signature === S.signature) {renderStatus();return;}
    S.signature = signature;
    const focused = body.contains(document.activeElement) ? document.activeElement.dataset.dashboardKey : null;
    const tableOpen = body.querySelector('details')?.open;
    const tableScroll = body.querySelector('.dashboard-table__scroll')?.scrollTop || 0;
    body.replaceChildren(h('div',{class:'dashboard-live'},
      list('tasks',activeTasks,row => row.title,row => `${agents.find(a=>a.id===row.agent_id)?.name || tx('deleted_agent')} · ${projectName(row.project_id)}`,
        row => {window.saTasks.open();window.saTasks.openTask(row.id);}),
      list('agents',activeAgents,row => row.name,row => row.role || tx('working'),row => window.saAgents.openAgentChat(row.id)),
      list('chats',activeChats,row => row.title || t('sidebar.new_chat'),row => projectName(row.project_id),
        row => window.saAgents.ui.openConversationById(row.id).catch(error => showError(localizeError(error))))),
      h('section',{class:'dashboard-usage','aria-labelledby':'dashboard-usage-title'},
        h('h2',{id:'dashboard-usage-title',text:tx('usage')}),
        h('p',{class:'dashboard-retention',text:tx('retention',{date:usage.started_on ? date(usage.started_on) : tx('unknown')})}),
        h('div',{class:'dashboard-charts'},chart('tokens',values),chart('cost',values)),
        h('details',{class:'dashboard-table',open:tableOpen},h('summary',{dataset:{dashboardKey:'daily-data'}},
          h('span',{text:tx('daily_data')}),icon('chevron')),
          h('div',{class:'dashboard-table__scroll'},h('table',{},
            h('thead',{},h('tr',{},...['date','tokens','cost','unpriced_tokens'].map(k => h('th',{scope:'col',text:tx(k)})))),
            h('tbody',{},...values.map(b => h('tr',{},h('th',{scope:'row',text:date(b.day)}),
              h('td',{text:b.observed ? number(b.tokens) : tx('not_recorded')}),
              h('td',{text:b.observed ? money(b.cost) : tx('not_recorded')}),
              h('td',{text:b.observed ? number(b.unpriced_tokens) : tx('not_recorded')})))))))));
    body.querySelector('.dashboard-table__scroll').scrollTop = tableScroll;
    const restore = focused && body.querySelector(`[data-dashboard-key="${CSS.escape(focused)}"]`);
    if (restore) {
      if (restore.classList.contains('dashboard-bar')) restore.parentElement.querySelectorAll('button').forEach(el=>{el.tabIndex=el===restore?0:-1;});
      restore.focus({preventScroll:true});
    }
    renderStatus();
  }

  async function setup() {
    $('btn-dashboard').onclick = open;
    $('dashboard-refresh').onclick = refresh;
    for (const name of ['usage-changed','agents-changed','agent-tasks-changed','companion-started','companion-updated','data-changed','chat-progress']) {
      await appWindow.listen(name, ({payload}) => {
        if (!S.open) return;
        if (name === 'chat-progress' && payload?.kind !== '__usage') return;
        if (S.loading) {S.dirty=true;return;}
        clearTimeout(S.timer);S.timer=setTimeout(refresh,250);
      });
    }
    await appWindow.listen('usage-ledger-error', ({payload}) => {
      if (payload?.email !== state.config.firebase_email) return;
      S.ledgerError = true;renderStatus();showError(tx('ledger_failed'));
    });
  }
  window.dashboard = {open,close,reset,setup,bins,refresh};
})();
