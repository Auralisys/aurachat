// Activities are persisted objectives, not estimates derived from an agent's shared chat state.
(() => {
  const ui = window.saAgents.ui;
  const {h, ic, tx, call, errMsg, byId, picker, withFocus} = ui;
  const stages = ['todo', 'active', 'review', 'done'];
  const glyphs = {todo:'clock', active:'panel', review:'shield', done:'ok'};
  const $ = id => document.getElementById(id);
  const S = {owner:undefined, epoch:0, seq:0, detailSeq:0, loaded:false, loading:false, error:'', tasks:[],
    open:false, scope:'all', query:'', project:'', agent:'', view:'board', id:null, detail:null, detailError:'',
    tab:'goal', feedback:false, feedbackRevision:null, busy:false, reviewError:'', drafts:new Map(), timer:0, listening:false};
  const name = id => byId(id)?.name || tx('tasks.deleted_agent');
  const members = task => [task, ...(task.children || []).filter(child => child.review !== 'superseded')];
  const performer = task => members(task).find(member => member.id === task.performer_id) || task;
  const avatar = task => agentAvatar({...byId(task.agent_id), id:task.agent_id,
    name:name(task.agent_id), activity:task.activity || {kind:'idle'}}, {size:'md'});
  const stageName = task => tx(`tasks.stage.${task.stage}`);
  const progress = task => {
    const items = task.plan || [];
    return {total:items.length, done:items.filter(item => item.status === 'done').length};
  };
  function current(task) {
    if (task.review === 'superseded') return tx('tasks.previous_attempt');
    if (task.state === 'failed' || task.state === 'cancelled') return tx(`tasks.${task.state}`);
    if (task.stage === 'done' || task.stage === 'review') return tx(`tasks.${task.stage === 'done' ? 'accepted' : 'delivered'}`);
    if (task.activity?.kind === 'paused') return tx('tasks.paused');
    if (task.activity?.reason) return tx(`tasks.wait.${task.activity.reason}`);
    if (task.activity?.kind === 'working') {
      if (task.activity.tool) return progressLabel({kind:'tool', action:task.activity.tool});
      return task.plan?.find(item => item.status === 'in_progress')?.title || tx('tasks.working');
    }
    return tx('tasks.queued');
  }
  function status(task) {
    return h('span', {class:`at-status at-status--${task.needs_input ? 'attention' : task.stage}`},
      ic(task.needs_input ? 'alert' : glyphs[task.stage]), stageName(task));
  }
  const button = (id, label, action, cls = 'secondary') => h('button', {id:id || null, type:'button', class:`sa-btn ${cls}`,
    dataset:{saKey:id || label}, 'data-i18n':label, text:tx(label), onclick:action});
  function prose(text) {
    const el = h('div', {class:'at-prose msg__content'});
    renderMarkdown(el, text || '');
    return el;
  }
  function agentLine(task) {
    return h('div', {class:`at-worker${task.needs_input ? ' needs-input' : ''}`}, avatar(task),
      h('div', {class:'at-worker__text'}, h('strong', {text:name(task.agent_id)}), h('span', {text:current(task)})));
  }

  function mount() {
    const request = h('select', {id:'at-new', dataset:{i18nAriaLabel:'tasks.new', i18nTitle:'tasks.new'},
      onchange:event => requestTask(event.target.value)});
    const requestPicker = picker(request, id => byId(id) ? agentAvatar(byId(id), {size:'xs', presence:false}) : null, 'plus');
    const rows = ['all', 'review', 'attention'].map(scope => h('button', {type:'button', class:'at-nav', dataset:{taskScope:scope},
      onclick:() => open(scope)}, ic(scope === 'all' ? 'panel' : scope === 'review' ? 'shield' : 'alert'),
      h('span', {'data-i18n':`tasks.scope.${scope}`}), h('span', {class:'at-nav__count', 'aria-hidden':'true'})));
    $('sa-sidebar').before(h('details', {id:'at-sidebar', class:'sidebar-section sa-section', open:true},
      h('summary', {class:'sidebar__section-head', 'aria-labelledby':'at-sidebar-label'}, h('span', {class:'section-label'},
        h('span', {id:'at-sidebar-label', 'data-i18n':'tasks.title'}), ic('down')),
        h('span', {class:'section-actions'},
          h('button', {id:'at-all', type:'button', class:'sa-link-btn', 'aria-pressed':'false',
            'data-i18n':'tasks.all', 'data-i18n-aria-label':'tasks.scope.all', onclick:() => {clearFilters();open();}}),
          requestPicker)), ...rows));
    const project = h('select', {id:'at-project', 'aria-label':tx('tasks.filter.project'), onchange:event => {S.project = event.target.value;render();}});
    const agent = h('select', {id:'at-agent', 'aria-label':tx('tasks.filter.agent'), onchange:event => {S.agent = event.target.value;render();}});
    const projectPicker = picker(project);
    const agentPicker = picker(agent, id => id && byId(id) ? agentAvatar(byId(id), {size:'xs', presence:false}) : null);
    projectPicker.classList.add('at-filter');agentPicker.classList.add('at-filter');
    document.querySelector('main.main').append(h('section', {id:'view-agent-tasks', class:'view at-page', hidden:true, 'aria-labelledby':'at-title'},
      h('header', {class:'at-heading'}, h('div', {}, h('h1', {id:'at-title', tabindex:'-1', 'data-i18n':'tasks.title'}),
        h('p', {id:'at-summary', role:'status'})), button('at-refresh', 'tasks.refresh', refresh, 'ghost')),
      h('div', {class:'at-toolbar'},
        h('label', {class:'sa-input sa-search at-search'}, ic('search'), h('input', {id:'at-search', type:'search', autocomplete:'off',
          'data-i18n-placeholder':'tasks.search', 'data-i18n-aria-label':'tasks.search',
          oninput:event => {S.query = event.target.value;render();},
          onkeydown:event => {if (event.key === 'Escape') {event.target.value = '';S.query = '';render();}}})),
        projectPicker, agentPicker, button('at-clear', 'tasks.clear_filters', clearFilters, 'ghost'),
        h('div', {class:'at-views', role:'group', 'data-i18n-aria-label':'tasks.view'},
          ...['board', 'list'].map(view => h('button', {id:`at-view-${view}`, type:'button', 'aria-pressed':String(view === S.view),
            onclick:() => {S.view = view;render();}}, ic(view === 'board' ? 'panel' : 'list'), h('span', {'data-i18n':`tasks.view.${view}`}))))),
      h('div', {id:'at-notice', class:'at-notice', hidden:true}),
      h('div', {id:'at-scroll', class:'at-scroll'},
        h('div', {id:'at-board', class:'at-board'}, ...stages.map(stage => h('section', {class:'at-column', dataset:{stage}, 'aria-labelledby':`at-heading-${stage}`},
          h('header', {}, h('h2', {id:`at-heading-${stage}`, 'data-i18n':`tasks.stage.${stage}`}), h('span', {id:`at-count-${stage}`, class:'at-count'})),
          h('div', {id:`at-lane-${stage}`, class:'at-lane'}), h('p', {class:'at-column__empty', 'data-i18n':`tasks.empty.${stage}`})))),
        h('div', {id:'at-list', class:'at-list', hidden:true, 'aria-label':tx('tasks.view.list')}))));
    document.body.append(h('dialog', {id:'at-detail', class:'at-drawer', 'aria-labelledby':'at-detail-title',
      onclose:() => {if (!$('at-detail').open) {S.id = null;S.detailSeq++;render();}},
      onclick:event => {if (event.target === $('at-detail') && event.clientX < $('at-detail').getBoundingClientRect().left) $('at-detail').close();}},
      h('header', {class:'at-detail-head'}, h('div', {id:'at-detail-status'}),
        h('button', {type:'button', class:'sa-icon-btn', id:'at-detail-close', 'data-i18n-aria-label':'tasks.close', onclick:() => $('at-detail').close()}, ic('x'))),
      h('div', {class:'at-detail-heading'}, h('h2', {id:'at-detail-title'}), h('div', {id:'at-detail-worker'})),
      h('div', {class:'at-tabs', role:'tablist', 'data-i18n-aria-label':'tasks.detail_tabs'},
        ...['goal', 'history', 'source'].map(tab => h('button', {type:'button', id:`at-tab-${tab}`, role:'tab', 'aria-controls':`at-pane-${tab}`,
          'data-i18n':`tasks.tab.${tab}`, onclick:() => setTab(tab), onkeydown:tabKeys}))),
      h('div', {id:'at-detail-notice', class:'at-notice', hidden:true}),
      h('div', {id:'at-detail-scroll', class:'at-detail-scroll'},
        ...['goal', 'history', 'source'].map(tab => h('section', {id:`at-pane-${tab}`, role:'tabpanel', 'aria-labelledby':`at-tab-${tab}`, tabindex:'0'}))),
      h('footer', {class:'at-detail-footer'},
        h('p', {id:'at-review-error', class:'at-review-error', role:'alert', hidden:true}),
        button('at-reread', 'tasks.reread', async () => {
          const id = S.id, epoch = S.epoch;
          await loadDetail();
          if (id === S.id && epoch === S.epoch && !S.detailError) {S.feedbackRevision = S.detail?.revision;S.reviewError = '';paintDetail();}
        }, 'ghost'),
        h('form', {id:'at-feedback-form', hidden:true, onsubmit:event => {event.preventDefault();review('changes');}},
          h('label', {for:'at-feedback', 'data-i18n':'tasks.feedback_label'}),
          h('textarea', {id:'at-feedback', rows:3, maxlength:8000, required:true, 'data-i18n-placeholder':'tasks.feedback_placeholder',
            oninput:event => {if (S.id) S.drafts.set(S.id, event.target.value);}}),
          h('div', {class:'at-actions'}, h('button', {type:'submit', id:'at-send-feedback', class:'sa-btn primary', 'data-i18n':'tasks.send_feedback'}),
            button('at-cancel-feedback', 'tasks.cancel', () => {S.feedback = false;paintDetail();}, 'ghost'))),
        h('div', {id:'at-review-actions', class:'at-actions'},
          button('at-accept', 'tasks.accept', () => review('accept'), 'primary'),
          button('at-changes', 'tasks.changes', () => {S.feedback = true;S.feedbackRevision = S.detail.revision;paintDetail();$('at-feedback').focus();}),
          button('at-open-chat', 'tasks.open_chat', () => openChat(performer(S.detail).conversation_id), 'ghost')))));
  }

  function sync() {
    const config = state.config || {};
    const owner = config.firebase_auth_set ? config.firebase_email || 'signed-in' : '';
    if (owner !== S.owner) {
      $('at-new').blur();$('at-new-native').disabled = false;
      close();
      S.owner = owner;S.epoch++;S.seq++;S.detailSeq++;S.tasks = [];S.loaded = false;S.loading = false;S.error = '';S.busy = false;
      S.drafts.clear();S.detail = null;S.query = '';S.project = '';S.agent = '';S.scope = 'all';
      $('at-search').value = '';
    }
    $('at-sidebar').hidden = !owner;
    if (!owner) return;
    if (!S.listening) {
      S.listening = true;
      const win = window.__TAURI__.window.getCurrentWindow();
      Promise.all(['agent-tasks-changed', 'agents-changed', 'companion-updated'].map(event => win.listen(event, scheduleRefresh)))
        .catch(error => {S.error = errMsg(error);render();});
    }
    if (!S.loaded && !S.loading && !S.error) refresh();
    render();
  }
  function scheduleRefresh() {
    clearTimeout(S.timer);
    S.timer = setTimeout(refresh, 80);
  }
  async function refresh() {
    if (!S.owner) return;
    const seq = ++S.seq, epoch = S.epoch;
    S.loading = true;render();
    try {
      const tasks = await call('agent_tasks_list');
      if (epoch !== S.epoch || seq !== S.seq) return;
      if (!Array.isArray(tasks)) throw 'invalid_task_response';
      S.tasks = tasks;S.loaded = true;S.error = '';
      if (S.id) loadDetail();
    } catch (error) {if (epoch === S.epoch && seq === S.seq) S.error = errMsg(error);}
    finally {if (epoch === S.epoch && seq === S.seq) {S.loading = false;render();}}
  }
  function open(scope = 'all') {
    if (!S.owner) sync();
    if (!S.owner) return;
    if (!S.open) window.saAgents.closePage();
    S.open = true;S.scope = scope;
    if (typeof closeTreeMenu === 'function') closeTreeMenu();
    $('view-chat').hidden = true;$('view-agent-tasks').hidden = false;
    window.saAgents.renderSidebar();
    if (typeof renderActivity === 'function') renderActivity();
    render();refresh();
    $('at-title').focus({preventScroll:true});
  }
  function close() {
    if ($('at-detail')?.open) {S.id = null;S.detailSeq++;$('at-detail').close();}
    if (!S.open) return;
    S.open = false;
    $('view-agent-tasks').hidden = true;
    if ($('view-onboarding')?.hidden) $('view-chat').hidden = false;
    render();
  }
  function clearFilters() {
    S.query = '';S.project = '';S.agent = '';S.scope = 'all';$('at-search').value = '';render();
  }
  function requestOptions() {
    const select = $('at-new-native');
    if ($('at-new').getAttribute('aria-expanded') === 'true') return;
    const agents = ui.list(), sig = JSON.stringify([agents.map(a => [a.id, a.name, a.role, a.state]), ui.loc()]);
    if (select._sig === sig) return;
    select._sig = sig;
    select.replaceChildren(h('option', {value:'', disabled:true, text:tx(agents.length ? 'tasks.choose_agent' : 'tasks.no_agents')}),
      ...agents.map(agent => h('option', {value:agent.id, disabled:agent.state !== 'active',
        text:[agent.name, agent.state === 'active' ? agent.role : tx(`agents.status.${agent.state}`)].filter(Boolean).join(' · ')})),
      ...(!agents.length ? [h('option', {value:'__new_agent__', text:tx('agents.hire')})] : []));
    select.value = '';
  }
  async function requestTask(id) {
    const select = $('at-new-native'), epoch = S.epoch;
    select.value = '';
    if (id === '__new_agent__') {window.saAgents.openCreate();return;}
    select.disabled = true;
    try {
      const cid = await call('agent_open_chat', {id, kind:'direct'});
      if (epoch !== S.epoch) return;
      if (!cid) throw 'task_chat_unavailable';
      await ui.openConversationById(cid);
      if (epoch === S.epoch) {
        if (browserIsOpen() && !$('composer-input').getClientRects().length) closeBrowser();
        $('composer-input').focus({preventScroll:true});
      }
    } catch (error) {if (epoch === S.epoch) showError(errMsg(error));}
    finally {if (epoch === S.epoch) select.disabled = false;}
  }
  function options(id, values, value) {
    const select = $(`${id}-native`);
    $(id).setAttribute('aria-label', tx(`tasks.filter.${id === 'at-agent' ? 'agent' : 'project'}`));
    if ($(id).getAttribute('aria-expanded') === 'true') return;
    const sig = JSON.stringify(values);
    if (select._sig !== sig) {select._sig = sig;select.replaceChildren(...values.map(([value, label]) => h('option', {value, text:label})));}
    select.value = value;
  }
  function filters() {
    const projects = new Map();
    for (const task of S.tasks) for (const member of members(task)) if (member.project_id) projects.set(member.project_id, member.project_name || ui.projectName(member.project_id) || tx('tasks.deleted_project'));
    const ordered = [...projects].sort((a, b) => a[1].localeCompare(b[1]));
    options('at-project', [['', tx('tasks.all_projects')], ...ordered], S.project);
    const ids = new Set(S.tasks.flatMap(task => members(task).map(member => member.agent_id)));
    options('at-agent', [['', tx('tasks.all_agents')], ...[...ids].map(id => [id, name(id)]).sort((a, b) => a[1].localeCompare(b[1]))], S.agent);
    $('at-clear').hidden = !(S.query || S.project || S.agent || S.scope !== 'all');
  }
  function visible() {
    const query = S.query.trim().toLocaleLowerCase();
    return S.tasks.filter(task => {
      const family = members(task);
      return (S.scope === 'all' || S.scope === 'review' && task.stage === 'review' || S.scope === 'attention' && task.needs_input) &&
        (!S.project || family.some(member => member.project_id === S.project)) &&
        (!S.agent || family.some(member => member.agent_id === S.agent)) &&
        (!query || family.some(member => [member.title, member.project_name, name(member.agent_id)].join(' ').toLocaleLowerCase().includes(query)));
    });
  }
  function card(task, existing) {
    const node = existing || h('button', {type:'button', class:'at-card', dataset:{taskId:task.id}, onclick:() => openTask(task.id)});
    const worker = performer(task), p = progress(task);
    const sig = JSON.stringify([task, members(task).map(member => byId(member.agent_id)), S.id, ui.loc()]);
    if (node._sig === sig) return node;
    node._sig = sig;
    node.classList.toggle('is-selected', S.id === task.id);
    node.setAttribute('aria-label', `${task.title}, ${stageName(task)}, ${name(worker.agent_id)}, ${current(worker)}`);
    node.replaceChildren(
      h('span', {class:'at-card__meta'}, h('span', {text:task.project_name || tx('tasks.no_project')}), status(task)),
      h('strong', {class:'at-card__title', text:task.title}),
      agentLine(worker),
      h('span', {class:'at-card__foot'},
        h('span', {text:p.total ? tx('tasks.progress', p) : tx('tasks.no_plan')}),
        h('time', {datetime:new Date(task.updated_at).toISOString(), text:ui.shortTime(task.updated_at)})),
      p.total ? h('progress', {max:p.total, value:p.done, 'aria-label':tx('tasks.progress', p)}) : '');
    return node;
  }
  function cards(container, tasks) {
    const scroll = $('at-scroll').scrollTop;
    const existing = new Map([...container.children].filter(el => el.dataset.taskId).map(el => [el.dataset.taskId, el]));
    tasks.forEach((task, index) => {
      const node = card(task, existing.get(task.id));existing.delete(task.id);
      if (container.children[index] !== node) container.insertBefore(node, container.children[index] || null);
    });
    existing.forEach(node => node.remove());
    container.querySelectorAll('.at-list-empty').forEach(node => node.remove());
    if (!tasks.length && container.id === 'at-list') container.append(h('p', {class:'at-list-empty', text:tx('tasks.no_matches')}));
    $('at-scroll').scrollTop = scroll;
  }
  function render() {
    if (!$('at-sidebar')) return;
    requestOptions();
    $('at-all').setAttribute('aria-pressed', String(S.open && S.scope === 'all'));
    const counts = {all:S.tasks.length, review:S.tasks.filter(task => task.stage === 'review').length, attention:S.tasks.filter(task => task.needs_input).length};
    document.querySelectorAll('.at-nav').forEach(node => {
      const scope = node.dataset.taskScope;
      node.classList.toggle('is-active', S.open && S.scope === scope);
      if (S.open && S.scope === scope) node.setAttribute('aria-current', 'page');else node.removeAttribute('aria-current');
      node.querySelector('.at-nav__count').textContent = S.loaded ? String(counts[scope]) : '';
    });
    if (!S.open) return;
    filters();
    const tasks = visible();
    $('at-refresh').disabled = S.loading;
    $('at-summary').textContent = !S.loaded ? tx(S.error ? 'tasks.load_failed' : 'tasks.loading') :
      !S.tasks.length ? tx('tasks.first_run') : tx('tasks.summary', {count:tasks.length, review:tasks.filter(task => task.stage === 'review').length});
    const notice = $('at-notice');
    notice.hidden = !S.error;
    if (S.error) notice.textContent = `${tx('tasks.load_failed')} ${S.error}`;
    $('at-board').hidden = S.view !== 'board';$('at-list').hidden = S.view !== 'list';
    $('at-scroll').setAttribute('aria-busy', String(!S.loaded && S.loading));
    ['board', 'list'].forEach(view => $(`at-view-${view}`).setAttribute('aria-pressed', String(view === S.view)));
    stages.forEach(stage => {
      const rows = tasks.filter(task => task.stage === stage);
      $(`at-count-${stage}`).textContent = S.loaded ? String(rows.length) : '';
      cards($(`at-lane-${stage}`), rows);
      $(`at-lane-${stage}`).nextElementSibling.hidden = rows.length > 0 || !S.loaded;
    });
    cards($('at-list'), tasks);
    if (S.id) paintDetail();
  }

  async function openTask(id) {
    if (id !== S.id) {
      S.id = id;S.detail = null;S.detailError = '';S.reviewError = '';S.feedback = false;S.tab = 'goal';
      $('at-feedback').value = S.drafts.get(id) || '';
      ['goal', 'history', 'source'].forEach(tab => {const node = $(`at-pane-${tab}`);node._sig = '';node.replaceChildren();});
      $('at-detail-scroll').scrollTop = 0;
    }
    if (!$('at-detail').open) $('at-detail').showModal();
    paintDetail();render();
    await loadDetail();
  }
  async function loadDetail() {
    if (!S.id) return;
    const id = S.id, epoch = S.epoch, seq = ++S.detailSeq;
    try {
      const task = await call('agent_task_get', {id});
      if (S.id !== id || epoch !== S.epoch || seq !== S.detailSeq) return;
      if (!task || task.id !== id) throw 'invalid_task_response';
      S.detail = task;S.detailError = '';
    } catch (error) {if (S.id === id && epoch === S.epoch && seq === S.detailSeq) S.detailError = errMsg(error);}
    finally {if (S.id === id && epoch === S.epoch && seq === S.detailSeq) paintDetail();}
  }
  function checklist(task) {
    const p = progress(task);
    return h('section', {class:'at-checklist'}, h('h3', {text:tx('tasks.checklist')}),
      p.total ? h('ul', {}, ...(task.plan || []).map(item => h('li', {class:`at-step at-step--${item.status}`},
        ic(item.status === 'done' ? 'ok' : item.status === 'in_progress' ? 'right' : 'clock'),
        h('div', {}, h('span', {text:item.title}), item.note ? h('small', {text:item.note}) : null)))) :
        h('p', {class:'at-muted', text:tx('tasks.no_plan_detail')}));
  }
  function goal(task) {
    const kids = [];
    if (task.needs_input) kids.push(h('div', {class:'at-attention'}, h('p', {text:current(performer(task))}),
      button('', 'tasks.open_wait', () => openChat(performer(task).conversation_id), 'secondary')));
    if (task.result) kids.push(h('section', {}, h('h3', {text:tx('tasks.result')}), prose(task.result)));
    else if (task.state === 'done') kids.push(h('p', {class:'at-muted', text:tx('tasks.result_missing')}));
    kids.push(h('section', {}, h('h3', {text:tx('tasks.objective')}), prose(task.note || task.title)), checklist(task));
    if (task.children?.length) kids.push(h('section', {class:'at-delegations'}, h('h3', {text:tx('tasks.delegations')}),
      ...task.children.map(child => h('details', {class:'at-delegation', dataset:{childId:child.id}},
        h('summary', {dataset:{saKey:`child-${child.id}`}}, avatar(child), h('span', {}, h('strong', {text:child.title}),
          h('small', {text:`${name(child.agent_id)} · ${current(child)}`})), ic('down')),
        checklist(child), child.result ? prose(child.result) : null,
        button(`at-child-chat-${child.id}`, 'tasks.open_chat', () => openChat(child.conversation_id), 'ghost')))));
    return kids;
  }
  function history(task) {
    if (!task.events?.length) return [h('p', {class:'at-muted', text:tx('tasks.no_history')})];
    return [h('ol', {class:'at-history'}, ...task.events.map(event => h('li', {},
      h('div', {}, h('strong', {text:tx(`tasks.event.${event.kind}`)}), h('time', {datetime:new Date(event.created_at).toISOString(), text:ui.shortTime(event.created_at)})),
      h('span', {class:'at-muted', text:event.actor === 'user' ? tx('tasks.you') : name(event.actor)}),
      event.body && event.kind === 'changes_requested' ? h('p', {text:event.body}) : null)))];
  }
  function source(task) {
    const original = task.source_ref?.conversation_id;
    return [h('h3', {text:tx('tasks.source')}), h('p', {class:'at-muted', text:tx('tasks.source_note')}),
      h('div', {class:'at-source-links'},
        original ? button('at-source-chat', 'tasks.open_source', () => openChat(original)) : null,
        button('at-work-chat', 'tasks.open_work', () => openChat(task.conversation_id))),
      h('h3', {text:tx('tasks.responsible')}), agentLine({...task, activity:{kind:'idle'}})];
  }
  function pane(id, sig, build) {
    const node = $(id);
    if (node._sig === sig) return;
    node._sig = sig;
    const scroll = $('at-detail-scroll').scrollTop;
    const opened = new Set([...node.querySelectorAll('details[open][data-child-id]')].map(el => el.dataset.childId));
    withFocus(node, () => node.replaceChildren(...build()));
    node.querySelectorAll('details[data-child-id]').forEach(el => {el.open = opened.has(el.dataset.childId);});
    $('at-detail-scroll').scrollTop = scroll;
  }
  function paintDetail() {
    if (!S.id) return;
    const task = S.detail;
    $('at-detail-title').textContent = task?.title || S.tasks.find(task => task.id === S.id)?.title || tx(S.detailError ? 'tasks.title' : 'tasks.loading');
    const notice = $('at-detail-notice');
    notice.hidden = !S.detailError;
    notice.replaceChildren();
    if (S.detailError) notice.append(h('span', {text:S.detailError}), button('', 'tasks.refresh', loadDetail, 'ghost'));
    $('at-detail-status').replaceChildren(...(task ? [status(task)] : []));
    $('at-detail-worker').replaceChildren(...(task ? [agentLine(performer(task))] : []));
    $('at-review-error').hidden = !S.reviewError;$('at-review-error').textContent = S.reviewError;
    $('at-reread').hidden = !S.reviewError || S.busy;
    $('at-feedback-form').hidden = !task || !S.feedback;
    $('at-review-actions').hidden = !task || S.feedback;
    if (task) {
      const sig = JSON.stringify([task, members(task).map(member => byId(member.agent_id)), ui.loc()]);
      pane('at-pane-goal', sig, () => goal(task));
      pane('at-pane-history', sig, () => history(task));
      pane('at-pane-source', sig, () => source(task));
      $('at-accept').hidden = task.stage !== 'review';
      const runningChildren = (task.children || []).some(child => child.review !== 'superseded' && ['queued', 'running'].includes(child.state));
      const canReturn = ['done', 'failed', 'cancelled'].includes(task.state) || task.activity?.kind === 'blocked' || ['error', 'unfinished'].includes(task.activity?.reason);
      $('at-changes').hidden = task.stage === 'done' || runningChildren || !canReturn;
      $('at-open-chat').dataset.i18n = task.needs_input ? 'tasks.open_wait' : 'tasks.open_chat';
      $('at-open-chat').textContent = tx($('at-open-chat').dataset.i18n);
    }
    ['at-accept', 'at-changes', 'at-send-feedback', 'at-cancel-feedback', 'at-open-chat'].forEach(id => {$(id).disabled = S.busy || !task || !!S.detailError;});
    $('at-feedback').disabled = S.busy;
    setTab(S.tab);
  }
  function setTab(tab) {
    S.tab = tab;
    ['goal', 'history', 'source'].forEach(key => {
      $(`at-tab-${key}`).setAttribute('aria-selected', String(key === tab));
      $(`at-tab-${key}`).tabIndex = key === tab ? 0 : -1;
      $(`at-pane-${key}`).hidden = key !== tab;
    });
  }
  function tabKeys(event) {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const tabs = ['goal', 'history', 'source'], index = tabs.indexOf(S.tab);
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? 2 : (index + (event.key === 'ArrowLeft' ? 2 : 1)) % 3;
    setTab(tabs[next]);$(`at-tab-${tabs[next]}`).focus();
  }
  async function review(decision) {
    if (S.busy || !S.detail) return;
    const id = S.id, epoch = S.epoch;
    const feedback = $('at-feedback').value.trim();
    if (decision === 'changes' && !feedback) {$('at-feedback').reportValidity();return;}
    const revision = decision === 'changes' ? S.feedbackRevision : S.detail.revision;
    S.busy = true;S.reviewError = '';paintDetail();
    try {
      const task = await call('agent_task_review', {id, revision, decision, feedback});
      if (S.id !== id || epoch !== S.epoch) return;
      if (!task || task.id !== id) throw 'invalid_task_response';
      S.detail = task;S.feedback = false;S.drafts.delete(id);$('at-feedback').value = '';
      await refresh();
    } catch (error) {if (S.id === id && epoch === S.epoch) {S.reviewError = errMsg(error);await loadDetail();}}
    finally {if (epoch === S.epoch) {S.busy = false;paintDetail();}}
  }
  async function openChat(id) {
    const taskId = S.id, epoch = S.epoch, scope = S.scope;
    try {
      if (!id) throw 'task_chat_unavailable';
      await ui.openConversationById(id);
    } catch (error) {
      if (epoch !== S.epoch) return;
      open(scope);if (taskId) await openTask(taskId);
      S.reviewError = errMsg(error);paintDetail();
    }
  }
  mount();
  window.saTasks = {sync, render, refresh, open, close, openTask};
})();
