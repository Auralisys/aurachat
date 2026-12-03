// Agents mentioned with `@` (contracts §12) and projects tagged with `#` in a Super agent chat are not ranges:
// the text keeps «@Name» or «#Name» and `mentions` names them.
const MAX_AGENT_MENTIONS = 6, MAX_PROJECT_MENTIONS = 3;

function messageMentions(message) {
  const seen = new Set();
  return (Array.isArray(message?.mentions) ? message.mentions : []).flatMap(mention => {
    const kind = mention?.kind, id = kind === 'agent' ? mention.agent_id : kind === 'project' ? mention.project_id : null;
    if (typeof id !== 'string' || !id || seen.has(`${kind}:${id}`)) return [];
    seen.add(`${kind}:${id}`);
    return [kind === 'agent' ? {kind, agent_id:id} : {kind, project_id:id}];
  });
}

function mentionedAgent(id) {
  return window.saAgents?.ui?.byId(id) || null;
}

function mentionedProject(id) {
  return (state.data?.projects || []).find(project => project.id === id) || null;
}

// «@Name» of each mentioned agent still in the roster, and «#Name» of each tagged project that still exists,
// becomes its own part; the longest name wins.
function splitAgentMentions(parts, message) {
  const named = messageMentions(message).map(mention => mention.kind === 'agent'
    ? {sigil:'@', kind:'agent', item:mentionedAgent(mention.agent_id)} : {sigil:'#', kind:'project', item:mentionedProject(mention.project_id)})
    .filter(entry => entry.item?.name).sort((a, b) => b.item.name.length - a.item.name.length);
  if (!named.length) return parts;
  return parts.flatMap(part => {
    if (part.pasted) return [part];
    const text = part.text, out = [];
    let last = 0;
    for (const {index} of text.matchAll(/[@#]/g)) {
      if (index < last || (index > 0 && !/\s/.test(text[index - 1]))) continue;
      const found = named.find(({sigil, item}) => text[index] === sigil && text.startsWith(item.name, index + 1) &&
        !/[\p{L}\p{N}_]/u.test(text[index + 1 + item.name.length] || ''));
      if (!found) continue;
      if (index > last) out.push({text:text.slice(last, index)});
      last = index + 1 + found.item.name.length;
      out.push({text:text.slice(index, last), pasted:true, kind:found.kind, ...(found.kind === 'agent' ? {agent_id:found.item.id} : {project_id:found.item.id})});
    }
    if (!out.length) return [part];
    if (last < text.length) out.push({text:text.slice(last)});
    return out;
  });
}

// Display-only ranges: content remains the complete plain text sent to the model.
function messageParts(message) {
  return splitAgentMentions(pasteParts(message), message);
}

function pasteParts(message) {
  const content = message.content || '', ranges = message.pastes;
  if (ranges == null || (Array.isArray(ranges) && !ranges.length)) return [{text:content}];
  let end = 0;
  const boundary = n => !(n > 0 && n < content.length && /[\uD800-\uDBFF]/.test(content[n - 1]) && /[\uDC00-\uDFFF]/.test(content[n]));
  if (!Array.isArray(ranges) || ranges.length > 100 || !ranges.every(range => {
    if (!range || !Number.isSafeInteger(range.start) || !Number.isSafeInteger(range.end) ||
      range.start < end || range.end <= range.start || range.end > content.length || !boundary(range.start) || !boundary(range.end)) return false;
    end = range.end;return true;
  })) {
    console.warn('Invalid pasted-text ranges; displaying the complete message');
    return [{text:content}];
  }
  const parts = [];end = 0;
  for (const range of ranges) {
    if (range.start > end) parts.push({text:content.slice(end, range.start)});
    parts.push({text:content.slice(range.start, range.end), pasted:true, ...(range.kind === 'file' ? {kind:'file'} : {})});end = range.end;
  }
  if (end < content.length) parts.push({text:content.slice(end)});
  return parts;
}

function composerMessage(parts = composerParts()) {
  const raw = parts.map(part => part.text).join('');
  const content = raw.trim(), left = raw.length - raw.trimStart().length, right = left + content.length;
  let offset = 0;
  const pastes = [], agents = [], projects = [];
  for (const part of parts) {
    const start = Math.max(offset, left), end = Math.min(offset + part.text.length, right);
    if (part.pasted && (part.kind === 'agent' || part.kind === 'project')) {
      // The chip's «@Name» or «#Name» stays plain text; only a whole chip names the agent or the project.
      if (end - start === part.text.length) {
        if (part.kind === 'agent' && part.agent_id) agents.push({kind:'agent', agent_id:part.agent_id});
        if (part.kind === 'project' && part.project_id) projects.push({kind:'project', project_id:part.project_id});
      }
    } else if (part.pasted && end > start) {
      // A mention cut by trimming is no longer a whole path: it stays an ordinary block.
      pastes.push({start:start - left, end:end - left, ...(part.kind === 'file' && end - start === part.text.length ? {kind:'file'} : {})});
    }
    offset += part.text.length;
  }
  const mentions = [...messageMentions({mentions:agents}).slice(0, MAX_AGENT_MENTIONS), ...messageMentions({mentions:projects}).slice(0, MAX_PROJECT_MENTIONS)];
  if (pastes.length > 100) {
    console.warn('Too many pasted-text blocks; displaying the complete message');
    return {content, ...pasteMetadata({mentions})};
  }
  return {content, ...pasteMetadata({pastes, mentions})};
}

function pasteMetadata(message) {
  const mentions = messageMentions(message);
  return {...(message.pastes?.length ? {pastes:message.pastes} : {}), ...(mentions.length ? {mentions} : {})};
}

function restoreMessageDraft(message, append = false) {
  const existing = append && composerText().trim() ? [...composerParts(), {text:'\n'}] : [];
  setComposerParts([...existing, ...messageParts(message)]);
}

function messagePreview(message) {
  return messageParts(message).map(part => part.kind === 'file' ? pathName(part.text) : part.pasted && part.kind !== 'agent' && part.kind !== 'project' ? pastedLabel(part.text) : part.text).join(' ');
}

function pastedLabel(text) {
  return t('chat.pasted_lines').replace('{count}', String(pastedLineCount(text)));
}

// A mentioned agent that cannot answer now says so instead of disappearing.
function agentMentionNote(agent) {
  if (!agent) return '';
  return window.saAgents?.ui?.isPaused?.(agent) ? t('mentions.agent_paused').replace('{name}', agent.name) : '';
}

function renderMessagePastes(target, message) {
  for (const part of messageParts(message)) {
    if (!part.pasted) {target.append(document.createTextNode(part.text));continue;}
    if (part.kind === 'agent' || part.kind === 'project') {
      const name = document.createElement('span');name.className = part.kind === 'project' ? 'mnp mnp--project' : 'mnp';name.textContent = part.text;
      const note = part.kind === 'agent' ? agentMentionNote(mentionedAgent(part.agent_id)) : t('mentions.project');
      if (note) name.title = note;
      target.append(name);continue;
    }
    const chip = document.createElement('button');chip.type = 'button';chip.className = 'paste-token message-paste';
    if (part.kind === 'file') {
      chip.classList.add('mention-token');chip.title = part.text;
      chip.setAttribute('aria-label', `${t('mentions.open')}: ${part.text}`);
      chip.append(fileIcon(part.text), document.createTextNode(pathName(part.text)));
      chip.onclick = () => openMentionedPath(part.text);
      target.append(chip);continue;
    }
    chip.setAttribute('aria-haspopup', 'dialog');chip.setAttribute('aria-label', `${t('chat.open_paste')}: ${pastedLabel(part.text)}`);
    chip.append(icon('file'), document.createTextNode(pastedLabel(part.text)));
    chip.onclick = () => openMessagePaste(part.text, chip);
    target.append(chip);
  }
}

function openMessagePaste(text, opener) {
  if (document.querySelector('.message-paste-viewer[open]')) return;
  const dialog = document.createElement('dialog');dialog.className = 'project-dialog message-paste-viewer';
  dialog.setAttribute('aria-labelledby', 'message-paste-title');
  const header = document.createElement('header');header.className = 'project-dialog__header';
  const title = document.createElement('h2');title.id = 'message-paste-title';title.textContent = pastedLabel(text);
  const actions = document.createElement('div');actions.className = 'message-paste-viewer__actions';
  const copy = messageAction('copy', 'chat.copy', button => copyText(text, button));
  const close = messageAction('close', 'chat.close_paste', () => dialog.close());
  actions.append(copy, close);header.append(title, actions);
  const body = document.createElement('pre');body.className = 'message-paste-viewer__text';body.tabIndex = 0;body.textContent = text;
  dialog.append(header, body);document.body.append(dialog);
  dialog.addEventListener('close', () => {dialog.remove();if (opener.isConnected) opener.focus();}, {once:true});
  dialog.showModal();close.focus();
}
