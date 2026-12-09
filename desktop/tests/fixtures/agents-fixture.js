// Demo data and an in-page mock of the Super agents commands (contracts.md §4.2), for UI tests only.
// Load with `page.addInitScript({path})` before the test's own __TAURI__ mock, then call
// `window.__agentsFixture.handle(cmd, args)` first: it returns `undefined` for commands it does not own.
// Names, roles, colours and states reproduce the approved prototype so screenshots are comparable.
(() => {
  const now = Date.UTC(2026, 11, 1, 11, 52);
  const minute = 60_000;
  const agent = (id, name, role, color, extra) => ({
    id, name, role, avatar_text:name[0], avatar_color:color, intro:'', model:null, reports_to:null,
    report_cadence:'on_task', state:'active', activity:{kind:'idle'}, position:0, last_used_at:now - 60 * minute,
    created_at:now - 30 * 24 * 60 * minute, updated_at:now, direct_chat_id:`chat-${id}`, training_chat_id:`train-${id}`,
    unread:0, last_message:null, follows:0, rules:0, profile_version:0, budget:{used_today_tokens:0}, tags:[], projects:[], ...extra,
  });
  const tagList = value => Array.isArray(value) ? value : String(value || '').split(',').map(tag => tag.trim()).filter(Boolean);
  const agents = [
    agent('olga', 'Olga', 'Product Owner', '#E0B33F', {position:0, rules:6, profile_version:3, follows:2, last_used_at:now - 3 * 60 * minute,
      activity:{kind:'queued', queued:1}, report_cadence:'daily@18:00',
      last_message:{text:'Riepilogo per te alle 18:00', at:now - 3 * 60 * minute, from:'agent'}}),
    agent('rodrigo', 'Rodrigo', 'Project Manager', '#8B3FE0', {position:1, reports_to:'olga', rules:14, profile_version:7, follows:3, unread:2,
      tags:['pianificazione', 'consegne'], projects:[{id:'p-spalletta', name:'Spalletta e ganci', at:now - 60 * minute}],
      last_used_at:now, activity:{kind:'typing', conversation_id:'chat-rodrigo'},
      last_message:{text:'Riprendo «Spalletta e ganci» da dove si è fermato Codex.', at:now, from:'agent'}}),
    agent('greta', 'Greta', 'Revisione codice', '#2FA79A', {position:2, reports_to:'rodrigo', rules:9, profile_version:4, follows:3,
      last_used_at:now - 11 * minute, activity:{kind:'working', step:3, steps:7, conversation_id:'chat-greta'},
      last_message:{text:'Controlla la PR #214 prima di stasera', at:now - 11 * minute, from:'user', ticks:'taken'}}),
    agent('bruno', 'Bruno', 'Test', '#E0813F', {position:3, reports_to:'rodrigo', rules:5, profile_version:2, follows:2,
      last_used_at:now - 97 * minute, activity:{kind:'queued', queued:2},
      last_message:{text:'Parto quando Greta chiude la PR #214.', at:now - 97 * minute, from:'agent'}}),
    agent('lia', 'Lia', 'Design UI', '#D9467A', {position:4, reports_to:'rodrigo', rules:7, profile_version:3, follows:1, unread:1,
      last_used_at:now - 25 * minute, activity:{kind:'waiting', reason:'question'},
      last_message:{text:'Due domande sulla palette', at:now - 25 * minute, from:'agent'}}),
    agent('ettore', 'Ettore', 'Documentazione', '#3F7BE0', {position:5, reports_to:'olga', rules:3, profile_version:1, state:'paused',
      last_used_at:now - 7 * 24 * 60 * minute, activity:{kind:'paused'}}),
  ];
  const rule = (id, section, text) => ({id, section, text, source_refs:[{conversation_id:'train-rodrigo', message_index:2, label:'Addestramento'}]});
  const profiles = {
    rodrigo:{id:'pv-rodrigo-7', agent_id:'rodrigo', version:7, state:'applied', author:'user', mandate_id:null, created_at:now - 86_400_000, applied_at:now - 86_400_000,
      compiled:'Sei Rodrigo, Project Manager.', diff:[],
      rules:[rule('r1', 'tasks', 'Riprendi le chat interrotte da Codex, Claude e Copilot.'), rule('r2', 'preferences', 'Se Codex si blocca preferisci Claude a DeepSeek.')]},
  };
  const tasks = {
    bruno:[{id:'t1', agent_id:'bruno', from_agent:'rodrigo', title:'Screenshot della pagina prezzi su mobile', state:'queued', project_id:null, conversation_id:null, note:'dopo Greta', created_at:now, updated_at:now},
      {id:'t2', agent_id:'bruno', from_agent:'rodrigo', title:'Test del selettore annuale', state:'queued', project_id:null, conversation_id:null, note:'dopo Greta', created_at:now, updated_at:now}],
  };
  const depth = id => {let level = 0, node = agents.find(a => a.id === id);while (node) {level++;node = agents.find(a => a.id === node.reports_to);}return level;};
  const branch = id => {const out = new Set([id]);let grew = true;while (grew) {grew = false;for (const a of agents) if (a.reports_to && out.has(a.reports_to) && !out.has(a.id)) {out.add(a.id);grew = true;}}return out;};
  const height = id => Math.max(0, ...agents.filter(a => a.reports_to === id).map(a => 1 + height(a.id)));
  const find = id => {const found = agents.find(a => a.id === id);if (!found) throw 'agent_not_found';return found;};
  const changed = ids => window.__emit?.('agents-changed', {ids});
  const clone = value => structuredClone(value);
  const calls = [];
  const objectives = [];
  const handlers = {
    agent_tasks_list:() => clone(objectives),
    agent_task_get:({id}) => {
      const task = objectives.find(task => task.id === id);
      if (!task) throw 'task_not_found';
      return clone(task);
    },
    agent_task_add:({title,description,project_id,agent_id}) => {
      if (!title.trim()) throw 'task_title_required';
      const task={id:`manual-${objectives.length}`,manual:true,unassigned:!agent_id,agent_id:agent_id || '',title,note:description,project_id,
        conversation_id:agent_id ? `chat-${agent_id}` : null,stage:'todo',state:'queued',revision:1,activity:{kind:'queued'},deletable:true,
        plan:[],children:[],events:[],updated_at:now,created_at:now};
      objectives.push(task);window.__emit?.('agent-tasks-changed',{});return clone(task);
    },
    agent_task_assign:({id,agent_id}) => {
      const task=objectives.find(t=>t.id===id);
      if (!task?.unassigned || !find(agent_id)) throw 'agent_not_found';
      Object.assign(task,{unassigned:false,agent_id,conversation_id:`chat-${agent_id}`});task.revision++;
      window.__emit?.('agent-tasks-changed',{});return clone(task);
    },
    agent_task_resume:({id}) => {
      const task=objectives.find(t=>t.id===id);
      if (!task?.interrupted) throw 'task_not_interrupted';
      Object.assign(task,{interrupted:false,state:'running',stage:'active',activity:{kind:'working'}});task.revision++;
      window.__emit?.('agent-tasks-changed',{});return clone(task);
    },
    agent_task_anchor:({id}) => {
      const task=objectives.find(t=>t.id===id);
      if (!task) throw 'task_not_found';
      return {anchored:task.stage==='review',conversation_id:task.conversation_id};
    },
    agent_task_delete:({id}) => {
      const index=objectives.findIndex(t=>t.id===id && t.deletable===true);
      if (index<0) throw 'task_not_completed';
      objectives.splice(index,1);window.__emit?.('agent-tasks-changed',{});return {deleted:true};
    },
    agent_task_complete:({id, revision}) => {
      const task = objectives.find(task => task.id === id);
      if (!task) throw 'task_not_found';
      if (revision !== task.revision) throw 'task_revision_conflict';
      if (task.state !== 'done' || task.stage!=='review' || task.needs_input) throw 'task_not_delivered';
      task.revision++;
      Object.assign(task,{stage:'done', review:'accepted', reviewed_at:now, deletable:true});
      task.events ||= [];
      task.events.push({id:task.events.length + 1, task_id:id, kind:'accepted', actor:'user', body:'', created_at:now});
      window.__emit?.('agent-tasks-changed', {});
      return clone(task);
    },
    agents_list:() => clone([...agents].sort((a, b) => a.position - b.position)),
    agent_get:({id}) => {const a = find(id);return clone({agent:a, profile:profiles[id] || null, tasks:tasks[id] || [], follows:[], mandates:[], permission_mode:'ask', reports:agents.filter(x => x.reports_to === id)});},
    agent_create:({draft}) => {
      if (!draft?.name?.trim()) throw 'name_required';
      const id = `a_${agents.length + 1}`;
      agents.push(agent(id, draft.name.trim(), draft.role || '', draft.avatar_color || '#8B3FE0', {...draft, tags:tagList(draft.tags), position:agents.length, last_used_at:now + 1}));
      changed([id]);return clone(find(id));
    },
    agent_update:({id, patch}) => {
      const a = find(id);
      if ('avatar_color' in patch && !/^#[0-9A-F]{6}$/.test(patch.avatar_color)) throw 'invalid_color';
      if ('reports_to' in patch && patch.reports_to) {
        if (branch(id).has(patch.reports_to)) throw 'agent_cycle';
        if (depth(patch.reports_to) + 1 + height(id) > 4) throw 'agent_depth';
      }
      Object.assign(a, patch, 'tags' in patch ? {tags:tagList(patch.tags)} : {}, {updated_at:now + 1});changed([id]);return clone(a);
    },
    agent_set_state:({id, state}) => {const a = find(id);a.state = state;a.activity = {kind:state === 'active' ? 'idle' : 'paused'};changed([id]);return clone(a);},
    agent_delete_preview:({id}) => {const a = find(id), boss = agents.find(x => x.id === a.reports_to);
      return {reassigned:agents.filter(x => x.reports_to === id).map(x => ({id:x.id, name:x.name})), new_boss:boss ? {id:boss.id, name:boss.name} : null};},
    agent_delete:({id}) => {const a = find(id), moved = agents.filter(x => x.reports_to === id);
      moved.forEach(x => {x.reports_to = a.reports_to;});agents.splice(agents.indexOf(a), 1);changed([id, ...moved.map(x => x.id)]);return {reassigned:moved.map(x => x.id)};},
    agent_open_chat:({id, kind}) => kind === 'training' ? find(id).training_chat_id : find(id).direct_chat_id,
    agent_mark_read:({conversation_id}) => {
      const a = agents.find(agent => agent.direct_chat_id === conversation_id);
      if (!a?.unread) return false;
      a.unread = 0;changed([a.id]);return true;
    },
    team_chat_open:() => 'team-chat',
    agents_org:() => ({nodes:agents.map(a => ({id:a.id, reports_to:a.reports_to, depth:depth(a.id),
      open_tasks:(tasks[a.id] || []).filter(t => t.from_agent === a.reports_to && ['running','queued'].includes(t.state)).length,
      last_report_at:Math.max(0, ...window.__agentsFixture.messages.filter(m => m.kind === 'report' && m.from_agent === a.id && m.to_agent === a.reports_to).map(m => m.created_at)) || null})), max_depth:4}),
    agent_boss_options:({id}) => [{id:null, name:'Tu', disabled:null}, ...agents.filter(a => a.id !== id).map(a => ({id:a.id, name:a.name,
      disabled:branch(id).has(a.id) ? 'own_branch' : depth(a.id) + 1 + height(id) > 4 ? 'too_deep' : null}))],
    agent_route:({from, to}) => ({from, to, via:[]}),
    agent_profile_versions:({id}) => clone(profiles[id] ? [profiles[id]] : []),
    agent_examples:() => [],
    agent_journal:() => [],
    agent_messages:() => [],
    agent_memory_search:() => [],
    grill_nodes:() => clone(window.__grillNodes || []),
    agent_permission_mode:() => 'ask',
  };
  window.__agentsFixture = {
    now, agents, profiles, tasks, objectives, calls,
    handle(cmd, args = {}) {
      if (!Object.hasOwn(handlers, cmd)) return undefined;
      calls.push([cmd, clone(args)]);
      return Promise.resolve().then(() => handlers[cmd](args));
    },
  };
})();

// v3:grill — what the tabbed panel and the training cards read (piano §8, §11): the chats Rodrigo follows with their
// tool, his queue and permissions, his grilling decisions as the prototype draws them, profile versions and tests.
(() => {
  const fixture = window.__agentsFixture, base = fixture.handle.bind(fixture), now = fixture.now, minute = 60_000;
  const clone = value => structuredClone(value);
  const follows = {
    rodrigo:[
      {conversation_id:'c-codex', title:'Spalletta e ganci', state:'failed', tool:'Codex'},
      {conversation_id:'c-ui', title:'Refactor UI Spazio cliente Auralisys', state:'running', tool:'AuraChat'},
      {conversation_id:'c-claude', title:'Auralisys · 3 agosto', state:'done', tool:'Claude'},
      {conversation_id:'c-review', title:'Revisione agenti always-on', state:'done_today', tool:'Copilot'},
    ],
  };
  const queue = {
    rodrigo:[
      {id:'t-r1', agent_id:'rodrigo', from_agent:null, title:'Avvisarti quando Codex si azzera', state:'queued', project_id:null, conversation_id:null, note:'mar 17:47', created_at:now, updated_at:now},
      {id:'t-r2', agent_id:'rodrigo', from_agent:null, title:'Riepilogo settimanale dei progetti', state:'queued', project_id:null, conversation_id:null, note:'ven 18:00', created_at:now, updated_at:now},
    ],
  };
  const modes = {rodrigo:'full', greta:'auto'};
  let order = 0;
  const node = (id, parent_id, title, extra = {}) => ({id, chat_id:'train-rodrigo', agent_id:'rodrigo', parent_id, question:extra.question ?? (parent_id ? `${title}?` : ''),
    title, recommended:null, why:null, options:[], answer:null, state:'open', round:1, source_message_id:null, created_at:now - 600 * minute + (order++) * minute, updated_at:now, ...extra});
  const nodes = [
    node('g-tasks', null, 'Compiti', {question:''}),
    node('g-t1', 'g-tasks', 'Riprendere le chat interrotte', {state:'decided'}),
    node('g-t2', 'g-tasks', 'Riepilogo quotidiano', {state:'decided'}),
    node('g-limits', null, "Limiti d'uso", {question:''}),
    node('g-l1', 'g-limits', 'Avviso prima del blocco', {state:'decided', answer:'al 90%'}),
    node('g-l2', 'g-limits', 'Dove continuare', {question:'Quando Codex si blocca, dove continuo il lavoro?', round:2,
      recommended:'Claude', why:'Hai detto che preferisci Claude a DeepSeek per il codice.', options:['Claude', 'DeepSeek', 'Chiedimelo ogni volta']}),
    node('g-pr', null, 'Pull request', {question:''}),
    node('g-p1', 'g-pr', 'Aprire PR senza chiedere', {round:2}),
    node('g-p2', 'g-pr', 'Chi le revisiona', {round:2}),
    node('g-notify', null, 'Notifiche', {question:''}),
    node('g-n1', 'g-notify', 'Finestra di 30 minuti', {state:'decided'}),
    node('g-n2', 'g-notify', 'Lingua e tono', {state:'decided'}),
    node('g-n3', 'g-notify', 'Orari di silenzio', {state:'deferred'}),
  ];
  const day = 24 * 60 * minute;
  const examples = {
    rodrigo:['Codex si è fermato a metà della PR', 'Mi riassumi la settimana?', 'Claude ha finito i token', 'Apri una PR per il fix',
      'Notifica alle 23:30', 'Chi revisiona la PR #214?'].map((prompt, index) => ({id:`ex-r${index + 1}`, agent_id:'rodrigo', prompt, expected:'Come da profilo',
      observed:'Come da profilo', model:'demo', profile_version:7, status:'pass', source_ref:null, created_at:now - 10 * day, run_at:now - day})),
  };
  const versions = {
    rodrigo:[
      {id:'pv-rodrigo-8', agent_id:'rodrigo', version:8, state:'draft', compiled:'', author:'agent:rodrigo', mandate_id:null, created_at:now, applied_at:null,
        rules:[{id:'r15', text:'Quando Codex si blocca continua su Claude, non su DeepSeek.', section:"Limiti d'uso", source_refs:[{kind:'message', label:'Dalla tua risposta alla Q2 del giro 2'}]}],
        diff:[{op:'add', rule_id:'r15', after:'Quando Codex si blocca continua su Claude, non su DeepSeek.'},
          {op:'edit', rule_id:'r4', before:'Avvisami quando i limiti finiscono.', after:'Avvisami quando i limiti arrivano al 90%.'},
          {op:'remove', rule_id:'r9', before:'Chiedimi sempre prima di aprire una PR.'}]},
      {id:'pv-rodrigo-7', agent_id:'rodrigo', version:7, state:'applied', compiled:'', author:'user', mandate_id:null, created_at:now - day, applied_at:now - day,
        rules:[{id:'r13', text:'Le notifiche sul telefono solo se mi hai aperto negli ultimi 30 minuti.', section:'Notifiche', source_refs:[{kind:'message', label:'Dalla tua risposta alla Q3 del giro 1'}]},
          {id:'r7', text:'Il riepilogo settimanale si manda il venerdì alle 18:00, non il lunedì.', section:'Compiti', source_refs:[{kind:'message', label:'Dalla tua risposta alla Q2 del giro 1'}]}],
        diff:[{op:'add', rule_id:'r13', after:'Le notifiche sul telefono solo se mi hai aperto negli ultimi 30 minuti.'},
          {op:'edit', rule_id:'r7', before:'Il riepilogo settimanale si manda il lunedì alle 9:00.', after:'Il riepilogo settimanale si manda il venerdì alle 18:00, non il lunedì.'}]},
      {id:'pv-rodrigo-6', agent_id:'rodrigo', version:6, state:'superseded', rules:[], compiled:'', author:'user', mandate_id:null, created_at:now - 5 * day, applied_at:now - 5 * day, diff:[]},
    ],
  };
  const find = (id, versionId) => {const found = (versions[id] || []).find(item => item.id === versionId);if (!found) throw 'version_not_found';return found;};
  const changed = (event, payload) => window.__emit?.(event, payload);
  const agentOf = id => fixture.agents.find(agent => agent.id === id);
  const handlers = {
    agent_get:async args => {
      const detail = await base('agent_get', args);
      // alignPrototype() may already list the same queued tasks: keep one row per id, with the note the prototype shows.
      const own = new Map(detail.tasks.map(task => [task.id, task]));
      const queued = clone(queue[args.id] || []).map(task => own.has(task.id) ? {...own.get(task.id), note:own.get(task.id).note ?? task.note} : task);
      return {...detail, follows:clone(follows[args.id] || detail.follows), tasks:[...detail.tasks.filter(task => !queued.some(item => item.id === task.id)), ...queued], permission_mode:modes[args.id] || detail.permission_mode};
    },
    grill_nodes:({agent_id, chat_id}) => {
      const list = window.__grillNodes || nodes;
      return clone(list.filter(item => (!agent_id || (item.agent_id ?? agent_id) === agent_id) && (!chat_id || item.chat_id === chat_id)));
    },
    grill_node_update:({id, patch}) => {
      const list = window.__grillNodes || nodes, found = list.find(item => item.id === id);
      if (!found) throw 'grill_node_not_found';
      Object.assign(found, 'answer' in (patch || {}) ? {answer:patch.answer} : {}, patch?.state ? {state:patch.state} : {}, {updated_at:now + 1});
      changed('grill-changed', {chat_id:found.chat_id, ids:[id]});return clone(found);
    },
    agent_examples:({id}) => clone(examples[id] || []),
    agent_examples_run:({id, example_ids}) => {
      const list = (examples[id] || []).filter(item => !example_ids?.length || example_ids.includes(item.id));
      list.forEach(item => Object.assign(item, {run_at:now + 1, status:window.__exampleStatus?.[item.id] || 'pass', observed:window.__exampleObserved?.[item.id] || item.expected}));
      changed('agents-changed', {ids:[id]});return clone(list);
    },
    agent_profile_versions:({id}) => clone(versions[id] || []),
    agent_profile_apply:({id, version_id}) => {
      const draft = find(id, version_id);
      if (draft.state !== 'draft') throw 'version_not_draft';
      (versions[id] || []).forEach(item => {if (item.state === 'applied') item.state = 'superseded';});
      Object.assign(draft, {state:'applied', applied_at:now + 1});
      const agent = agentOf(id);if (agent) agent.profile_version = draft.version;
      changed('agents-changed', {ids:[id]});return clone(draft);
    },
    agent_profile_reject:({id, version_id}) => {
      const draft = find(id, version_id);
      if (draft.state !== 'draft') throw 'version_not_draft';
      draft.state = 'rejected';changed('agents-changed', {ids:[id]});return clone(draft);
    },
    agent_profile_restore:({id, version}) => {
      const list = versions[id] || [], source = list.find(item => item.version === version);
      if (!source) throw 'version_not_found';
      list.forEach(item => {if (item.state === 'applied') item.state = 'superseded';});
      const next = {...clone(source), id:`pv-${id}-${Math.max(...list.map(item => item.version)) + 1}`, version:Math.max(...list.map(item => item.version)) + 1,
        state:'applied', author:'user', created_at:now + 1, applied_at:now + 1, diff:[]};
      list.unshift(next);
      const agent = agentOf(id);if (agent) agent.profile_version = next.version;
      changed('agents-changed', {ids:[id]});return clone(next);
    },
  };
  fixture.grill = {nodes, follows, queue, examples, versions};
  fixture.handle = (cmd, args = {}) => {
    if (!Object.hasOwn(handlers, cmd)) return base(cmd, args);
    if (cmd !== 'agent_get') fixture.calls.push([cmd, clone(args)]); // agent_get logs itself through the base handler
    return Promise.resolve().then(() => handlers[cmd](args));
  };
})();

// v3:ui-a (append-only): extra commands for the Super agents UI (cards, permissions, routes, messages) and
// `alignPrototype()`, which makes the demo data match the approved prototype frames for screenshot comparison.
(() => {
  const fx = window.__agentsFixture;
  if (!fx || fx.alignPrototype) return;
  const {now, agents, tasks, calls} = fx;
  const minute = 60_000;
  const clone = value => structuredClone(value);
  const find = id => {const found = agents.find(a => a.id === id);if (!found) throw 'agent_not_found';return found;};
  const changed = ids => window.__emit?.('agents-changed', {ids});
  const original = fx.handle.bind(fx);
  // Delegating handlers must not log the inner call twice.
  const quiet = (cmd, args) => {const mark = calls.length;const result = original(cmd, args);calls.splice(mark);return result;};
  const at = (h, m, dayOffset = 0) => Date.UTC(2026, 11, 1 + dayOffset, h, m);
  const msg = (id, from, to, kind, body, created, task_id = null) => ({id, from_agent:from, to_agent:to, kind, body, task_id, hop:0, chain:[from].filter(Boolean), created_at:created, read_at:null});
  const messages = [
    msg('m-olga-report', 'olga', null, 'report', 'Riepilogo di ieri: 3 attività chiuse, 1 decisione per te.', at(18, 0, -1)),
    msg('m-greta-report', 'greta', 'rodrigo', 'report', 'Ho rivisto la PR #214: 2 commenti, nessun blocco.', at(11, 40)),
    msg('m-rodrigo-report', 'rodrigo', 'olga', 'report', 'Resoconto della squadra: Greta, Bruno e Lia.', at(11, 52)),
    msg('m-gb-1', 'greta', 'bruno', 'message', 'La PR #214 tocca il login: puoi rifare i test end-to-end?', at(11, 29)),
    msg('m-gb-2', 'bruno', 'greta', 'message', 'Li metto in coda dopo quelli di Rodrigo.', at(11, 30)),
    msg('m-gb-3', 'greta', 'bruno', 'message', 'Perfetto, lo scrivo nella revisione.', at(11, 31)),
  ];
  const sessions = [
    {id:'codex:spalletta', source:'codex', title:'Spalletta e ganci', cwd:'C:\\Lavori\\Bambu studio', project_key:'C:/Lavori/Bambu studio', project_id:null,
      started_at:Date.UTC(2026, 10, 20, 9, 0), updated_at:Date.UTC(2026, 10, 28, 16, 20), status:'bloccata_limite', last_user_text:'continua',
      error:{code:'usage_limit', message:'Limite d’uso', resets_at:Date.UTC(2026, 11, 2, 17, 47)}, size_bytes:4_300_000},
  ];
  const packages = {
    'pkg-1':{id:'pkg-1', state:'proposed', errors:[], changes:[{op:'create', name:'Nadia', role:'Copy', reports_to:'rodrigo'}, {op:'update', agent_id:'bruno', reports_to:'greta'}]},
    'pkg-partial':{id:'pkg-partial', state:'proposed', errors:[], changes:[{op:'update', agent_id:'lia', reports_to:'olga'}, {op:'update', agent_id:'ettore', reports_to:'bruno'}]},
  };
  const mandates = [
    {id:'md-1', grantee:'rodrigo', scope:{actions:['create', 'train'], roles:['Test']}, limits:{max_agents:2, expires_at:Date.UTC(2026, 11, 8, 18, 0)},
      request_ref:{conversation_id:'team-chat', message_index:0}, created_at:now - 60 * minute, expires_at:Date.UTC(2026, 11, 8, 18, 0), revoked_at:null},
  ];
  const modes = {};
  // Phone windows per agent (piano §9): set by alignPrototype() or a test through x.phone.
  const phone = fx.phone = {};
  const sameBoss = (a, b) => (a.reports_to ?? null) === (b.reports_to ?? null);
  const pathUp = id => {const out = [];let node = agents.find(a => a.id === id);while (node) {out.push(node.id);node = agents.find(a => a.id === node.reports_to);}return out;};
  const extra = {
    agent_get:async ({id}) => {const info = await quiet('agent_get', {id});
      return {...info, mandates:clone(mandates.filter(m => m.grantee === id)), permission_mode:modes[id] || info.permission_mode || 'ask', phone_watch:clone(phone[id] ?? null)};},
    agent_permission_mode:({id}) => {find(id);return modes[id] || 'full';},
    set_agent_permission_mode:({id, mode}) => {find(id);if (!['ask', 'auto', 'full'].includes(mode)) throw 'invalid_mode';modes[id] = mode;changed([id]);return mode;},
    agent_mandate_revoke:({id}) => {const m = mandates.find(item => item.id === id);if (!m) throw 'mandate_not_found';
      m.revoked_at = now + minute;changed([m.grantee]);return clone(m);},
    agent_route:({from, to}) => {
      const a = find(from), b = find(to);
      if (sameBoss(a, b) || a.reports_to === b.id || b.reports_to === a.id) return {from, to, via:[]};
      const up = pathUp(from), down = pathUp(to), meet = up.find(id => down.includes(id));
      const via = meet ? [...up.slice(1, up.indexOf(meet) + 1), ...down.slice(1, down.indexOf(meet)).reverse()] : [...up.slice(1), ...down.slice(1).reverse()];
      return {from, to, via:via.filter(id => id !== from && id !== to)};
    },
    agent_messages:({id, with:other, limit = 50}) => clone(messages
      .filter(m => (m.from_agent === id || m.to_agent === id) && (other === undefined || m.from_agent === other || m.to_agent === other))
      .sort((x, y) => x.created_at - y.created_at).slice(-limit)),
    ext_sessions:({query = '', source, status, limit = 50} = {}) => clone(sessions
      .filter(s => (!source || s.source === source) && (!status || s.status === status) && (!query || s.title.toLowerCase().includes(String(query).toLowerCase())))
      .slice(0, limit)),
    pm_continue:({id, target}) => {const s = sessions.find(item => item.id === id);if (!s) throw 'session_not_found';
      if (!['aurachat', 'claude', 'wait'].includes(target)) throw 'invalid_target';
      return target === 'wait' ? {timer_id:'timer-1'} : target === 'aurachat' ? {conversation_id:'chat-rodrigo'} : {};},
    agent_package_get:({package_id}) => {if (!packages[package_id]) throw 'package_not_found';return clone(packages[package_id]);},
    agent_package_apply:({package_id}) => {const p = packages[package_id];if (!p) throw 'package_not_found';
      if (p.state !== 'proposed') return clone(p);
      if (package_id === 'pkg-partial') {p.state = 'partial';p.errors = [{index:1, op:'update', error:'agent_depth'}];}
      else {p.state = 'applied';p.errors = [];}
      return clone(p);},
    agent_package_reject:({package_id}) => {const p = packages[package_id];if (!p) throw 'package_not_found';p.state = 'rejected';return clone(p);},
    // Flow A: «Rilascia» on a project chat an agent follows.
    agent_release_chat:({conversation_id}) => {
      const chat = (window.__agentsData?.projects || []).flatMap(p => p.conversations).find(c => c.id === conversation_id);
      if (!chat?.agent_id) throw 'chat_not_followed';
      const released = chat.agent_id;chat.agent_id = null;
      return {conversation_id, released};
    },
    // The client registry: written by the agents' observer; the user corrects it and may add a client by hand.
    clients_list:() => clone(clients.filter(c => !c.deleted).map(({deleted, ...c}) => ({...c, traits:c.traits.filter(t => !t.removed)}))),
    client_create:({name, role}) => {const n = String(name || '').trim();if (!n) throw 'invalid_name';
      if (clients.some(o => !o.deleted && o.name.toLowerCase() === n.toLowerCase())) throw 'client_exists';
      const id = `c-new-${clients.length + 1}`;
      clients.push({id, name:n, role:String(role || '').trim(), created_by:null, created_at:fx.now, updated_at:fx.now, projects:[], traits:[]});
      clientsChanged([id]);return id;},
    client_update:({id, name, role}) => {const c = client(id);
      if (name !== undefined) {if (!String(name).trim()) throw 'invalid_name';if (clients.some(o => o !== c && !o.deleted && o.name.toLowerCase() === name.trim().toLowerCase())) throw 'client_exists';c.name = name.trim();}
      if (role !== undefined) c.role = String(role).trim();
      clientsChanged([id]);return null;},
    client_delete:({id}) => {client(id).deleted = true;clientsChanged([id]);return null;},
    client_trait_delete:({id}) => {const c = clients.find(o => o.traits.some(t => t.id === id));if (!c) throw 'trait_not_found';
      c.traits.find(t => t.id === id).removed = true;clientsChanged([c.id]);return null;},
    client_unlink:({id, project_id}) => {const c = client(id);c.projects = c.projects.filter(p => p !== project_id);clientsChanged([id]);return null;},
    agent_close_session:({conversation_id}) => ({conversation_id, closed:true}),
  };
  const clients = fx.clients = [];
  const client = id => {const c = clients.find(o => o.id === id && !o.deleted);if (!c) throw 'client_not_found';return c;};
  const clientsChanged = ids => window.__emit?.('clients-changed', {ids});
  fx.messages = messages;
  fx.sessions = sessions;
  fx.packages = packages;
  fx.mandates = mandates;
  fx.handle = (cmd, args = {}) => {
    if (!Object.hasOwn(extra, cmd)) return original(cmd, args);
    calls.push([cmd, clone(args)]);
    return Promise.resolve().then(() => extra[cmd](args));
  };
  // Prototype frames: sidebar Rodrigo/Greta/Bruno, Olga's 18:00 summary, Lia's palette question, Ettore paused since 24 Nov.
  fx.alignPrototype = () => {
    const get = id => agents.find(a => a.id === id);
    Object.assign(get('olga'), {activity:{kind:'idle'}, report_cadence:'daily@18:00', last_used_at:at(18, 0, -1),
      last_message:{text:'Riepilogo di ieri: 3 attività chiuse, 1 decisione per te.', at:at(18, 0, -1), from:'agent'}});
    Object.assign(get('rodrigo'), {follows:4});
    phone.rodrigo = {until:at(12, 20), opened_at:at(11, 50), chats:['chat-rodrigo']};
    Object.assign(get('greta'), {last_used_at:at(11, 40), last_message:{...get('greta').last_message, at:at(11, 40)}});
    Object.assign(get('bruno'), {last_used_at:at(10, 15)});
    Object.assign(get('lia'), {last_used_at:at(9, 30), last_message:{text:'2 domande sulla palette', at:at(9, 30), from:'agent'}});
    Object.assign(get('ettore'), {activity:{kind:'paused', since:Date.UTC(2026, 10, 24, 9, 0)}});
    tasks.rodrigo = [
      // The work row of the direct chat: started with the 11:50 message, «passo 3 di 7» from the chat's plan.
      {id:'t-r0', agent_id:'rodrigo', from_agent:null, title:'Spalletta e ganci', state:'running', project_id:null, conversation_id:'chat-rodrigo', note:'rileggo le foto dal telefono', created_at:at(11, 50), updated_at:at(11, 50)},
      {id:'t-r1', agent_id:'rodrigo', from_agent:null, title:'Avvisarti quando Codex si azzera', state:'queued', project_id:null, conversation_id:'chat-rodrigo', note:null, created_at:now, updated_at:now},
      {id:'t-r2', agent_id:'rodrigo', from_agent:null, title:'Riepilogo settimanale dei progetti', state:'queued', project_id:null, conversation_id:null, note:null, created_at:now, updated_at:now}];
    tasks.lia = [{id:'t-l1', agent_id:'lia', from_agent:'rodrigo', title:'Palette della pagina prezzi', state:'running', project_id:null, conversation_id:null, note:null, created_at:now, updated_at:now}];
  };
})();
