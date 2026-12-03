// `@` mentions of Super agents and files, and files linked by path. A file mention is a chip in the composer,
// but the message text carries the absolute path: that is what the model receives. File candidates come only
// from the authenticated search_project_paths command, which stays inside the project's authorized folders.
// An agent mention keeps «@Name» in the text and travels as `mentions` (contracts §12); so does a `#` project tag,
// offered only in a Super agent's own chat.

function pathName(path) {
  const text = String(path ?? '');
  return text.split(/[\\/]/).filter(Boolean).at(-1) || text;
}

// A linked attachment carries only a path: the file stays where it is and is never copied into the chat.
function isLinkedAttachment(file) {
  return typeof file?.path === 'string' && file.path.length > 0 && typeof file.data !== 'string';
}

function attachmentChip(file) {
  const chip = document.createElement('span');chip.className = 'attachment-chip';
  const name = document.createElement('span');name.textContent = file.name;
  chip.append(fileIcon(file), name);
  return chip;
}

function linkedAttachmentChip(file) {
  const chip = document.createElement('span');chip.className = 'attachment-chip attachment-chip--linked';
  const open = document.createElement('button');open.type = 'button';open.className = 'attachment-chip__open';
  open.title = file.path;open.setAttribute('aria-label', `${t('mentions.open')}: ${file.path}`);
  const name = document.createElement('span');name.textContent = file.name;
  open.append(fileIcon(file), name);
  open.onclick = () => openMentionedPath(file.path);
  chip.append(open);
  return chip;
}

function mentionProjectId() {
  return findConversation(state.activeConversationId)?.project?.id || state.pendingProjectId || null;
}

// Shows a mentioned or linked file in the side panel. Only files inside the project folders can be previewed.
async function openMentionedPath(path) {
  if (typeof path !== 'string' || !path) return;
  const id = `file:${path}`, record = activityRecord(state.activeConversationId);
  const source = {id, title: pathName(path), summary: t('mentions.file'), path, plain: true, note: t('mentions.loading')};
  record.sources.set(id, source);
  openActivity('sources', id);
  const projectId = mentionProjectId();
  try {
    if (!projectId) throw new Error('outside_project');
    const preview = await invoke('preview_project_path', {project_id: projectId, path});
    if (record.sources.get(id) !== source) return;
    delete source.note;
    if (preview?.kind === 'image' && typeof preview.data === 'string') {
      source.kind = 'image';source.image = {name: source.title, mime_type: preview.mime_type, data: preview.data, content: ''};
    } else if (preview?.kind === 'text') {
      source.content = preview.content;
      if (!preview.content) source.note = t('mentions.empty');
      else if (preview.truncated) source.note = t('mentions.truncated');
    } else source.note = t('mentions.binary');
  } catch (error) {
    if (record.sources.get(id) !== source) return;
    source.note = String(error?.message || error) === 'file_unavailable' ? t('mentions.unavailable') : t('mentions.outside');
  }
  scheduleActivityRender();
}

function setupFileMentions() {
  const input = document.querySelector('#composer-input');
  const panel = document.querySelector('#mention-chooser');
  const list = document.querySelector('#mention-options');
  const status = document.querySelector('#mention-status');
  const CONTROLS = input.getAttribute('aria-controls');
  let context = '', epoch = 0, timer = null, pending = false, failed = false, dismissed = false;
  let results = null, rows = [], selected = 0, lastQuery = '';

  function contextKey() {
    return JSON.stringify([state.config.firebase_email, state.activeConversationId, mentionProjectId()]);
  }
  // `#` tags a project only in a Super agent's own chat or training: project chats already have theirs.
  function projectTagsAllowed() {
    const conversation = findConversation(state.activeConversationId)?.conversation;
    return !!window.saAgents?.isAgentChat?.(conversation) && conversation.type !== 'team_management';
  }
  // The last `@` (or `#`) before the caret that starts a word, with no chip or whitespace after it.
  function currentToken() {
    if (document.activeElement !== input || state.preparing || state.loadingConversation || state.changingModel) return null;
    const selection = window.getSelection();
    if (!selection || !selection.isCollapsed) return null;
    const cursor = caretOffset();
    // Chips count as opaque characters so that a path inside one is never read as typed text.
    let masked = '';
    for (const part of composerNodes()) masked += part.pasted ? '\u0000'.repeat(part.text.length) : part.text;
    const before = masked.slice(0, cursor);
    for (const sigil of projectTagsAllowed() ? '@#' : '@') {
      const at = before.lastIndexOf(sigil);
      if (at < 0 || (at > 0 && !/\s/.test(before[at - 1]))) continue;
      const query = before.slice(at + 1);
      if (query.length > 120 || /[\s@\u0000]/.test(query) || (sigil === '#' && query.includes('#'))) continue;
      return {at, query, sigil};
    }
    return null;
  }
  function closePanel() {
    clearTimeout(timer);
    panel.hidden = true;list.replaceChildren();rows = [];
    if (input.getAttribute('aria-controls') === 'mention-options') {
      input.setAttribute('aria-controls', CONTROLS);input.setAttribute('aria-expanded', 'false');input.removeAttribute('aria-activedescendant');
    }
  }
  function highlightRow() {
    const options = [...list.querySelectorAll('[role=option]')];
    options.forEach((row, index) => row.setAttribute('aria-selected', String(index === selected)));
    const active = options[selected];
    if (active) {
      input.setAttribute('aria-activedescendant', active.id);
      active.scrollIntoView({block: 'nearest'});
    } else input.removeAttribute('aria-activedescendant');
  }
  function choose(index) {
    const token = currentToken(), row = rows[index];
    // Agents come from the roster already in memory: only file rows wait for a fresh search.
    if (!token || !row || context !== contextKey() || (row.kind === 'file' && results?.query !== token.query)) {sync();return;}
    const selection = window.getSelection();
    selection.removeAllRanges();selection.addRange(composerRange(token.at, token.at + 1 + token.query.length));
    closePanel();
    if (!insertPastedNode(row.kind === 'agent' ? agentMentionToken(row.agent) : row.kind === 'project' ? projectMentionToken(row.project) : mentionToken(row.file.path))) return;
    if (!/^\s/.test(composerText().slice(caretOffset()))) insertComposerText(' ');
    notifyComposerInput();
    input.focus();
  }
  // Super agents whose name or role starts with the query, before the files (plan §12).
  function matchingAgents(query) {
    const q = query.toLocaleLowerCase();
    return (window.saAgents?.ui?.list?.() || []).filter(agent => typeof agent?.id === 'string' && typeof agent.name === 'string' &&
      [agent.name, agent.role || ''].some(text => text.toLocaleLowerCase().startsWith(q))).slice(0, 8);
  }
  // Projects with a word of the name starting with the query.
  function matchingProjects(query) {
    const q = query.toLocaleLowerCase();
    return (state.data?.projects || []).filter(project => typeof project?.id === 'string' && typeof project.name === 'string' &&
      project.name.toLocaleLowerCase().split(/\s+/).some(word => word.startsWith(q))).slice(0, 8);
  }
  function sectionLabel(text) {
    const label = document.createElement('p');label.className = 'mention-section';label.setAttribute('role', 'presentation');
    label.textContent = text;return label;
  }
  function optionRow(index, title) {
    const row = document.createElement('button');row.type = 'button';row.tabIndex = -1;
    row.className = 'skill-option mention-option';row.id = `mention-option-${index}`;row.setAttribute('role', 'option');
    if (title) row.title = title;
    row.addEventListener('pointerdown', event => event.preventDefault());
    row.addEventListener('click', () => choose(index));
    return row;
  }
  function agentRow(agent, index) {
    const row = optionRow(index, '');row.classList.add('agent-option');
    const paused = window.saAgents.ui.isPaused?.(agent);
    row.classList.toggle('is-paused', !!paused);
    const text = document.createElement('span');text.className = 'agent-option__text';
    const name = document.createElement('span');name.className = 'skill-option__name';name.textContent = agent.name;
    const role = document.createElement('span');role.className = 'skill-option__source';
    role.textContent = [agent.role, paused ? t('mentions.paused') : ''].filter(Boolean).join(' · ');
    text.append(name, role);
    row.append(agentAvatar(agent, {size:'md', presence:false}), text);
    return row;
  }
  function fileRow(file, index) {
    const row = optionRow(index, file.path);
    const name = document.createElement('span');name.className = 'skill-option__name';name.textContent = file.name;
    name.prepend(fileIcon(file));
    const where = document.createElement('span');where.className = 'skill-option__source';where.textContent = file.relative;
    row.append(name, where);
    return row;
  }
  function projectRow(project, index) {
    const row = optionRow(index, '');
    const name = document.createElement('span');name.className = 'skill-option__name';name.textContent = project.name;
    name.prepend(icon('project'));
    const chats = document.createElement('span');chats.className = 'skill-option__source';
    chats.textContent = t('mentions.project_chats').replace('{count}', String(project.conversations?.filter(c => !window.saAgents?.isAgentChat?.(c)).length || 0));
    row.append(name, chats);
    return row;
  }
  function projectName() {
    const id = mentionProjectId();
    return findConversation(state.activeConversationId)?.project?.name || (state.data?.projects || []).find(project => project.id === id)?.name || '';
  }
  function render() {
    const token = currentToken();
    if (!token || dismissed) {closePanel();return;}
    if (token.sigil === '#') {
      const projects = matchingProjects(token.query);
      if (!projects.length && token.query) {closePanel();return;}
      rows = projects.map(project => ({kind:'project', project}));
      status.textContent = projects.length ? t('mentions.keys') : t('mentions.no_projects');
      panel.hidden = false;input.setAttribute('aria-expanded', 'true');input.setAttribute('aria-controls', 'mention-options');
      list.replaceChildren();
      const title = $('#mention-title');if (title) title.textContent = t('mentions.title_projects');
      projects.forEach((project, index) => list.append(projectRow(project, index)));
      if (token.query !== lastQuery) selected = 0;
      lastQuery = token.query;selected = Math.min(selected, Math.max(0, rows.length - 1));highlightRow();
      return;
    }
    const agents = matchingAgents(token.query), fresh = results?.query === token.query;
    // With matching agents a typed query keeps the list open even when no file can be suggested.
    const hide = token.query && !agents.length;
    let files = [], note = '';
    if (!mentionProjectId()) {
      if (hide) {closePanel();return;}
      if (!token.query) note = t('mentions.no_project');
    } else if (failed) {
      note = t('mentions.failed');
    } else if (!results || (!fresh && !results.files.length)) {
      note = t('mentions.loading');
    } else if (fresh && results.noFolders) {
      // Unlike a plain search with no hits, an empty `@` explains why nothing can be suggested.
      if (hide) {closePanel();return;}
      if (!token.query) note = t('mentions.no_folders');
    } else if (fresh && !results.files.length) {
      if (hide) {closePanel();return;}
      if (!token.query) note = t('mentions.empty_project');
    } else files = results.files;
    rows = [...agents.map(agent => ({kind:'agent', agent})), ...files.map(file => ({kind:'file', file}))];
    status.textContent = note || `${t('mentions.keys')}${files.length && results.truncated ? ` ${t('mentions.truncated_list')}` : ''}`;
    panel.hidden = false;input.setAttribute('aria-expanded', 'true');input.setAttribute('aria-controls', 'mention-options');
    list.replaceChildren();
    const title = $('#mention-title');if (title) title.textContent = t(agents.length ? 'mentions.title_agents' : 'mentions.title');
    if (agents.length) list.append(sectionLabel(t('mentions.agents')));
    agents.forEach((agent, index) => list.append(agentRow(agent, index)));
    if (agents.length && files.length) {
      const name = projectName();
      list.append(sectionLabel(name ? t('mentions.files_of').replace('{project}', name) : t('mentions.files')));
    }
    files.forEach((file, index) => list.append(fileRow(file, agents.length + index)));
    if (token.query !== lastQuery) selected = 0;
    lastQuery = token.query;selected = Math.min(selected, Math.max(0, rows.length - 1));highlightRow();
  }
  async function search(query, key) {
    const request = ++epoch;
    pending = true;failed = false;
    try {
      const result = await invoke('search_project_paths', {project_id: mentionProjectId(), query: query.replace(/\\/g, '/')});
      if (request !== epoch || key !== contextKey()) return;
      if (!result || !Array.isArray(result.files)) throw new Error('invalid file search');
      results = {query, truncated: !!result.truncated, noFolders: result.no_folders === true,
        files: result.files.filter(file => typeof file?.path === 'string' && typeof file.name === 'string' && typeof file.relative === 'string')};
    } catch (_) {
      if (request !== epoch || key !== contextKey()) return;
      failed = true;results = null;
    }
    pending = false;
    render();
  }
  function sync() {
    const key = contextKey();
    if (key !== context) {
      context = key;results = null;pending = false;failed = false;
      epoch++;dismissed = false;selected = 0;lastQuery = '';
      closePanel();
    }
    const token = currentToken();
    if (!token || dismissed) {if (!panel.hidden) closePanel();return;}
    if (token.sigil === '@' && mentionProjectId() && !failed) {
      clearTimeout(timer);
      if (results?.query === token.query) {epoch++;pending = false;}
      else {
        // Debounce typing: the previous rows stay visible but cannot be chosen until the new ones arrive.
        pending = true;
        timer = setTimeout(() => {if (currentToken()?.query === token.query && context === contextKey()) search(token.query, context);}, results ? 120 : 0);
      }
    }
    render();
  }

  input.addEventListener('input', () => {dismissed = false;failed = false;sync();});
  input.addEventListener('focus', () => {dismissed = false;sync();});
  input.addEventListener('click', sync);
  input.addEventListener('blur', event => {if (!panel.contains(event.relatedTarget)) closePanel();});
  input.addEventListener('keydown', event => {
    if (event.isComposing) return;
    // A caret move changes the token without an input event.
    if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) setTimeout(sync, 0);
    if (panel.hidden || event.shiftKey || event.ctrlKey || event.metaKey || event.altKey) return;
    if (!['ArrowDown', 'ArrowUp', 'Enter', 'Tab', 'Escape'].includes(event.key)) return;
    if (event.key === 'Tab' && !rows.length) return;
    event.preventDefault();event.stopImmediatePropagation();
    const current = results?.query === currentToken()?.query && !pending;
    if (event.key === 'Escape') {dismissed = true;closePanel();}
    else if (event.key === 'Enter' || event.key === 'Tab') {if (rows.length && (current || rows[selected]?.kind !== 'file')) choose(selected);}
    else if (rows.length) {selected = (selected + (event.key === 'ArrowDown' ? 1 : -1) + rows.length) % rows.length;highlightRow();}
  });
  document.addEventListener('pointerdown', event => {if (event.target !== input && !panel.contains(event.target)) {dismissed = true;closePanel();}});
  return {sync};
}
