// Super agents cards inside the chat flow (v3:ui-a, contracts §4.6): dossier, report, agent_thread,
// team_package and mandate. A card event carries references plus a snapshot: the snapshot is the last known
// state, live state is read from the backend by reference, and every action is a backend command.
(() => {
  const ui = window.saAgents?.ui;
  if (!ui || typeof agentCards === 'undefined') return;
  const {h, ic, tx, count, call, errMsg, byId, listJoin, loc} = ui;
  const SOURCES = {codex:'Codex', claude:'Claude', copilot:'Copilot'};
  const sourceName = source => SOURCES[source] || String(source || '');
  const safeId = value => String(value).replace(/[^a-zA-Z0-9_-]/g, '_');
  const nameOf = id => byId(id)?.name || '';
  const avatarOf = (id, fallbackName) => {
    const agent = byId(id);
    return agentAvatar(agent || {id, name:fallbackName || '?', state:'active'}, {size:'sm', presence:false});
  };

  // Rebuilds a card only when what it shows changed, so focus and hover survive live updates.
  function paint(node, sig, build) {
    if (node._saSig === sig) return node;
    const focusKey = node.contains(document.activeElement) ? document.activeElement.closest('[data-sa-key]')?.dataset.saKey : null;
    node._saSig = sig;
    node.replaceChildren(...build().filter(Boolean));
    if (focusKey) node.querySelector(`[data-sa-key="${CSS.escape(focusKey)}"]`)?.focus({preventScroll:true});
    return node;
  }

  function shell(existing, type) {
    const node = existing || h('div', {class:'sa-card'});
    node.classList.add('sa-card');
    node.dataset.saCard = type;
    node._sa ||= {};
    return node;
  }

  // Re-runs the renderer on the same node once async data lands.
  function rerender(node) {
    if (node.isConnected && node._cardEvent) agentCards.render(node._cardEvent, node);
  }

  function errorLine(text) {
    return text ? h('p', {class:'sa-field-err', role:'alert', text}) : null;
  }

  function pill(tone, glyph, text) {
    return h('span', {class:`sa-pill ${tone}`}, glyph ? ic(glyph) : null, text);
  }

  async function act(node, key, run) {
    const st = node._sa;
    if (st.busy) return;
    st.busy = key;st.error = '';
    node._saSig = '';rerender(node);
    try {await run();} catch (error) {st.error = errMsg(error);}
    st.busy = '';
    node._saSig = '';rerender(node);
  }

  function button(node, key, cls, label, onclick) {
    const busy = node._sa.busy === key;
    return h('button', {type:'button', class:`sa-btn ${cls}${busy ? ' is-busy' : ''}`, dataset:{saKey:key}, disabled:!!node._sa.busy,
      'aria-busy':busy ? 'true' : null, onclick}, label);
  }

  const time = ms => ms ? h('time', {datetime:new Date(ms).toISOString(), text:ui.shortTime(ms)}) : null;
  const weekdayShort = ms => new Intl.DateTimeFormat(loc(), {weekday:'short', day:'numeric', month:'short'}).format(ms).replace(/\./g, '');
  const weekdayLong = ms => new Intl.DateTimeFormat(loc(), {weekday:'long'}).format(ms);
  const at = ms => tx('agents.time.at', {time:ui.hm(ms)});
  function bytes(size) {
    const number = new Intl.NumberFormat(loc(), {maximumFractionDigits:1});
    if (size >= 1_048_576) return `${number.format(size / 1_048_576)} MB`;
    return `${number.format(Math.max(1, Math.round(size / 1024)))} KB`;
  }

  // ===== dossier: an external session (Codex / Claude / Copilot) the PM can continue =====
  // The shown state stays until the new read lands; a failed refresh keeps the last live state.
  function loadLive(node, card) {
    const st = node._sa;
    const seq = st.liveSeq = (st.liveSeq || 0) + 1;
    call('ext_sessions', {query:card.title || '', source:card.source, limit:20})
      .then(list => {if (seq === st.liveSeq) st.live = (Array.isArray(list) ? list : []).find(item => item.id === card.session_id) || null;},
        () => {if (seq === st.liveSeq && st.live === undefined) st.live = null;})
      .finally(() => {if (seq === st.liveSeq) {node._saSig = '';rerender(node);}});
  }

  function dossier(event, existing) {
    const node = shell(existing, 'dossier');
    const card = event.card || {};
    const st = node._sa;
    if (!('live' in st) && card.session_id) {
      st.live = undefined;
      loadLive(node, card);
    }
    const s = {...card, ...(st.live || {})};
    const quota = card.quota || null;
    const resets = quota?.resets_at || s.error?.resets_at || null;
    const decision = st.result || card.decision || null;
    const stopped = s.status === 'bloccata_limite' || s.status === 'interrotta';
    const sig = JSON.stringify([s, quota, decision, st.busy, st.error, loc()]);
    return paint(node, sig, () => {
      const status = {
        bloccata_limite:pill('err', 'ban', tx('agents.card.dossier.status.bloccata_limite')),
        interrotta:pill('wait', 'alert', tx('agents.card.dossier.status.interrotta')),
        in_corso:pill('acc', null, tx('agents.card.dossier.status.in_corso')),
        conclusa:pill('ok', 'check', tx('agents.card.dossier.status.conclusa')),
      }[s.status] || null;
      const projectName = typeof card.project === 'string' ? card.project : card.project?.name;
      const folder = String(s.cwd || '').split(/[\\/]/).filter(Boolean).pop();
      const place = projectName ? tx('agents.card.dossier.project', {name:projectName}) : folder ? tx('agents.card.dossier.folder', {name:folder}) : '';
      const sub = [place, s.updated_at ? tx('agents.card.dossier.last_try', {date:ui.longDay(s.updated_at)}) : ''].filter(Boolean).join(' · ');
      const facts = [];
      if (quota && quota.used_percent != null) {
        const window = ['5h', '7d', 'credits'].includes(quota.window) ? quota.window : 'unknown';
        facts.push(h('dt', {text:tx(`agents.card.dossier.window_${window}`)}),
          h('dd', {}, h('span', {class:'sa-num', text:`${Math.round(quota.used_percent)}%`}),
            resets ? ` · ${tx('agents.card.dossier.resets', {when:`${weekdayShort(resets)} ${at(resets)}`})}` : ''));
      } else if (s.error?.message) {
        facts.push(h('dt', {text:tx('agents.card.dossier.error')}), h('dd', {text:s.error.message}));
      }
      if (s.last_user_text) {
        facts.push(h('dt', {text:tx('agents.card.dossier.last_message')}),
          h('dd', {text:tx(stopped ? 'agents.card.dossier.unanswered' : 'agents.card.dossier.quoted', {text:s.last_user_text})}));
      }
      if (s.size_bytes) facts.push(h('dt', {text:tx('agents.card.dossier.context')}), h('dd', {text:tx('agents.card.dossier.transcript', {size:bytes(s.size_bytes)})}));
      const source = sourceName(s.source);
      const choose = target => act(node, `pm-${target}`, async () => {
        const result = await call('pm_continue', {id:card.session_id, target});
        st.result = {target, ...(result && typeof result === 'object' ? result : {})};
        const conversation = st.result.conversation_id;
        if (target !== 'wait' && conversation && conversation !== ui.activeConversationId()) await ui.openConversationById(conversation);
      });
      let footer;
      if (decision) {
        const open = decision.conversation_id && decision.conversation_id !== ui.activeConversationId()
          ? h('button', {type:'button', class:'sa-link', dataset:{saKey:'pm-open'}, text:tx('agents.card.dossier.open_chat'), onclick:() => ui.openConversationById(decision.conversation_id)}) : null;
        const text = decision.target === 'wait'
          ? resets ? tx('agents.card.dossier.done_wait_at', {source, when:`${weekdayLong(resets)} ${at(resets)}`}) : tx('agents.card.dossier.done_wait', {source})
          : decision.target === 'claude' ? tx('agents.card.dossier.done_claude') : tx('agents.card.dossier.done_here');
        footer = h('div', {class:'sa-actions sa-decided'}, pill(decision.target === 'wait' ? 'wait' : 'ok', decision.target === 'wait' ? 'clock' : 'check', text), open);
      } else if (stopped && card.session_id) {
        footer = h('div', {class:'sa-actions'},
          button(node, 'pm-aurachat', 'primary', tx('agents.card.dossier.continue_here'), () => choose('aurachat')),
          button(node, 'pm-wait', 'secondary', resets
            ? tx('agents.card.dossier.resume_at', {source, when:`${weekdayLong(resets)} ${at(resets)}`})
            : tx('agents.card.dossier.resume_later', {source}), () => choose('wait')),
          s.source === 'claude' ? null : button(node, 'pm-claude', 'ghost', tx('agents.card.dossier.open_claude'), () => choose('claude')));
      }
      return [
        h('div', {class:'sa-pc-head'}, source ? h('span', {class:'sa-tool-tag', text:source}) : null, h('span', {class:'sa-pc-title', text:s.title || card.title || ''}), status),
        sub ? h('div', {class:'sa-pc-sub', text:sub}) : null,
        facts.length ? h('dl', {class:'sa-facts'}, ...facts) : null,
        footer,
        errorLine(st.error),
      ];
    });
  }

  // ===== report: a boss summarising its team, upwards =====
  function report(event, existing) {
    const node = shell(existing, 'report');
    const card = event.card || {};
    const rows = Array.isArray(card.rows) ? card.rows : [];
    const who = [card.agent_id, card.to_agent, ...rows.map(row => row.agent_id)].map(id => {const a = byId(id);return a ? [a.id, a.name, a.avatar_text, a.avatar_color, a.avatar_url, a.state] : id;});
    const sig = JSON.stringify([card, event.at, who, loc()]);
    return paint(node, sig, () => {
      const to = card.to_agent ? nameOf(card.to_agent) || card.to_agent : '';
      const title = card.to_agent ? tx('agents.card.report.title', {name:to}) : tx('agents.card.report.title_you');
      return [
        h('div', {class:'sa-pc-head'}, card.agent_id ? avatarOf(card.agent_id) : null, h('span', {class:'sa-pc-title', text:title}), time(event.at || card.at)),
        h('ul', {class:'sa-rep'}, ...rows.map(row => {
          const name = nameOf(row.agent_id) || row.name || row.agent_id || '';
          const parts = [row.done, row.doing, row.blocked].filter(Boolean).join(' · ');
          return h('li', {}, avatarOf(row.agent_id, name),
            h('span', {},
              byId(row.agent_id)
                ? h('button', {type:'button', class:'sa-rep-name', dataset:{saKey:`rep-${row.agent_id}`}, title:tx('agents.card.report.open', {name}),
                  onclick:() => ui.openAgentChat(row.agent_id, 'direct')}, name)
                : h('b', {text:name}),
              ` ${parts}`));
        })),
        h('div', {class:'sa-pc-foot', text:[count('agents.card.report.summary', rows.length), card.to_agent ? tx('agents.card.report.no_notice') : ''].filter(Boolean).join(' · ')}),
      ];
    });
  }

  // ===== agent_thread: messages between two agents, one compact row that opens =====
  function thread(event, existing) {
    const node = shell(existing, 'agent_thread');
    const card = event.card || {};
    const st = node._sa;
    st.open ??= false;
    if (st.open && st.messages === undefined && !st.loading) {
      st.loading = true;
      call('agent_messages', {id:card.from, with:card.to, limit:50})
        .then(list => {
          const pair = new Set([card.from, card.to]);
          st.messages = (Array.isArray(list) ? list : [])
            .filter(m => pair.has(m.from_agent) && pair.has(m.to_agent) && m.from_agent !== m.to_agent && (!card.task_id || m.task_id === card.task_id))
            .sort((a, b) => a.created_at - b.created_at);
          st.error = '';
        }, error => {st.messages = null;st.error = errMsg(error);})
        .finally(() => {st.loading = false;node._saSig = '';rerender(node);});
    }
    const from = byId(card.from), to = byId(card.to);
    st.openMsgs ||= new Set();
    const sig = JSON.stringify([card, st.open, st.loading, st.messages, st.error, [...st.openMsgs], [from, to].map(a => a && [a.name, a.avatar_text, a.avatar_color, a.avatar_url, a.reports_to]), loc()]);
    return paint(node, sig, () => {
      const listId = `sa-th-${safeId(event.id || `${card.from}-${card.to}`)}`;
      const total = Array.isArray(st.messages) ? st.messages.length : card.count || 0;
      const toggle = h('button', {type:'button', class:'sa-thread', 'aria-expanded':String(st.open), 'aria-controls':listId, dataset:{saKey:'thread'},
        onclick:() => {st.open = !st.open;if (st.open && st.messages === null) st.messages = undefined;node._saSig = '';rerender(node);}},
      h('span', {class:'sa-pair'}, avatarOf(card.from), avatarOf(card.to)),
      h('span', {class:'sa-grow'}, h('b', {text:`${from?.name || card.from} ↔ ${to?.name || card.to}`}), ` · ${count('agents.card.thread.messages', total)}`),
      time(card.last_at),
      ic('down'));
      let body = null;
      if (st.open) {
        body = h('div', {class:'sa-tmsgs', id:listId},
          st.loading && !st.messages ? h('p', {class:'sa-note-s', text:tx('agents.loading')}) : null,
          Array.isArray(st.messages) && !st.messages.length ? h('p', {class:'sa-note-s', text:tx('agents.card.thread.empty')}) : null,
          ...(st.messages || []).map(m => {
            const note = ui.reportNote({kind:m.kind, body:String(m.body || '').trim()});
            const kind = ui.noteKind(note, m.task_id);
            const open = st.openMsgs.has(m.id);
            const flip = () => {if (!st.openMsgs.delete(m.id)) st.openMsgs.add(m.id);node._saSig = '';rerender(node);};
            return h('div', {class:'sa-tmsg'}, avatarOf(m.from_agent),
              h('div', {class:'sa-tmsg__main'},
                h('div', {class:'sa-tmsg__head'}, h('b', {text:nameOf(m.from_agent) || m.from_agent}),
                  kind ? h('span', {class:`sa-pill ${kind.tone}`, text:kind.label}) : null, time(m.created_at)),
                note.title ? h('p', {class:'sa-note__title', text:note.title}) : null,
                ...ui.clampedText(note.body, open, flip, `tmsg-${m.id}`)));
          }));
      }
      let foot = '';
      if (from && to) {
        if ((from.reports_to || null) === (to.reports_to || null)) foot = tx('agents.card.thread.colleagues');
        else if (from.reports_to === to.id || to.reports_to === from.id) foot = tx('agents.card.thread.boss');
      }
      return [toggle, body, errorLine(st.error), foot ? h('div', {class:'sa-pc-foot', text:foot}) : null];
    });
  }

  // ===== team_package: several manage_agents changes, applied together =====
  const decidingPackages = new Set();
  function describeChange(change, refs) {
    if (!change || typeof change !== 'object') return {title:String(change || '')};
    const op = change.op || change.action || change.kind;
    const summary = change.text || change.summary || change.title;
    if (!op || (summary && !change.draft && !change.patch)) return {title:summary || ''};
    const create = op === 'create';
    const fields = (create ? change.draft : change.patch) || change;
    const id = change.agent_id || change.id;
    const name = (create ? fields.name : nameOf(id) || id || change.name) || '';
    const to = fields.reports_to;
    const boss = to ? refs.get(to) || nameOf(to) || to : tx('agents.you_lower');
    const action = ['create','move','pause','resume','train','delete'].includes(op) ? op : 'update';
    const title = tx(`agents.card.package.${action}`, {name, boss});
    const details = [];
    const field = (key, value) => details.push(`${tx(`agents.field.${key}`)}: ${value ?? '—'}`);
    if (!create && change.patch?.name) field('name', fields.name);
    if ('role' in fields && !fields.role && !create) field('role', null);
    if (action !== 'move' && (create || 'reports_to' in fields)) details.push(tx('agents.meta.reports_to', {name:boss}));
    const cadence = fields.report_cadence ?? (create ? 'on_task' : '');
    if (cadence) {
      const daily = /^daily@(\d{2}:\d{2})$/.exec(cadence);
      field('reports', daily ? tx('agents.cadence.daily', {time:daily[1]})
        : ['on_task','on_decision'].includes(cadence) ? tx(`agents.cadence.${cadence}`) : cadence);
    }
    if ('intro' in fields && (fields.intro || !create)) field('intro', fields.intro || null);
    if ('tags' in fields) {
      const tags = Array.isArray(fields.tags) ? fields.tags : String(fields.tags || '').split(',').map(tag => tag.trim()).filter(Boolean);
      if (tags.length || !create) field('tags', tags.join(', ') || null);
    }
    if (fields.avatar_text) field('monogram', fields.avatar_text);
    if (fields.avatar_color) field('color', fields.avatar_color);
    if (fields.position != null) field('position', fields.position);
    if ('model' in fields) field('model', fields.model || tx('agents.field.model_default'));
    if ('budget' in fields) {
      const budget = fields.budget || {};
      if (budget.daily_tokens != null) field('daily_tokens', budget.daily_tokens.toLocaleString(loc()));
      if (budget.monthly_cost != null) field('monthly_cost', budget.monthly_cost.toLocaleString(loc(), {maximumFractionDigits:20}));
      if (budget.daily_tokens == null && budget.monthly_cost == null) field('budget', tx('agents.field.no_limit'));
    }
    return {title, role:fields.role, detail:details.join(' · ')};
  }

  function teamPackage(event, existing) {
    const node = shell(existing, 'team_package');
    const card = event.card || {};
    const st = node._sa;
    const id = card.package_id;
    const live = st.decided && st.decided.id === id ? st.decided : id ? ui.packageById(id) : null;
    if (live && ['applied','rejected','partial'].includes(live.state)) st.decided = live;
    const state = live?.state ?? (['applied','rejected','partial'].includes(card.state) ? card.state : null);
    const changes = live?.changes ?? card.changes ?? [];
    const errors = live?.errors ?? card.errors ?? [];
    const deciding = decidingPackages.has(id);
    const refs = new Map(changes.filter(c => c?.ref).map(c => [`ref:${c.ref}`, c.draft?.name || c.name]));
    const rows = changes.map(change => describeChange(change, refs));
    const sig = JSON.stringify([id, state, live === null, deciding, rows, errors, st.busy, st.error, loc()]);
    return paint(node, sig, () => {
      const byIndex = new Map();
      const general = [];
      errors.forEach(error => {
        const index = Number.isInteger(error?.index) ? error.index : Number.isInteger(error?.change) ? error.change : null;
        const text = errMsg(error?.error ?? error?.code ?? error?.message ?? error);
        if (index != null) byIndex.set(index, text); else general.push(text);
      });
      const tone = {proposed:['acc', null], applied:['ok', 'check'], rejected:['', 'ban'], partial:['wait', 'alert']}[state] || ['acc', null];
      const run = cmd => act(node, cmd, async () => {
        if (decidingPackages.has(id) || ui.packageById(id)?.state !== 'proposed') return;
        decidingPackages.add(id);
        try {await call(cmd, {package_id:id});}
        finally {decidingPackages.delete(id);ui.refreshPackage(id);}
      });
      const actions = state === 'proposed' && !deciding
        ? h('div', {class:'sa-actions'}, button(node, 'agent_package_apply', 'primary', tx('agents.card.package.apply'), () => run('agent_package_apply')),
          button(node, 'agent_package_reject', 'ghost', tx('agents.card.package.reject'), () => run('agent_package_reject')))
        : null;
      return [
        h('div', {class:'sa-pc-head'}, h('span', {class:'sa-pc-title', text:count('agents.card.package.title', changes.length)}),
          h('span', {role:'status'}, pill(tone[0], tone[1], tx(state ? `agents.card.package.state.${state}` : live === null ? 'agents.card.package.unavailable' : 'agents.card.package.checking')))),
        h('ul', {class:'sa-changes'}, ...rows.map(({title, role, detail}, index) => {
          const error = byIndex.get(index);
          const dot = error ? 'err' : state === 'applied' || state === 'partial' ? 'ok' : '';
          return h('li', {}, h('span', {class:`sa-sdot${dot ? ` ${dot}` : ''}`, 'aria-hidden':'true'}),
            h('span', {class:'sa-grow'}, h('b', {text:title}), role ? ` · ${role}` : null,
              detail ? h('span', {class:'sa-change-detail', text:detail}) : null, error ? h('small', {class:'sa-change-err', text:error}) : null));
        })),
        ...general.map(errorLine),
        actions ? h('p', {class:'sa-pc-note', text:tx('agents.card.package.note')}) : null,
        actions,
        !state && live === null && id ? button(node, 'package-refresh', 'ghost', tx('agents.retry'), () => ui.refreshPackage(id)) : null,
        errorLine(st.error),
      ];
    });
  }

  // ===== mandate: what you allowed an agent to do for you, revocable =====
  function mandate(event, existing) {
    const node = shell(existing, 'mandate');
    const card = event.card || {};
    const st = node._sa;
    if (!('live' in st) && card.grantee && card.mandate_id) {
      st.live = undefined;
      call('agent_get', {id:card.grantee})
        .then(info => {st.live = (info?.mandates || []).find(item => item.id === card.mandate_id) || null;}, () => {st.live = null;})
        .finally(() => {node._saSig = '';rerender(node);});
    }
    const live = st.revoked || st.live || null;
    const scope = live?.scope || card.scope || {};
    const limits = live?.limits || card.limits || {};
    const expires = live?.expires_at ?? limits.expires_at ?? null;
    const state = live?.revoked_at ? 'revoked' : expires && expires < Date.now() ? 'expired' : live ? 'active' : card.state || 'active';
    const grantee = byId(card.grantee);
    const sig = JSON.stringify([card, scope, limits, state, st.busy, st.error, grantee && [grantee.name, grantee.avatar_text, grantee.avatar_color, grantee.avatar_url], (scope.agents || []).map(nameOf), loc()]);
    return paint(node, sig, () => {
      const actions = (scope.actions || []).map(action => tx(`agents.card.mandate.action.${action}`));
      const targets = [];
      if (scope.agents?.length) targets.push(listJoin(scope.agents.map(id => nameOf(id) || id)));
      if (scope.roles?.length) targets.push(tx('agents.card.mandate.roles', {roles:listJoin(scope.roles)}));
      if (scope.project_id) targets.push(tx('agents.card.mandate.project', {name:ui.projectName(scope.project_id) || scope.project_id}));
      const bounds = [];
      if (limits.max_agents != null) bounds.push(count('agents.card.mandate.max_agents', limits.max_agents));
      if (expires) bounds.push(tx('agents.card.mandate.until', {date:ui.longDay(expires)}));
      const tone = {active:['acc', null], revoked:['', 'ban'], expired:['', 'clock']}[state] || ['acc', null];
      return [
        h('div', {class:'sa-pc-head'}, avatarOf(card.grantee), h('span', {class:'sa-pc-title', text:tx('agents.card.mandate.title', {name:grantee?.name || card.grantee || ''})}),
          pill(tone[0], tone[1], tx(`agents.card.mandate.state.${state}`))),
        h('dl', {class:'sa-facts'},
          h('dt', {text:tx('agents.card.mandate.can')}), h('dd', {text:actions.length ? listJoin(actions) : '–'}),
          h('dt', {text:tx('agents.card.mandate.on')}), h('dd', {text:targets.length ? targets.join(' · ') : tx('agents.card.mandate.whole_team')}),
          h('dt', {text:tx('agents.card.mandate.limits')}), h('dd', {text:bounds.length ? bounds.join(' · ') : tx('agents.card.mandate.no_limits')})),
        h('p', {class:'sa-pc-note', text:tx('agents.card.mandate.note')}),
        state === 'active' ? h('div', {class:'sa-actions'}, button(node, 'mandate-revoke', 'danger sm', tx('agents.card.mandate.revoke'), () => act(node, 'mandate-revoke', async () => {
          const result = await call('agent_mandate_revoke', {id:card.mandate_id});
          st.revoked = result && typeof result === 'object' && result.revoked_at ? result : {...(st.live || {}), scope, limits, revoked_at:Date.now()};
        }))) : null,
        errorLine(st.error),
      ];
    });
  }

  // A registry scan changed these external sessions: the dossier cards on screen reread them.
  try {
    const win = window.__TAURI__?.window?.getCurrentWindow?.();
    Promise.resolve(win?.listen?.('ext-sessions-changed', ({payload}) => {
      const ids = Array.isArray(payload?.ids) ? payload.ids : null;
      document.querySelectorAll('.sa-card[data-sa-card="dossier"]').forEach(node => {
        const card = node._cardEvent?.card;
        if (node.isConnected && card?.session_id && node._sa && 'live' in node._sa && (!ids || ids.includes(card.session_id))) loadLive(node, card);
      });
    })).catch(() => {});
  } catch {}

  // ===== agent_reply: a Super agent mentioned with `@` answers in this chat (contracts §12) =====
  // The snapshot names the agent even after it is deleted; the live roster wins while it exists.
  function agentReply(event, existing) {
    const node = shell(existing, 'agent_reply');
    node.classList.add('sa-reply');
    const card = event.card || {};
    const live = byId(card.agent_id);
    const agent = live || {id:card.agent_id, name:card.name || card.agent_id || '?', role:card.role || '', avatar_text:card.avatar_text, avatar_color:card.avatar_color, state:'active'};
    const status = String(card.status || 'answered');
    const sig = JSON.stringify([card, live && [live.name, live.role, live.avatar_text, live.avatar_color, live.avatar_url], loc()]);
    node.setAttribute('aria-busy', status === 'running' ? 'true' : 'false');
    return paint(node, sig, () => {
      const name = agent.name;
      const body = card.text ? h('div', {class:'sa-reply-text markdown'}) : null;
      if (body) {if (typeof renderMarkdown === 'function') renderMarkdown(body, card.text);else body.textContent = card.text;}
      const note = {
        running:['acc', null, 'agents.card.reply.running'], handed_off:['acc', 'msg', 'agents.card.reply.handed_off'],
        paused:['', 'pause', 'agents.card.reply.paused'], blocked:['wait', 'alert', 'agents.card.reply.blocked'],
        deleted:['', 'ban', 'agents.card.reply.deleted'], failed:['err', 'alert', 'agents.card.reply.failed'],
      }[status];
      const line = note ? h('p', {class:`sa-reply-note ${note[0]}`, role:status === 'failed' ? 'alert' : null},
        note[1] ? ic(note[1]) : null,
        h('span', {text:[tx(note[2], {name}), status === 'failed' && card.error ? errMsg(card.error) : ''].filter(Boolean).join(' · ')}),
        status === 'running' ? h('span', {class:'agent-dots', 'aria-hidden':'true'}, h('i'), h('i'), h('i')) : null) : null;
      const open = live ? h('button', {type:'button', class:'sa-reply-open', dataset:{saKey:'reply-open'},
        onclick:() => ui.openAgentChat(card.agent_id, 'direct')}, tx('agents.card.reply.open', {name}), ic('right')) : null;
      return [
        h('div', {class:'sa-reply-head'}, agentAvatar(agent, {presence:false}),
          h('div', {class:'sa-reply-who'}, h('b', {text:name}), agent.role ? h('span', {text:agent.role}) : null)),
        body, line, open,
      ];
    });
  }

  // ===== review: a boss's verdict on a followed chat, then «ready for you» at the top of the chain =====
  // The message already carries the comment or the summary: the card only states the outcome, in one strip.
  function review(event, existing) {
    const node = shell(existing, 'review');
    node.classList.add('sa-review');
    const card = event.card || {};
    const status = String(card.status || 'approved');
    return paint(node, JSON.stringify([card, loc()]), () => {
      const meta = text => h('span', {class:'sa-review__meta', text});
      const names = list => (Array.isArray(list) ? list : []).filter(Boolean);
      const round = Number(card.round) || 0, max = Number(card.max_rounds) || 0;
      const rounds = round > 1 && max ? meta(tx('agents.card.review.round', {n:round, max})) : null;
      if (status === 'ready') {
        const by = names(card.approved_by), skipped = names(card.skipped);
        return [pill('ok', 'checks', tx('agents.card.review.ready')),
          by.length ? meta(tx('agents.card.review.approved_by', {names:listJoin(by)})) : null,
          skipped.length ? meta(tx('agents.card.review.skipped', {names:listJoin(skipped)})) : null, rounds];
      }
      if (status === 'stuck') {
        const reason = ['failed', 'unclear', 'rounds'].includes(card.reason) ? card.reason : 'unclear';
        return [pill('wait', 'alert', tx(`agents.card.review.reason.${reason}`)), reason === 'rounds' ? null : rounds];
      }
      return [pill('ok', 'check', tx('agents.card.review.approved')), rounds];
    });
  }

  agentCards.register('agent_project_chat', (event, existing) => {
    const node = shell(existing, 'agent_project_chat'), card = event.card;
    const found = findConversation(card.conversation_id);
    const title = found?.conversation.title || card.title || tx('sidebar.new_chat');
    return paint(node, JSON.stringify([title, !!found, loc(), node._sa.busy, node._sa.error]), () => [
      h('strong', {text:title}),
      found ? button(node, 'project-chat-open', 'ghost', tx('tasks.open_chat'),
        () => act(node, 'project-chat-open', () => ui.openConversationById(card.conversation_id)))
        : h('span', {class:'sa-muted', text:tx('errors.conversation_not_found')}),
      errorLine(node._sa.error),
    ]);
  });
  agentCards.register('dossier', dossier);
  agentCards.register('report', report);
  agentCards.register('agent_thread', thread);
  agentCards.register('team_package', teamPackage);
  agentCards.register('mandate', mandate);
  agentCards.register('agent_reply', agentReply);
  agentCards.register('review', review);
})();
