// v3:grill — training view (piano §8). The training chat is the common chat view: this file only adds the two
// cards of contracts §4.6 («profile_proposal», «training_exercise») and, in training chats, the composer placeholder
// and the «Interrogami» / «Esercitazione» chips. Cards keep a snapshot; live state and every decision stay in the
// backend (agent_profile_* and agent_examples_*), this file reads, draws and forwards clicks.
const training = {cache:new Map(), busy:new Set(), errors:new Map()};

// One cached read per key; when it lands, the cards of that agent (and the composer) repaint themselves.
function trainingData(key, cmd, args) {
  let entry = training.cache.get(key);
  if (!entry) training.cache.set(key, entry = {value:null, error:null, ready:false, loading:false, stale:true});
  if (entry.stale && !entry.loading) {
    entry.loading = true;entry.stale = false;
    Promise.resolve().then(() => invoke(cmd, args))
      .then(value => {entry.value = value ?? null;entry.ready = true;entry.error = null;})
      .catch(error => {entry.error = typeof localizeError === 'function' ? localizeError(error) : String(error);})
      .finally(() => {entry.loading = false;if (training.cache.get(key) === entry) trainingRefresh(key);});
  }
  return entry;
}

function trainingRefresh(key) {
  if (key === 'agents') {if (typeof updateComposerControls === 'function') updateComposerControls();return;}
  const agentId = key.slice(key.indexOf(':') + 1);
  document.querySelectorAll('.tcard[data-agent]').forEach(node => {
    if (node.dataset.agent === agentId && node._trainingEvent) trainingPaint(node, node._trainingEvent);
  });
}

function trainingEl(tag, cls = '', text = '') {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text) el.textContent = text;
  return el;
}

function trainingButton(cls, label, action, icon) {
  const button = trainingEl('button', cls);button.type = 'button';
  if (icon) button.append(grillIcon(icon));
  button.append(label);
  button.onclick = action;
  return button;
}

function trainingPill(cls, label, icon) {
  const pill = trainingEl('span', `pill ${cls}`.trim());
  if (icon) pill.append(grillIcon(icon));
  pill.append(label);
  return pill;
}

function trainingDate(at) {
  const date = new Date(at);
  return `${date.toLocaleDateString(lang, {day:'numeric', month:'long'})}, ${date.toLocaleTimeString(lang, {hour:'2-digit', minute:'2-digit'})}`;
}

// A click runs once; while it runs the buttons of that card keep focus but stop answering (aria-disabled).
async function trainingAct(node, key, cmd, args) {
  if (training.busy.has(key)) return;
  training.busy.add(key);training.errors.delete(key);
  trainingPaint(node, node._trainingEvent);
  try {
    await invoke(cmd, args);
    training.cache.forEach((entry, cacheKey) => {if (cacheKey.endsWith(`:${args.id}`)) entry.stale = true;});
  } catch (error) {
    training.errors.set(key, typeof localizeError === 'function' ? localizeError(error) : String(error));
  } finally {
    training.busy.delete(key);
    trainingRefresh(`any:${args.id}`);
  }
}

function trainingErrorRow(message, retry) {
  const row = trainingEl('div', 'g-error');
  row.setAttribute('role', 'alert');
  row.append(grillIcon('alert'), trainingEl('span', '', message));
  if (retry) row.append(trainingButton('link-btn', t('training.retry'), retry));
  return row;
}

function trainingPaint(node, event) {
  if (event?.card?.type === 'profile_proposal') trainingPaintProposal(node, event.card);
  else if (event?.card?.type === 'training_exercise') trainingPaintExercise(node, event.card);
}

function trainingRender(event, existing) {
  const node = existing || trainingEl('section', 'tcard panel-card grill-ui');
  node._trainingEvent = event;
  node.dataset.agent = event?.card?.agent_id || '';
  trainingPaint(node, event);
  return node;
}

// --- «profile_proposal»: the diff of one profile version, with its live state and actions ---

function trainingDiffRow(item, rules) {
  const op = item.op === 'remove' ? 'del' : item.op === 'add' ? 'add' : 'chg';
  const row = trainingEl('div', op);
  const text = trainingEl('span', '', item.text ?? item.after ?? item.before ?? '');
  const source = rules.get(item.rule_id)?.source_refs?.[0]?.label;
  const note = source || (op === 'chg' && item.before ? planText('training.profile.before', {text:item.before}) : '');
  if (note) text.append(trainingEl('small', '', note));
  row.append(trainingEl('b', '', op === 'add' ? '+' : op === 'del' ? '−' : '~'), text);
  return row;
}

function trainingPaintProposal(node, card) {
  const agentId = card.agent_id, entry = trainingData(`versions:${agentId}`, 'agent_profile_versions', {id:agentId});
  const live = Array.isArray(entry.value) ? entry.value.find(item => item.id === card.version_id) : null;
  const version = live?.version ?? card.version ?? 0, state = live?.state || card.state || 'draft';
  const diff = live?.diff?.length ? live.diff : Array.isArray(card.diff) ? card.diff : [];
  const rules = new Map((live?.rules || []).map(rule => [rule.id, rule]));
  const key = `profile:${card.version_id}`, busy = training.busy.has(key), args = {id:agentId, version_id:card.version_id};
  node.dataset.state = state;
  node.setAttribute('aria-busy', String(busy));

  const head = trainingEl('div', 'pc-head');
  head.append(trainingEl('span', 'pc-title', version > 1
    ? planText('training.profile.title', {from:version - 1, to:version}) : planText('training.profile.title_first', {to:version})));
  if (state === 'applied') head.append(trainingPill('ok', t('training.profile.applied'), 'check'));
  else if (state === 'superseded') head.append(trainingPill('quiet', t('training.profile.superseded')));
  else if (state === 'rejected') head.append(trainingPill('err', t('training.profile.rejected'), 'x'));
  else head.append(trainingPill('acc', t('training.profile.draft')));
  const restore = state === 'applied' && version > 1 ? version - 1 : state === 'superseded' ? version : 0;
  if (restore) {
    const link = trainingButton('link-btn', planText(state === 'applied' ? 'training.profile.back' : 'training.profile.restore', {version:restore}),
      () => trainingAct(node, key, 'agent_profile_restore', {id:agentId, version:restore}));
    if (busy) link.setAttribute('aria-disabled', 'true');
    head.append(link);
  }
  const parts = [head];
  if (state === 'draft') parts.push(trainingEl('div', 'pc-sub', t('training.profile.pending')));
  const list = trainingEl('div', 'diff');
  if (diff.length) list.append(...diff.map(item => trainingDiffRow(item, rules)));
  else list.append(trainingEl('div', 'none', t('training.profile.empty')));
  parts.push(list);
  if (state === 'draft') {
    const actions = trainingEl('div', 'actions');
    const apply = trainingButton('btn primary', t('training.profile.apply'), () => trainingAct(node, key, 'agent_profile_apply', args), 'check');
    const fix = trainingButton('btn secondary', t('training.profile.fix'), () => trainingPrefix(planText('training.profile.fix_prefix', {version})));
    const reject = trainingButton('btn ghost', t('training.profile.reject'), () => trainingAct(node, key, 'agent_profile_reject', args));
    if (busy) [apply, reject].forEach(button => button.setAttribute('aria-disabled', 'true'));
    actions.append(apply, fix, reject);
    parts.push(actions);
  }
  if (training.errors.has(key)) parts.push(trainingErrorRow(training.errors.get(key)));
  else if (entry.error && !live) parts.push(trainingErrorRow(entry.error, () => {entry.stale = true;entry.error = null;trainingPaint(node, node._trainingEvent);}));
  trainingKeepFocus(node, parts);
}

// --- «training_exercise»: the saved tests, their last result and «Rifai le prove» ---

const TRAINING_STATUS = {
  pass:{cls:'ok', icon:'ok', tone:'s-ok', label:'training.ex.pass'},
  fail:{cls:'err', icon:'alert', tone:'s-err', label:'training.ex.fail'},
  changed:{cls:'warn', icon:'alert', tone:'s-warn', label:'training.ex.changed'},
  pending:{cls:'quiet', icon:'todo', tone:'s-todo', label:'training.ex.pending'},
};

function trainingPaintExercise(node, card) {
  const agentId = card.agent_id, entry = trainingData(`examples:${agentId}`, 'agent_examples', {id:agentId});
  const ids = Array.isArray(card.example_ids) && card.example_ids.length ? card.example_ids : null;
  const source = Array.isArray(entry.value) ? entry.value : Array.isArray(card.results) ? card.results : [];
  const examples = ids ? ids.map(id => source.find(item => item.id === id)).filter(Boolean) : source;
  const key = `examples:${agentId}`, busy = training.busy.has(key);
  node.setAttribute('aria-busy', String(busy || (entry.loading && !entry.ready)));

  const count = status => examples.filter(item => (TRAINING_STATUS[item.status] ? item.status : 'pending') === status).length;
  const failed = count('fail'), changed = count('changed'), pending = count('pending');
  const head = trainingEl('div', 'pc-head');
  head.append(trainingEl('span', 'pc-title', countLabel('training.ex.title', ids?.length ?? examples.length)));
  if (busy) head.append(trainingPill('acc', t('training.ex.running')));
  else if (failed) head.append(trainingPill('err', countLabel('training.ex.failed', failed), 'alert'));
  else if (changed) head.append(trainingPill('warn', countLabel('training.ex.changed_count', changed), 'alert'));
  else if (examples.length && !pending) head.append(trainingPill('ok', t('training.ex.all_pass'), 'check'));
  else if (examples.length) head.append(trainingPill('quiet', t('training.ex.pending')));
  const parts = [head];
  const ran = examples.map(item => item.run_at).filter(Boolean), versions = examples.map(item => item.profile_version).filter(Boolean);
  const sub = [versions.length ? planText('training.ex.profile', {version:Math.max(...versions)}) : '',
    ran.length ? planText('training.ex.ran', {date:trainingDate(Math.max(...ran))}) : t('training.ex.never')].filter(Boolean).join(' · ');
  if (examples.length) parts.push(trainingEl('div', 'pc-sub', sub));

  if (!examples.length && entry.loading) {
    const loading = trainingEl('div', 'g-loading');loading.append(trainingEl('span', 'ring sm'), t('training.ex.loading'));
    parts.push(loading);
  } else if (!examples.length && !entry.error) parts.push(trainingEl('div', 'g-empty', t('training.ex.empty')));
  else if (examples.length) {
    const list = trainingEl('div', 'tex');
    for (const example of examples) {
      const status = TRAINING_STATUS[example.status] ? example.status : 'pending', look = TRAINING_STATUS[status];
      const row = trainingEl('div', `tex__row is-${status}`);row.dataset.example = example.id;
      const icon = grillIcon(look.icon);icon.classList.add(look.tone);
      const body = trainingEl('span', 'tex__body');
      body.append(trainingEl('span', 'tex__prompt', example.prompt || ''));
      if (status === 'fail' || status === 'changed') {
        body.append(trainingEl('small', '', planText('training.ex.expected', {text:example.expected || ''})),
          trainingEl('small', '', planText('training.ex.observed', {text:example.observed || ''})));
      }
      row.append(icon, body, trainingPill(look.cls, t(look.label)));
      list.append(row);
    }
    parts.push(list);
  }
  if (examples.length || ids) {
    const actions = trainingEl('div', 'actions');
    const run = trainingButton('btn secondary', busy ? t('training.ex.running') : t('training.ex.run'),
      () => trainingRun(node, key, agentId, ids || examples.map(item => item.id)), busy ? null : 'play');
    if (busy) {run.prepend(trainingEl('span', 'ring sm'));run.setAttribute('aria-disabled', 'true');}
    actions.append(run);parts.push(actions);
  }
  if (training.errors.has(key)) parts.push(trainingErrorRow(training.errors.get(key)));
  else if (entry.error) parts.push(trainingErrorRow(entry.error, () => {entry.stale = true;entry.error = null;trainingPaint(node, node._trainingEvent);}));
  trainingKeepFocus(node, parts);
}

async function trainingRun(node, key, agentId, exampleIds) {
  if (training.busy.has(key)) return;
  training.busy.add(key);training.errors.delete(key);
  trainingPaint(node, node._trainingEvent);
  try {
    const results = await invoke('agent_examples_run', {id:agentId, example_ids:exampleIds});
    const entry = training.cache.get(key);
    if (entry && Array.isArray(entry.value) && Array.isArray(results)) {
      const byId = new Map(results.map(item => [item.id, item]));
      entry.value = entry.value.map(item => byId.get(item.id) || item);
    }
  } catch (error) {
    training.errors.set(key, typeof localizeError === 'function' ? localizeError(error) : String(error));
  } finally {
    training.busy.delete(key);
    trainingRefresh(key);
  }
}

// Repainting replaces the children: the focused button gets its focus back by label and position.
function trainingKeepFocus(node, parts) {
  const active = node.contains(document.activeElement) ? document.activeElement : null;
  const buttons = active ? [...node.querySelectorAll('button')] : [];
  const index = buttons.indexOf(active), label = active?.textContent;
  node.replaceChildren(...parts);
  if (!active) return;
  const next = [...node.querySelectorAll('button')];
  (next.find(button => button.textContent === label) || next[Math.min(index, next.length - 1)])?.focus({preventScroll:true});
}

// --- Composer of the training chats ---

function trainingAgentId() {
  const conversation = typeof activeConversation === 'function' ? activeConversation()?.conversation : null;
  return conversation?.type === 'training' && conversation.agent_id ? conversation.agent_id : null;
}

// Called by updateComposerControls (v3:grill hook): shows the chips and returns the placeholder of a training chat.
function trainingComposerPlaceholder() {
  const agentId = trainingAgentId(), chips = document.getElementById('training-chips');
  if (chips) chips.hidden = !agentId;
  if (!agentId) return null;
  const agents = trainingData('agents', 'agents_list', {}).value;
  const name = Array.isArray(agents) ? agents.find(agent => agent.id === agentId)?.name : '';
  return name ? planText('training.placeholder', {name}) : t('training.placeholder_any');
}

function trainingComposerChanged() {
  const input = composerEl();
  input.focus();
  input.dispatchEvent(new Event('input', {bubbles:true}));
  if (typeof autoGrow === 'function') autoGrow();
  if (typeof updateComposerControls === 'function') updateComposerControls();
}

// Puts a prefix in front of the draft (once) and leaves the caret at the end, without sending.
function trainingPrefix(prefix) {
  const parts = composerParts();
  if (!composerText().startsWith(prefix)) setComposerParts([{text:prefix}, ...parts]);
  else placeCaretAtEnd(composerEl());
  trainingComposerChanged();
}

// «Interrogami» asks for a grilling round: sent at once on an empty composer, a prefix in front of a draft.
function trainingAsk() {
  if (typeof composerHasContent === 'function' && composerHasContent()) {trainingPrefix(t('training.ask_prefix'));return;}
  setComposerText(t('training.ask_message'));
  trainingComposerChanged();
  if (typeof send === 'function') send();
}

function setupTraining() {
  agentCards.register('profile_proposal', trainingRender);
  agentCards.register('training_exercise', trainingRender);
  const chips = trainingEl('div', 'training-chips grill-ui');
  chips.id = 'training-chips';chips.hidden = true;chips.setAttribute('role', 'group');
  chips.dataset.i18nAriaLabel = 'training.chips';chips.setAttribute('aria-label', t('training.chips'));
  const chip = (key, action, icon) => {
    const label = trainingEl('span', '', t(key));label.dataset.i18n = key;
    const button = trainingButton('chip ghost', label, action, icon);
    button.dataset.i18nTitle = `${key}_title`;button.title = t(`${key}_title`);
    return button;
  };
  chips.append(chip('training.ask', trainingAsk, 'sparkle'), chip('training.drill', () => trainingPrefix(t('training.drill_prefix'))));
  document.getElementById('permission-control')?.after(chips);
  const listen = (name, fn) => Promise.resolve().then(() => window.__TAURI__.window.getCurrentWindow().listen(name, fn)).catch(() => {});
  listen('agents-changed', ({payload}) => {
    const ids = Array.isArray(payload?.ids) ? payload.ids : null;
    const touched = new Set();
    training.cache.forEach((entry, key) => {
      if (key === 'agents' || !ids || ids.includes(key.slice(key.indexOf(':') + 1))) {entry.stale = true;touched.add(key);}
    });
    touched.forEach(key => key === 'agents' ? trainingData('agents', 'agents_list', {}) : trainingRefresh(key));
  });
  if (typeof updateComposerControls === 'function') updateComposerControls();
}
