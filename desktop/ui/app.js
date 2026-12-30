// AuraChat — frontend statico (nessun bundler). Parla col backend Tauri
// tramite il global `__TAURI__` (withGlobalTauri: true).

const { invoke } = window.__TAURI__.core;
const appWindow = window.__TAURI__.window.getCurrentWindow();
const readAloud = { request: 0, button: null, source: null, context: null };

// Il backend sopprime le notifiche di fine turno solo se questa chat è aperta
// e la finestra è a fuoco; in tray/minimizzata la notifica arriva comunque.
function reportViewingChat(id) {
  invoke('set_viewing_chat', { conversation_id: id && chatViewVisible() ? id : null }).catch(() => {});
}

let skillsChooser = null;
let mentionsChooser = null;
let pendingConversationLink = null;

const DEFAULT_CONFIG = {
  firebase_project_id: '',
  firebase_api_key: '',
  firebase_email: '',
  firebase_auth_set: false,
  api_key_set: false,
  models: [],
  active_model: '',
};

const state = {
  config: { ...DEFAULT_CONFIG },
  data: { projects: [] },
  activeConversationId: null,
  activeConversationSection: null,
  pendingProjectId: null,
  messages: [],
  attachments: [],
  editingMessageIndex: null,
  failedSend: null,
  runs: new Map(),
  unread: new Set(),
  drafts: new Map(),
  queues: new Map(),
  pendingConversations: new Map(),
  persistedData: null,
  resultEpoch: 0,
  get busy() { return !!this.runs.get(this.activeConversationId)?.pending; },
  preparing: false,
  loadingConversation: false,
  conversationLoadFailed: false,
  conversationLoadEpoch: 0,
  changingModel: false,
  navigation: [],
  navigationIndex: -1,
  navigating: false,
  busySince: 0,
  lastUsage: null,
  timer: null,
};

const $ = (sel) => document.querySelector(sel);

// ===== i18n =====
let lang = 'en';
let strings = {};

function detectLang() {
  const n = (navigator.language || 'en').toLowerCase();
  return n.startsWith('it') ? 'it' : 'en';
}

async function loadLocales() {
  lang = detectLang();
  try {
    strings = JSON.parse(await invoke('get_locale', { lang }));
  } catch (_) {
    strings = {};
  }
}

function t(key) {
  if (strings[key] != null && strings[key] !== '') return strings[key];
  return key;
}

function applyTranslations() {
  document.documentElement.lang = lang;
  document.querySelectorAll('[data-i18n]').forEach((el) => (el.textContent = t(el.dataset.i18n)));
  document.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
    const value = t(el.dataset.i18nPlaceholder);
    if (el.hasAttribute('contenteditable')) {el.setAttribute('data-placeholder', value);el.setAttribute('aria-placeholder', value);}
    else el.setAttribute('placeholder', value);
  });
  document.querySelectorAll('[data-i18n-aria-label]').forEach((el) => el.setAttribute('aria-label', t(el.dataset.i18nAriaLabel)));
  document.querySelectorAll('[data-i18n-title]').forEach((el) => el.setAttribute('title', t(el.dataset.i18nTitle)));
}

// ===== Form =====
function formHTML(submitLabel) {
  return `
    <form class="form" data-form novalidate>
      <label class="field">
        <span class="field__label">${t('form.api_key')}</span>
        <input class="field__input" name="api_key" type="password" placeholder="••••••••" autocomplete="off" spellcheck="false" />
        <span class="field__note">${t('form.api_key_note')}</span>
      </label>

      <p class="form__error" data-role="error" hidden></p>

      <button type="submit" class="btn btn--primary">${submitLabel}</button>
    </form>`;
}

function fillForm(form) {
  form.elements.api_key.value = '';
}

async function handleSubmit(form) {
  const payload = {
    firebase_project_id: state.config.firebase_project_id,
    firebase_api_key: state.config.firebase_api_key,
    firebase_email: state.config.firebase_email,
    firebase_password: null,
    api_key: form.elements.api_key.value.trim() || null,
  };
  const error = form.querySelector('[data-role="error"]');
  error.hidden = true;
  const submit = form.querySelector('[type="submit"]');
  submit.disabled = true;
  try {
    state.config = await invoke('save_config', { input: payload });
    updateAccount();
    populateModelSelect();
    return true;
  } catch (e) {
    error.textContent = localizeError(e);
    error.hidden = false;
    return false;
  } finally {
    submit.disabled = false;
  }
}

// ===== Albero (progetti → cartelle → conversazioni) =====
function uid() {
  return crypto.randomUUID();
}

function findConversation(id) {
  const standalone = (state.data.conversations || []).find(c => c.id === id);
  if (standalone) return { project: null, folder: null, conversation: standalone };
  for (const project of state.data.projects) {
    const conversation = project.conversations.find(c => c.id === id);
    if (conversation) return { project, conversation };
  }
  return null;
}

function activeConversation() {
  return state.activeConversationId ? findConversation(state.activeConversationId) : null;
}

function allConversations() {
  const out = [...(state.data.conversations || [])];
  for (const project of state.data.projects) out.push(...project.conversations);
  return out;
}

function conversationInData(data, id) {
  return [...(data.conversations || []), ...(data.projects || []).flatMap(p => p.conversations)].find(c => c.id === id);
}

function saveChatDraft() {
  state.drafts.set(state.activeConversationId, {text:composerText(), parts:composerParts(), attachments:structuredClone(state.attachments), editing:state.editingMessageIndex});
}

function restoreChatDraft(id) {
  const draft = state.drafts.get(id);
  setComposerParts(draft?.parts || [{text:draft?.text || ''}]);autoGrow();
  state.attachments = structuredClone(draft?.attachments || []);state.editingMessageIndex = draft?.editing ?? null;renderDraft();
  if (mediaErrors.has(id)) composerStatus(mediaErrors.get(id));
}

function appendConversationDraft(id, text) {
  const draft = state.drafts.get(id) || { text: '', attachments: [], editing: null };
  const separator = draft.text && !/\s$/.test(draft.text) ? ' ' : '';
  draft.text = (draft.text || '') + separator + text;
  if (draft.parts) draft.parts.push({text:separator + text});
  state.drafts.set(id, draft);
}

function applyChatData(data) {
  const baseline = structuredClone(data);
  // A save or refresh can predate a chat created while that request was in flight.
  for (const [id, pending] of state.pendingConversations) {
    if (pending.owner !== state.config.firebase_email) {state.pendingConversations.delete(id);continue;}
    const current = findConversation(id);
    if (!current || conversationInData(data,id)) continue;
    const container = current.project ? data.projects.find(project => project.id === current.project.id) : data;
    if (container) (container.conversations ||= []).push(current.conversation);
  }
  state.data = data;state.persistedData = baseline;
}

let dataSave = Promise.resolve();
function persist(options = {}) {
  const owner = state.config.firebase_email;
  const data = structuredClone(state.data), base = structuredClone(state.persistedData);
  const save = dataSave.then(() => saveChatData(options,owner,data,base));
  dataSave = save.catch(() => {});
  return save;
}

async function saveChatData({throwOnError = false}, owner, desired, base) {
  try {
    if (owner !== state.config.firebase_email) throw new Error('login_required');
    const epoch = state.resultEpoch;
    const data = await invoke('save_data', { data: desired, base });
    if (owner !== state.config.firebase_email) throw new Error('login_required');
    // A background answer can arrive before this older save response.
    for (const [id, run] of state.runs) {
      if (run.completedEpoch > epoch && run.saved) {
        const target = conversationInData(data, id);if (target) Object.assign(target, structuredClone(run.saved));
      }
    }
    for (const conversation of allConversations()) {
      preserveConversationTitle(conversationInData(data, conversation.id), conversation);
    }
    for (const [id, pending] of state.pendingConversations) {
      if (conversationInData(data,id)) pending.saved = true;
    }
    applyChatData(data);
    renderSidebar();
    updateContextInfo();
    return true;
  } catch (e) {
    if (owner !== state.config.firebase_email) throw e;
    try {
      const data = await invoke('get_data');
      if (owner !== state.config.firebase_email) throw new Error('login_required');
      applyChatData(data);
    } catch (recoveryError) {
      if (owner !== state.config.firebase_email) throw e;
      console.error('Reloading chat data after a failed save failed',recoveryError);
    }
    renderSidebar();
    if (throwOnError) throw e;
    showError(localizeError(e));
    return false;
  }
}

// ===== Sidebar =====
function renderSidebar() {
  closeTreeMenu();
  hideProjectPreview();
  const startup = foldedOwner !== state.config.firebase_email;
  if (startup) {
    foldedChats.projects.clear();foldedChats.recents.clear();foldedOwner = state.config.firebase_email;
  }
  const tree = $('#sidebar-tree');
  const collapsed = new Set([...tree.querySelectorAll('details:not([open])')].map(el => el.dataset.projectId));
  // On the first render only the project of the last used chat is open; later renders keep what the user opened or closed.
  const activeProject = findConversation(state.activeConversationId)?.project?.id;
  tree.innerHTML = '';
  if (state.data.projects.length === 0) {
    const create = document.createElement('button');create.className = 'tree-empty-action';create.textContent = t('project.create');create.onclick = newProject;tree.appendChild(create);
  }
  for (const project of state.data.projects) {
    const element = projectEl(project);element.open = startup ? project.id === activeProject : !collapsed.has(project.id);tree.appendChild(element);
  }
  const recent = $('#recent-chats');
  const owners = new Map();
  for (const project of state.data.projects) for (const chat of project.conversations) owners.set(chat.id,project);
  recent.replaceChildren();
  // v3:ui-a: agent chats (direct, training, team management) live under «Super agents», not in Recenti.
  appendChatTree(recent,allConversations().filter(c => !window.saAgents?.isAgentChat(c)).sort((a,b) => b.updated_at-a.updated_at),'recents',chat => owners.get(chat.id),12);
  if (!recent.children.length) {
    const create = document.createElement('button');create.className = 'tree-empty-action';create.textContent = t('sidebar.new_chat');create.onclick = () => newChat();
    recent.appendChild(create);
  }
  populateProjectMenu();
  refreshChatCards();
  window.saAgents?.renderSidebar(); // v3:ui-a
}

const ICONS = {
  "shield-alert": '<path d="M12 3 4 6v6c0 5 8 9 8 9s8-4 8-9V6z"/><path d="M12 8v4"/><circle cx="12" cy="16" r=".5" fill="currentColor" stroke="none"/>',
  "shield": '<path d="M12 3 4 6v6c0 5 8 9 8 9s8-4 8-9V6z"/><path d="m8 12 3 3 5-6"/>',
  "terminal": '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="m7 9 3 3-3 3m6 0h4"/>',
  "back": "<path d=\"m10 6-6 6 6 6M4 12h16\"/>",
  "forward": "<path d=\"m14 6 6 6-6 6M4 12h16\"/>",
  "sidebar": "<rect x=\"3\" y=\"4\" width=\"18\" height=\"16\" rx=\"4\"/><path d=\"M9 4v16m-3-10 0 4\"/>",
  "home": "<path d=\"m3.5 10 7.3-6a2 2 0 0 1 2.4 0l7.3 6M5 9v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9M9 21v-7h6v7\"/>",
  "settings": "<path d=\"M4 7h7m4 0h5M4 17h3m4 0h9\"/><circle cx=\"13\" cy=\"7\" r=\"2\"/><circle cx=\"9\" cy=\"17\" r=\"2\"/>",
  "plus": "<path d=\"M12 5v14M5 12h14\"/>",
  "close": "<path d=\"m6 6 12 12M18 6 6 18\"/>",
  "minimize": "<path d=\"M5 12h14\"/>",
  "chevron": "<path d=\"m8 10 4 4 4-4\"/>",
  "send": "<path d=\"M12 19V5m-6 6 6-6 6 6\"/>",
  "project": "<path d=\"M3 8V6a2 2 0 0 1 2-2h4.2a2 2 0 0 1 1.4.6L13 7h6a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z\"/><path d=\"M3 10h18\"/>",
  "folder": "<path d=\"M3 8V6a2 2 0 0 1 2-2h4l3 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z\"/>",
  "folderPlus": "<path d=\"M3 8V6a2 2 0 0 1 2-2h4l3 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z\"/><path d=\"M12 11v6m-3-3h6\"/>",
  "chat": "<path d=\"M7 4h10a4 4 0 0 1 4 4v6a4 4 0 0 1-4 4h-6l-6 3v-4a4 4 0 0 1-2-3V8a4 4 0 0 1 4-4Z\"/>",
  "more": "<circle cx=\"5\" cy=\"12\" r=\".8\"/><circle cx=\"12\" cy=\"12\" r=\".8\"/><circle cx=\"19\" cy=\"12\" r=\".8\"/>",
  "rename": "<path d=\"m14 5 3-3 5 5-3 3M14 5l-9 9-1 6 6-1 9-9M14 5l5 5\"/>",
  "delete": "<path d=\"M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5m4-5v5\"/>",
  "copy": '<rect x="8" y="8" width="12" height="12" rx="3"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h3"/>',
  "speaker": '<path d="m11 5-6 4H2v6h3l6 4ZM15 8a6 6 0 0 1 0 8m3-11a10 10 0 0 1 0 14"/>',
  "thumbUp": '<path d="M8 10v10H4a2 2 0 0 1-2-2v-6a2 2 0 0 1 2-2h4Zm0 0 5-8a3 3 0 0 1 2 3l-1 4h5a3 3 0 0 1 3 3l-2 7a2 2 0 0 1-2 1H8"/>',
  "thumbDown": '<path d="M8 14V4H4a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h4Zm0 0 5 8a3 3 0 0 0 2-3l-1-4h5a3 3 0 0 0 3-3l-2-7a2 2 0 0 0-2-1H8"/>',
  "retry": '<path d="M20 7v5h-5M4 17v-5h5"/><path d="M6 7a7 7 0 0 1 12-2l2 2M4 17l2 2a7 7 0 0 0 12-2"/>',
  "mic": '<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10v2a7 7 0 0 0 14 0v-2M12 19v3m-4 0h8"/>',
  "stop": '<rect x="6" y="6" width="12" height="12" rx="3"/>',
  "file": '<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9l-6-6Z"/><path d="M14 3v6h6M8 13h8m-8 4h6"/>',
  "usage": '<path d="M4 19h16M7 15v-4m5 4V5m5 10V8"/>',
  "check": "<path d=\"m5 12 4 4L19 6\"/>"
};

function icon(name) {
  if (importedIcons[name]) {
    const template = document.createElement('template');
    template.innerHTML = importedIcons[name];
    const svg = template.content.firstElementChild;
    svg.classList.add('ui-icon');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    // Preserve filled glyphs and source strokes against the legacy outline icon rules.
    for (const [property, fallback] of Object.entries({fill:'black', stroke:'none', 'stroke-width':'1', 'stroke-linecap':'butt', 'stroke-linejoin':'miter'})) {
      svg.style.setProperty(property, svg.getAttribute(property) || fallback);
    }
    return svg;
  }
  const glyph = {computer:'Monitor', gear:'Settings', person:'UserRound', cpu:'Cpu', microphone:'Mic', search:'Search', back:'ArrowLeft', trash:'Trash2', compose:'MessageCirclePlus', chat:'MessageSquare', project:'Folder', file:'FileText', image:'Image', fileCode:'FileCode', fileData:'FileJson', shield:'ShieldCheck', agents:'Bot', settings:'Settings2', terminal:'SquareTerminal', check:'Check', more:'Ellipsis', chevron:'ChevronDown', globe:'Globe', external:'ExternalLink', forward:'ArrowRight', reload:'RotateCw', capture:'MessageSquarePlus', summary:'List', panelRight:'PanelRight', expand:'Maximize2', restore:'Minimize2', git:'GitBranch', sources:'Files', link:'Link2', handoff:'ArrowRightLeft', alert:'CircleAlert', plan:'ListChecks', sparkles:'Sparkles', undo:'Undo2'}[name];
  if (glyph && lucide.icons[glyph]) return lucide.createElement(lucide.icons[glyph], {class:'ui-icon','aria-hidden':'true'});
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('ui-icon');
  svg.innerHTML = ICONS[name];
  return svg;
}

function actionBtn(iconName, i18nKey, onClick, danger) {
  const b = document.createElement('button');
  b.className = 'tree-action' + (danger ? ' tree-action--danger' : '');
  b.appendChild(icon(iconName));
  b.title = t(i18nKey);
  b.setAttribute('aria-label', t(i18nKey));
  b.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    onClick();
  });
  return b;
}

function projectHeadEl(project) {
  const el = document.createElement('summary');
  el.className = 'tree-project__head';
  const disclosure = icon('chevron');
  disclosure.classList.add('tree-disclosure');
  const folder = icon('project');
  folder.classList.add('tree-icon', 'tree-icon--closed');
  const openFolder = icon('projectOpen');
  openFolder.classList.add('tree-icon', 'tree-icon--open');
  const name = document.createElement('span');
  name.className = 'tree-project__name';
  name.textContent = project.name;
  name.addEventListener('dblclick', () => renameInline(name, project.name, value => renameProject(project.id, value)));
  const actions = document.createElement('div');
  actions.className = 'tree-actions';
  const more = actionBtn('more', 'sidebar.options', () => {
    if (more.getAttribute('aria-expanded') === 'true') closeTreeMenu();
    else openProjectMenu(el, project, name, more);
  });
  configureMenuTrigger(more);
  actions.append(more, actionBtn('compose', 'sidebar.new_chat', () => newChat(project.id)));
  el.append(disclosure, folder, openFolder, name, actions);
  el.addEventListener('contextmenu', e => {
    if (e.target.closest('input')) return;
    e.preventDefault();
    openProjectMenu(el, project, name, more, { x:e.clientX, y:e.clientY });
  });
  el.addEventListener('keydown', e => {
    if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
      e.preventDefault();openProjectMenu(el, project, name, more);
    }
  });
  el.addEventListener('pointerenter', () => scheduleProjectPreview(el, project.id));
  el.addEventListener('pointerleave', deferHideProjectPreview);
  el.addEventListener('focusin', () => scheduleProjectPreview(el, project.id));
  el.addEventListener('focusout', deferHideProjectPreview);
  return el;
}

function configureMenuTrigger(button) {
  button.setAttribute('aria-haspopup', 'menu');
  button.setAttribute('aria-expanded', 'false');
  button.setAttribute('aria-controls', 'tree-menu');
}

let treeMenuTrigger = null;
let previewTimer = null;
let previewRow = null;

function positionTreeOverlay(panel, row, point) {
  const rect = row.getBoundingClientRect();
  const width = panel.offsetWidth, height = panel.offsetHeight;
  let left = point ? point.x : rect.right + 8;
  if (left + width > innerWidth - 8) left = point ? innerWidth - width - 8 : rect.left - width - 8;
  panel.style.left = `${Math.max(8, left)}px`;
  panel.style.top = `${Math.max(8, Math.min(point ? point.y : rect.top, innerHeight - height - 8))}px`;
}

function closeTreeMenu(restoreFocus = false) {
  const resumeTurn = !!treeMenuTrigger?.closest('.msg--queued');
  const resumeGit = !!treeMenuTrigger?.closest('.git-group, .git-panel');
  $('#tree-menu').hidden = true;
  treeMenuTrigger?.setAttribute('aria-expanded', 'false');
  treeMenuTrigger?.closest('.tree-project__head, .tree-conv, .sidebar__section-head, .chat-header')?.classList.remove('is-menu-open');
  if (restoreFocus) treeMenuTrigger?.focus();
  treeMenuTrigger = null;
  if (resumeTurn) requestAnimationFrame(() => updateLiveTurn());
  if (resumeGit) scheduleActivityRender();
}

function showTreeMenu(row, trigger, heading, entries, point) {
  closeTreeMenu();hideProjectPreview();closeChoiceMenus();
  const panel = $('#tree-menu');
  const title = document.createElement('p');
  title.className = 'tree-menu__title';title.textContent = heading;
  panel.replaceChildren(title);
  for (const [glyph, key, action, disabled = false] of entries) {
    const button = document.createElement('button');
    button.className = 'tree-menu__item' + (glyph === 'delete' ? ' tree-menu__item--danger' : '');
    button.setAttribute('role', 'menuitem');
    const conversationId = row.closest('.tree-conv')?.dataset.conversationId;
    // A running chat locks its own row and its project's menu, never its sibling chats.
    const projectId = conversationId ? null : row.closest('.tree-project')?.dataset.projectId;
    button.disabled = disabled || state.preparing || queuedTurns.preparing.has(conversationId) || !!state.runs.get(conversationId)?.pending || !!state.data.projects.find(p => p.id === projectId)?.conversations.some(c => state.runs.get(c.id)?.pending || queuedTurns.preparing.has(c.id));
    const label = document.createElement('span');label.textContent = t(key);
    button.append(icon(glyph), label);
    button.onclick = () => { closeTreeMenu(true);action(); };
    panel.appendChild(button);
  }
  treeMenuTrigger = trigger;trigger.setAttribute('aria-expanded', 'true');
  row.classList.add('is-menu-open');panel.setAttribute('aria-label', heading);
  panel.hidden = false;
  const bounds = row.getBoundingClientRect();
  positionTreeOverlay(panel, row, point || {x:bounds.right - panel.offsetWidth,y:bounds.bottom + 4});
  panel.querySelector('button:not(:disabled)')?.focus();
}

function openProjectMenu(row, project, name, trigger, point) {
  const total = projectIndexChats(project).length;
  showTreeMenu(row, trigger, `${project.name} · ${total} ${t(total === 1 ? 'sidebar.chat_one' : 'sidebar.chat_many')}`, [
    ['settings', 'project.edit', () => openProjectEditor(project.id)],
    ['rename', 'sidebar.rename', () => renameInline(name, project.name, value => renameProject(project.id, value))],
    ['delete', 'sidebar.delete_project', () => deleteProject(project.id)],
  ], point);
}

function hideProjectPreview() {
  clearTimeout(previewTimer);
  $('#project-preview').hidden = true;
  previewRow?.removeAttribute('aria-describedby');
  previewRow = null;
}

function deferHideProjectPreview() {
  clearTimeout(previewTimer);
  previewTimer = setTimeout(hideProjectPreview, 120);
}

function scheduleTreePreview(row, trigger, populate) {
  hideProjectPreview();
  if (treeMenuTrigger) return;
  previewTimer = setTimeout(() => {
    if (!row.isConnected || !row.getClientRects().length || treeMenuTrigger || row.querySelector('input')) return;
    const panel = $('#project-preview');
    populate(panel);panel.hidden = false;
    previewRow = trigger;trigger.setAttribute('aria-describedby',panel.id);
    positionTreeOverlay(panel, row);
  }, 300);
}

function scheduleProjectPreview(row, id) {
  const project = state.data.projects.find(p => p.id === id);
  if (!project) return;
  scheduleTreePreview(row,row,panel => {
    const title = document.createElement('strong');
    title.append(icon('project'), document.createTextNode(project.name));
    const count = document.createElement('p');
    count.className = 'project-preview__count';
    const total = projectIndexChats(project).length;
    count.append(icon('chat'), document.createTextNode(`${total} ${t(total === 1 ? 'sidebar.chat_one' : 'sidebar.chat_many')}`));
    const folders = document.createElement('div');
    folders.className = 'project-preview__folders';
    for (const path of project.source_folders) {
      const entry = document.createElement('p');
      const name = document.createElement('span');name.textContent = path;name.title = path;
      entry.append(icon('folder'), name);folders.appendChild(entry);
    }
    if (!project.source_folders.length) folders.textContent = t('project.no_source');
    panel.replaceChildren(title, count, folders);
  });
}

function setupTreeOverlays() {
  const menu = $('#tree-menu'), preview = $('#project-preview');
  menu.addEventListener('keydown', e => {
    const items = [...menu.querySelectorAll('button:not(:disabled)')];
    if (!items.length) return;
    const index = items.indexOf(document.activeElement);
    if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
      e.preventDefault();
      const next = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : (index + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
      items[next].focus();
    }
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeTreeMenu(true); }
    if (e.key === 'Tab') closeTreeMenu(true);
  });
  preview.addEventListener('pointerenter', () => clearTimeout(previewTimer));
  preview.addEventListener('pointerleave', hideProjectPreview);
  document.addEventListener('pointerdown', e => {
    if (!e.target.closest('#tree-menu, [aria-controls="tree-menu"]')) closeTreeMenu();
    hideProjectPreview();
  });
  document.addEventListener('keydown', e => { if (e.key === 'Escape') hideProjectPreview(); });
  document.addEventListener('scroll', e => {
    if (e.target === $('#messages') && treeMenuTrigger?.closest('.msg--queued')) return;
    if (!e.target.closest?.('#tree-menu, #project-preview')) { closeTreeMenu(); hideProjectPreview(); }
  }, true);
  $('#messages').addEventListener('wheel', () => {
    if (treeMenuTrigger?.closest('.msg--queued')) closeTreeMenu();
  }, {passive:true});
  window.addEventListener('resize', () => { closeTreeMenu(); hideProjectPreview(); });
}

function projectIndexChats(project) { return project.conversations.filter(c => !window.saAgents?.isAgentChat(c)); }

function projectEl(project) {
  const el = document.createElement('details');el.open = true;
  el.className = 'tree-project';el.dataset.projectId = project.id;
  el.appendChild(projectHeadEl(project));
  const chats = document.createElement('div');chats.className = 'tree-project__chats';
  const shown = projectIndexChats(project);
  appendChatTree(chats, shown, 'projects', () => project);
  if (!shown.length) {
    const empty = document.createElement('button');empty.className = 'tree-empty-action';
    empty.textContent = t('project.first_chat');empty.onclick = () => newChat(project.id);
    chats.appendChild(empty);
  }
  el.appendChild(chats);return el;
}

function revealProject(id) {
  const details = $('#sidebar-tree').querySelector(`.tree-project[data-project-id="${CSS.escape(id)}"]`);
  if (details) details.open = true;
}

function linkedParent(conv) {
  return conv?.linked_from ? findConversation(conv.linked_from)?.conversation || null : null;
}

function linkedLabel(parent) {
  return t('chat.linked_from').replace('{title}', parent.title || t('sidebar.new_chat'));
}

function conversationEl(conv, section, project) {
  const el = document.createElement('div');
  const active = conv.id === state.activeConversationId && section === state.activeConversationSection;
  el.className = 'tree-conv' + (active ? ' is-active' : '');
  el.dataset.conversationId = conv.id;
  const status = chatStatus(conv.id);el.dataset.chatStatus = status.kind;
  const mark = document.createElement('span');mark.className = 'chat-mark';
  const indicator = document.createElement('span');indicator.className = 'chat-indicator';
  if (['running','loading','waiting'].includes(status.kind)) indicator.classList.add('tree-conv__spinner');
  if (status.kind === 'waiting') indicator.classList.add('is-waiting');
  if (state.unread.has(conv.id) && !state.runs.get(conv.id)?.pending) indicator.classList.add('tree-conv__unread');
  indicator.setAttribute('role','status');
  indicator.setAttribute('aria-label',status.label === status.description ? status.label : `${status.label} · ${status.description}`);
  indicator.title = status.description;mark.append(indicator);el.append(mark);
  const computer = remoteComputerIcon(conv.id);
  if (computer) el.append(computer);
  const title = document.createElement('span');
  title.className = 'tree-conv__title';
  title.tabIndex = 0;
  title.setAttribute('role', 'button');
  title.setAttribute('aria-description',indicator.getAttribute('aria-label'));
  if (active) title.setAttribute('aria-current', 'page');
  title.addEventListener('keydown', e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openConversation(conv.id, true, section); } });
  const name = document.createElement('span');name.textContent = conv.title || t('sidebar.new_chat');title.append(name);
  el.addEventListener('click', e => { if (!e.target.closest('button, input')) openConversation(conv.id, true, section); });
  title.addEventListener('dblclick', () => renameInline(title, conv.title, (n) => renameConversation(conv.id, n)));
  el.appendChild(title);
  if (project) {
    const hint = document.createElement('span');hint.className = 'chat-project-hint';
    hint.textContent = project.name;hint.setAttribute('aria-hidden','true');el.append(hint);
  }
  setupChatPeek(el,title,conv,project);

  const actions = document.createElement('div');
  actions.className = 'tree-actions';
  const more = actionBtn('more', 'sidebar.options', () => openMenu());
  configureMenuTrigger(more);
  const openMenu = point => showTreeMenu(el, more, conv.title || t('sidebar.new_chat'), [
    ['rename','sidebar.rename',() => renameInline(title, conv.title, value => renameConversation(conv.id, value))],
    ['delete','sidebar.delete',() => deleteConversation(conv.id)],
  ], point);
  actions.appendChild(more);
  el.addEventListener('contextmenu', e => {
    if (e.target.closest('input')) return;
    e.preventDefault();openMenu({x:e.clientX,y:e.clientY});
  });
  title.addEventListener('keydown', e => {
    if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) { e.preventDefault();openMenu(); }
  });
  el.appendChild(actions);
  return el;
}

function renameInline(nameEl, current, commit) {
  const input = document.createElement('input');
  input.className = 'tree-input';
  input.value = current;
  nameEl.parentElement.replaceChild(input, nameEl);
  input.focus();
  input.select();
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      input.blur();
    } else if (e.key === 'Escape') {
      input.value = current;
      input.blur();
    }
  });
  input.addEventListener('blur', () => {
    const v = input.value.trim();
    input.replaceWith(nameEl);
    if (v && v !== current) commit(v);
    renderSidebar();
  });
}

// ===== Project editor and local source folders =====
let projectDraft = null;
let projectEditorBusy = false;

function projectEditorError(error) {
  const element = $('#project-error');element.textContent = localizeError(error);element.hidden = false;
}

function updateProjectEditor() {
  const list = $('#project-sources');list.replaceChildren();
  for (const path of projectDraft.source_folders) {
    const row = document.createElement('div');row.className = 'project-source';
    const text = document.createElement('div');
    const name = document.createElement('strong');name.textContent = path.split(/[\\/]/).filter(Boolean).at(-1) || path;
    const full = document.createElement('span');full.textContent = path;full.title = path;
    const status = document.createElement('small');
    status.textContent = t(projectDraft.allowed.includes(path) ? 'project.allowed' : 'project.not_allowed');
    text.append(name,full,status);
    const remove = actionBtn('close','project.remove_source',() => {
      projectDraft.source_folders = projectDraft.source_folders.filter(p => p !== path);
      updateProjectEditor();
    });
    remove.disabled = projectEditorBusy;
    row.append(icon('folder'),text,remove);
    if (!projectDraft.allowed.includes(path)) {
      const authorize = document.createElement('button');
      authorize.type = 'button';
      authorize.className = 'project-source__authorize';
      authorize.textContent = t('project.authorize');
      authorize.disabled = projectEditorBusy;
      authorize.onclick = () => authorizeDraftFolder(path);
      row.append(authorize);
    }
    list.appendChild(row);
  }
  $('#project-source-empty').hidden = projectDraft.source_folders.length > 0;
  $('#project-save').disabled = projectEditorBusy || !$('#project-name-input').value.trim() || !projectDraft.source_folders.length;
  $('#project-add-source').disabled = projectEditorBusy;
  $('#project-cancel').disabled = projectEditorBusy;
  $('#project-dialog-close').disabled = projectEditorBusy;
  $('#project-name-input').disabled = projectEditorBusy;
}

async function openProjectEditor(id = null) {
  if (state.preparing) return;
  closeTreeMenu();hideProjectPreview();
  const project = state.data.projects.find(p => p.id === id);
  projectDraft = { id:project?.id || uid(), source_folders:[...(project?.source_folders || [])], allowed:[], editing:!!project };
  $('#project-editor-title').textContent = t(project ? 'project.edit' : 'project.create');
  $('#project-save').textContent = t(project ? 'project.save' : 'project.create');
  $('#project-name-input').value = project?.name || '';
  $('#project-error').hidden = true;
  updateProjectEditor();$('#project-dialog').showModal();
  try { projectDraft.allowed = await invoke('project_folder_access',{project_id:projectDraft.id}); }
  catch (e) { projectEditorError(e); }
  updateProjectEditor();
}

async function addProjectSource() {
  if (!projectDraft || projectEditorBusy) return;
  projectEditorBusy = true;$('#project-error').hidden = true;updateProjectEditor();
  try {
    const path = await invoke('choose_project_folder',{project_id:projectDraft.id,lang});
    if (path) {
      if (!projectDraft.source_folders.includes(path)) projectDraft.source_folders.push(path);
      if (!projectDraft.allowed.includes(path)) projectDraft.allowed.push(path);
      if (!$('#project-name-input').value.trim()) $('#project-name-input').value = path.split(/[\\/]/).filter(Boolean).at(-1) || path;
    }
  } catch (e) { projectEditorError(e); }
  finally { projectEditorBusy = false;updateProjectEditor();$('#project-name-input').focus(); }
}

async function authorizeDraftFolder(oldPath) {
  if (!projectDraft || projectEditorBusy) return;
  projectEditorBusy = true;$('#project-error').hidden = true;updateProjectEditor();
  try {
    const path = await invoke('choose_project_folder',{project_id:projectDraft.id,lang});
    if (path) {
      const index = projectDraft.source_folders.indexOf(oldPath);
      if (index >= 0) projectDraft.source_folders[index] = path;
      if (!projectDraft.allowed.includes(path)) projectDraft.allowed.push(path);
    }
  } catch (e) { projectEditorError(e); }
  finally { projectEditorBusy = false;updateProjectEditor();$('#project-name-input').focus(); }
}

async function closeProjectEditor() {
  if (projectEditorBusy) return;
  try { await invoke('prune_folder_access'); }
  catch (e) { projectEditorError(e);return; }
  $('#project-dialog').close();projectDraft = null;
}

function setupProjectEditor() {
  $('#project-add-source').onclick = addProjectSource;
  $('#project-name-input').oninput = updateProjectEditor;
  $('#project-cancel').onclick = closeProjectEditor;
  $('#project-dialog-close').onclick = closeProjectEditor;
  $('#project-dialog').addEventListener('cancel', e => {e.preventDefault();closeProjectEditor();});
  $('#project-form').onsubmit = async e => {
    e.preventDefault();if (!projectDraft || projectEditorBusy) return;
    const name = $('#project-name-input').value.trim();
    if (!name || !projectDraft.source_folders.length) return;
    projectEditorBusy = true;$('#project-error').hidden = true;updateProjectEditor();
    const project = state.data.projects.find(p => p.id === projectDraft.id);
    if (project) { project.name = name;project.source_folders = [...projectDraft.source_folders]; }
    else state.data.projects.push({id:projectDraft.id,name,source_folders:[...projectDraft.source_folders],conversations:[]});
    const ok = await persist();projectEditorBusy = false;updateProjectEditor();
    if (ok) { $('#projects-section').open = true;await closeProjectEditor(); }
    else projectEditorError(t('project.save_failed'));
  };
}

function setupSidebarSections() {
  for (const prefix of ['projects','recents']) {
    const section = $(`#${prefix}-section`), row = section.querySelector('summary');
    const more = $(`#${prefix}-options`);configureMenuTrigger(more);
    more.onclick = e => {
      e.preventDefault();e.stopPropagation();
      if (more.getAttribute('aria-expanded') === 'true') {closeTreeMenu();return;}
      showTreeMenu(row,more,t(prefix === 'projects' ? 'ui.projects' : 'ui.recents'),[
        [prefix === 'projects' ? 'folderPlus' : 'compose',prefix === 'projects' ? 'sidebar.new_project' : 'sidebar.new_chat',() => prefix === 'projects' ? newProject() : newChat()],
        ['chevron',section.open ? 'sidebar.collapse_section' : 'sidebar.expand_section',() => {section.open = !section.open;}],
      ]);
    };
  }
  $('#btn-new-chat').onclick = e => {e.preventDefault();e.stopPropagation();newChat();}; // v3:ui-a: «Nuova chat» is the + of Recenti
}

// ===== Mutazioni =====
async function newProject(e) {
  e?.preventDefault();
  if (state.preparing) return;
  await openProjectEditor();
  await addProjectSource();
}

function newChat(projectId = null) {
  if (state.preparing) return;
  clearChat();
  state.pendingProjectId = state.data.projects.some(p => p.id === projectId) ? projectId : null;
  if (state.pendingProjectId) revealProject(state.pendingProjectId);
  populateProjectMenu();renderSidebar();$('#composer-input').focus();
}

function deleteProject(id) {
  if (state.data.projects.find(p => p.id === id)?.conversations.some(c => state.runs.get(c.id)?.pending || queuedTurns.preparing.has(c.id))) return;
  state.data.projects = state.data.projects.filter((p) => p.id !== id);
  if (!findConversation(state.activeConversationId)) clearChat();
  persist();
}

function deleteConversation(id) {
  if (state.runs.get(id)?.pending || queuedTurns.preparing.has(id)) return;
  state.pendingConversations.delete(id);state.queues.delete(id);
  state.data.conversations = (state.data.conversations || []).filter(c => c.id !== id);
  for (const project of state.data.projects) project.conversations = project.conversations.filter(c => c.id !== id);
  if (state.activeConversationId === id) clearChat();
  persist();
}

function renameProject(id, name) {
  const p = state.data.projects.find((p) => p.id === id);
  if (p) {
    p.name = name;
    persist();
  }
}

function renameConversation(id, title) {
  if (queuedTurns.preparing.has(id)) return;
  const c = findConversation(id);
  if (c) {
    c.conversation.title = title;
    c.conversation.title_state = 'manual';
    persist();
  }
}

function clearChat(recordNavigation = true) {
  window.dashboard?.close();
  window.saAgents?.closePage(); // v3:ui-a
  releaseRemoteTurn(state.activeConversationId);
  saveChatDraft();
  state.conversationLoadEpoch++;state.loadingConversation=false;
  state.attachments=[];state.editingMessageIndex=null;state.failedSend=null;renderDraft();composerStatus();
  window.speechSynthesis?.cancel();
  state.activeConversationId = null;
  reportViewingChat(null);
  state.activeConversationSection = null;
  state.pendingProjectId = null;
  state.messages = [];
  clearComposer();autoGrow();
  state.lastUsage = null;
  renderMessages();
  updateContextInfo();
  populateProjectMenu();
  if (recordNavigation) rememberNavigation(null);
  populateModelSelect();
  renderSidebar();
  voiceUi();
}

function restoreConversationHistory(id, conversation) {
  const run = state.runs.get(id);
  let retained = !!run?.pending;
  if (run?.queueOutcome === 'failed') {
    const unchanged = run.baseRevision != null && conversation?.revision != null
      ? run.baseRevision === conversation.revision
      : run.baseUpdatedAt === conversation?.updated_at;
    const attempted = run.messages.filter(message => message.role !== 'error');
    const savedAttempt = conversation?.messages?.length === attempted.length
      && conversation.messages.every((message,index) => message.role === attempted[index].role && sameGuidance(message,attempted[index]));
    // Keep an unsaved failure (or the same partial turn saved by the gateway),
    // but never hide a newer conversation from another device.
    retained = unchanged || savedAttempt || conversation?.messages_loaded === false;
    if (!retained) {run.failedSend = null;run.queueOutcome = null;}
  }
  state.messages = (retained ? run.messages : conversation?.messages || []).slice();
  state.lastUsage = run?.usage || null;
  state.failedSend = run?.failedSend || null;
}

async function openConversation(id, refresh = true, section = null) {
  window.dashboard?.close();
  window.saAgents?.closePage(); // v3:ui-a
  saveChatDraft();
  if (id !== state.activeConversationId) releaseRemoteTurn(state.activeConversationId);
  const epoch=++state.conversationLoadEpoch;
  state.loadingConversation=false;state.conversationLoadFailed=false;
  state.attachments=[];state.editingMessageIndex=null;renderDraft();composerStatus();window.speechSynthesis?.cancel();
  state.activeConversationId = id;
  reportViewingChat(id);
  const run = state.runs.get(id);
  const found = findConversation(id);
  state.activeConversationSection = section || (found?.project ? 'projects' : 'recents');
  // Navigation from the header/history can land inside a manually closed branch.
  const scope = state.activeConversationSection;
  const list = $(scope === 'projects' ? '#sidebar-tree' : '#recent-chats');
  let group = list.querySelector(`[data-conversation-id="${CSS.escape(id)}"]`)?.closest('.chat-children');
  while (group) {
    foldedChats[scope].delete(group.parentElement.firstElementChild.dataset.conversationId);
    group = group.parentElement.closest('.chat-children');
  }
  if (scope === 'projects' && found?.project) revealProject(found.project.id);
  // `get_conversation` reads `aurachat.db` only: reopening re-reads it locally, never Firestore.
  const needsLoad=found && !run?.pending && (run?.awaitingHistory || found.conversation.messages_loaded===false || (refresh && found.conversation.revision != null));
  state.loadingConversation=!!needsLoad;
  restoreConversationHistory(id,found?.conversation);
  restoreChatDraft(id);
  markConversationRead(id);
  renderSidebar();
  renderMessages();
  updateContextInfo();
  rememberNavigation(id);
  populateModelSelect();
  voiceUi();
  if (needsLoad) {
    state.loadingConversation=true;voiceUi();
    let loaded = false;
    try {
      const conversation=await invoke('get_conversation',{conversation_id:id});
      if (epoch !== state.conversationLoadEpoch) return;
      const target=findConversation(id);if(!target)return;
      Object.assign(target.conversation,conversation);
      const baseline = state.persistedData && conversationInData(state.persistedData, id);if (baseline) Object.assign(baseline, structuredClone(conversation));
      if (run?.awaitingHistory) {
        run.messages = (conversation.messages || []).slice();run.awaitingHistory=false;
        run.baseRevision=conversation.revision;run.baseUpdatedAt=conversation.updated_at;
      }
      restoreConversationHistory(id,conversation);renderMessages();updateContextInfo();
      loaded = true;
    } catch(e) {
      if(epoch===state.conversationLoadEpoch) {state.conversationLoadFailed=true;composerStatus(localizeError(e));}
    } finally {
      if(epoch===state.conversationLoadEpoch){state.loadingConversation=false;if(loaded)markConversationRead(id);renderSidebar();renderMessages();voiceUi();}
    }
  }
  if (epoch === state.conversationLoadEpoch && !state.pendingConversations.has(id)) refreshRemoteTurn();
}

function rememberNavigation(id, view = 'chat') {
  const current = state.navigation[state.navigationIndex];
  const section = state.activeConversationSection;
  if (!state.navigating && (!current || current.id !== id || current.section !== section || (current.view || 'chat') !== view)) {
    state.navigation = state.navigation.slice(0, state.navigationIndex + 1);
    state.navigation.push({id, section, view});
    state.navigationIndex = state.navigation.length - 1;
  }
  $('#nav-back').disabled = state.navigationIndex <= 0;
  $('#nav-forward').disabled = state.navigationIndex >= state.navigation.length - 1;
}

function navigateHistory(direction) {
  if (state.preparing) return;
  let i = state.navigationIndex + direction;
  while (i >= 0 && i < state.navigation.length) {
    const {id, section, view} = state.navigation[i];
    if (id === null || findConversation(id)) {
      state.navigationIndex = i;
      state.navigating = true;
      try { if (view === 'dashboard') window.dashboard.open(); else if (id === null) clearChat(); else openConversation(id, true, section); }
      finally { state.navigating = false; }
      return;
    }
    i += direction;
  }
}

async function ensureConversation(optimistic = false) {
  if (state.activeConversationId) return;
  const project = state.data.projects.find(p => p.id === state.pendingProjectId);
  const now = Date.now();
  const conversation = { id:uid(), title:t('sidebar.new_chat'), messages:[], created_at:now, updated_at:now, context_tokens:0 };
  if (optimistic) conversation.model = activeModel();
  (project ? project.conversations : (state.data.conversations ||= [])).push(conversation);
  if (optimistic) {
    state.pendingConversations.set(conversation.id,{owner:state.config.firebase_email,saved:false});
    await openConversation(conversation.id,false);
  } else if (await persist()) await openConversation(conversation.id,false);
}

// ===== Chat =====
function emptyHTML() {
  return `
    <div class="empty">
      <img class="empty__logo" src="assets/logo-auralisys.svg" alt="" />
      <h2 class="empty__title">${t('chat.empty_title')}</h2>
      <p class="empty__hint">${t('chat.empty_hint')}</p>
    </div>`;
}

// DOMPurify's default URI list plus `file:` URLs and drive-letter paths, which become local file links.
const MARKDOWN_URI = /^(?:(?:(?:f|ht)tps?|mailto|tel|callto|sms|cid|xmpp|matrix|file):|[a-z]:(?:[\\/]|%5c)|[^a-z]|[a-z+.\-]+(?:[^a-z+.\-:]|$))/i;

function markdownHTML(content) {
  return DOMPurify.sanitize(marked.parse(content, {gfm:true, breaks:false}), {
    ALLOWED_TAGS:['p','br','strong','em','del','blockquote','ul','ol','li','h1','h2','h3','h4','pre','code','a','table','thead','tbody','tr','th','td','hr','details','summary'],
    ALLOWED_ATTR:['href','title','start','class'], ALLOW_DATA_ATTR:false, ALLOWED_URI_REGEXP:MARKDOWN_URI,
  });
}

function localFilePath(href) {
  if (!/^(?:file:|[a-z]:(?:[\\/]|%5c)|\/(?!\/))/i.test(href || '')) return null;
  try {return projectFileLocation(/^file:/i.test(href) ? href : decodeURIComponent(href)).path;} catch (_) {return null;}
}

// One floating hint for every file link: the full path that the link text shortens to a name.
function showFileHint(link) {
  let hint = document.querySelector('#file-link-hint');
  if (!hint) {
    hint = document.createElement('div');hint.id = 'file-link-hint';hint.className = 'file-link-hint';hint.setAttribute('role','tooltip');
    document.body.append(hint);addEventListener('scroll', hideFileHint, true);
  }
  hint.textContent = link.dataset.path;hint.hidden = false;
  const box = link.getBoundingClientRect(), below = box.bottom + 6;
  hint.style.left = `${Math.max(8, Math.min(box.left, innerWidth - hint.offsetWidth - 8))}px`;
  hint.style.top = `${below + hint.offsetHeight > innerHeight - 8 ? box.top - hint.offsetHeight - 6 : below}px`;
}

function hideFileHint() {
  const hint = document.querySelector('#file-link-hint');if (hint) hint.hidden = true;
}

function decorateFileLink(link, path) {
  if (!link.textContent.trim() || /^(?:file:|[a-z]:[\\/]|\/)/i.test(link.textContent.trim())) link.textContent = pathName(path);
  link.setAttribute('aria-label', `${link.textContent.trim()} · ${t('chat.reveal_file')}: ${path}`);
  link.prepend(fileIcon(path));link.classList.add('file-link');link.dataset.path = path;link.removeAttribute('title');
  link.onpointerenter = link.onfocus = () => showFileHint(link);
  link.onpointerleave = link.onblur = hideFileHint;
  link.onclick = async event => {
    event.preventDefault();hideFileHint();
    if (remoteTarget(state.activeConversationId)) {showError(t('preview.remote'));return;}
    try {await invoke('reveal_local_path', {path});} catch (error) {showError(previewError(error));}
  };
}

// Keep unchanged Markdown blocks mounted: selection, disclosures and horizontal
// reading positions must survive streaming updates. Parsing stays authoritative
// so late reference definitions and unfinished fences resolve correctly.
function renderMarkdown(target, content) {
  if (target._raw === content) return;
  target._raw = content;
  const parsed = document.createElement('template');parsed.innerHTML = markdownHTML(content);
  const old = [...target.children];
  const blocks = [...parsed.content.childNodes].filter(node => node.nodeType === Node.ELEMENT_NODE || node.textContent.trim()).map(node => {
    if (node.nodeType === Node.ELEMENT_NODE) return node;
    const span = document.createElement('span');span.textContent = node.textContent;return span;
  });
  const nodes = blocks.map((node,index) => {
    const source = node.outerHTML;
    if (old[index]?._source === source) return old[index];
    let rendered = node;
    (node.matches('a') ? [node] : [...node.querySelectorAll('a')]).forEach(link => {
      link.rel = 'noopener noreferrer';
      const path = localFilePath(link.getAttribute('href'));
      if (path) {decorateFileLink(link,path);return;}
      link.onclick = async event => {
        event.preventDefault();
        if (!/^https?:$/.test(link.protocol)) return;
        await openLink(link.href, event);
      };
    });
    // Inline code holding just an absolute Windows path or file: URL reads as a file link too.
    node.querySelectorAll('code').forEach(code => {
      const text = code.textContent.trim();
      if (code.closest('pre,a') || !/^(?:file:\/\/\/|[a-z]:[\\/])[^*?"<>|\n]*$/i.test(text)) return;
      let location;try {location = projectFileLocation(text);} catch (_) {return;}
      const link = document.createElement('a');link.href = location.url;link.textContent = text;
      code.replaceWith(link);decorateFileLink(link,location.path);
    });
    const decorateCode = pre => {
      const code = pre.querySelector('code');if (!code) return;
      const language = document.createElement('span');language.className = 'code-language';
      const lang = code.className.match(/(?:^|\s)language-([\w#+.-]+)/)?.[1];
      language.textContent = lang || t('chat.code');
      const actions = document.createElement('div');actions.className = 'code-actions';
      if (SHELL_CODE_LANGUAGES.has(lang?.toLowerCase())) {
        const run = messageAction('terminal','chat.run_in_terminal',() => {});
        // Like the panel's new-terminal button, only a real click may start a shell.
        run.onclick = event => {if (event.isTrusted) runInTerminal(code.textContent);};
        actions.append(run);
      }
      actions.append(messageAction('copy','chat.copy_code',button => copyText(code.textContent,button)));
      pre.prepend(language);pre.append(actions);
    };
    if (node.matches('pre')) decorateCode(node);
    node.querySelectorAll('pre').forEach(decorateCode);
    const wrapTable = table => {
      const wrapper = document.createElement('div');wrapper.className = 'markdown-table';
      const scroller = document.createElement('div');scroller.className = 'markdown-table__scroll';scroller.tabIndex = 0;
      scroller.setAttribute('role','region');scroller.setAttribute('aria-label',t('chat.table'));
      table.replaceWith(wrapper);scroller.append(table);shapeTable(table,wrapper);
      wrapper.append(scroller,messageAction('copy','chat.copy_table',button => copyText(tableMessage(table),button)));
      return wrapper;
    };
    if (node.matches('table')) rendered = wrapTable(node);
    else node.querySelectorAll('table').forEach(wrapTable);
    rendered._source = source;
    // Even the growing block may have a reader scrolling sideways.
    if (old[index]?.tagName === rendered.tagName) {
      rendered._scrollLeft = sideScroller(old[index]).scrollLeft;
      rendered._scrollTop = sideScroller(old[index]).scrollTop;
    }
    return rendered;
  });
  reconcileChildren(target,nodes);
  nodes.forEach(node => {
    if (node._scrollLeft == null) return;
    const box = sideScroller(node);box.scrollLeft = node._scrollLeft;box.scrollTop = node._scrollTop;
    delete node._scrollLeft;delete node._scrollTop;
  });
}

const sideScroller = node => node.classList?.contains('markdown-table') ? node.querySelector('.markdown-table__scroll') : node;
const tableIndexCell = text => /^#?\d{1,3}[.)°]?$/.test(text);
const cellText = cell => cell?.textContent.replace(/\s+/g,' ').trim() || '';

// Short columns (an index, a status) stay on one line and text columns get a fair minimum,
// so a long neighbour cannot squeeze them to a word per line. Labels let a narrow frame show rows as cards.
function shapeTable(table, wrapper) {
  const rows = [...table.rows], body = [...table.tBodies].flatMap(part => [...part.rows]);
  const heads = [...(table.tHead?.rows[0]?.cells || [])].map(cellText);
  const columns = Math.max(0, ...rows.map(row => row.cells.length));
  const lengths = Array.from({length:columns}, (_,col) => Math.max(0, ...rows.map(row => cellText(row.cells[col]).length)));
  const index = columns > 2 && body.length > 0 && body.every(row => tableIndexCell(cellText(row.cells[0])));
  const wide = lengths.filter(length => length > 4).length || 1;
  wrapper.classList.toggle('has-index',index);
  rows.forEach(row => [...row.cells].forEach((cell,col) => {
    if (lengths[col] <= 4) cell.classList.add('is-tight');
    else cell.style.setProperty('--column-min',`${Math.min(lengths[col],22,Math.floor(60 / wide))}ch`);
  }));
  body.forEach(row => [...row.cells].forEach((cell,col) => {
    if (index && col === 0) cell.classList.add('is-index');
    else if (col === (index ? 1 : 0)) cell.classList.add('is-title');
    else if (heads[col]) cell.dataset.label = heads[col];
  }));
}

// Chat apps paste plain text: every row becomes a bold title with labelled values in WhatsApp markup.
function tableMessage(table) {
  const heads = [...(table.tHead?.rows[0]?.cells || [])].map(cellText);
  const rows = [...table.tBodies].flatMap(part => [...part.rows]).map(row => [...row.cells]);
  const wrap = (mark, text) => text.replace(/^(\s*)([^]*?)(\s*)$/, (_,lead,core,tail) => core ? `${lead}${mark}${core}${mark}${tail}` : text);
  const inline = node => [...node.childNodes].map(child => {
    if (child.nodeType === Node.TEXT_NODE) return child.textContent.replace(/\s+/g,' ');
    if (child.nodeType !== Node.ELEMENT_NODE) return '';
    const inner = inline(child), href = child.getAttribute('href') || '';
    if (child.matches('br')) return '\n';
    if (child.matches('strong,b')) return wrap('*',inner);
    if (child.matches('em,i')) return wrap('_',inner);
    if (child.matches('del,s')) return wrap('~',inner);
    if (child.matches('code')) return `\`${child.textContent}\``;
    if (child.matches('a') && /^https?:/i.test(href) && href !== inner.trim()) return `${inner} (${href})`;
    return inner;
  }).join('');
  const value = cell => inline(cell).split('\n').map(line => line.trim()).join('\n').trim();
  if (Math.max(0, ...rows.map(cells => cells.length)) < 2) return rows.map(cells => `• ${value(cells[0])}`).join('\n');
  const index = rows.length > 0 && rows[0].length > 2 && rows.every(cells => tableIndexCell(cellText(cells[0])));
  const start = index ? 2 : 1;
  const title = cells => index ? `${cellText(cells[0]).replace(/^#|[.)°]$/g,'')}. ${cellText(cells[1])}` : cellText(cells[0]);
  const values = rows.map(cells => cells.slice(start).map((cell,col) => [heads[col + start] || '',value(cell)]).filter(([,text]) => text));
  // Short key–value tables read best as one line per row.
  if (values.every(list => list.length <= 1 && (list[0]?.[1].length || 0) <= 40 && !list[0]?.[1].includes('\n')))
    return rows.map((cells,row) => [`*${title(cells)}*`,values[row][0]?.[1]].filter(Boolean).join(': ')).join('\n');
  return rows.map((cells,row) => [
    title(cells) && `*${title(cells)}*`,
    ...values[row].map(([label,text]) => label ? `_${label}:_ ${text}` : text),
  ].filter(Boolean).join('\n')).join('\n\n');
}

async function copyText(text, button) {
  try {
    if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(text);
    else {
      const input = document.createElement('textarea');input.value = text;input.className = 'sr-only';
      (document.querySelector('dialog[open]') || document.body).appendChild(input);input.select();
      const copied = document.execCommand('copy');input.remove();
      if (!copied) throw new Error('clipboard');
    }
    if (button) {button.replaceChildren(icon('check'));button.setAttribute('aria-label',t('chat.copied'));}
  } catch (_) { composerStatus(t('chat.copy_failed')); }
}

function messageAction(glyph, key, action) {
  const button = document.createElement('button');button.className = 'message-action';button.type = 'button';
  button.title = t(key);button.setAttribute('aria-label',t(key));button.appendChild(icon(glyph));
  button.onclick = () => action(button);return button;
}

async function setMessageFeedback(index, value) {
  const conversation = activeConversation()?.conversation;
  if (!conversation || state.busy) return;
  conversation.messages[index].feedback = conversation.messages[index].feedback === value ? null : value;
  await persist();state.messages = activeConversation()?.conversation.messages.slice() || [];
  renderMessages();
}

function readAloudText(content) {
  const root = document.createElement('div');root.innerHTML = markdownHTML(content);
  const text = node => {
    if (node.nodeType === Node.TEXT_NODE) return node.textContent.replace(/\s+/g,' ');
    if (node.nodeType !== Node.ELEMENT_NODE) return '';
    if (node.tagName === 'BR' || node.tagName === 'HR') return '\n';
    const value = node.tagName === 'TR'
      ? [...node.children].map(cell => text(cell).trim()).join(', ')
      : [...node.childNodes].map(text).join('');
    return node.matches('p,li,h1,h2,h3,h4,blockquote,pre,tr,details,summary') ? `\n${value}\n` : value;
  };
  // Line breaks alone are folded into spaces by the phonemizer.
  return text(root).split(/\n+/).map(line => line.replace(/\s+/g,' ').trim()).filter(Boolean)
    .map(line => /[.!?;:,\u2026]["'\u00bb\u201d\u2019)\]]*$/.test(line) ? line : `${line}.`).join('\n');
}

function readAloudButton(button, phase = 'idle') {
  const active = phase !== 'idle';
  const loading = phase === 'loading' || phase === 'synthesizing';
  const label = t(loading ? 'chat.cancel_read_aloud' : active ? 'chat.stop_read_aloud' : 'chat.read_aloud');
  button.replaceChildren(icon(active ? 'stop' : 'speaker'));
  button.title = label;button.setAttribute('aria-label',label);
  button.classList.toggle('is-loading',loading);
  button.setAttribute('aria-busy',String(loading));
  if (loading) {
    if (!button._readAloudStatus) {
      const status = document.createElement('span');status.className = 'read-aloud-status';
      status.setAttribute('role','status');button.after(status);button._readAloudStatus = status;
    }
    button._readAloudStatus.textContent = t(phase === 'loading' ? 'voice.tts_loading' : 'voice.tts_busy');
  } else {
    button._readAloudStatus?.remove();button._readAloudStatus = null;
  }
}

function finishReadAloud(request) {
  if (request !== readAloud.request) return;
  readAloud.source = null;
  if (readAloud.context) readAloud.context.close().catch(() => {});
  readAloud.context = null;
  if (readAloud.button) readAloudButton(readAloud.button);
  readAloud.button = null;
}

function stopReadAloud() {
  readAloud.request++;
  if (readAloud.source) {
    readAloud.source.onended = null;
    try { readAloud.source.stop(); } catch (_) {}
  }
  readAloud.source = null;
  if (readAloud.context) readAloud.context.close().catch(() => {});
  readAloud.context = null;
  window.speechSynthesis?.cancel();
  if (readAloud.button) readAloudButton(readAloud.button);
  readAloud.button = null;
}

function systemReadAloud(text, button, request) {
  if (request !== readAloud.request) return;
  if (!('speechSynthesis' in window) || typeof SpeechSynthesisUtterance !== 'function') {
    finishReadAloud(request);composerStatus(t('chat.voice_unavailable'));return;
  }
  const utterance = new SpeechSynthesisUtterance(text);utterance.lang = lang;
  utterance.onstart = () => {
    if (request === readAloud.request) readAloudButton(button,'playing');
  };
  utterance.onend = () => finishReadAloud(request);
  utterance.onerror = event => {
    finishReadAloud(request);
    if (!['canceled','interrupted'].includes(event.error)) composerStatus(t('chat.voice_unavailable'));
  };
  speechSynthesis.speak(utterance);
}

async function readMessage(content, button) {
  if (readAloud.button) {
    const sameButton = readAloud.button === button;
    stopReadAloud();
    if (sameButton) return;
  }
  const text = readAloudText(content);
  const request = ++readAloud.request;
  readAloud.button = button;readAloudButton(button,'loading');
  let context = null;
  try {
    // Unlock during the click, not after model loading loses user activation.
    context = 'AudioContext' in window ? new AudioContext() : null;
    readAloud.context = context;
    if (context) await context.resume();
    if (request !== readAloud.request) return;
    await invoke('prepare_tts_model');
    if (request !== readAloud.request) return;
    readAloudButton(button,'synthesizing');
    const audio = await invoke('synthesize_tts',{text,voice:selectedTtsVoice()});
    if (request !== readAloud.request) return;
    if (!audio?.samples?.length || !audio.sample_rate) throw new Error('tts_audio_invalid');
    if (!context) throw new Error('tts_audio_unavailable');
    const buffer = context.createBuffer(1,audio.samples.length,audio.sample_rate);
    buffer.copyToChannel(Float32Array.from(audio.samples),0);
    const source = context.createBufferSource();
    source.buffer = buffer;source.onended = () => finishReadAloud(request);
    source.connect(context.destination);readAloud.source = source;
    await context.resume();
    if (request !== readAloud.request) return;
    readAloudButton(button,'playing');
    source.start();
  } catch (error) {
    if (request !== readAloud.request) return;
    if (String(error).includes('tts_model_missing')) {
      context?.close().catch(() => {});
      if (readAloud.context === context) readAloud.context = null;
      readAloudButton(button,'synthesizing');
      systemReadAloud(text,button,request);
      return;
    }
    finishReadAloud(request);
    composerStatus(t('voice.tts_error'));
  }
}

function editMessage(index) {
  if (state.busy || state.preparing || state.loadingConversation || state.messages[index]?.role !== 'user') return;
  const message = state.messages[index];state.editingMessageIndex = index;
  state.attachments = structuredClone(message.attachments || []);
  restoreMessageDraft(message);autoGrow();renderDraft();$('#composer-input').focus();
}

function messageEl(m, index) {
  const role = m.role === 'user' ? 'user' : m.role === 'error' ? 'error' : 'assistant';
  const el = document.createElement('article');el.className = 'msg msg--' + role;
  el.setAttribute('aria-label',t(role === 'user' ? 'chat.you' : role === 'assistant' ? 'chat.assistant' : 'chat.error_label'));
  if (m.guidance) {const guide = document.createElement('span');guide.className = 'msg__state msg__state--guide';guide.textContent = t('chat.guide');el.prepend(guide);}
  const text = document.createElement('div');text.className = 'msg__text';
  if (role === 'assistant') {
    text.classList.add('markdown');renderTurnBody(text, m);
  } else if (role === 'user') renderMessagePastes(text, m);
  else {
    const title = document.createElement('p');title.className = 'msg__error-title';
    title.append(icon('alert'),document.createTextNode(m.content));text.appendChild(title);
    if (m.hint) {const hint = document.createElement('p');hint.className = 'msg__error-hint';hint.textContent = m.hint;text.appendChild(hint);}
    if (canRetryError(m,index)) {
      const retry = document.createElement('button');retry.type = 'button';retry.className = 'msg__error-retry';
      retry.append(icon('retry'),document.createTextNode(t('chat.retry')));retry.disabled = state.busy;
      retry.addEventListener('click',retryFailedTurn);text.appendChild(retry);el._busyRetry = retry;
    }
    if (m.detail) {
      const details = document.createElement('details');details.className = 'msg__error-details';
      const summary = document.createElement('summary');summary.textContent = t('chat.error_details');
      const detail = document.createElement('p');detail.textContent = m.detail;
      details.append(summary,detail);text.appendChild(details);
    }
  }
  const images = (m.attachments || []).filter(file => isImageAttachment(file) || isVideoAttachment(file)), files = (m.attachments || []).filter(file => !isImageAttachment(file) && !isVideoAttachment(file));
  images.sort((a,b) => Number(isVideoAttachment(b)) - Number(isVideoAttachment(a)));
  if (images.length) el.appendChild(messageImagesEl(images));
  if (m.content || m.activity?.length) el.appendChild(text);
  if (files.length) {
    const attachments = document.createElement('div');attachments.className = 'message-attachments';
    for (const file of files) attachments.appendChild(isLinkedAttachment(file) ? linkedAttachmentChip(file) : attachmentChip(file));
    el.appendChild(attachments);
  }
  const actions = document.createElement('div');actions.className = 'msg-actions';
  // Reused history nodes follow busy changes without being rebuilt.
  el._busyControls = el._busyRetry ? [el._busyRetry] : [];
  if (m.content) actions.appendChild(messageAction('copy','chat.copy',button => copyText([m.content,m.hint,m.detail].filter(Boolean).join('\n'),button)));
  if (role === 'assistant') {
    if ('AudioContext' in window || ('speechSynthesis' in window && typeof SpeechSynthesisUtterance === 'function')) actions.appendChild(messageAction('speaker','chat.read_aloud',button => readMessage(m.content,button)));
    for (const [glyph,key,value] of [['thumbUp','chat.helpful',true],['thumbDown','chat.not_helpful',false]]) {
      const button = messageAction(glyph,key,() => setMessageFeedback(index,value));
      button.setAttribute('aria-pressed',String(m.feedback === value));button.disabled = state.busy;actions.appendChild(button);el._busyControls.push(button);
    }
    const latest = state.messages.findLastIndex(message => message.role === 'assistant') === index;
    if (latest) {const retry = messageAction('retry','chat.regenerate',() => regenerateReply());retry.disabled = state.busy;actions.appendChild(retry);el._busyControls.push(retry);}
    const more = messageAction('more','sidebar.options',button => showTreeMenu(actions,button,t('chat.message_options'),[
      ['copy','chat.copy',() => copyText(m.content)],
      ...(latest ? [['retry','chat.regenerate',regenerateReply]] : []),
    ]));configureMenuTrigger(more);actions.appendChild(more);
  } else if (role === 'user') {
    const edit = messageAction('rename','chat.edit',() => editMessage(index));
    edit.classList.add('message-action--edit');edit.append(document.createTextNode(t('chat.edit_short')));
    edit.disabled = state.busy;actions.appendChild(edit);el._busyControls.push(edit);
  }
  el.appendChild(actions);return el;
}

// Only the latest failure can be retried, and an unsaved message needs its original payload.
function canRetryError(m, index) {
  return !!m.retry && index === state.messages.length - 1 && (m.retry === 'regenerate' || !!state.failedSend);
}

// Unchanged history keeps its DOM. Rebuilding a long chat re-parses every Markdown
// block and activity row, which froze the UI before a sent bubble could paint.
const renderedMessages = {conversation:undefined, entries:[]};

// Messages can be cloned, replaced by the native result or edited in place (feedback):
// compare against a structural copy that shares the immutable strings.
function messageSnapshot(value) {
  if (!value || typeof value !== 'object') return value;
  if (Array.isArray(value)) return value.map(messageSnapshot);
  return Object.fromEntries(Object.entries(value).map(([key,item]) => [key,messageSnapshot(item)]));
}

function sameMessageValue(a, b) {
  if (a === b) return true;
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every(key => Object.hasOwn(b,key) && sameMessageValue(a[key],b[key]));
}

// The native copy of a just-sent message carries its own timestamp: it must not rebuild the bubble.
function sameMessage(a, b) {
  if (a === b) return true;
  const keys = Object.keys(a).filter(key => key !== 'created_at'), other = Object.keys(b).filter(key => key !== 'created_at');
  return keys.length === other.length && keys.every(key => Object.hasOwn(b,key) && sameMessageValue(a[key],b[key]));
}

function renderedMessage(message, index, latest) {
  const failed = message.role === 'error' && canRetryError(message,index);
  const entry = renderedMessages.entries[index];
  if (entry && entry.latest === latest && entry.failed === failed && sameMessage(entry.message,message)) {
    entry.node._busyControls.forEach(button => {button.disabled = state.busy;});
    return entry.node;
  }
  const node = messageEl(message,index);node.dataset.messageIndex = String(index);
  // Only a prompt sent just now glides in; history and rebuilds of the same bubble appear in place.
  if (message.role === 'user' && !(entry && sameMessage(entry.message,message)) && typeof message.created_at === 'number' && Date.now() - message.created_at < 1500) {
    node.classList.add('msg--arriving');
    node.addEventListener('animationend', event => {if (event.target === node) node.classList.remove('msg--arriving');});
  }
  renderedMessages.entries[index] = {message:messageSnapshot(message), node, latest, failed};
  return node;
}

function renderMessages() {
  const reading = chatScroll.beforeRender();
  renderQuestions();
  $('#model-select').disabled = state.busy || state.changingModel || queuedTurns.preparing.has(state.activeConversationId);
  $('#composer-attach').disabled = state.preparing || state.loadingConversation;
  voiceUi();
  renderActivity();
  const box = $('#messages');
  box.dataset.conversation = String(state.activeConversationId);
  $('.composer__project').hidden = state.activeConversationId !== null;
  const empty = state.messages.length === 0 && !state.loadingConversation && !state.busy && !state.queues.get(state.activeConversationId)?.length;
  $('#view-chat').classList.toggle('is-empty', empty);
  $('#conversation-title').textContent = activeConversation()?.conversation.title || t('sidebar.new_chat');
  $('#conversation-remote')?.remove();
  const computer = remoteComputerIcon(state.activeConversationId);
  if (computer) {computer.id = 'conversation-remote';$('#conversation-title').before(computer);}
  $('#conversation-link')?.remove();
  const parent = linkedParent(activeConversation()?.conversation);
  if (parent) {
    const chip = document.createElement('button');chip.id = 'conversation-link';chip.type = 'button';chip.className = 'chat-link';
    const text = document.createElement('span');text.textContent = linkedLabel(parent);
    chip.title = text.textContent;chip.append(icon('link'),text);
    chip.onclick = () => openConversation(parent.id);
    $('#conversation-title').after(chip);
  }
  $('#conversation-options').disabled = !state.activeConversationId || state.busy || queuedTurns.preparing.has(state.activeConversationId);
  renderThinkingStatus();
  if (empty) {
    renderedMessages.entries = [];
    box.innerHTML = emptyHTML();
    window.saAgents?.afterRender(); // v3:ui-a
    chatScroll.afterRender(reading);
    chatRail.refresh();
    return;
  }
  if (renderedMessages.conversation !== state.activeConversationId || box.querySelector(':scope > .empty')) {
    renderedMessages.conversation = state.activeConversationId;renderedMessages.entries = [];box.replaceChildren();
  }
  const latest = state.messages.findLastIndex(message => message.role === 'assistant');
  // An agent's direct chat only builds the session on screen; the rest is folded cards (agents.js `renderRange`).
  const range = window.saAgents?.renderRange?.(); // v3:ui-a
  const from = Math.max(0, Math.min(range?.start ?? 0, state.messages.length));
  const until = Math.min(range?.end ?? state.messages.length, state.messages.length);
  const nodes = [];
  for (let index = from; index < until; index++) nodes.push(renderedMessage(state.messages[index],index,index === latest));
  // Bubbles outside it are dropped, not kept hidden: a months-long chat would hold tens of MB of DOM.
  renderedMessages.entries.length = state.messages.length;
  for (let index = 0; index < renderedMessages.entries.length; index++) if (index < from || index >= until) renderedMessages.entries[index] = undefined;
  if (state.busy) {
    const pending = document.createElement('article');pending.className = 'msg msg--assistant msg--stream';
    pending.dataset.messageIndex = String(state.messages.length);
    pending.setAttribute('aria-label', t('chat.assistant'));
    const body = document.createElement('div');body.className = 'msg__text markdown';pending.append(body);nodes.push(pending);
  }
  const queued = document.createDocumentFragment();
  renderQueuedMessages(queued, state.activeConversationId);
  nodes.push(...queued.children);
  window.saAgents?.beforeRender?.(); // session cards leave before the reconcile, so no message node moves
  reconcileChildren(box,nodes);
  if (state.busy) updateLiveTurn();
  renderThinkingStatus();
  window.saAgents?.afterRender(); // v3:ui-a: agent chat header and message authors
  chatScroll.afterRender(reading);
  chatRail.refresh();
  updateThinkingTimer();
}

function showError(msg) {composerStatus(msg);}

function startTimer() {
  if (!state.timer) state.timer = setInterval(updateThinkingTimer, 1000);
}

function updateThinkingTimer() {
  // The pointer in a shared page follows the turn, so it stays on screen for as long as the model works.
  syncBrowserCursor();
  const el = $('#messages .turn-history[data-live-history] .thinking__timer'), run = state.runs.get(state.activeConversationId);
  if (!el || !run?.pending) return;
  const secs = Math.floor((Date.now() - run.since) / 1000);
  el.textContent = secs < 60 ? `${secs}s` : `${Math.floor(secs / 60)}m ${secs % 60}s`;
}

function stopTimer() {
  if (state.timer && ![...state.runs.values()].some(run => run.pending)) {
    clearInterval(state.timer);
    state.timer = null;
  }
  syncBrowserCursor();
}

async function requestChat(payload) {
  const id = payload.conversation_id;
  if (state.runs.get(id)?.pending || queuedTurns.preparing.has(id) || voiceBusy(id)) return false;
  // A queue can start a background conversation: never seed it (or the UI)
  // with the messages of the chat that happens to be open.
  const isActive = id === state.activeConversationId;
  const saved = findConversation(id)?.conversation;
  const seed = isActive ? state.messages : (saved?.messages || []);
  const run = {pending:true, since:Date.now(), messages:structuredClone(seed), usage:null, failedSend:null, stopping:false, initialMessageCount:seed.length, pendingGuidance:[], guidanceEvents:[],
    baseRevision:saved?.revision, baseUpdatedAt:saved?.updated_at, baseUsage:structuredClone(saved?.usage || null)};
  if (!isActive && !payload.retry) {
    if (Number.isInteger(payload.edit_index)) run.messages = run.messages.slice(0,payload.edit_index);
    run.messages.push({role:'user',content:payload.content,attachments:payload.attachments || [],created_at:Date.now(),...pasteMetadata(payload)});
    run.initialMessageCount = run.messages.length;
  }
  state.runs.set(id, run);if (isActive) {state.messages = run.messages;state.failedSend = null;}markConversationRead(id);
  if (isActive) chatScroll.follow();
  closeChoiceMenus();startTimer();if (isActive) {renderMessages();updateContextInfo();}renderSidebar();
  try {
    const result = remoteTarget(id) ? await requestRemoteChat(payload,run) : await invoke('chat',payload);
    await finishLiveTurn(run);
    // The saved chat total below already includes this turn: drop the live copy to avoid counting it twice.
    run.messages = markGuidanceHistory(run, result.messages);run.usage = result.usage;run.liveUsage = null;run.completedEpoch = ++state.resultEpoch;run.queueOutcome = result.cancelled ? 'cancelled' : 'completed';
    const saved = conversationInData(result.data, id);
    run.saved = {...saved, messages:result.messages, messages_loaded:true};
    const target = findConversation(id)?.conversation;
    preserveConversationTitle(run.saved, target);
    // The open chat keeps its own array: a later push for the next turn must
    // never leak into data that sidebar saves send to save_data.
    if (target) Object.assign(target, structuredClone(run.saved));
    const baseline = state.persistedData && conversationInData(state.persistedData, id);if (baseline) Object.assign(baseline, structuredClone(run.saved));
    if (result.cancelled && state.activeConversationId === id) composerStatus(t('chat.stopped'));
    return true;
  } catch (e) {
    await finishLiveTurn(run);
    // Guidance or summaries added during the turn mean the gateway saved the user message: retry regenerates it.
    const savedTurn = !payload.retry && run.messages.length > run.initialMessageCount;
    if (run.stream?.content || run.stream?.activity.length) run.messages.push({role:'assistant', content:run.stream.content, activity:run.stream.activity});
    run.messages.push({role:'error', ...chatError(e,id), retry:payload.retry || savedTurn ? 'regenerate' : 'resend'});
    // Requests already billed before the failure stay visible as the last reply.
    run.usage = run.liveUsage || null;run.liveUsage = null;
    run.queueOutcome = 'failed';
    if (!payload.retry && !savedTurn) run.failedSend = {content:payload.content, attachments:payload.attachments || [],edit_index:payload.edit_index,index:run.initialMessageCount - 1,...pasteMetadata(payload)};
    return false;
  }
  finally {
    state.pendingConversations.delete(id);
    run.pending = false;run.submitting = false;stopTimer();invalidateBalances();
    if (state.activeConversationId === id) {
      state.conversationLoadFailed = false;
      state.messages = run.messages;state.lastUsage = run.usage;state.failedSend = run.failedSend;
      renderMessages();updateContextInfo();
    }
    markConversationFinished(id);
    renderSidebar();updateComposerControls();
    // Completed or stopped: the user's drafts continue in FIFO order. Only an
    // unknown failure pauses the queue to avoid replaying a lost request.
    if (run.queueOutcome === 'failed') {if (state.queues.get(id)?.length) queuedTurns.paused.add(id);}
    else flushQueue(id);
  }
}

async function regenerateReply() {
  if (state.busy || state.preparing || queuedTurns.preparing.has(state.activeConversationId) || state.loadingConversation || !state.activeConversationId) return;
  try {await discoverRemoteTarget(state.activeConversationId);}
  catch (error) {composerStatus(localizeError(error));return;}
  if (state.busy) return;
  await requestChat({conversation_id:state.activeConversationId,content:'',retry:true});
}

// The failed bubble stays in place: an unsaved message is sent again as it was,
// a turn the gateway already saved is regenerated from its last user message.
async function retryFailedTurn() {
  const id = state.activeConversationId, failed = state.messages.at(-1);
  if (failed?.role !== 'error' || !failed.retry || state.loadingConversation || !canStartRequest(id)) return;
  const message = failed.retry === 'resend' ? state.failedSend : null;
  if (failed.retry === 'resend' && !message) return;
  try {await discoverRemoteTarget(id);}
  catch (error) {composerStatus(localizeError(error));return;}
  if (id !== state.activeConversationId || state.messages.at(-1) !== failed || !canStartRequest(id)) return;
  const run = state.runs.get(id);if (run) {run.failedSend = null;run.queueOutcome = null;}
  state.failedSend = null;queuedTurns.paused.delete(id);
  if (!message) {state.messages.pop();await requestChat({conversation_id:id,content:'',retry:true});return;}
  state.messages.splice(message.index + 1);
  await requestChat({conversation_id:id, content:message.content, attachments:message.attachments, edit_index:message.edit_index,...pasteMetadata(message)});
}

// ===== Nome della chat =====
// Il titolo nasce dal primo messaggio, subito: non a risposta conclusa.
function titleFromMessage(text, attachments) {
  const source = text.trim() ? text : (attachments?.[0]?.name || 'Chat');
  const title = Array.from(source.replace(/\s+/g, ' ').trim()).slice(0, 40).join('');
  return title || 'Chat';
}

function nameConversationFromMessage(id, text, attachments, editIndex) {
  const found = findConversation(id);
  if (!found || found.conversation.title_state === 'manual' || editIndex !== null || state.messages.length || state.queues.get(id)?.length) return;
  const title = titleFromMessage(text, attachments);
  if (found.conversation.title === title) return;
  found.conversation.title = title;
}

// ===== Invio, coda e stop =====
function composerHasContent() {
  return !!composerText().trim() || state.attachments.length > 0;
}

function updateComposerControls() {
  const send = $('#composer-send'), stop = $('#composer-stop');
  const dictating = voiceBusy(state.activeConversationId) && !voice.recording;
  const recording = !!voice.recording;
  const notReady = state.preparing || state.loadingConversation || state.changingModel || activeConversation()?.conversation.messages_loaded === false;
  const busy = state.busy, run = state.runs.get(state.activeConversationId);
  const input = composerEl(), placeholderKey = busy ? 'chat.placeholder_steer' : 'chat.placeholder';
  const trainingHint = typeof trainingComposerPlaceholder === 'function' ? trainingComposerPlaceholder() : null; // v3:grill
  const placeholder = (!busy && (trainingHint || window.saAgents?.placeholder())) || t(placeholderKey); // v3:grill, v3:ui-a: agent chats address the agent
  input.dataset.i18nPlaceholder = placeholderKey;
  input.dataset.placeholder = placeholder;
  input.setAttribute('aria-placeholder', placeholder);
  // Transcribe-and-send keeps the text on screen but read-only until it is queued.
  const sendingVoice = voice.jobs.some(job => job.sendAfter && !job.cancelled && job.conversationId === state.activeConversationId);
  if (input.isContentEditable === sendingVoice) {
    input.contentEditable = String(!sendingVoice);
    if (sendingVoice) input.setAttribute('aria-readonly', 'true');
    else input.removeAttribute('aria-readonly');
  }
  const preparingImages = !!imageJobs.get(state.activeConversationId);
  // Composer vuoto durante un turno: solo Stop. Con un messaggio scritto: Stop e Invia (accodato).
  // Durante la registrazione vocale lo stop del modello non ha senso: resta solo Invia (trascrivi e invia).
  stop.hidden = !busy || recording;
  stop.disabled = !busy || notReady || dictating || recording || !!run?.stopping;
  send.hidden = busy && !composerHasContent() && !recording && !preparingImages;
  send.disabled = notReady || dictating || preparingImages;
  send.classList.toggle('is-spinning', sendingVoice);
  const label = t(busy ? 'chat.queue_send' : state.editingMessageIndex !== null ? 'chat.send_edit' : 'titlebar.send');
  send.setAttribute('aria-label', label);
  send.title = label;
  skillsChooser?.sync();mentionsChooser?.sync();
}

function canStartRequest(id) {
  return !!id && !state.runs.get(id)?.pending && !queuedTurns.preparing.has(id) && !state.preparing && !voiceBusy(id);
}

async function dispatchMessage(id, message) {
  if (id === state.activeConversationId) {
    composerStatus();
    if (message.edit_index !== null && message.edit_index !== undefined) state.messages = state.messages.slice(0, message.edit_index);
    state.messages.push({role:'user', content:message.content, attachments:message.attachments, created_at:Date.now(),...pasteMetadata(message)});
  }
  await requestChat({conversation_id:id, content:message.content, attachments:message.attachments, edit_index:message.edit_index,...pasteMetadata(message)});
}

// I messaggi accodati partono uno alla volta, appena la conversazione torna libera.
async function flushQueue(id = state.activeConversationId) {
  const queue = state.queues.get(id);
  if (queuedTurns.paused.has(id) || !queue?.length || !canStartRequest(id)) return;
  const message = queue[0], owner = state.config.firebase_email;
  queuedTurns.preparing.set(id,message);delete message.prepare_error;
  refreshQueue(id);
  const current = () => owner === state.config.firebase_email && !!findConversation(id) && state.queues.get(id)?.[0] === message;
  let ready = false;
  try {
    // Let the optimistic bubble paint before IPC serialization and setup work.
    // The timeout also releases sends when the window is minimized before the frame.
    await new Promise(resolve => {
      const frame = requestAnimationFrame(() => {clearTimeout(timeout);setTimeout(resolve,0);});
      const timeout = setTimeout(() => {cancelAnimationFrame(frame);resolve();},50);
    });
    if (!current()) return;
    if (state.pendingConversations.get(id)?.saved === false) await persist({throwOnError:true});
    if (!current()) return;
    await discoverRemoteTarget(id);
    if (!current() || state.runs.get(id)?.pending) return;
    const missingFolder = await missingProjectFolder(id);
    if (!current()) return;
    if (missingFolder) {
      const path = await invoke('choose_project_folder',{project_id:missingFolder.project.id,lang});
      if (!current()) return;
      if (!path) throw new Error('folder_permission_required');
      const project = findConversation(id)?.project;
      if (project?.id !== missingFolder.project.id) throw new Error('project_not_found');
      const index = project.source_folders.indexOf(missingFolder.path);
      if (index >= 0) project.source_folders[index] = path;
      else project.source_folders.push(path);
      await persist({throwOnError:true});
    }
    if (!current() || state.runs.get(id)?.pending || voiceBusy(id)) return;
    removeQueuedMessage(id,message);
    ready = true;
  } catch (error) {
    if (current()) {
      message.prepare_error = localizeError(error);
      queuedTurns.paused.add(id);
    }
  } finally {
    queuedTurns.preparing.delete(id);
    if (!ready) refreshQueue(id);
  }
  if (!ready) return;
  return dispatchMessage(id, message);
}

async function stopChat() {
  const id = state.activeConversationId, run = state.runs.get(id);
  if (!id || !run?.pending || run.stopping) return;
  run.stopping = true;
  composerStatus(t('chat.stopping'));
  updateComposerControls();
  try { await conversationCommand('stop_chat', {conversation_id:id}); }
  catch (e) {run.stopping = false;updateComposerControls();if (!errText(e).includes('chat_not_running')) composerStatus(localizeError(e));}
}

async function missingProjectFolder(id) {
  if (remoteTarget(id)) return null;
  const project = findConversation(id)?.project;
  if (!project) return null;
  if (!project.source_folders.length) return {project, path:null};
  const granted = await invoke('project_folder_access',{project_id:project.id});
  const path = project.source_folders.find(p => !granted.includes(p));
  return path ? { project, path } : null;
}

async function send() {
  if (voice.recording) {
    if (voice.conversationId === state.activeConversationId) return stopVoice(true);
    const voiceTitle = findConversation(voice.conversationId)?.conversation.title;
    composerStatus(`${t('voice.recording_in')}${voiceTitle ? ` «${voiceTitle}»` : ''}`);
    return;
  }
  if (state.preparing || state.loadingConversation || activeConversation()?.conversation.messages_loaded === false || state.changingModel || voiceBusy(state.activeConversationId)) return;
  if (imageJobs.get(state.activeConversationId) || browserAnnotate?.saving) {composerStatus(t('chat.preparing_image'));return;}
  const input = $('#composer-input'), draft = composerMessage(), text = draft.content;
  const attachments = structuredClone(state.attachments), editIndex = state.editingMessageIndex;
  if (!text && !attachments.length) return;
  if (browserAnnotate) closeBrowserAnnotate();
  if (!state.activeConversationId) await ensureConversation(true);
  const id = state.activeConversationId;
  if (!id) return;
  setComposerText('');autoGrow();state.attachments=[];state.editingMessageIndex=null;renderDraft();composerStatus();
  // A withdrawn guide that was edited goes back to the running turn as guidance.
  const asGuide = state.guidanceDraft === id;state.guidanceDraft = null;
  nameConversationFromMessage(id, text, attachments, editIndex);
  input.focus();
  const message = {...draft, attachments, edit_index:editIndex};
  chatScroll.follow();
  const existing = state.queues.get(id) || [];
  const waiting = existing.length || state.runs.get(id)?.pending;
  existing.push(message);state.queues.set(id, existing);
  renderSidebar();
  if (waiting || queuedTurns.paused.has(id)) {
    refreshQueue(id);
    if (asGuide && state.runs.get(id)?.pending && !messageMentions(message).length) {steerQueuedMessage(id,message);return;}
    // Drain older drafts first; a new message never jumps the FIFO queue.
    if (!state.runs.get(id)?.pending) flushQueue(id);
    return;
  }
  await flushQueue(id);
}

function composerStatus(message = '') {showSnackbar(message, 'composer');}

// Quick handoff: the model writes the summary and creates the chat itself, so nothing is saved to a file.
async function startHandoff(linked) {
  const id = state.activeConversationId;
  if (!id || !state.messages.length || state.queues.get(id)?.length || !canStartRequest(id)) return;
  const message = {content:t(linked ? 'chat.handoff_prompt_linked' : 'chat.handoff_prompt'), attachments:[], edit_index:null};
  state.queues.set(id,[message]);
  chatScroll.follow();renderSidebar();
  await flushQueue(id);
}

function renderDraft() {
  renderActivity();
  const list = $('#composer-attachments');list.replaceChildren();
  const pending = imageJobs.get(state.activeConversationId) || 0;
  const notes = browserNotes();
  if (notes.length) list.append(browserNoteChip(notes));
  const images = state.attachments.filter(file => (isImageAttachment(file) || isVideoAttachment(file)) && !isBrowserNote(file));
  images.sort((a,b) => Number(isVideoAttachment(b)) - Number(isVideoAttachment(a)));
  const remove = file => () => {
    const generated = new Set(file.video?.generated_ids || []);
    state.attachments = state.attachments.filter(item => item !== file && !generated.has(item.id));
    renderDraft();
    const input = $('#composer-input');input.focus();placeCaretAtEnd(input);
  };
  if (images.length || pending) {
    const group = document.createElement('div');group.className = 'attachment-images';
    images.forEach((file,index) => group.append(imageTile(images,index,remove(file),isImageAttachment(file) ? opener => annotateDraftImage(file,opener) : null)));
    for (let i = 0; i < pending; i++) group.append(imageSkeleton());
    list.append(group);
  }
  for (const file of state.attachments) {
    if (isImageAttachment(file) || isVideoAttachment(file)) continue;
    const chip = isLinkedAttachment(file) ? linkedAttachmentChip(file) : attachmentChip(file);
    chip.append(messageAction('close','chat.remove_attachment',remove(file)));list.appendChild(chip);
  }
  list.hidden=!state.attachments.length && !pending;
  // Linked files are not copied into the chat: only their path reaches the model.
  $('#attachment-note').hidden=!state.attachments.some(file=>!isLinkedAttachment(file) && !isBrowserNote(file));
  $('#attachment-note').dataset.i18n = state.attachments.some(isVideoAttachment) ? 'chat.video_attachment_note' : 'chat.attachment_note';
  $('#attachment-note').textContent = t($('#attachment-note').dataset.i18n);
  $('#linked-note').hidden=!state.attachments.some(isLinkedAttachment);
  $('#editing-message').hidden=state.editingMessageIndex===null;updateComposerControls();
  if (browserAnnotate) updateAnnotateTools(browserAnnotate);
}

async function annotateDraftImage(file, opener) {
  const id = ensureAttachmentId(file), origin = state.activeConversationId;
  const annotation = await openAnnotator(file, {opener});
  if (annotation === undefined || origin !== state.activeConversationId || !state.attachments.includes(file)) return;
  if (annotation) file.annotation = annotation;else delete file.annotation;
  renderDraft();
  [...document.querySelectorAll('#composer-attachments .image-tile__annotate')].find(button => button.closest('.image-tile')?.dataset.id === id)?.focus();
}

async function attachFiles() {
  if (state.preparing || state.loadingConversation) return;
  const origin = state.activeConversationId;
  $('#composer-attach').disabled=true;composerStatus();
  let images = [], videos = [];
  try {
    const files=await invoke('choose_chat_files');
    images = files.filter(isImageAttachment);
    videos = files.filter(isVideoSource);
    const attachments = attachmentDraft(origin);
    const known=new Set(attachments.filter(isLinkedAttachment).map(file=>file.path));
    const next=[...attachments,...files.filter(file=>!isImageAttachment(file)&&!isVideoSource(file)&&!(isLinkedAttachment(file)&&known.has(file.path)))];
    const texts=next.filter(file=>!isImageAttachment(file)&&!isLinkedAttachment(file)&&!isVideoAttachment(file));
    if(next.filter(isLinkedAttachment).length>16 || texts.length>4 || texts.reduce((sum,file)=>sum+new TextEncoder().encode(file.content).length,0)>262144) throw new Error('invalid_attachments');
    attachments.splice(0,attachments.length,...next);
    if (origin === state.activeConversationId) renderDraft();
  } catch(e){composerStatus(localizeError(e));}
  finally{$('#composer-attach').disabled=false;}
  if (images.length) addImageAttachments(images,origin);
  if (videos.length) addVideoAttachments(videos,origin);
}

function attachmentDraft(origin) {
  if (origin === state.activeConversationId) return state.attachments;
  if (!state.drafts.has(origin)) state.drafts.set(origin, {text:'', attachments:[], editing:null});
  return state.drafts.get(origin).attachments;
}

// Images are prepared one at a time in the background and always land in the
// draft of the chat where they were added, even if the user switches chat meanwhile.
async function addImageAttachments(sources, origin = state.activeConversationId) {
  const draft = () => attachmentDraft(origin);
  const room = IMAGE_LIMIT.count - draft().filter(isImageAttachment).length - (imageJobs.get(origin) || 0);
  const accepted = sources.slice(0, Math.max(0, room));
  let error = accepted.length < sources.length ? 'invalid_attachments' : null;
  if (accepted.length) {
    imageJobs.set(origin, (imageJobs.get(origin) || 0) + accepted.length);
    if (origin === state.activeConversationId) renderDraft();
  }
  for (const source of accepted) {
    let file = null;
    try {file = source?.prepared ? source.file : await prepareImage(source);}
    catch (e) {error ||= errText(e);}
    const files = draft();
    if (file) {
      const total = attachmentImageBytes(files);
      if (total + file.data.length > IMAGE_LIMIT.total) error ||= 'image_too_large';
      else {file.name = uniqueImageName(file.name, new Set(files.map(item => item.name)));ensureAttachmentId(file);files.push(file);}
    }
    const left = imageJobs.get(origin) - 1;
    if (left > 0) imageJobs.set(origin, left);else imageJobs.delete(origin);
    if (origin === state.activeConversationId) renderDraft();
  }
  if (origin !== state.activeConversationId) return;
  if (error) composerStatus(localizeError(error));
  else if (!imageJobs.has(origin) && snackbarText('composer') === t('chat.preparing_image')) composerStatus();
}

function clipboardImages(clipboard) {
  const items = [...(clipboard?.items || [])].filter(item => item.kind === 'file' && item.type.startsWith('image/')).map(item => item.getAsFile()).filter(Boolean);
  return items.length ? items : [...(clipboard?.files || [])].filter(file => file.type.startsWith('image/'));
}

function setupComposerExtras() {
  const options=$('#conversation-options');configureMenuTrigger(options);
  options.onclick=()=>{
    const found=activeConversation();if(!found)return;
    showTreeMenu($('.chat-header'),options,found.conversation.title,[
      ['rename','sidebar.rename',()=>renameInline($('#conversation-title'),found.conversation.title,name=>{renameConversation(found.conversation.id,name);renderMessages();})],
      ['copy','chat.copy_conversation',()=>copyText(state.messages.map(m=>`${m.role === 'user' ? t('chat.you') : t('chat.assistant')}:\n${m.content}`).join('\n\n'))],
      ['handoff','chat.handoff_new',()=>startHandoff(false),!state.messages.length],
      ['link','chat.handoff_linked',()=>startHandoff(true),!state.messages.length],
      ['delete','sidebar.delete',()=>deleteConversation(found.conversation.id)],
    ]);
  };
  $('#composer-attach').onclick=attachFiles;
  $('#cancel-edit').onclick=()=>{state.editingMessageIndex=null;state.guidanceDraft=null;state.attachments=[];clearComposer();autoGrow();renderDraft();};
  setupLocalVoice();
}

function autoGrow() {
  // The composer is a contenteditable element that auto-sizes via CSS.
}

function activeModel() {
  const conversation = activeConversation()?.conversation;
  return conversation?.model || state.config.active_model;
}

// ===== Modello =====
function populateModelSelect() {
  const cur = activeModel();
  const models = new Map((state.config.providers || []).flatMap(provider => provider.models.map(model => [model.id, { provider, model }])));
  const label = id => models.has(id) ? `${models.get(id).provider.name} · ${models.get(id).model.model}` : id || t('chat.model');
  const contents = id => {
    const info = models.get(id);
    const text = document.createElement('span');
    text.textContent = info?.provider.kind === 'deepseek' ? info.model.model : label(id);
    if (info?.provider.kind !== 'deepseek') return [text];
    const logo = document.createElement('img');
    logo.src = 'assets/providers/deepseek.svg'; logo.alt = ''; logo.className = 'model-provider-logo';
    return [logo, text];
  };
  $('#model-name').replaceChildren(...contents(cur));
  $('#model-select').title = `${t('chat.model')}: ${label(cur)}`;
  $('#model-select').setAttribute('aria-label', `${t('chat.model')}: ${label(cur)}`);
  const menu = $('#model-menu');
  menu.replaceChildren();
  for (const m of state.config.models) {
    const option = choiceOption(label(m), m === cur, () => onModelChange(m));
    option.firstElementChild.replaceChildren(...contents(m));
    option.setAttribute('aria-label', label(m));
    menu.appendChild(option);
  }
  const manage = document.createElement('button');
  manage.className = 'model-menu__option';
  manage.setAttribute('role', 'menuitem');
  manage.textContent = t('settings.manage_providers');
  manage.onclick = () => { closeChoiceMenus(); openSettings(); selectSettingsTab('inference'); };
  menu.append(manage);
}

async function onModelChange(model) {
  if (state.busy || state.changingModel || queuedTurns.preparing.has(state.activeConversationId)) return;
  const conversation = activeConversation()?.conversation;
  const current = activeModel();
  if (model === current) return;
  if (conversation) {
    if (!(await confirmModelChange())) { populateModelSelect(); return; }
    await applyConversationModel(model);
    return;
  }
  const trigger = $('#model-select');
  state.changingModel = true;
  trigger.disabled = true;
  $('#composer-send').disabled = true;
  try {
    state.config = await invoke('set_model', { model });
  } catch (e) {
    showError(localizeError(e));
  } finally {
    populateModelSelect();
    trigger.disabled = false;
    state.changingModel = false;
    $('#composer-send').disabled = false;
    trigger.focus();
  }
}

async function applyConversationModel(model) {
  const id = state.activeConversationId;
  const trigger = $('#model-select');
  state.changingModel = true;
  trigger.disabled = true;
  $('#composer-send').disabled = true;
  try {
    const data = await invoke('set_conversation_model', { conversation_id: id, model });
    applyChatData(data);
    const found = findConversation(id);
    if (found && state.activeConversationId === id) {
      state.messages = (found.conversation.messages || []).slice();
      renderMessages(); updateContextInfo();
    }
  } catch (e) {
    showError(localizeError(e));
  } finally {
    populateModelSelect();
    trigger.disabled = state.busy;
    state.changingModel = false;
    $('#composer-send').disabled = false;
    trigger.focus();
  }
}

function confirmModelChange() {
  const dialog = $('#model-confirm');
  return new Promise(resolve => {
    dialog.onclose = () => resolve(dialog.returnValue === 'switch');
    dialog.returnValue = 'stay';
    dialog.showModal();
  });
}

function choiceOption(label, checked, onSelect) {
  const button = document.createElement('button');
  button.className = 'model-menu__option';
  button.setAttribute('role', 'menuitemradio');
  button.setAttribute('aria-checked', String(checked));
  const text = document.createElement('span');
  text.textContent = label;
  button.append(text, icon('check'));
  button.onclick = () => { closeChoiceMenus(); onSelect(); };
  return button;
}

function populateProjectMenu() {
  refreshPermissions();
  const project = state.data.projects.find(p => p.id === state.pendingProjectId);
  if (!project) state.pendingProjectId = null;
  skillsChooser?.sync();mentionsChooser?.sync();
  $('#project-name').textContent = project?.name || t('chat.no_project');
  const menu = $('#project-menu');
  const choose = id => {
    state.pendingProjectId = id;
    populateProjectMenu();
    $('#project-select').focus();
  };
  menu.replaceChildren(choiceOption(t('chat.no_project'), !project, () => choose(null)));
  for (const p of state.data.projects) menu.appendChild(choiceOption(p.name, p.id === state.pendingProjectId, () => choose(p.id)));
}

let permissionEpoch = 0;
const permissionModes = new Map();
// Chats without a project share one saved mode (backend CHAT_KEY); full access stays a project feature.
const CHAT_PERMISSION_KEY = '__chats__';
async function refreshPermissions() {
  const epoch = ++permissionEpoch;
  const active = activeConversation();
  const project = active?.project || state.data.projects.find(p => p.id === state.pendingProjectId);
  // A Super agent's own mode applies in all its chats, whatever the project's mode.
  const agentId = active?.conversation?.type !== 'training' && active?.conversation?.agent_id;
  const control = $('#permission-control'), trigger = $('#permission-select'), menu = $('#permission-menu');
  const scopeId = agentId ? `agent:${agentId}` : project?.id || CHAT_PERMISSION_KEY, suffix = project || agentId ? '' : '_chat';
  const getMode = () => agentId ? invoke('agent_permission_mode', { id:agentId }) : invoke('project_permission_mode', { project_id:scopeId });
  const setMode = mode => agentId ? invoke('set_agent_permission_mode', { id:agentId, mode }) : invoke('project_permission_mode', { project_id:scopeId, mode });
  control.hidden = false;
  trigger.disabled = true;
  const cacheKey = `${state.config.firebase_email}:${scopeId}`;
  $('#permission-name').textContent = permissionModes.has(cacheKey) ? t(`permissions.${permissionModes.get(cacheKey)}`) : t('ui.loading');
  try {
    const mode = await getMode();
    if (epoch !== permissionEpoch) return;
    if (!['ask', 'auto', 'full'].includes(mode)) throw new Error(t('permissions.unavailable'));
    permissionModes.set(cacheKey,mode);$('#permission-name').textContent = t(`permissions.${mode}`);
    control.dataset.mode = mode;
    trigger.querySelector('svg').replaceWith(icon(mode === 'full' ? 'shield-alert' : 'shield'));
    menu.replaceChildren();
    for (const value of project || agentId ? ['ask', 'auto', 'full'] : ['ask', 'auto']) {
      const option = choiceOption(t(`permissions.${value}`), value === mode, async () => {
        if (!agentId && value === 'full' && mode !== 'full' && !await confirmFullAccess(project)) return;
        trigger.disabled = true;
        try { await setMode(value); }
        catch(e) { if (epoch === permissionEpoch) composerStatus(localizeError(e)); }
        finally { if (epoch === permissionEpoch) { await refreshPermissions(); trigger.focus(); } }
      });
      const description = document.createElement('small');description.textContent = t(`permissions.${value}_description${suffix}`);
      option.querySelector('span').append(description);menu.append(option);
    }
    const chats = project ? project.conversations : state.data.conversations || [];
    trigger.disabled = chats.some(c => state.runs.get(c.id)?.pending) || state.preparing;
  } catch(e) {
    if (epoch === permissionEpoch) { $('#permission-name').textContent = t('permissions.unavailable'); trigger.title = localizeError(e); }
  }
}

function closeChoiceMenus() {
  for (const id of ['model', 'project', 'permission']) {
    $(`#${id}-menu`).hidden = true;
    $(`#${id}-select`).setAttribute('aria-expanded', 'false');
  }
}

function setupChoiceMenu(id) {
  const trigger = $(`#${id}-select`), menu = $(`#${id}-menu`);
  function open(last = false) {
    closeTreeMenu();
    hideProjectPreview();
    closeChoiceMenus();
    menu.hidden = false;
    if (id === 'permission') {
      const rect = trigger.getBoundingClientRect();
      menu.style.left = `${Math.max(16, Math.min(rect.left, innerWidth - Math.min(350, innerWidth - 32) - 16))}px`;
      menu.style.bottom = `${innerHeight - rect.top + 8}px`;
    }
    trigger.setAttribute('aria-expanded', 'true');
    const options = menu.querySelectorAll('button');
    (last ? options[options.length - 1] : menu.querySelector('[aria-checked="true"]') || options[0])?.focus();
  }
  trigger.onclick = () => { if (menu.hidden) open(); else closeChoiceMenus(); };
  trigger.onkeydown = e => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); open(e.key === 'ArrowUp'); }
  };
  menu.onkeydown = e => {
    const options = [...menu.querySelectorAll('button')];
    const i = options.indexOf(document.activeElement);
    if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
      e.preventDefault();
      const next = e.key === 'Home' ? 0 : e.key === 'End' ? options.length - 1 : (i + (e.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length;
      options[next]?.focus();
    }
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeChoiceMenus(); trigger.focus(); }
    if (e.key === 'Tab') closeChoiceMenus();
  };
}

// ===== Utilizzo e costo stimato =====
// Locale compact notation would not abbreviate thousands in Italian: k/M stay explicit.
function formatTokens(value) {
  const n = Math.max(0, Number(value) || 0);
  if (n < 1000) return new Intl.NumberFormat(lang).format(n);
  let scaled = n / 1000, suffix = 'k';
  if (Math.round(scaled * 10) / 10 >= 1000) { scaled = n / 1e6; suffix = 'M'; }
  return new Intl.NumberFormat(lang, { maximumFractionDigits: scaled < 100 ? 1 : 0 }).format(scaled) + suffix;
}

function exactTokens(value) { return `${new Intl.NumberFormat(lang).format(Number(value) || 0)} ${t('chat.tokens')}`; }

// About two significant digits: cents for whole dollars, down to $0.00001 for single replies.
function formatUsd(value) {
  const n = Math.max(0, Number(value) || 0);
  const currency = digits => new Intl.NumberFormat(lang, { style:'currency', currency:'USD', currencyDisplay:'narrowSymbol', minimumFractionDigits:digits, maximumFractionDigits:digits });
  if (n > 0 && n < 0.00001) return '< ' + currency(5).format(0.00001);
  return currency(n === 0 || n >= 1 ? 2 : Math.min(5, Math.max(2, 1 - Math.floor(Math.log10(n))))).format(n);
}

function usageElement(tag, className, text) {
  const el = document.createElement(tag);
  if (className) el.className = className;
  if (text != null) el.textContent = text;
  return el;
}

function usageCost(usage) { return usage.cost_usd != null ? formatUsd(usage.cost_usd) : '—'; }

const USAGE_COUNTS = ['prompt_tokens', 'completion_tokens', 'total_tokens', 'requests', 'cache_hit_tokens', 'cache_miss_tokens', 'reasoning_tokens', 'unpriced_tokens'];
const MODEL_USAGE_COUNTS = ['requests', 'prompt_tokens', 'completion_tokens', 'cache_hit_tokens', 'cache_miss_tokens', 'reasoning_tokens', 'unpriced_tokens'];
const EMPTY_USAGE = Object.freeze({ ...Object.fromEntries(USAGE_COUNTS.map(key => [key, 0])), cost_usd:0, models:[] });

function usageTotals(usage) {
  if (!usage?.total_tokens) return null;
  const totals = { ...usage, models: Array.isArray(usage.models) ? usage.models : [] };
  for (const key of USAGE_COUNTS) totals[key] = Number(usage[key]) || 0;
  return totals;
}

function addCost(a, b) { return a == null && b == null ? null : (a || 0) + (b || 0); }

// Same merge as `Usage::add` in Rust: saved chat totals plus the turn still running.
function addUsage(base, extra) {
  if (!base || !extra) return base || extra;
  const sum = { ...base, cost_usd:addCost(base.cost_usd, extra.cost_usd), models:base.models.map(row => ({ ...row })) };
  for (const key of USAGE_COUNTS) sum[key] = base[key] + extra[key];
  for (const row of extra.models) {
    const existing = sum.models.find(item => item.model === row.model && !!item.off_peak === !!row.off_peak);
    if (!existing) { sum.models.push({ ...row }); continue; }
    for (const key of MODEL_USAGE_COUNTS) existing[key] = (Number(existing[key]) || 0) + (Number(row[key]) || 0);
    existing.cost_usd = addCost(existing.cost_usd, row.cost_usd);
  }
  return sum;
}

function usageRow(label, value, title, swatch) {
  const row = usageElement('div', 'usage-row');
  const dt = usageElement('dt', '', label);
  if (swatch) dt.prepend(usageElement('i', 'usage-swatch usage-swatch--' + swatch));
  const dd = usageElement('dd', '', value);
  if (title) dd.title = title;
  row.append(dt, dd);
  return row;
}

function usageBar(usage) {
  const parts = usage.cache_hit_tokens + usage.cache_miss_tokens > 0
    ? [['hit', usage.cache_hit_tokens], ['miss', usage.cache_miss_tokens], ['output', usage.completion_tokens]]
    : [['miss', usage.prompt_tokens], ['output', usage.completion_tokens]];
  const bar = usageElement('div', 'usage-bar');
  bar.setAttribute('aria-hidden', 'true');
  for (const [kind, tokens] of parts) if (tokens > 0) { const part = usageElement('span', 'usage-bar__part usage-swatch--' + kind); part.style.flexGrow = tokens; bar.append(part); }
  return bar;
}

function usageSection(title, usage, detailed) {
  const section = usageElement('section', 'usage-section');
  const head = usageElement('header', 'usage-section__head');
  head.append(usageElement('h2', 'usage-section__title', title), usageElement('strong', 'usage-section__cost', usageCost(usage)));
  if (usage.cost_usd != null) head.lastChild.title = new Intl.NumberFormat(lang, { style:'currency', currency:'USD', maximumFractionDigits:6 }).format(usage.cost_usd);
  section.append(head);
  const list = usageElement('dl', 'usage-list');
  const split = usage.cache_hit_tokens + usage.cache_miss_tokens > 0;
  if (!detailed) {
    list.append(usageRow(t('usage.input'), formatTokens(usage.prompt_tokens), exactTokens(usage.prompt_tokens)),
      usageRow(t('usage.output'), formatTokens(usage.completion_tokens), exactTokens(usage.completion_tokens)));
    section.append(list);
    return section;
  }
  section.append(usageBar(usage));
  if (split) {
    const share = Math.round(usage.cache_hit_tokens / Math.max(1, usage.cache_hit_tokens + usage.cache_miss_tokens) * 100);
    list.append(usageRow(t('usage.cache_hit'), formatTokens(usage.cache_hit_tokens), exactTokens(usage.cache_hit_tokens), 'hit'),
      usageRow(t('usage.cache_miss'), formatTokens(usage.cache_miss_tokens), exactTokens(usage.cache_miss_tokens), 'miss'));
    list.append(usageRow(t('usage.cache_share'), new Intl.NumberFormat(lang, { style:'percent' }).format(share / 100)));
  } else {
    list.append(usageRow(t('usage.input'), formatTokens(usage.prompt_tokens), exactTokens(usage.prompt_tokens), 'miss'));
  }
  list.append(usageRow(t('usage.output'), formatTokens(usage.completion_tokens), exactTokens(usage.completion_tokens), 'output'));
  if (usage.reasoning_tokens > 0) {
    const reasoning = usageRow(t('usage.reasoning'), formatTokens(usage.reasoning_tokens), exactTokens(usage.reasoning_tokens));
    reasoning.classList.add('usage-row--nested'); list.append(reasoning);
  }
  if (usage.requests > 0) list.append(usageRow(t('usage.requests'), new Intl.NumberFormat(lang).format(usage.requests)));
  section.append(list);
  const models = usage.models || [];
  if (models.length) {
    const table = usageElement('ul', 'usage-models');
    table.setAttribute('aria-label', t('usage.by_model'));
    for (const row of models) {
      const item = usageElement('li', 'usage-model');
      const name = usageElement('span', 'usage-model__name');
      name.append(usageElement('span', 'usage-model__id', row.model));
      name.title = row.model;
      if (row.off_peak) name.append(usageElement('span', 'usage-model__tag', t('usage.off_peak')));
      const tokens = usageElement('span', 'usage-model__tokens', formatTokens(row.prompt_tokens + row.completion_tokens));
      tokens.title = exactTokens(row.prompt_tokens + row.completion_tokens);
      item.append(name, tokens, usageElement('span', 'usage-model__cost', row.cost_usd != null ? formatUsd(row.cost_usd) : t('usage.no_price')));
      table.append(item);
    }
    section.append(table);
  }
  return section;
}

// `scoped`: in a Super agent's direct chat split into sessions (agents.js), the headline is the session on screen.
function conversationUsage(id, scoped = false) {
  const conversation = id ? findConversation(id)?.conversation : null;
  const run = state.runs.get(id);
  const pending = !!run?.pending;
  const live = pending ? usageTotals(run.liveUsage) : null;
  // A metadata refresh can already contain this turn before the native response settles.
  const saved = pending && run.baseUsage !== undefined ? run.baseUsage : conversation?.usage;
  const chat = addUsage(usageTotals(saved), live);
  const last = pending ? null : usageTotals(id === state.activeConversationId ? state.lastUsage : run?.usage);
  const legacy = conversation?.context_tokens || 0;
  const scope = scoped && id === state.activeConversationId ? window.saAgents?.sessionScope?.() || null : null;
  const session = scope ? addUsage(scope.usage, scope.current ? live : null) : null;
  const headline = scope ? session : chat || last;
  const tokens = headline ? headline.total_tokens : scope ? 0 : legacy;
  const growing = pending && (!scope || scope.current);
  const text = headline?.cost_usd != null ? `${formatTokens(tokens)} · ${formatUsd(headline.cost_usd)}` : `${formatTokens(tokens)} ${t('chat.tokens')}`;
  const label = `${t('chat.usage')}${scope ? ` · ${scope.title}` : ''}: ${exactTokens(tokens)}${headline?.cost_usd != null ? ` · ${t('usage.estimated_cost')} ${formatUsd(headline.cost_usd)}` : ''}${growing ? ` · ${t('usage.current_reply')}` : ''}`;
  return {pending,live,chat,last,legacy,headline,text,label,idle:!headline && (!!scope || !legacy),scope,session,growing};
}

// Always visible in a chat: with no usage yet it stays as an idle "0 token" chip that still gives access to the balance.
function updateContextInfo() {
  const details = $('#context-info');
  const {pending,live,chat,last,legacy,headline,text,label,idle,scope,session,growing} = conversationUsage(state.activeConversationId, true);
  details.hidden = false;
  details.classList.toggle('context-info--idle', idle);
  details.classList.toggle('context-info--live', growing);
  $('#context-summary').textContent = text;
  details.querySelector('summary').setAttribute('aria-label', label);
  details.querySelector('summary').title = label;
  const panel = $('#context-details'); panel.replaceChildren();
  if (scope) {
    // Turns saved before sessions existed carry no usage of their own: the session says so instead of showing 0.
    if (session || !growing) {
      const own = usageSection(`${t('usage.this_session')} · ${scope.title}`, session || EMPTY_USAGE, !!session);
      if (!session) own.append(usageElement('p', 'usage-note', t('usage.session_note')));
      panel.append(own);
    }
    if (chat) panel.append(usageSection(t('usage.this_chat'), chat, false));
  } else if (chat) panel.append(usageSection(t('usage.this_chat'), chat, true));
  if (pending) {
    const current = usageSection(t('usage.current_reply'), live || EMPTY_USAGE, false);
    current.append(usageElement('p', 'usage-note', t('usage.live_note')));
    panel.append(current);
  } else if (last && !scope) panel.append(usageSection(t('usage.last_reply'), last, !chat));
  if (!headline && legacy && !scope) {
    const section = usageElement('section', 'usage-section');
    const list = usageElement('dl', 'usage-list');
    list.append(usageRow(t('usage.last_context'), formatTokens(legacy), exactTokens(legacy)));
    section.append(list, usageElement('p', 'usage-note', t('usage.legacy_note')));
    panel.append(section);
    appendPopoverBalance(panel, details.open);
    return;
  }
  if (!headline && !pending && !scope) {
    const idle = usageSection(t('usage.this_chat'), EMPTY_USAGE, false);
    idle.append(usageElement('p', 'usage-note', t('usage.idle_note')));
    panel.append(idle);
  }
  const footer = usageElement('footer', 'usage-footer');
  const unpriced = Math.max(session?.unpriced_tokens || 0, chat?.unpriced_tokens || 0, last?.unpriced_tokens || 0);
  if (headline) footer.append(usageElement('p', 'usage-note', t(unpriced ? 'usage.unpriced_note' : 'usage.estimate_note')));
  const prices = usageElement('button', 'usage-link', t('usage.edit_prices'));
  prices.type = 'button';
  prices.onclick = () => { details.open = false; openSettings(); selectSettingsTab('inference'); };
  footer.append(prices);
  panel.append(footer);
  appendPopoverBalance(panel, details.open);
}

function closeUsagePanel(restoreFocus) {
  const details = $('#context-info');
  if (!details?.open) return;
  details.open = false;
  if (restoreFocus) details.querySelector('summary').focus();
}

// ===== Viste / modal =====
function showView(name) {
  if (name === 'onboarding') window.dashboard?.reset();
  else if (name !== 'dashboard') window.dashboard?.close();
  window.saAgents?.closePage(); // v3:ui-a
  $('#view-onboarding').hidden = name !== 'onboarding';
  $('#view-chat').hidden = name !== 'chat';
  $('#sidebar').hidden = name === 'onboarding';
  $('#sidebar-collapse').disabled = name === 'onboarding';
  if (name === 'dashboard') window.dashboard.open();
  renderActivity();
}

function openSettings() {
  closeTreeMenu();
  hideProjectPreview();
  $('#settings-overlay').hidden = false;
  $('.app').inert = true;
  closeAccountMenu();
  renderSettingsAccount();
  $('#settings-search').value = '';
  filterSettings();
  selectSettingsTab('general');
  $('#modal-close').focus();
}
function closeSettings() {
  if (!discardProviderEditor()) return;
  $('#settings-overlay').hidden = true;
  $('.app').inert = false;
  ($('#btn-settings').getClientRects().length ? $('#btn-settings') : $('#sidebar-collapse')).focus();
  acknowledgeVisibleChat();
}

// ===== Utility =====
function errText(e) {
  if (typeof e === 'string') return e;
  if (e && typeof e === 'object') {
    if (typeof e.message === 'string') return e.message;
    try {
      return JSON.stringify(e);
    } catch {
      return String(e);
    }
  }
  return String(e);
}

function localizeError(e) {
  const raw = errText(e);
  const key = 'errors.' + raw;
  if (t(key) !== key) return t(key);
  return t('chat.error_prefix') + raw;
}

// Provider failures read as a plain sentence; the raw text stays under the technical details.
function chatError(e, id) {
  const raw = errText(e);
  if (t('errors.' + raw) !== 'errors.' + raw) return {content:localizeError(e)};
  const kind = /richiesta HTTP fallita|lettura risposta|stream interrupted|error sending request|timed out/i.test(raw) ? 'network'
    : /\bAPI 40[13]\b/.test(raw) ? 'auth' : /\bAPI 429\b/.test(raw) ? 'rate' : /\bAPI 5\d\d\b/.test(raw) ? 'server' : null;
  if (!kind) return {content:localizeError(e)};
  const model = findConversation(id)?.conversation?.model || state.config.active_model;
  const host = raw.match(/https?:\/\/([^/\s)]+)/)?.[1];
  const presets = Object.values(PROVIDER_PRESETS);
  const provider = state.config.providers?.find(item => item.models.some(entry => entry.id === model))?.name
    || (host && presets.find(item => item.endpoint.includes(host))?.name)
    || presets.find(item => item.models.includes(model))?.name || host || t('chat.error_provider');
  const title = t('chat.error_' + kind).replace('{provider}', provider);
  return {content:title.charAt(0).toUpperCase() + title.slice(1), hint:t(`chat.error_${kind}_hint`), detail:raw};
}

// Native events only start after the splash has finished restoring normal bounds.
let windowSaveTimer = null;
let windowSaveQueue = Promise.resolve();
let windowExpanded = false;

function saveWindowState() {
  windowSaveQueue = windowSaveQueue.then(() => invoke('save_window_state')).catch(() => {
    showError(t('errors.window_save'));
  });
}

async function prepareWindow(restoreSaved) {
  clearTimeout(windowSaveTimer);
  await windowSaveQueue;
  await invoke('restore_window', { restore_saved: restoreSaved });
  windowExpanded = true;
}

// ===== Init =====
async function init() {
  await loadLocales();
  applyTranslations();
  await runUpdateGate();
  document.querySelectorAll('[data-icon]').forEach(el => {
    el.replaceWith(icon(el.dataset.icon));
  });
  setupChatScroll();
  setupChatReadStatus();
  setupTreeOverlays();
  setupProjectEditor();
  setupComposerExtras();
  setupSidebarSections();
  await window.dashboard.setup();
  await setupActivity();
  await setupPlanTeam(); // v3:grill
  await setupGrillPanel(); // v3:grill
  setupTraining(); // v3:grill
  await setupBrowser();
  await appWindow.listen('conversation-title-updated', ({payload}) => {
    if (payload?.email !== state.config.firebase_email || typeof payload.title !== 'string') return;
    applyConversationTitle(payload.conversation_id,payload.title,payload.title_state);
  });
  await appWindow.listen('conversation-title-error', ({payload}) => {
    if (payload?.email === state.config.firebase_email && state.activeConversationId === payload.conversation_id) composerStatus(t('chat.title_failed'));
  });
  await appWindow.listen('companion-permissions', () => {refreshPermissions();skillsChooser?.invalidate();if(settingsTab==='skills')refreshSkillSettings();});
  await appWindow.listen('companion-started', async ({payload}) => {
    const id = payload?.conversation_id;if (!id || state.runs.get(id)?.pending) return;
    const run = {pending:true, external:true, since:Date.now(), messages:[], usage:null};
    state.runs.set(id,run);markConversationRead(id);
    try {
      applyChatData(await invoke('get_data'));
      const saved = findConversation(id)?.conversation;
      const history = saved?.messages || [];
      const prefix = Number.isInteger(payload.keep_count) ? history.slice(0,payload.keep_count) : history;
      run.messages = [...prefix, payload.message || {role:'user',content:payload.content,attachments:[]}];
      if (state.activeConversationId === id) {state.messages=run.messages;startTimer();renderMessages();updateComposerControls();}
      renderSidebar();
    } catch (error) { showError(localizeError(error)); }
  });
  await appWindow.listen('companion-updated', async ({payload}) => {
    const run = state.runs.get(payload?.conversation_id);
    const completed = !!run?.external && run.pending && ['completed','failed'].includes(payload.status);
    if (completed) {
      run.pending=false;run.awaitingHistory=true;
      run.queueOutcome=payload.status === 'failed' ? 'failed' : payload.cancelled ? 'cancelled' : 'completed';
      await finishLiveTurn(run);stopTimer();
      if (findConversation(payload.conversation_id)) state.unread.add(payload.conversation_id);
      renderSidebar();
    }
    if (state.preparing || [...state.runs.values()].some(run => run.pending && !run.external)) return;
    try {
      const data = await invoke('get_data');
      applyChatData(data);
      const completedChat = run?.external && run.awaitingHistory && conversationInData(data,payload.conversation_id);
      if (completedChat?.messages_loaded) {
        run.messages = (completedChat.messages || []).slice();run.awaitingHistory=false;
        run.baseRevision = completedChat.revision;run.baseUpdatedAt = completedChat.updated_at;
      }
      if (state.activeConversationId && !findConversation(state.activeConversationId)) clearChat();
      const active = findConversation(state.activeConversationId)?.conversation;
      if (active?.messages_loaded) {
        restoreConversationHistory(state.activeConversationId,active);state.conversationLoadFailed=false;
        renderMessages();updateContextInfo();markConversationRead();
      }
      if (run?.external && !run.pending) {run.messages=(conversationInData(data,payload.conversation_id)?.messages || run.messages).slice();stopTimer();}
      renderSidebar();updateComposerControls();
      // The turn ended elsewhere: continue this chat's local FIFO queue.
      if (completed && run.queueOutcome === 'failed') {if (state.queues.get(payload.conversation_id)?.length) queuedTurns.paused.add(payload.conversation_id);}
      else if (completed) flushQueue(payload.conversation_id);
    } catch (error) { showError(localizeError(error)); }
  });
  await appWindow.listen('open-conversation', ({payload}) => {
    if (typeof payload !== 'string') return;
    if (findConversation(payload) && state.config.firebase_auth_set) {showView('chat');openConversation(payload);}
    else pendingConversationLink = payload;
  });
  // A notification clicked while only dictation was running: the chat it named opens now.
  try {
    const pending = await invoke('take_pending_conversation');
    if (typeof pending === 'string' && pending) {
      if (findConversation(pending) && state.config.firebase_auth_set) {showView('chat');openConversation(pending);}
      else pendingConversationLink = pending;
    }
  } catch (error) { console.warn('Pending conversation unavailable:', error); }
  setupDictation();
  await appWindow.listen('window-geometry-changed', () => {
    clearTimeout(windowSaveTimer);
    windowSaveTimer = setTimeout(saveWindowState, 1000);
  });
  await setupChatProgress();
  await setupSync();
  await setupPermissions();
  await setupQuestions();
  setupShell();

  $('#btn-settings').addEventListener('click', openSettings);
  $('#modal-close').addEventListener('click', closeSettings);
  $('#settings-overlay').addEventListener('click', (e) => {
    if (e.target === e.currentTarget) closeSettings();
  });

  // Form
  $('#onboarding-form-slot').innerHTML = formHTML(t('form.submit_onboarding'));
  setupSettings();
  setupBalance();

  // Sidebar
  $('#btn-new-project').addEventListener('click', newProject);
  // v3:ui-a: #btn-new-chat is now the + of Recenti, bound with the section actions.

  // Composer
  setupComposerPastes();
  skillsChooser = setupProjectSkills();
  mentionsChooser = setupFileMentions();
  const input = $('#composer-input');
  input.addEventListener('input', () => {autoGrow();updateComposerControls();});
  // Chromium leaves a <br> after deleting everything, which defeats :empty; mutating the content would break undo.
  const syncComposerEmpty = () => input.classList.toggle('is-empty', !input.textContent && !input.querySelector('.paste-token'));
  new MutationObserver(syncComposerEmpty).observe(input, {childList:true, subtree:true, characterData:true});
  syncComposerEmpty();
  input.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || e.isComposing) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      if (e.shiftKey || e.ctrlKey) {
        insertComposerNewline();
        notifyComposerInput();
      } else {
        send();
      }
    }
  });
  input.addEventListener('paste', (e) => {
    e.preventDefault();
    const literal = takeLiteralPaste();
    const clipboard = e.clipboardData || window.clipboardData;
    const text = clipboard?.getData('text/plain') || '';
    // Spreadsheets and documents also offer a picture of the copied text: prefer the text.
    const images = text.trim() ? [] : clipboardImages(clipboard);
    if (images.length) {addImageAttachments(images);return;}
    insertComposerPaste(text, literal);
    notifyComposerInput();
  });
  $('#composer-send').addEventListener('click', send);
  $('#composer-stop').addEventListener('click', stopChat);
  setupChoiceMenu('model');
  setupChoiceMenu('project');
  setupChoiceMenu('permission');

  document.addEventListener('submit', async (e) => {
    const form = e.target.closest('[data-form]');
    if (!form) return;
    e.preventDefault();
    const ok = await handleSubmit(form);
    if (!ok) return;
    if (form.closest('#onboarding-form-slot')) {
      await routeAccount();
    } else {
      closeSettings();
    }
  });

  $('#login-form').addEventListener('submit', async e => {
    e.preventDefault();
    const form = e.currentTarget;
    const error = $('#login-error');
    const button = form.querySelector('button');
    error.hidden = true;
    button.disabled = true;
    try {
      state.config = await invoke('login', { email: form.elements.email.value.trim(), password: form.elements.password.value });
      form.elements.password.value = '';
      await routeAccount();
    } catch (e) {
      error.textContent = localizeError(e);
      error.hidden = false;
    } finally { button.disabled = false; }
  });
  $('#retry-session').addEventListener('click', restoreSession);
  $('#migrate-history').addEventListener('click', migrateHistory);
  await restoreSession();
}

function welcomeHeading(title, sub) {
  $('.onboarding__title').textContent = t(title);
  $('.onboarding__sub').textContent = t(sub);
}
function showLogin(error) {
  showView('onboarding');
  $('#login-form').hidden = false;
  $('#onboarding-form-slot').hidden = true;
  $('#restore-error').hidden = true;
  $('#login-form').elements.email.value = state.config.firebase_email || '';
  welcomeHeading('auth.welcome', 'auth.login_note');
  $('#login-error').hidden = !error;
  if (error) $('#login-error').textContent = localizeError(error);
}
async function routeAccount() {
  await prepareWindow(state.config.firebase_auth_set);
  updateAccount();
  populateModelSelect();
  fillForm($('#onboarding-form-slot form'));
  if (!state.config.firebase_auth_set) { showLogin(); return; }
  $('#login-form').hidden = true;
  $('#restore-error').hidden = true;
  if (state.config.api_key_set || state.config.providers?.length === 0) {
    $('#onboarding-form-slot').hidden = true;
    await enterChat();
  } else {
    showView('onboarding');
    $('#onboarding-form-slot').hidden = false;
    welcomeHeading('auth.configure', 'auth.configure_note');
    const form = $('#onboarding-form-slot form');
    form.querySelectorAll('.field').forEach(field => { field.hidden = !field.querySelector('[name="api_key"]'); });
  }
}
async function restoreSession() {
  $('#boot-splash').hidden = false;
  try {
    state.config = await invoke('get_local_config');
    state.config = await invoke('get_config');
    await routeAccount();
  } catch (e) {
    if (errText(e) === 'session_expired' || errText(e) === 'login_required' || errText(e).startsWith('auth signIn 400:')) {
      showLogin(e);
    } else {
      const migration = errText(e) === 'history_migration_required';
      showView('onboarding');
      $('#login-form').hidden = true;
      $('#onboarding-form-slot').hidden = true;
      $('#restore-error').hidden = false;
      $('#migrate-history').hidden = !migration;
      welcomeHeading(migration ? 'history.migration_title' : 'auth.restore_failed', migration ? 'history.migration_note' : 'auth.retry_note');
      $('#restore-error-text').textContent = migration ? t('history.migration_detail') : localizeError(e);
    }
  } finally {
    if (!windowExpanded) {
      try { await prepareWindow(false); } catch (e) { console.error('Window restore failed', e); }
    }
    $('#boot-splash').hidden = true;
  }
}

async function enterChat() {
  try {
    state.data = await invoke('refresh_data');
    state.persistedData = structuredClone(state.data);
  } catch (e) {
    throw e;
  }
  renderSidebar();
  const linked = pendingConversationLink;
  pendingConversationLink = null;
  if (linked && findConversation(linked)) {showView('chat');await openConversation(linked);}
  else showView('dashboard');
}

// ===== Sincronizzazione v3 =====
let dataChangedTimer = null;
async function applyRemoteChanges(changedId) {
  const owner = state.config.firebase_email;
  await dataSave;
  const data = await invoke('get_data');
  if (owner !== state.config.firebase_email) return;
  applyChatData(data);
  const activeId = state.activeConversationId;
  if (activeId && !findConversation(activeId)) clearChat();
  else if (activeId && !state.preparing && (!changedId || changedId === activeId) && !state.runs.get(activeId)?.pending) {
    const conversation = await invoke('get_conversation', {conversation_id: activeId});
    const target = findConversation(activeId);
    if (target && owner === state.config.firebase_email && state.activeConversationId === activeId && !state.runs.get(activeId)?.pending) {
      Object.assign(target.conversation, conversation);
      const baseline = state.persistedData && conversationInData(state.persistedData, activeId);
      if (baseline) Object.assign(baseline, structuredClone(conversation));
      const run = state.runs.get(activeId);
      if (run?.awaitingHistory) {
        run.messages = conversation.messages.slice();run.awaitingHistory = false;
        run.baseRevision = conversation.revision;run.baseUpdatedAt = conversation.updated_at;
      }
      state.conversationLoadFailed = false;
      restoreConversationHistory(activeId, conversation);renderMessages();updateContextInfo();markConversationRead(activeId);
    }
  }
  renderSidebar();updateComposerControls();
}

async function setupSync() {
  const changedChats = new Set();
  await appWindow.listen('data-changed', ({payload}) => {
    changedChats.add(payload?.conversation_id);
    clearTimeout(dataChangedTimer);
    dataChangedTimer = setTimeout(() => {
      const id = changedChats.size === 1 ? changedChats.values().next().value : null;
      changedChats.clear();applyRemoteChanges(id).catch(error => showError(localizeError(error)));
    }, 150);
  });
  await appWindow.listen('sync-conflict', ({payload}) => {
    if (payload?.conversation_id === state.activeConversationId) composerStatus(t(payload.deleted ? 'history.conflict_deleted' : 'history.conflict_merged'));
  });
  await appWindow.listen('sync-status', ({payload}) => {
    document.body.dataset.sync = payload?.error ? 'error' : 'ok';
    $('#account-button').title = payload?.error ? `${state.config.firebase_email} ? ${t('history.sync_error')}` : state.config.firebase_email;
  });
  await appWindow.listen('sync-progress', ({payload}) => {
    const label = $('#boot-splash span');
    if (label && payload?.total) label.textContent = t('history.downloading').replace('{done}', payload.done).replace('{total}', payload.total);
  });
  await appWindow.listen('history-migration-required', () => showError(t('errors.history_migration_required')));
  const wake = () => { if (state.config.firebase_auth_set && document.visibilityState === 'visible') invoke('sync_now').catch(() => {}); };
  window.addEventListener('focus', wake);
  document.addEventListener('visibilitychange', wake);
}

async function migrateHistory() {
  const button = $('#migrate-history');
  button.disabled = true;
  $('#restore-error-text').textContent = t('history.migrating');
  try {
    await invoke('migrate_history_v3');
    await restoreSession();
  } catch (e) {
    $('#restore-error-text').textContent = localizeError(e);
  } finally { button.disabled = false; }
}

init().catch(e => { showView('onboarding'); console.error('UI initialization failed'); }).finally(() => { $('#boot-splash').hidden = true; });

function updateAccount() {
  const email = state.config.firebase_email || t('ui.account');
  const name = email.split('@')[0];
  $('.account-name').textContent = name;
  $('#account-email').textContent = email;
  $('#account-button .avatar').textContent = name.slice(0, 2).toUpperCase();
  $('#account-button').title = email;
}
function setupAppMenus() {
  let editTarget = null;
  document.addEventListener('focusin', e => {
    if (e.target.matches('input, textarea, [contenteditable="true"]')) editTarget = e.target;
  });
  const triggers = [...document.querySelectorAll('[data-app-menu]')];
  const close = () => {
    for (const trigger of triggers) {
      trigger.setAttribute('aria-expanded', 'false');
      $(`#${trigger.getAttribute('aria-controls')}`).hidden = true;
    }
  };
  const edit = command => {
    if (!editTarget?.isConnected || !editTarget.getClientRects().length) return;
    editTarget.focus();
    if (command === 'selectAll' && typeof editTarget.select === 'function') editTarget.select();
    else document.execCommand(command);
  };
  const actions = {
    file: [
      ['sidebar.new_chat', 'Ctrl+N', () => $('#btn-new-chat').click()],
      ['sidebar.new_project', '', () => $('#btn-new-project').click()],
      ['titlebar.settings', 'Ctrl+,', openSettings],
    ],
    edit: [
      ['menu.undo', 'Ctrl+Z', () => edit('undo')],
      ['menu.redo', 'Ctrl+Y', () => edit('redo')],
      ['menu.select_all', 'Ctrl+A', () => edit('selectAll')],
    ],
    view: [
      ['menu.toggle_sidebar', 'Ctrl+B', () => $('#sidebar-collapse').click()],
      ['menu.focus_composer', '', () => $('#composer-input').focus()],
    ],
    help: [['help.shortcuts', '', () => $('#help-dialog').showModal()]],
  };
  function open(trigger, last = false) {
    closeTreeMenu();
    hideProjectPreview();
    close();
    closeChoiceMenus();
    const panel = $(`#${trigger.getAttribute('aria-controls')}`);
    panel.hidden = false;
    trigger.setAttribute('aria-expanded', 'true');
    for (const item of panel.querySelectorAll('button')) {
      item.disabled = trigger.dataset.appMenu === 'help' ? false : trigger.dataset.appMenu === 'edit'
        ? !editTarget?.isConnected || !editTarget.getClientRects().length || editTarget.disabled || editTarget.readOnly
        : !$('#view-onboarding').hidden || state.preparing || (item.dataset.chatOnly === 'true' && $('#view-chat').hidden);
    }
    const items = panel.querySelectorAll('button:not(:disabled)');
    (last ? items[items.length - 1] : items[0])?.focus();
  }
  for (const trigger of triggers) {
    const panel = $(`#${trigger.getAttribute('aria-controls')}`);
    for (const [key, shortcut, action] of actions[trigger.dataset.appMenu]) {
      const button = document.createElement('button');
      button.className = 'app-menu__item';
      if (key === 'menu.focus_composer') button.dataset.chatOnly = 'true';
      button.setAttribute('role', 'menuitem');
      button.setAttribute('aria-label', t(key));
      const label = document.createElement('span');
      label.textContent = t(key);
      button.appendChild(label);
      if (shortcut) {
        button.setAttribute('aria-keyshortcuts', shortcut.replace('Ctrl', 'Control'));
        const kbd = document.createElement('kbd');
        kbd.textContent = shortcut;
        button.appendChild(kbd);
      }
      button.onclick = () => { close(); trigger.focus(); action(); };
      panel.appendChild(button);
    }
    trigger.onclick = () => { if (panel.hidden) open(trigger); else close(); };
    trigger.onkeydown = e => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); open(trigger, e.key === 'ArrowUp'); }
    };
    panel.onkeydown = e => {
      const items = [...panel.querySelectorAll('button:not(:disabled)')];
      const index = items.indexOf(document.activeElement);
      if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
        e.preventDefault();
        const next = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : (index + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
        items[next]?.focus();
      }
      if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
        e.preventDefault();
        open(triggers[(triggers.indexOf(trigger) + (e.key === 'ArrowRight' ? 1 : -1) + triggers.length) % triggers.length]);
      }
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); trigger.focus(); }
      if (e.key === 'Tab') close();
    };
  }
  document.addEventListener('click', e => { if (!e.target.closest('.app-menu')) close(); });
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape') close();
    if ($('#project-dialog').open) return;
    if ((!e.ctrlKey && !e.metaKey) || e.altKey || e.shiftKey || !$('#settings-overlay').hidden || $('#help-dialog').open || !$('#view-onboarding').hidden) return;
    const command = { n: () => $('#btn-new-chat').click(), b: () => $('#sidebar-collapse').click(), ',': openSettings }[e.key.toLowerCase()];
    if (command) { e.preventDefault(); close(); command(); }
  });
}

function setupSidebarResize(compact) {
  const sidebar = $('#sidebar'), handle = $('#sidebar-resize'), workspace = $('.workspace');
  const panel = $('#browser-panel'), main = $('.main'), key = 'aurachat.sidebarWidth';
  const min = parseFloat(getComputedStyle(sidebar).getPropertyValue('--sidebar-min-width'));
  let preferred = min, drag = null;
  try {
    const saved = Number(localStorage.getItem(key));
    if (Number.isFinite(saved) && saved >= min) preferred = saved;
  } catch (error) {console.warn('Sidebar width could not be read:', error);}
  function maximum() {
    const occupied = getComputedStyle(main).display === 'none' ? 0 : panel.offsetWidth;
    return Math.max(min, Math.min(480, sidebar.offsetWidth + workspace.clientWidth - occupied - BROWSER_WIDTH.keep));
  }
  function apply(width = preferred) {
    const max = maximum(), next = Math.round(Math.max(min, Math.min(width, max)));
    sidebar.style.setProperty('--sidebar-width', `${next}px`);
    handle.setAttribute('aria-valuemin', min);handle.setAttribute('aria-valuemax', max);handle.setAttribute('aria-valuenow', next);
    return next;
  }
  function save(width) {
    preferred = width;
    try {localStorage.setItem(key, String(width));} catch (error) {console.warn('Sidebar width could not be saved:', error);}
  }
  handle.addEventListener('pointerdown', event => {
    if (event.button !== 0 || !event.isPrimary || drag) return;
    event.preventDefault();handle.focus({preventScroll:true});handle.setPointerCapture(event.pointerId);
    drag = {id:event.pointerId, x:event.clientX, width:sidebar.offsetWidth};
    handle.classList.add('is-resizing');
  });
  handle.addEventListener('pointermove', event => {
    if (drag?.id === event.pointerId) apply(drag.width + event.clientX - drag.x);
  });
  handle.addEventListener('pointerup', event => {
    if (drag?.id !== event.pointerId) return;
    const next = apply(drag.width + event.clientX - drag.x);
    if (next !== drag.width) save(next);
    handle.releasePointerCapture(event.pointerId);
  });
  handle.addEventListener('lostpointercapture', event => {
    if (drag?.id !== event.pointerId) return;
    drag = null;handle.classList.remove('is-resizing');apply();
  });
  handle.addEventListener('keydown', event => {
    const step = event.shiftKey ? 80 : 24;
    const next = {ArrowLeft:sidebar.offsetWidth - step, ArrowRight:sidebar.offsetWidth + step, Home:min, End:maximum()}[event.key];
    if (next === undefined) return;
    event.preventDefault();save(apply(next));
  });
  // Keep the preferred width when the window or the opposite panel temporarily limits it.
  const refresh = () => {if (!compact.matches && !drag) apply();};
  const observer = new ResizeObserver(refresh);
  observer.observe(workspace);observer.observe(panel);
  compact.addEventListener('change', refresh);refresh();
}

function closeAccountMenu() {
  $('#account-menu').hidden = true;
  $('#account-button').setAttribute('aria-expanded', 'false');
}

function setupShell() {
  window.addEventListener('resize',closeChoiceMenus);
  const compact = matchMedia('(max-width:850px)');
  setupSidebarResize(compact);
  const shade = document.createElement('button');shade.className = 'sidebar-shade';shade.type = 'button';
  shade.tabIndex = -1;shade.setAttribute('aria-label',t('ui.collapse'));$('.sidebar').after(shade);
  const setSidebar = collapsed => {
    closeTreeMenu();
    hideProjectPreview();
    closeAccountMenu();
    $('.content').classList.toggle('sidebar-collapsed',collapsed);
    $('.main').inert = compact.matches && !collapsed;
    renderActivity();
    const button = $('#sidebar-collapse');
    button.setAttribute('aria-expanded', String(!collapsed));
    button.setAttribute('aria-label', t(collapsed ? 'ui.sidebar' : 'ui.collapse'));
    button.title = button.getAttribute('aria-label');
  };
  $('#sidebar-collapse').onclick = () => setSidebar(!$('.content').classList.contains('sidebar-collapsed'));
  shade.onclick = () => {setSidebar(true);$('#sidebar-collapse').focus();};
  compact.addEventListener('change', () => setSidebar(compact.matches));
  setSidebar(compact.matches);
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && compact.matches && $('#account-menu').hidden && $('#settings-overlay').hidden && !$('.content').classList.contains('sidebar-collapsed')) {
      setSidebar(true);$('#sidebar-collapse').focus();
    }
  });
  $('.sidebar').addEventListener('click', event => {
    if (compact.matches && event.target.closest('.tree-conv__title,.sidebar__btn,#btn-new-chat,.sa-agent,#sa-all,#at-all,#at-new,.at-nav')) setSidebar(true); // v3:ui-a
  });
  $('#nav-back').onclick = () => navigateHistory(-1);
  $('#nav-forward').onclick = () => navigateHistory(1);
  setupAppMenus();
  $('#account-button').onclick = () => {
    const menu = $('#account-menu'); menu.hidden = !menu.hidden;
    $('#account-button').setAttribute('aria-expanded', String(!menu.hidden));
  };
  document.querySelectorAll('[data-settings-tab]').forEach(b => b.onclick = () => {
    if ($('#settings-overlay').hidden) openSettings();
    selectSettingsTab(b.dataset.settingsTab);
  });
  document.addEventListener('click', e => {
    if (!e.target.closest('.model-select, .composer__project, .permission-control')) closeChoiceMenus();
    // composedPath still includes the popover when the clicked control was re-rendered while handling the click.
    if (!e.composedPath().includes($('#context-info'))) closeUsagePanel(false);
    if (!e.target.closest('.sidebar__footer')) closeAccountMenu();
  });
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      if (!$('#settings-overlay').hidden) closeSettings();
      closeUsagePanel(!!document.activeElement?.closest('.context-info'));
      closeChoiceMenus();
      if (!$('#account-menu').hidden) {
        closeAccountMenu();
        $('#account-button').focus();
      }
    }
    if (e.key === 'Tab' && !$('#settings-overlay').hidden) {
      const items = [...$('.modal').querySelectorAll('button,input,select,textarea,a[href]')].filter(el => el.getClientRects().length && !el.disabled);
      const first = items[0], last = items[items.length-1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
    }
  });
}
