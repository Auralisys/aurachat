// Activities are persisted objectives, not estimates derived from an agent's shared chat state.
(() => {
  const ui = window.saAgents.ui;
  const {h, ic, tx, call, errMsg, byId, picker, withFocus} = ui;
  const stages = ['todo', 'active', 'review', 'done'];
  const glyphs = {todo:'clock', active:'panel', review:'shield', done:'ok'};
  const $ = id => document.getElementById(id);
  const S = {owner:undefined, epoch:0, seq:0, detailSeq:0, loaded:false, loading:false, error:'', tasks:[],
    open:false, scope:'all', query:'', project:'', agent:'', view:'board', id:null, detail:null, detailError:'',
    tab:'goal', busy:false, reviewError:'', clearError:'', timer:0, listening:false};
  const name = id => id ? byId(id)?.name || tx('tasks.deleted_agent') : tx('tasks.unassigned');
  const members = task => [task, ...(task.children || []).filter(child => child.review !== 'superseded')];
  const performer = task => members(task).find(member => member.id === task.performer_id) || task;
  const chatOf = task => task.conversation_id || task.source_ref?.conversation_id;
  const avatar = task => agentAvatar({...byId(task.agent_id), id:task.agent_id,
    name:name(task.agent_id), activity:task.activity || {kind:'idle'}}, {size:'md'});
  const stageName = task => tx(`tasks.stage.${task.stage}`);
  const progress = task => {
    const items = task.plan || [];
    return {total:items.length, done:items.filter(item => item.status === 'done').length};
  };
  function timing(task) {
    const estimate = task.estimate_minutes > 0 ? tx('tasks.estimate',{minutes:task.estimate_minutes}) : '';
    const actual = Number.isFinite(task.elapsed_ms) && (task.stage === 'done' || task.state === 'done' || task.elapsed_ms > 0)
      ? tx('tasks.elapsed',{time:formatDuration(task.elapsed_ms)}) : '';
    return [estimate,actual].filter(Boolean).join(' · ');
  }
  function current(task) {
    if (task.review === 'superseded') return tx('tasks.previous_attempt');
    if (task.state === 'failed' || task.state === 'cancelled') return tx(`tasks.${task.state}`);
    if (task.interrupted) return tx('tasks.wait.interrupted');
    if (task.stage === 'done') return tx('tasks.accepted');
    if (task.activity?.kind === 'paused') return tx('tasks.paused');
    if (task.activity?.reason) return tx(`tasks.wait.${task.activity.reason}`);
    if (task.stage === 'review' && task.state === 'done') return tx('tasks.delivered');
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
    return h('div', {class:`at-worker${task.needs_input ? ' needs-input' : ''}`}, task.agent_id ? avatar(task) : ic('user'),
      h('div', {class:'at-worker__text'}, h('strong', {text:name(task.agent_id)}), h('span', {text:current(task)})));
  }

  function mount() {
    const rows = ['all', 'review', 'attention'].map(scope => h('button', {type:'button', class:'at-nav', dataset:{taskScope:scope},
      onclick:() => open(scope)}, ic(scope === 'all' ? 'panel' : scope === 'review' ? 'shield' : 'alert'),
      h('span', {'data-i18n':`tasks.scope.${scope}`}), h('span', {class:'at-nav__count', 'aria-hidden':'true'})));
    $('sa-sidebar').before(h('details', {id:'at-sidebar', class:'sidebar-section sa-section', open:true},
      h('summary', {class:'sidebar__section-head', 'aria-labelledby':'at-sidebar-label'}, h('span', {class:'section-label'},
        h('span', {id:'at-sidebar-label', 'data-i18n':'tasks.title'}), ic('down')),
        h('span', {class:'section-actions'},
          h('button', {id:'at-all', type:'button', class:'sa-link-btn', 'aria-pressed':'false',
            'data-i18n':'tasks.all', 'data-i18n-aria-label':'tasks.scope.all', onclick:() => {clearFilters();open();}}),
          h('button', {id:'at-new',type:'button',class:'sa-icon-btn','data-i18n-aria-label':'tasks.new','data-i18n-title':'tasks.new',onclick:openCreate}, ic('plus')))), ...rows));
    const project = h('select', {id:'at-project', 'aria-label':tx('tasks.filter.project'), onchange:event => {S.project = event.target.value;render();}});
    const agent = h('select', {id:'at-agent', 'aria-label':tx('tasks.filter.agent'), onchange:event => {S.agent = event.target.value;render();}});
    const projectPicker = picker(project);
    const agentPicker = picker(agent, id => id && byId(id) ? agentAvatar(byId(id), {size:'xs', presence:false}) : null);
    projectPicker.classList.add('at-filter');agentPicker.classList.add('at-filter');
    document.querySelector('main.main').append(h('section', {id:'view-agent-tasks', class:'view at-page', hidden:true, 'aria-labelledby':'at-title'},
      h('header', {class:'at-heading'}, h('div', {}, h('h1', {id:'at-title', tabindex:'-1', 'data-i18n':'tasks.title'}),
        h('p', {id:'at-summary', role:'status'})), h('div',{class:'at-actions'},button('at-clear-failed', 'tasks.clear_failed', confirmClearFailed, 'ghost'),button('at-refresh', 'tasks.refresh', refresh, 'ghost'),button('at-add', 'tasks.new', openCreate, 'primary'))),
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
        h('div', {id:'at-review-actions', class:'at-actions'},
          button('at-accept', 'tasks.accept', () => mutate('complete',{revision:S.detail.revision}), 'primary'),
          button('at-resume', 'tasks.resume', () => mutate('resume'), 'primary'),
          button('at-open-chat', 'tasks.open_chat', () => openChat(chatOf(S.detail), S.detail.stage === 'review' && S.detail.state === 'done' && !S.detail.needs_input)),
          button('at-delete', 'tasks.delete', confirmDelete, 'danger')))));
    const field = (label, input) => h('label',{class:'field'},h('span',{class:'field__label','data-i18n':label}),input);
    document.body.append(h('dialog',{id:'at-create',class:'project-dialog','aria-labelledby':'at-create-heading'},
      h('form',{id:'at-create-form',onsubmit:addTask},
        h('header',{class:'project-dialog__header'},h('h2',{id:'at-create-heading','data-i18n':'tasks.new'})),
        field('tasks.form.title',h('input',{id:'at-name',class:'field__input',required:true,maxlength:60,autocomplete:'off'})),
        field('tasks.form.description',h('textarea',{id:'at-description',class:'field__input',maxlength:8000,rows:3})),
        field('tasks.form.project',h('select',{id:'at-new-project',class:'field__input'})),
        field('tasks.form.agent',h('select',{id:'at-new-agent',class:'field__input'})),
        h('p',{id:'at-create-error',class:'form__error',role:'alert',hidden:true}),
        h('footer',{class:'project-dialog__footer'},button('', 'tasks.cancel', () => $('at-create').close(),'ghost'),
          h('button',{id:'at-create-submit',class:'sa-btn primary',type:'submit','data-i18n':'tasks.new'})))),
      h('dialog',{id:'at-delete-dialog',class:'permission-confirm','aria-labelledby':'at-delete-title','aria-describedby':'at-delete-note'},
        h('form',{method:'dialog'},h('h2',{id:'at-delete-title'}),h('p',{id:'at-delete-note','data-i18n':'tasks.delete_note'}),
          h('div',{},h('button',{value:'cancel',autofocus:true,'data-i18n':'tasks.cancel'}),h('button',{value:'delete',class:'git-discard-confirm-action','data-i18n':'tasks.delete'})))));
  }

  function sync() {
    const config = state.config || {};
    const owner = config.firebase_auth_set ? config.firebase_email || 'signed-in' : '';
    if (owner !== S.owner) {
      if ($('at-create').open) $('at-create').close();
      if ($('at-delete-dialog').open) $('at-delete-dialog').close();
      $('at-create-form').reset();$('at-create-submit').disabled = false;
      close();
      S.owner = owner;S.epoch++;S.seq++;S.detailSeq++;S.tasks = [];S.loaded = false;S.loading = false;S.error = '';S.busy = false;
      S.detail = null;S.query = '';S.project = '';S.agent = '';S.scope = 'all';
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
    window.dashboard?.close();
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
  function agentOptions() {
    return [h('option',{value:'',text:tx('tasks.unassigned')}),...ui.list().filter(a => a.state === 'active').map(a => h('option',{value:a.id,text:a.name}))];
  }
  function openCreate() {
    $('at-create-form').reset();$('at-create-error').hidden = true;
    $('at-new-project').replaceChildren(h('option',{value:'',text:tx('tasks.no_project')}),...(state.data?.projects || []).map(p=>h('option',{value:p.id,text:p.name})));
    $('at-new-agent').replaceChildren(...agentOptions());
    $('at-create').showModal();$('at-name').focus();
  }
  async function addTask(event) {
    event.preventDefault();
    const epoch = S.epoch, submit = $('at-create-submit');
    if (submit.disabled) return;
    const title = $('at-name').value.trim(), error = $('at-create-error');
    error.hidden = true;
    if (!title) {error.textContent=tx('errors.task_title_required');error.hidden=false;$('at-name').focus();return;}
    submit.disabled = true;
    try {
      const task = await call('agent_task_add',{title,description:$('at-description').value.trim() || null,
        project_id:$('at-new-project').value || null,agent_id:$('at-new-agent').value || null});
      if (epoch !== S.epoch) return;
      if (!task?.id) throw 'invalid_task_response';
      $('at-create').close();clearFilters();open();await openTask(task.id);
    } catch (err) {if (epoch === S.epoch) {error.textContent=errMsg(err);error.hidden=false;}}
    finally {if (epoch === S.epoch) submit.disabled = false;}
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
    const ids = new Set(S.tasks.flatMap(task => members(task).map(member => member.agent_id)).filter(Boolean));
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
        h('span', {text:[timing(task),p.total ? tx('tasks.progress',p) : ''].filter(Boolean).join(' · ')}),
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
    notice.hidden = !S.error && !S.clearError;
    if (S.error) notice.textContent = `${tx('tasks.load_failed')} ${S.error}`;
    else if (S.clearError) notice.textContent = S.clearError;
    const failed = failedTasks();
    $('at-clear-failed').hidden = !failed.length;
    $('at-clear-failed').disabled = S.busy || S.loading;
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
      S.id = id;S.detail = null;S.detailError = '';S.reviewError = '';S.tab = 'goal';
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
    if (task.needs_input) kids.push(h('div', {class:'at-attention'}, h('p', {text:current(performer(task))})));
    if (task.manual && task.unassigned && task.stage === 'todo') {
      const select = h('select',{id:'at-assignee',class:'field__input'}, ...agentOptions());
      const assign = button('at-assign','tasks.assign',()=>mutate('assign',{agent_id:select.value}));
      assign.disabled = true;
      select.onchange = () => {assign.disabled = !select.value || S.busy;};
      kids.push(h('div',{class:'at-assignment'},h('label',{class:'field',for:'at-assignee'},h('span',{class:'field__label',text:tx('tasks.form.agent')}),select),assign));
    }
    if (timing(task)) kids.push(h('p',{class:'at-muted',text:timing(task)}));
    if (task.result) kids.push(h('section', {}, h('h3', {text:tx('tasks.result')}), prose(task.result)));
    else if (task.state === 'done') kids.push(h('p', {class:'at-muted', text:tx('tasks.result_missing')}));
    kids.push(h('section', {}, h('h3', {text:tx('tasks.objective')}), prose(task.note || task.title)), checklist(task));
    const links = (task.chat_links || []).filter(chat=>chat.conversation_id && chat.conversation_id !== chatOf(task));
    if (links.length) kids.push(h('section',{},h('h3',{text:tx('tasks.work_chats')}),h('div',{class:'at-source-links'},
      ...links.map(chat => h('button',{class:'sa-btn ghost',type:'button',
        dataset:{saKey:`work-${chat.conversation_id}`},onclick:()=>openChat(chat.conversation_id)},ic('msg'),chat.title || tx('sidebar.new_chat'))))));
    const delegates = (task.children || []).filter(child => child.kind !== 'chat');
    if (delegates.length) kids.push(h('section', {class:'at-delegations'}, h('h3', {text:tx('tasks.delegations')}),
      ...delegates.map(child => h('details', {class:'at-delegation', dataset:{childId:child.id}},
        h('summary', {dataset:{saKey:`child-${child.id}`}}, avatar(child), h('span', {}, h('strong', {text:child.title}),
          h('small', {text:`${name(child.agent_id)} · ${current(child)}`})), ic('down')),
        checklist(child), child.result ? prose(child.result) : null,
        child.conversation_id && child.conversation_id !== chatOf(task) && !links.some(c => c.conversation_id === child.conversation_id)
          ? button(`at-child-chat-${child.id}`, 'tasks.open_delegation', () => openChat(child.conversation_id), 'ghost') : null))));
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
      original && original !== chatOf(task) ? h('div', {class:'at-source-links'},
        button('at-source-chat', 'tasks.open_source', () => openChat(original))) : null,
      h('h3', {text:tx('tasks.responsible')}), agentLine({...task, activity:{kind:'idle'}})];
  }
  function pane(id, sig, build) {
    const node = $(id);
    if (node._sig === sig) return;
    node._sig = sig;
    const scroll = $('at-detail-scroll').scrollTop;
    const opened = new Set([...node.querySelectorAll('details[open][data-child-id]')].map(el => el.dataset.childId));
    withFocus(node, () => node.replaceChildren(...build().filter(Boolean)));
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
    $('at-review-actions').hidden = !task;
    if (task) {
      const sig = JSON.stringify([task, members(task).map(member => byId(member.agent_id)),task.unassigned && ui.list().map(a=>[a.id,a.name,a.state]), ui.loc()]);
      pane('at-pane-goal', sig, () => goal(task));
      pane('at-pane-history', sig, () => history(task));
      pane('at-pane-source', sig, () => source(task));
      $('at-accept').hidden = task.stage !== 'review' || task.state !== 'done' || task.needs_input;
      $('at-resume').hidden = task.stage !== 'todo' || !task.interrupted;
      $('at-delete').hidden = task.deletable !== true;
      $('at-open-chat').hidden = !chatOf(task);
      if ($('at-assign')) $('at-assign').disabled = !$('at-assignee').value || S.busy || !!S.detailError;
    }
    ['at-accept','at-resume','at-delete','at-open-chat'].forEach(id => {$(id).disabled = S.busy || !task || !!S.detailError;});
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
  function confirmDelete() {
    const task = S.detail, epoch = S.epoch, dialog = $('at-delete-dialog');
    $('at-delete-title').textContent = tx('tasks.delete_title',{title:task.title});
    dialog.returnValue = 'cancel';
    dialog.addEventListener('close',() => {
      if (dialog.returnValue === 'delete' && S.id === task.id && epoch === S.epoch) mutate('delete');
    }, {once:true});
    dialog.showModal();
  }
  // An objective that failed or was cancelled leaves the board only this way: it cannot be marked
  // completed, because it was not. «Elimina le non riuscite» does in one confirmation what the
  // detail of each one does alone.
  function failedTasks() {
    return visible().filter(task => task.deletable === true && (task.state === 'failed' || task.state === 'cancelled'));
  }
  function confirmClearFailed() {
    const tasks = failedTasks(), epoch = S.epoch, dialog = $('at-delete-dialog');
    if (!tasks.length || S.busy) return;
    $('at-delete-title').textContent = tx('tasks.clear_failed_title',{n:tasks.length});
    dialog.returnValue = 'cancel';
    dialog.addEventListener('close',() => {
      if (dialog.returnValue === 'delete' && epoch === S.epoch) clearFailed(tasks.map(task => task.id), epoch);
    }, {once:true});
    dialog.showModal();
  }
  async function clearFailed(ids, epoch) {
    if (S.busy) return;
    S.busy = true;S.clearError = '';render();
    try {
      for (const id of ids) {
        const result = await call('agent_task_delete',{id});
        if (epoch !== S.epoch) return;
        if (result?.deleted !== true) throw 'invalid_task_response';
      }
    } catch (error) {if (epoch === S.epoch) S.clearError = errMsg(error);}
    finally {
      if (epoch === S.epoch) {S.busy = false;await refresh();}
    }
  }
  async function mutate(action,args = {}) {
    if (S.busy || !S.detail) return;
    const id = S.id, epoch = S.epoch;
    S.busy = true;S.reviewError = '';paintDetail();
    try {
      const result = await call(`agent_task_${action}`,{id,...args});
      if (S.id !== id || epoch !== S.epoch) return;
      if (action === 'delete') {
        if (result?.deleted !== true) throw 'invalid_task_response';
        S.id = null;S.detail = null;S.detailSeq++;$('at-detail').close();$('at-title').focus();
      } else {
        if (result?.id !== id) throw 'invalid_task_response';
        S.detail = result;
      }
      await refresh();
    } catch (error) {if (S.id === id && epoch === S.epoch) {S.reviewError = errMsg(error);await loadDetail();}}
    finally {if (epoch === S.epoch) {S.busy = false;paintDetail();}}
  }
  async function openChat(id, anchor = false) {
    const taskId = S.id, epoch = S.epoch, scope = S.scope;
    try {
      if (anchor) {
        const target = await call('agent_task_anchor',{id:taskId});
        if (S.id !== taskId || S.epoch !== epoch) return;
        id = target?.conversation_id;
      }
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
