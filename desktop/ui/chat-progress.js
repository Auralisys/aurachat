// Native progress is scoped to each conversation, including background turns.
const progressMotion = matchMedia('(prefers-reduced-motion: reduce)');

// Tools with their own glyph; the rest fall back to their kind or name.
const PROGRESS_ICONS = new Map(Object.entries({ask_user:'MessageCircle', create_chat:'MessageSquarePlus', message_chat:'MessageSquareShare', ask_chat:'MessageCircleQuestion', read_image:'ScanEye', update_plan:'ListChecks', compact_context:'FoldVertical', list_browser_tabs:'Globe', open_browser_tab:'Globe', read_browser_tab:'Globe', interact_browser_tab:'MousePointerClick', inspect_browser_tab:'ScanEye', run_browser_steps:'MousePointerClick', list_chrome_tabs:'Globe', open_chrome_tab:'Globe', read_chrome_tab:'Globe', interact_chrome_tab:'MousePointerClick', list_windows:'AppWindow', inspect_window:'ScanEye', list_computer_apps:'AppWindow', screenshot_computer:'Monitor', computer_action:'MousePointerClick', find_project_files:'FileSearch', view_project_image:'Image', list_project_commands:'Terminal', stop_project_command:'SquareStop'}));

function progressIcon(item) {
  const name = PROGRESS_ICONS.get(item?.action) || (item?.kind === 'approval' ? 'ShieldCheck' : item?.kind === 'agent' ? 'Bot' : item?.kind === 'reasoning' ? 'Brain' : /search/.test(item?.action) ? 'Search' : /write|edit/.test(item?.action) ? 'FilePenLine' : /read/.test(item?.action) ? 'FileText' : /list/.test(item?.action) ? 'FolderSearch' : 'Terminal');
  return lucide.createElement(lucide.icons[name], {class:'ui-icon', 'aria-hidden':'true'});
}

function progressHost(url) {
  try {return new URL(url).hostname.replace(/^www\./, '');} catch (_) {return url;}
}

function progressLabel(item) {
  if (item.kind === 'approval') return `${approvalLabel(item)}${item.action?.path ? ` · ${item.action.path}` : ''}`;
  if (item.kind === 'agent') return item.title || t('activity.agent');
  if (item.kind === 'reasoning') return t('progress.reasoned');
  if (item.action === 'compact_context') {
    if (item.status === 'running') return t(item.reason === 'session' ? 'progress.session_summary_running' : 'progress.compact_context');
    if (item.status !== 'completed') return t('progress.compact_failed');
    if (item.reason === 'session') return t('progress.session_summary');
    return t('progress.compacted').replace('{count}', item.removed ?? 0).replace('{tokens}', Math.max(1, Math.round((item.tokens ?? 0) / 1000)));
  }
  if (item.action === 'create_chat' && typeof item.arguments?.title === 'string') return `${t('progress.create_chat')} · ${item.arguments.title}`;
  if ((item.action === 'message_chat' || item.action === 'ask_chat') && typeof item.arguments?.chat_id === 'string') {
    const title = findConversation(item.arguments.chat_id)?.conversation.title;
    if (title) return `${t(`progress.${item.action}`)} · ${title}`;
  }
  if (item.action === 'create_subagent' && typeof item.arguments?.title === 'string') return `${t('activity.agent')} · ${item.arguments.title}`;
  if (item.action === 'open_browser_tab' && typeof item.arguments?.url === 'string') return `${t('progress.open_browser_tab')} · ${progressHost(item.arguments.url)}`;
  if (item.action === 'open_chrome_tab' && typeof item.arguments?.url === 'string') return `${t('progress.open_chrome_tab')} · ${progressHost(item.arguments.url)}`;
  const browserKey = ['interact_browser_tab', 'interact_chrome_tab'].includes(item.action) ? `progress.browser_${item.arguments?.action}` : '';
  if (browserKey && t(browserKey) !== browserKey) return t(browserKey);
  const key = `progress.${item.action}`;
  return `${t(key) === key ? item.action || t('progress.command') : t(key)}${item.path ? ` · ${item.path}` : ''}`;
}

// A chat created by the model stays reachable from a card in the turn that created it.
function createdChatId(item) {
  if (item?.action !== 'create_chat' || !item.output) return null;
  try {
    const id = JSON.parse(item.output).chat_id;
    return typeof id === 'string' && findConversation(id) ? id : null;
  } catch (_) {return null;}
}

const CHAT_CARD_STATUS = {running:'running', loading:'running', waiting:'waiting', failed:'failed', stopped:'cancelled'};

function renderChatCard(item, existing) {
  const id = createdChatId(item), card = existing || document.createElement('button');
  if (!existing) {
    card.type = 'button';card.className = 'turn-agent turn-chat';
    const lead = activityText('span', '', 'turn-agent__lead');lead.append(icon('chat'));
    const text = activityText('span', '', 'turn-agent__text');
    text.append(activityText('span', '', 'turn-agent__title'), activityText('span', '', 'turn-agent__status'));
    card.append(lead, text, icon('chevron'));
  }
  card._item = item;card.dataset.chatId = id;
  card.onclick = () => {showView('chat');openConversation(id);};
  const conv = findConversation(id).conversation, current = chatStatus(id), run = state.runs.get(id);
  const latest = (run?.messages?.length ? run.messages : conv.messages || []).findLast(message => message.content)?.content || item.arguments?.message || '';
  if (card._latest !== latest) {
    const box = document.createElement('div');box.innerHTML = markdownHTML(latest);
    card._latest = latest;card._preview = box.textContent.replace(/\s+/g, ' ').trim();
  }
  const busy = ['running','loading','waiting'].includes(current.kind);
  const name = conv.title || item.arguments?.title || t('sidebar.new_chat'), detail = busy || !card._preview ? current.description : card._preview;
  const status = card.querySelector('.turn-agent__status');
  card.dataset.status = CHAT_CARD_STATUS[current.kind] || 'completed';
  card.querySelector('.turn-agent__title').textContent = name;
  status.textContent = detail;status.classList.toggle('is-working-text', busy);
  card.title = name;
  card.setAttribute('aria-label', `${name} · ${detail} · ${t('chat.open_created')}`);
  return card;
}

// Chat status lives in the sidebar state; cards follow every sidebar refresh.
function refreshChatCards() {
  document.querySelectorAll('#messages .turn-chat').forEach(card => {
    if (createdChatId(card._item)) renderChatCard(card._item, card);
    else card.remove();
  });
}

function reconcileChildren(parent, nodes) {
  nodes.forEach((node,index) => {if (parent.children[index] !== node) parent.insertBefore(node,parent.children[index] || null);});
  while (parent.children.length > nodes.length) parent.lastElementChild.remove();
}

// Resolve command activity against the latest native shell snapshot, including events
// arriving before the tool result. This is a display overlay; it never starts commands.
function shellProgressItem(item) {
  if (!['execute_project_command','inspect_project_command','stop_project_command'].includes(item.action)) return item;
  let output;
  try {output = JSON.parse(item.output || '{}');} catch (_) {output = {};}
  const snapshot = commandShell(item, output || {});
  if (!snapshot) return item;
  if (Number.isFinite(output.revision) && Number.isFinite(snapshot.revision) && output.revision > snapshot.revision) return item;
  if (['completed','failed','cancelled'].includes(output.status) && ['running','stopping'].includes(snapshot.status)) return item;
  return {...item, shell_id:snapshot.id, status:snapshot.status, output:JSON.stringify(snapshot)};
}

// The tool reports its shell id only when it returns (up to 15s later); until then the
// running command is the first matching process started after the call.
function commandShell(item, output) {
  const shells = activity.conversations.get(state.activeConversationId)?.shells;
  const id = item.shell_id || output.id;
  if (typeof id === 'string') return shells?.get(id) || null;
  if (!shells || item.action !== 'execute_project_command' || item.status !== 'running' || !Number.isFinite(item.at)) return null;
  const wanted = JSON.stringify([item.arguments?.program, item.arguments?.arguments]);
  let match = null;
  for (const shell of shells.values()) {
    let command;
    try {command = JSON.parse(shell.command);} catch (_) {continue;}
    if (shell.started_at >= item.at && JSON.stringify([command?.program, command?.arguments]) === wanted && !(match?.started_at <= shell.started_at)) match = shell;
  }
  return match;
}

// Commands run by the model read like a terminal: live output while running, one quiet
// row once done, failures included. Open state survives rebuilds of the same turn.
const shellCardOpen = new Map();
let shellCardTimer = null;

function setShellCardOpen(card, open) {
  card.open = open;
  shellCardOpen.delete(card._key);shellCardOpen.set(card._key, open);
  if (shellCardOpen.size > 400) shellCardOpen.delete(shellCardOpen.keys().next().value);
}

function tickShellCards() {
  const cards = document.querySelectorAll('#messages .turn-shell:is([data-status="running"],[data-status="stopping"])');
  cards.forEach(card => {
    const elapsed = shellDuration(card._shell);
    card.querySelector('.turn-shell__time').textContent = elapsed == null ? '' : formatDuration(elapsed);
  });
  if (!cards.length) {clearInterval(shellCardTimer);shellCardTimer = null;}
}

function stopShellCard(card) {
  const conversationId = state.activeConversationId;
  const shell = activity.conversations.get(conversationId)?.shells.get(card._shell?.id);
  if (!shell) return;
  const done = stopActivityShell(shell);
  refreshShellProgress(conversationId);
  done.finally(() => {
    if (shell.stop_error) composerStatus(shell.stop_error);
    refreshShellProgress(conversationId);
  });
}

function renderShellCard(item, existing, live) {
  const resolved = shellProgressItem(item);
  let data;
  try {data = JSON.parse(resolved.output || '{}');} catch (_) {data = {error:resolved.output};}
  if (!data || typeof data !== 'object') data = {};
  let status = resolved.status || 'completed';
  // Without a process: still awaiting approval while live; on a saved turn the app has since stopped it.
  if (['running','stopping'].includes(status) && !Number.isFinite(data.started_at)) status = !live ? 'cancelled' : data.id ? 'running' : 'waiting';
  const card = existing || document.createElement('details');
  if (!existing) {
    card.className = 'turn-shell';
    const summary = document.createElement('summary');
    const lead = activityText('span', '', 'turn-shell__lead');lead.append(icon('terminal'));
    summary.append(lead, activityText('code', '', 'turn-shell__command'), activityText('span', '', 'turn-shell__status'), activityText('span', '', 'turn-shell__time'), icon('chevron'));
    const output = activityText('pre', '', 'turn-shell__output');output.tabIndex = 0;
    output._follow = scrollFollower(output);
    const stop = messageAction('stop', 'activity.stop_shell', () => stopShellCard(card));stop.classList.add('turn-shell__stop');
    const footer = activityText('div', '', 'turn-shell__footer');
    footer.append(activityText('span', '', 'turn-shell__cwd'), stop, messageAction('copy', 'chat.copy_output', button => copyText(card._text, button)));
    card.append(summary, output, footer);
    card.addEventListener('toggle', () => {
      setShellCardOpen(card, card.open);
      if (card.open) output._follow.bottom();
    });
  }
  const previous = card.dataset.status;
  card._item = item;card._live = live;card._key = `${state.activeConversationId}|${item.id}`;card._shell = data;
  card.dataset.status = status;
  if (!existing) setShellCardOpen(card, shellCardOpen.get(card._key) ?? ['running','stopping'].includes(status));
  else if (previous !== status) {
    if (status === 'running') setShellCardOpen(card, true);
    else if (['completed','failed'].includes(status)) setShellCardOpen(card, false);
  }
  const args = item.arguments || {};
  const command = (data.command && shellCommand(data)) || shellCommand({command:JSON.stringify({program:args.program, arguments:args.arguments})});
  const code = card.querySelector('.turn-shell__command');
  code.textContent = command;code.title = command;
  const exit = Number.isFinite(data.exit_code) ? ` · ${t('progress.exit_code').replace('{code}', data.exit_code)}` : '';
  card.querySelector('.turn-shell__status').textContent = {waiting:t('activity.shell_waiting'), stopping:t('activity.stopping'), failed:t('activity.failed') + exit, cancelled:t('activity.cancelled')}[status] || '';
  const elapsed = shellDuration(data);
  card.querySelector('.turn-shell__time').textContent = elapsed == null ? '' : formatDuration(elapsed);
  card._text = typeof data.output === 'string' ? data.output : typeof data.error === 'string' ? localizeError(data.error) : '';
  const output = card.querySelector('.turn-shell__output');
  const shown = card._text || t(['waiting','running','stopping'].includes(status) ? 'activity.no_shell_output' : 'progress.no_output');
  if (output.textContent !== shown) output.textContent = shown;
  output.classList.toggle('is-empty', !card._text);
  if (card.open) output._follow.sync();
  card.querySelector('.turn-shell__cwd').textContent = data.cwd || args.path || '';
  card.querySelector('.turn-shell__stop').hidden = status !== 'running' || !activity.conversations.get(state.activeConversationId)?.shells.has(data.id);
  if (['running','stopping'].includes(status) && !shellCardTimer) shellCardTimer = setInterval(tickShellCards, 1000);
  return card;
}

// Finished commands between two pieces of text fold into one deck: the edges behind count them,
// opening it lists their own folded cards. Running commands stay out, with their live output.
function shellCards(items, existing, live) {
  const cards = items.map(item => {
    const key = `shell-${item.id}`;
    const card = renderShellCard(item, existing.get(key), live);card.dataset.partKey = key;
    return card;
  });
  const done = cards.filter(card => !['waiting','running','stopping'].includes(card.dataset.status));
  if (done.length < 2) return cards;
  const key = `shells-${done[0]._item.id}`;
  let stack = existing.get(key);
  if (!stack) {
    stack = document.createElement('details');stack.className = 'turn-shells';stack.dataset.partKey = key;
    const summary = document.createElement('summary');
    const lead = activityText('span', '', 'turn-shell__lead');lead.append(icon('terminal'));
    summary.append(lead, activityText('span', '', 'turn-shells__count'), activityText('code', '', 'turn-shells__last'), activityText('span', '', 'turn-shells__failed'), icon('chevron'));
    stack.append(summary, activityText('div', '', 'turn-shells__list'));
    stack._key = `${state.activeConversationId}|${key}`;
    stack.open = shellCardOpen.get(stack._key) ?? false;
    stack.addEventListener('toggle', () => setShellCardOpen(stack, stack.open));
  }
  stack.dataset.depth = Math.min(done.length - 1, 2);
  stack.querySelector('.turn-shells__count').textContent = t('progress.commands').replace('{count}', done.length);
  const last = done.at(-1).querySelector('.turn-shell__command').textContent;
  stack.querySelector('.turn-shells__last').textContent = last;stack.querySelector('.turn-shells__last').title = last;
  const failed = done.filter(card => card.dataset.status === 'failed').length;
  stack.querySelector('.turn-shells__failed').textContent = failed ? t('progress.commands_failed').replace('{count}', failed) : '';
  reconcileChildren(stack.lastElementChild, done);
  return [stack, ...cards.filter(card => !done.includes(card))];
}

function updateProgressRow(row, original, live, last) {
  row._progressItem = original;row._progressLive = live;row._progressLast = last;
  const item = shellProgressItem(original);
    row.querySelector('.turn-step__label').textContent = progressLabel(item);
    const status = item.status || (live && last && item.kind === 'reasoning' ? 'running' : 'completed');
    row.dataset.status = status;row.dataset.kind = item.kind;
    row.querySelector('.turn-step__status').textContent = item.kind === 'approval' ? approvalLabel(item) : t(`progress.${status}`);
    row.querySelector('.turn-step__label').classList.toggle('is-working-text',live && ['running','reviewing'].includes(status));
    // A compaction opens onto the summary that replaced the old messages.
    const text = item.kind === 'reasoning' ? item.text || '' : item.kind === 'approval' ? [item.reason && (item.reason === 'review_unavailable' ? t('permissions.review_unavailable') : item.reason),JSON.stringify(item.action,null,2)].filter(Boolean).join('\n\n') : [item.arguments && JSON.stringify(item.arguments,null,2),item.action === 'compact_context' && item.summary ? item.summary : item.output].filter(Boolean).join('\n\n');
    const body = row.lastElementChild;
    if (item.kind === 'reasoning') {
      body._reasoning = text;
      if (row.open) renderMarkdown(body,text);
    } else if (body.textContent !== text) body.textContent = text;
    if (row.open) body._follow?.sync();
    updateToolImages(row, item);
}

function reasoningPreview(text, live) {
  const lines = String(text || '').replace(/\r\n/g,'\n').split('\n');
  // Only preview a completed line while streaming; avoid a label changing per token.
  if (live) lines.pop();
  const line = live ? lines.findLast(line => line.trim()) : lines.find(line => line.trim());
  return (line || '').replace(/^\s{0,3}(?:#{1,6}\s+|>\s*)/, '').replace(/\*\*|__|`/g,'').trim();
}

function progressScroller(container, details) {
  container._follow = scrollFollower(container);
  details.addEventListener('toggle', event => {
    if (event.target !== details || !details.open) return;
    if (container._reasoning != null) renderMarkdown(container,container._reasoning);
    if (container._restored) {container._restored = false;return;}
    container._follow.restore(container.scrollHeight <= container.clientHeight + 2, container.scrollTop);
  });
}

// Full-size images returned by tools (e.g. browser screenshots) stay in memory for
// this session; the saved history keeps only the small previews of `item.images`.
const toolImages = new Map();
let toolImagesSize = 0;
const savedImages = new WeakMap();

function toolImageFiles(images) {
  return images.filter(image => IMAGE_TYPES.includes(image?.mime_type) && typeof image.data === 'string' && image.data)
    .map((image, index) => ({name:`${t('chat.tool_image')} ${index + 1}`, mime_type:image.mime_type, data:image.data, content:''}));
}

function savedToolFiles(images) {
  if (!Array.isArray(images)) return null;
  if (!savedImages.has(images)) {const files = toolImageFiles(images);savedImages.set(images, files.length ? files : null);}
  return savedImages.get(images);
}

function rememberToolImages(conversationId, item) {
  if (typeof item?.id !== 'string' || !Array.isArray(item.images)) return false;
  const files = toolImageFiles(item.images);
  if (!files.length) return false;
  const key = `${conversationId}|${item.id}|${item.at}`, size = files.reduce((sum, file) => sum + file.data.length, 0);
  if (toolImages.has(key)) toolImagesSize -= toolImages.get(key).size;
  toolImages.delete(key);toolImages.set(key, {files, size});toolImagesSize += size;
  for (const [old, entry] of toolImages) {
    if (toolImagesSize <= 64 << 20) break;
    if (old !== key) {toolImages.delete(old);toolImagesSize -= entry.size;}
  }
  return true;
}

function updateToolImages(row, item) {
  const files = item.kind === 'tool' ? toolImages.get(`${state.activeConversationId}|${item.id}|${item.at}`)?.files || savedToolFiles(item.images) : null;
  let strip = row.querySelector(':scope > .turn-step__images');
  if (strip && strip._files === files) return;
  strip?.remove();
  if (!files) return;
  strip = document.createElement('div');strip.className = 'turn-step__images';strip._files = files;
  files.forEach((_, index) => strip.append(imageThumb(files, index, 'turn-step__image')));
  row.insertBefore(strip, row.lastElementChild);
}

function refreshShellProgress(conversationId) {
  if (conversationId !== state.activeConversationId) return;
  document.querySelectorAll('#messages .turn-step').forEach(row => {
    if (row._progressItem) updateProgressRow(row, row._progressItem, row._progressLive, row._progressLast);
  });
  document.querySelectorAll('#messages .turn-shell').forEach(card => renderShellCard(card._item, card, card._live));
}

function progressHistory(items, live = false, existing = null) {
  const details = existing || document.createElement('details');details.className = 'turn-history';
  if (!existing) {
    const summary = document.createElement('summary');
    const timer = document.createElement('span');timer.className = 'thinking__timer';timer.hidden = true;
    const label = document.createElement('span');label.className = 'turn-history__label';
    const preview = document.createElement('span');preview.className = 'turn-history__preview';preview.setAttribute('aria-hidden','true');
    summary.append(progressIcon({kind:'reasoning'}), label, preview, timer, icon('chevron'));
    summary.onclick = event => {if (!details.lastElementChild.children.length) event.preventDefault();};
    const list = document.createElement('div');list.className = 'turn-history__list';details.append(summary,list);
    progressScroller(list,details);
  }
  details.querySelector(':scope > summary > span').textContent = t('progress.history') + (items.length ? ` · ${items.length}` : '');
  details.querySelector(':scope > summary').setAttribute('aria-disabled', String(!items.length));
  details.querySelector('.thinking__timer').hidden = true;
  const latest = items.at(-1);
  const preview = details.querySelector('.turn-history__preview');
  preview.textContent = latest?.kind === 'reasoning' ? reasoningPreview(latest.text,live) : latest ? progressLabel(latest) : '';
  preview.title = preview.textContent;
  const list = details.lastElementChild;
  const rows = items.map((item,index) => {
    const key = item.id || `reasoning-${index}`;
    let row = [...list.children].find(el => el.dataset.stepId === key);
    if (!row) {
      row = document.createElement('details');row.className = 'turn-step';row.dataset.stepId = key;
      const title = document.createElement('summary');
      const label = document.createElement('span');label.className = 'turn-step__label';
      const status = document.createElement('span');status.className = 'turn-step__status';title.append(progressIcon(item),label,status);
      const body = document.createElement(item.kind === 'reasoning' ? 'div' : 'pre');
      body.className = item.kind === 'reasoning' ? 'turn-step__body markdown markdown--reasoning' : 'turn-step__body';
      row.append(title,body);progressScroller(body,row);
    }
    updateProgressRow(row, item, live, index === items.length - 1);
    return row;
  });
  reconcileChildren(list,rows);
  if (details.open) list._follow.sync();
  details.toggleAttribute('data-live-history',live);return details;
}

function renderTurnBody(body, message, live = false) {
  const existing = new Map([...body.querySelectorAll(':scope > [data-part-key], :scope > .turn-shells > .turn-shells__list > [data-part-key]')].map(el => [el.dataset.partKey,el]));
  const agentTools = new Set((message.activity || []).filter(item => item.kind === 'agent' && item.tool_event_id).map(item => item.tool_event_id));
  let offset = 0, group = [], groupOffset = 0, groupStart = 0, shells = [];
  const nodes = [];
  let afterPackage = false;
  const appendText = text => {
    const commentary = afterPackage;
    if (!text || (commentary && !text.trim())) return;
    const key = `${commentary ? 'team-comment' : 'text'}-${offset}`;
    const part = existing.get(key) || document.createElement(commentary ? 'details' : 'div');
    part.className = commentary ? 'team-comment' : 'turn-text';part.dataset.partKey = key;
    if (commentary) {
      if (!part.firstChild) part.append(document.createElement('summary'),document.createElement('div'));
      part.firstElementChild.textContent = t('agents.card.package.comment');
    }
    renderMarkdown(commentary ? part.lastElementChild : part,text);
    nodes.push(part);
  };
  // Between two pieces of text, one history of the steps then the commands it ran.
  const flush = () => {
    if (group.length) {
      const key = `group-${groupOffset}-${groupStart}`;
      const history = progressHistory(group,live && message.content.length <= groupOffset,existing.get(key));history.dataset.partKey = key;
      history.dataset.historyKey = key;nodes.push(history);group = [];
    }
    if (shells.length) {nodes.push(...shellCards(shells, existing, live));shells = [];}
  };
  for (const [index, item] of (message.activity || []).entries()) {
    if (!['tool','reasoning','approval','agent','card'].includes(item.kind)) continue;
    // The card already exposes the task and result; failed launches without a child stay in history.
    if (item.kind === 'tool' && item.action === 'create_subagent' && agentTools.has(item.id)) continue;
    const position = Math.max(offset,Math.min(message.content.length,item.offset || 0));
    if (position > offset) {flush();appendText(message.content.slice(offset,position));offset = position;}
    if (item.kind !== 'reasoning' && !(item.kind === 'tool' && item.action === 'manage_agents')) afterPackage = false;
    if (item.kind === 'agent') {
      if (typeof item.id !== 'string') continue;
      flush();
      const key = `agent-${item.id}`;
      const card = renderAgentCard(item, existing.get(key));card.dataset.partKey = key;
      nodes.push(card);continue;
    }
    if (item.kind === 'card') {
      if (typeof item.id !== 'string' || typeof agentCards === 'undefined') continue;
      flush();
      const key = `card-${item.id}`;
      const card = agentCards.render(item, existing.get(key));card.dataset.partKey = key;
      afterPackage = card.dataset.saCard === 'team_package';
      nodes.push(card);continue;
    }
    if (item.kind === 'tool' && item.action === 'execute_project_command' && typeof item.id === 'string') {
      shells.push(item);continue;
    }
    if (createdChatId(item)) {
      flush();
      const key = `chat-${item.id}`;
      const card = renderChatCard(item, existing.get(key));card.dataset.partKey = key;
      nodes.push(card);continue;
    }
    if (!group.length) {groupOffset = position;groupStart = index;}
    group.push(item);
  }
  flush();appendText(message.content.slice(offset));
  if (live) {
    let history = nodes.findLast(node => node.classList.contains('turn-history'));
    if (!history) {
      history = progressHistory([], true, existing.get('group-0-0'));history.dataset.partKey = 'group-0-0';
      nodes.unshift(history);
    }
    history.toggleAttribute('data-live-history', true);
    const latest = message.activity?.at(-1);
    const waiting = latest?.kind === 'approval' && latest.status === 'pending';
    const thinking = latest?.kind === 'reasoning' && (latest.offset || 0) >= message.content.length;
    history.dataset.phase = waiting ? 'waiting' : thinking ? 'thinking' : 'working';
    if (!history.querySelector('.turn-history__preview').textContent) {
      history.querySelector('.turn-history__preview').textContent = t(waiting ? 'progress.waiting' : message.content ? 'progress.writing' : 'progress.thinking');
    }
    history.querySelector('.thinking__timer').hidden = false;
  }
  reconcileChildren(body,nodes);
  if (live) updateThinkingTimer();
}

function renderThinkingStatus() {
  renderPermissionRequests();
  updateThinkingTimer();
}

function updateLiveTurn() {
  // Keep queued-message actions stationary; incoming deltas remain buffered.
  if (treeMenuTrigger?.closest('.msg--queued')) return;
  const run = state.runs.get(state.activeConversationId);
  if (!run?.pending) return;
  const stream = run.stream ||= {content:'', shown:0, activity:[], frame:null};
  const body = $('#messages .msg--stream .msg__text');
  if (!stream || !body) return;
  renderTurnBody(body, {content:stream.content.slice(0, stream.shown), activity:stream.activity.filter(item => (item.offset || 0) <= stream.shown)}, true);
  chatScroll.sync();
  // The pointer drawn in a shared page says the same thing as the progress line above it.
  syncBrowserCursor();
}

function revealTurn(run) {
  const stream = run.stream;
  if (!stream || stream.frame) return;
  if (document.hidden || state.runs.get(state.activeConversationId) !== run) {
    stream.shown = stream.content.length;return;
  }
  let previous = performance.now();
  const tick = now => {
    stream.frame = null;
    if (document.hidden || state.runs.get(state.activeConversationId) !== run) {
      stream.shown = stream.content.length;stream.resolve?.();stream.resolve = null;return;
    }
    const remaining = stream.content.length - stream.shown;
    const step = progressMotion.matches ? remaining : Math.max(1, Math.ceil(Math.min(now - previous, 64) * Math.max(0.12, remaining / 700)));
    stream.shown = Math.min(stream.content.length, stream.shown + step);
    // Do not render half of a surrogate pair.
    if (stream.shown < stream.content.length && /[\uD800-\uDBFF]/.test(stream.content[stream.shown - 1])) stream.shown++;
    previous = now;
    if (state.runs.get(state.activeConversationId) === run && (!stream.lastPaint || now - stream.lastPaint >= 40 || stream.shown === stream.content.length)) {updateLiveTurn();stream.lastPaint = now;}
    if (stream.shown < stream.content.length) stream.frame = requestAnimationFrame(tick);
    else {stream.resolve?.();stream.resolve = null;}
  };
  stream.frame = requestAnimationFrame(tick);
}

async function finishLiveTurn(run) {
  const stream = run.stream;if (!stream) return;
  cancelAnimationFrame(stream.frame);stream.frame = null;stream.shown = stream.content.length;
  stream.resolve?.();stream.resolve = null;
  if (!document.hidden && state.runs.get(state.activeConversationId) === run) updateLiveTurn();
}

const remoteTurnSync = {busy:false, targets:new Map()};

const conversationTitleOrder = {pending:1,generating:2,generated:3,failed:3,manual:4};

function preserveConversationTitle(target, current) {
  if (target && current && (current.title_state === 'manual' ||
      (conversationTitleOrder[current.title_state] || 0) > (conversationTitleOrder[target.title_state] || 0))) {
    target.title = current.title;target.title_state = current.title_state;
  }
}

function applyConversationTitle(id, title, titleState) {
  const conversation = findConversation(id)?.conversation;
  if (!conversation || conversation.title_state === 'manual') return;
  if ((conversationTitleOrder[titleState] || 0) < (conversationTitleOrder[conversation.title_state] || 0)) return;
  const titleFailed = titleState === 'failed' && conversation.title_state !== 'failed';
  if (conversation.title === title && conversation.title_state === titleState) return;
  for (const target of [conversation, state.persistedData && conversationInData(state.persistedData,id), state.runs.get(id)?.saved]) {
    if (target) {target.title = title;target.title_state = titleState;}
  }
  const refreshTitle = () => {
    renderSidebar();
    const label = $('#conversation-title');
    if (state.activeConversationId === id && label) label.textContent = findConversation(id)?.conversation.title || title;
  };
  const editor = document.querySelector('.tree-input');
  if (editor) editor.addEventListener('blur',refreshTitle,{once:true});
  else refreshTitle();
  if (state.activeConversationId === id && titleFailed) composerStatus(t('chat.title_failed'));
}

function remoteTarget(id) {
  return remoteTurnSync.targets.get(JSON.stringify([state.config?.firebase_email, id]));
}

function rememberRemoteTarget(id, snapshot) {
  if (typeof snapshot?.device_id !== 'string') return false;
  const previous = remoteTarget(id);
  remoteTurnSync.targets.set(JSON.stringify([state.config?.firebase_email, id]),
    {device_id:snapshot.device_id, device_name:snapshot.device_name});
  return previous?.device_id !== snapshot.device_id || previous?.device_name !== snapshot.device_name;
}

function remoteComputerIcon(id) {
  const target = remoteTarget(id);
  if (!target) return null;
  const indicator = document.createElement('span');indicator.className = 'remote-computer';
  const label = t('chat.remote_device').replace('{device}', target.device_name || 'AuraChat');
  indicator.title = label;indicator.setAttribute('role','img');indicator.setAttribute('aria-label',label);
  indicator.append(icon('computer'));
  return indicator;
}

async function waitRemoteReceipt(target, requestId, control = false) {
  const owner = state.config.firebase_email, deadline = Date.now() + (control ? 45000 : 24 * 60 * 60 * 1000);
  while (Date.now() < deadline) {
    if (state.config.firebase_email !== owner) throw new Error('login_required');
    const receipt = await invoke('remote_chat_receipt', {device_id:target.device_id,request_id:requestId});
    if (state.config.firebase_email !== owner) throw new Error('login_required');
    if (receipt.status === 'completed') return receipt;
    if (['failed','cancelled'].includes(receipt.status)) throw new Error(receipt.error || 'remote_request_failed');
    if (receipt.status === 'pending' && Date.now() - receipt.created_at > 300000) throw new Error('request_expired');
    await new Promise(resolve => setTimeout(resolve, 2000));
  }
  throw new Error('remote_request_unconfirmed');
}

async function conversationCommand(command, args) {
  const target = remoteTarget(args.conversation_id);
  if (!target) return invoke(command, args);
  const actions = {stop_chat:'stop',steer_chat:'steer',withdraw_guidance:'withdraw_guidance',resolve_approval:'approve',
    answer_question:'answer_question',stop_subagent:'stop_agent',stop_shell:'stop_shell',list_shells:'chat_recap'};
  const action = actions[command];
  if (!action) throw new Error('unsupported_remote_action');
  const arguments_ = {...args};
  if (command === 'resolve_approval') arguments_.approval_id = args.id;
  if (command === 'answer_question') arguments_.question_id = args.id;
  if (command === 'stop_subagent') arguments_.agent_id = args.id;
  if (command === 'stop_shell') arguments_.shell_id = args.id;
  delete arguments_.conversation_id;delete arguments_.id;
  const requestId = await invoke('remote_chat_request', {device_id:target.device_id,
    conversation_id:args.conversation_id,action,arguments:arguments_});
  return (await waitRemoteReceipt(target,requestId,true)).result;
}

async function requestRemoteChat(payload, run) {
  const target = remoteTarget(payload.conversation_id);
  run.remote = true;run.submitting = true;
  run.requestId = await invoke('remote_chat_request', {device_id:target.device_id,
    conversation_id:payload.conversation_id,action:'chat',arguments:payload});
  const receipt = await waitRemoteReceipt(target,run.requestId);
  const saved = await invoke('get_conversation', {conversation_id:payload.conversation_id});
  const data = await invoke('get_data');
  return {messages:saved.messages, data, usage:null, cancelled:receipt.result?.cancelled === true};
}

async function discoverRemoteTarget(id) {
  if (remoteTarget(id) || state.runs.get(id)?.pending) return;
  const owner = state.config.firebase_email;
  const snapshot = await invoke('remote_chat_snapshot', {conversation_id:id});
  if (owner !== state.config.firebase_email) throw new Error('login_required');
  rememberRemoteTarget(id, snapshot);
  if (snapshot?.status === 'running') await refreshRemoteTurn(id);
}

function releaseRemoteTurn(id) {
  if (!state.runs.get(id)?.remote || state.runs.get(id)?.pending || state.runs.get(id)?.queueOutcome === 'failed' || state.unread.has(id)) return;
  state.runs.delete(id);
  stopTimer();
}

async function refreshRemoteTurn(id = state.activeConversationId) {
  const owner = state.config?.firebase_email;
  const current = state.runs.get(id);
  if (!id || !owner || state.pendingConversations.get(id)?.saved === false || remoteTurnSync.busy || state.loadingConversation || (current?.pending && !current.remote)) return;
  remoteTurnSync.busy = true;
  const sameOwner = () => state.config?.firebase_email === owner;
  const stillActive = () => state.activeConversationId === id && sameOwner();
  try {
    const snapshot = await invoke('remote_chat_snapshot', {conversation_id:id,device_id:remoteTarget(id)?.device_id || null});
    if (!sameOwner()) return;
    if (typeof snapshot?.title === 'string') applyConversationTitle(id,snapshot.title,snapshot.title_state);
    if (rememberRemoteTarget(id, snapshot)) {
      renderSidebar();
      if (stillActive()) renderMessages();
      refreshActivityShells(id);
    }
    let run = state.runs.get(id);
    if (run?.pending && !run.remote) return;
    const target = remoteTarget(id);
    if (target) {
      const inbox = await invoke('remote_chat_inbox', {device_id:target.device_id,conversation_id:id});
      if (!sameOwner()) return;
      for (const item of inbox.approvals || []) retainApproval(item);
      const questions = inbox.questions || [];
      for (const item of pendingQuestions(id)) {
        if (!questions.some(remote => remote.id === item.id)) retainQuestion({...item,status:'answered'});
      }
      for (const item of questions) retainQuestion(item);
      if (stillActive()) {renderPermissionRequests();renderQuestions();}
      renderSidebar();
    }
    if (snapshot?.status === 'running') {
      if (run?.submitting && snapshot.started_at < run.since) return;
      if (!run?.remote || run.turnId !== snapshot.turn_id) {
        const saved = await invoke('get_conversation', {conversation_id:id});
        if (!sameOwner()) return;
        if (saved.updated_at > snapshot.started_at) return;
        run = Object.assign(run?.submitting ? run : {}, {pending:true, remote:true, turnId:snapshot.turn_id, since:snapshot.started_at,
          initialMessages:structuredClone(saved.messages || []), usage:null});
        state.runs.set(id, run);
        state.unread.delete(id);
      }
      if (run.remoteUpdatedAt === snapshot.updated_at) return;
      run.remoteUpdatedAt = snapshot.updated_at;
      const base = run.initialMessages;
      const prefix = Number.isInteger(snapshot.keep_count) ? base.slice(0, snapshot.keep_count) : base;
      const user = snapshot.user_message || (snapshot.user_content ? {role:'user',content:snapshot.user_content,attachments:[]} : null);
      run.messages = [...prefix, ...(user ? [user] : []), ...(snapshot.segments || [])];
      let guidanceCursor = prefix.length + (user ? 1 : 0);
      for (const pending of run.pendingGuidance || []) {
        const position = run.messages.findIndex((message,index) => index >= guidanceCursor && message.role === 'user' && message.content === pending.message.content);
        if (position >= 0) {pending.consumed = true;guidanceCursor = position + 1;}
      }
      syncRemoteGuidance(run,snapshot.guidance);
      if (run.stream?.frame) cancelAnimationFrame(run.stream.frame);
      run.stream = {content:snapshot.content || '', shown:(snapshot.content || '').length, activity:snapshot.activity || [], frame:null};
      if (stillActive()) {state.messages = run.messages;renderMessages();updateComposerControls();}
      startTimer();renderSidebar();
    } else if (!run?.submitting && (run?.pending && run.remote || (snapshot && snapshot.started_at > (findConversation(id)?.conversation.updated_at || 0)))) {
      const saved = await invoke('get_conversation', {conversation_id:id});
      if (!sameOwner()) return;
      const target = findConversation(id)?.conversation;if (target) Object.assign(target, saved);
      const baseline = state.persistedData && conversationInData(state.persistedData, id);
      if (baseline) Object.assign(baseline, structuredClone(saved));
      if (run?.queueOutcome === 'failed') {
        if (stillActive()) {restoreConversationHistory(id,saved);renderMessages();updateContextInfo();updateComposerControls();}
        if (run.queueOutcome === 'failed') return;
      }
      if (run) run.pending = false;
      state.runs.delete(id);
      let messages = (saved.messages || []).slice();
      if (!snapshot && run?.stream && saved.updated_at < run.since) {
        messages = [...run.messages, {role:'assistant',content:run.stream.content,activity:run.stream.activity}];
        queuedTurns.paused.add(id);
        if (stillActive()) composerStatus(t('chat.remote_offline'));
      } else if (stillActive()) composerStatus();
      const finished = ['completed','failed','cancelled'].includes(snapshot?.status);
      if (finished) state.runs.set(id,{pending:false,remote:true,messages,queueOutcome:snapshot.status,
        baseRevision:saved.revision,baseUpdatedAt:saved.updated_at});
      if (stillActive()) {state.conversationLoadFailed=false;state.messages = messages;renderMessages();updateContextInfo();updateComposerControls();}
      if (finished) markConversationFinished(id);
      stopTimer();renderSidebar();
      if (snapshot?.status === 'failed') {if (state.queues.get(id)?.length) queuedTurns.paused.add(id);}
      else flushQueue(id);
    }
  } catch (error) {
    console.error('Remote chat sync failed', error);
    if (stillActive()) composerStatus(localizeError(error));
  } finally {
    remoteTurnSync.busy = false;
  }
}

async function setupChatProgress() {
  const pollRemote = async () => {
    const ids = new Set([...state.runs].filter(([,run]) => run.remote && run.pending).map(([id]) => id));
    if (!document.hidden) ids.add(state.activeConversationId);
    for (const id of ids) await refreshRemoteTurn(id);
    const watching = [...state.runs.values()].some(run => run.remote && run.pending);
    setTimeout(pollRemote, watching ? 3000 : 15000);
  };
  setTimeout(pollRemote, 3000);
  document.addEventListener('visibilitychange', () => {
    document.documentElement.classList.toggle('is-backgrounded',document.hidden);
    if (!document.hidden) {updateLiveTurn();return;}
    for (const run of state.runs.values()) {
      const stream = run.stream;if (!stream) continue;
      cancelAnimationFrame(stream.frame);stream.frame = null;stream.shown = stream.content.length;
      stream.resolve?.();stream.resolve = null;
    }
  });
  await appWindow.listen('chat-progress', ({payload}) => {
    if (!payload || typeof payload.text !== 'string') return;
    const run = state.runs.get(payload.conversation_id);if (!run?.pending) return;
    if (payload.kind === '__usage') {
      try {run.liveUsage = JSON.parse(payload.text);} catch (error) {console.error('Invalid usage update', error);return;}
      refreshChatPreviewUsage(payload.conversation_id);
      if (state.activeConversationId === payload.conversation_id) updateContextInfo();
      return;
    }
    const stream = run.stream ||= {content:'', shown:0, activity:[], frame:null};
    if (payload.kind === '__delta') {stream.content += payload.text;revealTurn(run);}
    else if (payload.kind === '__reasoning') {
      let item = stream.activity.at(-1);
      if (item?.kind !== 'reasoning' || item.offset !== stream.content.length) {item = {kind:'reasoning', text:'', offset:stream.content.length};stream.activity.push(item);}
      item.text += payload.text;
    } else if (payload.kind === '__activity') {
      try {
        const item = JSON.parse(payload.text);if (!['tool','card'].includes(item.kind) || typeof item.id !== 'string') return;
        const previous = stream.activity.find(entry => entry.kind === item.kind && entry.id === item.id);
        if (previous) Object.assign(previous, item);else stream.activity.push({...item, offset:stream.content.length});
        if (item.action === 'update_plan' && state.activeConversationId === payload.conversation_id) scheduleActivityRender();
      } catch (_) {return;}
    } else if (payload.kind === '__tool_images') {
      let item;
      try {item = JSON.parse(payload.text);} catch (_) {return;}
      if (!rememberToolImages(payload.conversation_id, item)) return;
    }
    else if (payload.kind === '__question_summary') {
      let message;
      try {message = JSON.parse(payload.text);} catch (_) {return;}
      if (message.role !== 'user' || typeof message.content !== 'string') return;
      if (stream.frame) {cancelAnimationFrame(stream.frame);stream.frame=null;}
      if (stream.content || stream.activity.length) {
        run.messages.push({role:'assistant',content:stream.content,activity:stream.activity});
      }
      run.messages.push(message);
      stream.content='';stream.shown=0;stream.activity=[];
    }
    else if (payload.kind === '__guidance_queued' || payload.kind === '__guidance_withdrawn') {
      let item;
      try {item = JSON.parse(payload.text);} catch (_) {return;}
      if (payload.kind === '__guidance_queued') {if (!trackQueuedGuidance(run,item)) return;}
      else dropPendingGuidance(run,item?.id);
    }
    else if (payload.kind === '__steering') {
      let message;
      try { message = JSON.parse(payload.text); } catch (_) { return; }
      if (!consumeQueuedGuidance(payload.conversation_id, message)) return;
      delete message.guidance_id;
      if (stream.frame) { cancelAnimationFrame(stream.frame); stream.frame = null; }
      // Keep the partial answer and show the guidance as a normal user turn in chronology.
      if (stream.content || stream.activity.length) run.messages.push({role:'assistant',content:stream.content,activity:stream.activity});
      run.messages.push({...message, guidance:true});
      stream.content = ''; stream.shown = 0; stream.activity = [];
    }
    if (state.activeConversationId === payload.conversation_id) {
      if (['__steering','__question_summary','__guidance_queued','__guidance_withdrawn'].includes(payload.kind)) {
        state.messages = run.messages;renderMessages();
      }
      else revealTurn(run);
    }
  });
  // Retain compatibility with native project events emitted by older builds.
  await appWindow.listen('project-tool-activity', ({payload}) => {
    const run = state.runs.get(payload?.conversation_id);if (!run?.pending) return;
    run.activity = `${t(payload.action === 'read_project_file' ? 'chat.reading_file' : 'chat.listing_folder')}: ${payload.path}`;
    if (state.activeConversationId === payload.conversation_id) renderThinkingStatus();
  });
}
