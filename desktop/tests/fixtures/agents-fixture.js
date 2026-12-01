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
    unread:0, last_message:null, follows:0, rules:0, profile_version:0, budget:{used_today_tokens:0}, ...extra,
  });
  const agents = [
    agent('olga', 'Olga', 'Product Owner', '#E0B33F', {position:0, rules:6, profile_version:3, follows:2, last_used_at:now - 3 * 60 * minute,
      activity:{kind:'queued', queued:1}, report_cadence:'daily@18:00',
      last_message:{text:'Riepilogo per te alle 18:00', at:now - 3 * 60 * minute, from:'agent'}}),
    agent('rodrigo', 'Rodrigo', 'Project Manager', '#8B3FE0', {position:1, reports_to:'olga', rules:14, profile_version:7, follows:3, unread:2,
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
  const handlers = {
    agents_list:() => clone([...agents].sort((a, b) => a.position - b.position)),
    agent_get:({id}) => {const a = find(id);return clone({agent:a, profile:profiles[id] || null, tasks:tasks[id] || [], follows:[], mandates:[], permission_mode:'ask', reports:agents.filter(x => x.reports_to === id)});},
    agent_create:({draft}) => {
      if (!draft?.name?.trim()) throw 'name_required';
      const id = `a_${agents.length + 1}`;
      agents.push(agent(id, draft.name.trim(), draft.role || '', draft.avatar_color || '#8B3FE0', {...draft, position:agents.length, last_used_at:now + 1}));
      changed([id]);return clone(find(id));
    },
    agent_update:({id, patch}) => {
      const a = find(id);
      if ('avatar_color' in patch && !/^#[0-9A-F]{6}$/.test(patch.avatar_color)) throw 'invalid_color';
      if ('reports_to' in patch && patch.reports_to) {
        if (branch(id).has(patch.reports_to)) throw 'agent_cycle';
        if (depth(patch.reports_to) + 1 + height(id) > 4) throw 'agent_depth';
      }
      Object.assign(a, patch, {updated_at:now + 1});changed([id]);return clone(a);
    },
    agent_set_state:({id, state}) => {const a = find(id);a.state = state;a.activity = {kind:state === 'active' ? 'idle' : 'paused'};changed([id]);return clone(a);},
    agent_delete_preview:({id}) => {const a = find(id), boss = agents.find(x => x.id === a.reports_to);
      return {reassigned:agents.filter(x => x.reports_to === id).map(x => ({id:x.id, name:x.name})), new_boss:boss ? {id:boss.id, name:boss.name} : null};},
    agent_delete:({id}) => {const a = find(id), moved = agents.filter(x => x.reports_to === id);
      moved.forEach(x => {x.reports_to = a.reports_to;});agents.splice(agents.indexOf(a), 1);changed([id, ...moved.map(x => x.id)]);return {reassigned:moved.map(x => x.id)};},
    agent_open_chat:({id, kind}) => kind === 'training' ? find(id).training_chat_id : find(id).direct_chat_id,
    team_chat_open:() => 'team-chat',
    agents_org:() => ({nodes:agents.map(a => ({id:a.id, reports_to:a.reports_to, depth:depth(a.id)})), max_depth:4}),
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
    now, agents, profiles, tasks, calls,
    handle(cmd, args = {}) {
      if (!Object.hasOwn(handlers, cmd)) return undefined;
      calls.push([cmd, clone(args)]);
      return Promise.resolve().then(() => handlers[cmd](args));
    },
  };
})();
