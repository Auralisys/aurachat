// The side panel owns browser tabs and the existing conversation tools.
// Native pages stay alive when hidden, but never paint over a dialog or menu.
const browserPage = {open:false, expanded:false, tabs:[], active:null, frame:0, owner:null};
const BROWSER_WIDTH = {min:360, keep:420, key:'aurachat.browserWidth'};
const BROWSER_FLOATING = '.overlay:not([hidden]), .tree-menu:not([hidden]), .project-preview:not([hidden]), .model-menu:not([hidden]), .app-menu__panel:not([hidden]), .account-menu:not([hidden]), .boot-splash:not([hidden]), .snackbar:not([hidden]), .browser-suggestions:not([hidden]), .browser-menu:not([hidden]), .context-info[open] > div';
let browserQueue = Promise.resolve();

function browserIsOpen() { return browserPage.open; }
function activePanelTab() { return browserPage.tabs.find(tab => tab.id === browserPage.active); }
function panelHasTab(tab) { return browserPage.tabs.includes(tab); }
function panelShows(section) { return browserPage.open && activePanelTab()?.section === section; }

function browserIcon(name) {
  return lucide.icons[name] ? lucide.createElement(lucide.icons[name], {class:'ui-icon', 'aria-hidden':'true'}) : icon('more');
}

function queueBrowser(work) {
  const run = browserQueue.then(work);
  browserQueue = run.catch(() => {}); // The caller handles the error; the queue must remain usable.
  return run;
}

function setBrowserStatus(text = '', tab = activePanelTab()) {
  if (tab === activePanelTab()) showSnackbar(text, 'browser');
}

function browserError(error, tab) {
  console.error('Browser operation failed:', error);
  setBrowserStatus(localizeError(error), tab);
}

function browserCovered(panel) {
  if ($('#view-chat').hidden || $('.main').inert || document.querySelector('dialog[open]')) return true;
  const area = panel.getBoundingClientRect();
  return [...document.querySelectorAll(BROWSER_FLOATING)].some(element => {
    const box = element.getBoundingClientRect();
    return box.width && box.height && box.left < area.right && box.right > area.left && box.top < area.bottom && box.bottom > area.top;
  });
}

function browserBounds() {
  const box = $('#browser-view').getBoundingClientRect();
  return {x:Math.max(0, Math.round(box.left)), y:Math.max(0, Math.round(box.top)),
    width:Math.max(1, Math.round(box.width)), height:Math.max(1, Math.round(box.height))};
}

// Serialize native operations and read the active tab at execution time, not when queued.
function syncBrowser() {
  if (browserPage.frame) return;
  browserPage.frame = requestAnimationFrame(() => {
    browserPage.frame = 0;
    queueBrowser(async () => {
      const active = activePanelTab(), view = $('#browser-view');
      const bounds = browserBounds();
      const visible = browserPage.open && !view.hidden && view.clientWidth > 1 && view.clientHeight > 1 && !browserCovered($('#browser-panel'));
      // Hide first, so switching tabs cannot briefly expose two native pages.
      const pages = browserPage.tabs.filter(tab => tab.page).sort((a, b) => Number(a === active) - Number(b === active));
      for (const tab of pages) {
        const shown = visible && tab === active;
        const frame = browserFrame(tab, bounds);
        // Only the page on screen is zoomed: a hidden panel measures 1 px, which would zoom a device frame to the minimum.
        if (shown && (tab.appliedZoom ?? 1) !== frame.zoom) {
          tab.appliedZoom = frame.zoom;
          try {await invoke('browser_zoom', {tab_id:tab.id, factor:frame.zoom});} catch (error) {browserError(error, tab);}
        }
        const holes = shown && browserAnnotate?.tab === tab ? annotateHoles(frame.bounds) : [];
        const key = shown ? JSON.stringify([frame.bounds, holes]) : 'hidden';
        if (tab.shown === key) continue;
        try {
          await invoke('browser_bounds', {tab_id:tab.id, bounds:frame.bounds, visible:shown, ...(shown && (tab.clipped || holes.length) ? {holes} : {})});
          if (shown) tab.clipped = holes.length > 0;
          tab.shown = key;
        } catch (error) {
          tab.shown = null;
          if (browserAnnotate?.tab === tab) closeBrowserAnnotate();
          browserError(error, tab);
        }
      }
    }).catch(error => browserError(error, activePanelTab()));
  });
}

function panelTabTitle(tab) {
  if (tab.terminal) return t('terminal.title');
  if (tab.section === 'git') return `${t('git.changes')}${gitProject() ? ` · ${gitProject().name}` : ''}`;
  if (isGrillPanelSection(tab.section)) return grillPanelFullTitle(tab); // v3:grill
  if (tab.section) return t(`activity.${tab.section}`);
  if (tab.title) return tab.title;
  if (tab.url) {
    try {return new URL(tab.url).hostname;} catch (_) {return tab.url;}
  }
  return t('panel.new_tab');
}

// ===== Tab order =====
// Tabs are dragged along the strip like a browser's own: no handle, no drop target, just the tab
// following the pointer while the others slide out of its way.
let tabDrag = null;

// Puts the strip in the order of the tab list, moving only the tabs that are out of place, and
// slides the rest from where they were so a reorder reads as movement instead of a jump.
function orderPanelTabs(animate) {
  const list = $('#panel-tabs');
  const nodes = new Map([...list.children].map(node => [node.dataset.tabId, node]));
  const before = animate ? new Map([...nodes].map(([id, node]) => [id, node.getBoundingClientRect().left])) : null;
  let index = 0;
  for (const tab of browserPage.tabs) {
    const node = nodes.get(tab.id);
    if (!node) continue;
    if (list.children[index] !== node) list.insertBefore(node, list.children[index] || null);
    index += 1;
  }
  if (!before) return;
  for (const [id, node] of nodes) {
    if (node === tabDrag?.node) continue;
    const delta = before.get(id) - node.getBoundingClientRect().left;
    if (!delta) continue;
    node.style.transition = 'none';
    node.style.transform = `translateX(${delta}px)`;
    requestAnimationFrame(() => {node.style.transition = '';node.style.transform = '';});
  }
}

function movePanelTab(from, to) {
  if (to < 0 || to >= browserPage.tabs.length || to === from) return false;
  browserPage.tabs.splice(to, 0, browserPage.tabs.splice(from, 1)[0]);
  orderPanelTabs(true);
  return true;
}

function dragPanelTab(event) {
  if (!tabDrag || event.pointerId !== tabDrag.pointer) return;
  if (!tabDrag.moved) {
    if (Math.abs(event.clientX - tabDrag.startX) < 4) return;
    tabDrag.moved = true;
    tabDrag.node.classList.add('is-dragging');
    // The strip takes the capture only once a drag is real: held from the first press, it would
    // swallow the click that selects a tab. It stays on the strip because a tab that moves in the
    // list would lose it the moment it does.
    $('#panel-tabs').setPointerCapture(tabDrag.pointer);
    if (tabDrag.tab.id !== browserPage.active) selectPanelTab(tabDrag.tab);
  }
  const list = $('#panel-tabs'), node = tabDrag.node;
  // Where the tab's own left edge would be: the strip itself is not a fence, because it scrolls
  // and the slots can reach past both of its edges.
  const left = event.clientX - tabDrag.grab;
  const nodes = [...list.children], index = nodes.indexOf(node);
  // Slots are read from the layout, not from the boxes on screen: the tabs sliding out of the way
  // are mid-animation, and their drawn position is not where they belong.
  const base = node.getBoundingClientRect().left - tabDrag.offset - node.offsetLeft;
  const slot = other => base + other.offsetLeft + other.offsetWidth / 2;
  const previous = nodes[index - 1], next = nodes[index + 1];
  if (previous && left < slot(previous)) movePanelTab(index, index - 1);
  else if (next && left + node.offsetWidth > slot(next)) movePanelTab(index, index + 1);
  tabDrag.offset = left - (base + node.offsetLeft);
  node.style.transform = `translateX(${tabDrag.offset}px)`;
}

function endPanelTabDrag(event) {
  if (!tabDrag || (event && event.pointerId !== tabDrag.pointer)) return;
  const {node, moved} = tabDrag;
  tabDrag = null;
  node.style.transition = '';
  // The class goes first and the offset after, so the tab settles into its slot instead of jumping.
  node.classList.remove('is-dragging');
  void node.offsetWidth;
  node.style.transform = '';
  // The click that ends a drag would select a tab the user only meant to move. It arrives before
  // this timer, which clears the mark so the next real click on that tab is not swallowed too.
  if (!moved) return;
  node.dataset.dragged = '1';
  setTimeout(() => delete node.dataset.dragged);
}

function watchPanelTabDrag() {
  const list = $('#panel-tabs');
  list.addEventListener('pointerdown', event => {
    const node = event.target.closest('.panel-tab');
    if (event.button !== 0 || !node || event.target.closest('.panel-tab__close')) return;
    const tab = browserPage.tabs.find(item => item.id === node.dataset.tabId);
    if (!tab || browserPage.tabs.length < 2) return;
    tabDrag = {tab, node, pointer:event.pointerId, grab:event.clientX - node.getBoundingClientRect().left, startX:event.clientX, offset:0, moved:false};
  });
  list.addEventListener('pointermove', dragPanelTab);
  list.addEventListener('pointerup', endPanelTabDrag);
  list.addEventListener('pointercancel', endPanelTabDrag);
}

function renderPanelTabs() {
  const list = $('#panel-tabs');
  for (const node of [...list.children]) if (!browserPage.tabs.some(tab => tab.id === node.dataset.tabId)) node.remove();
  for (const tab of browserPage.tabs) {
    let node = [...list.children].find(node => node.dataset.tabId === tab.id);
    if (!node) {
      node = document.createElement('div');node.className = 'panel-tab';node.dataset.tabId = tab.id;
      const select = document.createElement('button');select.type = 'button';select.className = 'panel-tab__select';
      select.id = `panel-tab-${tab.id}`;select.setAttribute('role', 'tab');select.setAttribute('aria-controls', 'panel-content');
      select.onclick = () => {
        if (node.dataset.dragged) {delete node.dataset.dragged;return;}
        selectPanelTab(tab);
      };
      select.onkeydown = event => {
        const index = browserPage.tabs.indexOf(tab), count = browserPage.tabs.length;
        const next = {ArrowLeft:(index - 1 + count) % count, ArrowRight:(index + 1) % count, Home:0, End:count - 1}[event.key];
        if (next !== undefined) {event.preventDefault();selectPanelTab(browserPage.tabs[next], {focus:true});}
        if (event.key === 'Delete') {event.preventDefault();closePanelTab(tab);}
      };
      const glyph = document.createElement('span');glyph.className = 'panel-tab__icon';glyph.setAttribute('aria-hidden', 'true');
      const label = document.createElement('span');label.className = 'panel-tab__label';
      select.append(glyph, label);
      const close = activityButton(t('panel.close_tab'), 'close', () => closePanelTab(tab));
      close.classList.add('panel-tab__close');
      node.append(select, close);list.append(node);
      node.onauxclick = event => {if (event.button === 1) {event.preventDefault();closePanelTab(tab);}};
    }
    const selected = tab.id === browserPage.active, title = panelTabTitle(tab);
    node.classList.toggle('is-active', selected);
    const select = node.querySelector('[role=tab]');
    select.setAttribute('aria-selected', String(selected));select.tabIndex = selected ? 0 : -1;select.title = title;
    node.querySelector('.panel-tab__label').textContent = title;
    const grill = isGrillPanelSection(tab.section); // v3:grill
    node.classList.toggle('is-grill', grill);
    node.classList.toggle('is-fit', tab.section === 'plan'); // v3:grill: the plan tab fits its label, as in the prototype
    if (grill) node.querySelector('.panel-tab__label').textContent = grillPanelLabel(tab);
    const glyphName = tab.terminal ? 'terminal' : tab.file ? tab.file.icon : tab.section === 'git' ? 'git' : {outputs:'file',sources:'sources',agents:'agents',shells:'terminal',plan:'plan'}[tab.section] || 'globe';
    const glyph = node.querySelector('.panel-tab__icon');
    if (grill) grillPanelTabGlyph(glyph, tab); // v3:grill
    else if (glyph.dataset.icon !== glyphName) {glyph.dataset.icon = glyphName;glyph.replaceChildren(tab.file ? fileIcon(tab.file.path) : icon(glyphName));}
    glyph.classList.toggle('is-loading', !!tab.loading);
    const close = node.querySelector('.panel-tab__close');
    close.setAttribute('aria-label', `${t('panel.close_tab')}: ${title}`);
    close.disabled = !!(tab.busy || tab.closing);
  }
  if (browserPage.active) $('#panel-content').setAttribute('aria-labelledby', `panel-tab-${browserPage.active}`);
  orderPanelTabs();
}

// ===== The pointer the model draws in a page =====
// The page draws the pointer; this window owns the words beside it, because only it knows the
// user's language and what the turn is doing. Shared tabs only: the rest are the user's alone.
function agentCursorState() {
  const run = state.runs.get(state.activeConversationId);
  if (!run?.pending) return {state:'idle', label:''};
  const latest = (run.stream?.activity || []).at(-1);
  if (latest?.kind === 'approval' && latest.status === 'pending') return {state:'acting', label:t('progress.waiting')};
  if (latest?.kind === 'tool' && latest.status === 'running') return {state:'acting', label:progressLabel(latest)};
  if (latest?.kind === 'reasoning') return {state:'thinking', label:t('progress.thinking')};
  return {state:'thinking', label:t(run.stream?.content ? 'progress.writing' : 'progress.thinking')};
}

function syncBrowserCursor() {
  const next = agentCursorState(), key = `${next.state}|${next.label}`;
  for (const tab of browserPage.tabs) {
    if (!tab.page || tab.file || tab.oauth) continue;
    const wanted = tab.shared ? key : 'idle|';
    // A page that never had the pointer has nothing to put away.
    if (tab.cursorKey === wanted || (tab.cursorKey === undefined && wanted === 'idle|')) {tab.cursorKey = wanted;continue;}
    tab.cursorKey = wanted;
    const cut = wanted.indexOf('|');
    invoke('browser_cursor', {tab_id:tab.id, state:wanted.slice(0, cut), label:wanted.slice(cut + 1)}).catch(() => {});
  }
}

function renderBrowser() {
  const panel = $('#browser-panel'), toggle = $('#panel-toggle'), tab = activePanelTab();
  const open = browserPage.open && !$('#view-chat').hidden;
  panel.hidden = !open;panel.inert = $('.main').inert;
  document.querySelector('.workspace').classList.toggle('has-browser', open);
  document.querySelector('.workspace').classList.toggle('panel-expanded', open && browserPage.expanded);
  toggle.setAttribute('aria-expanded', String(open));toggle.classList.toggle('is-active', open);
  const expand = $('#panel-expand'), expandLabel = t(browserPage.expanded ? 'panel.restore' : 'panel.expand');
  expand.title = expandLabel;expand.setAttribute('aria-label', expandLabel);
  expand.setAttribute('aria-pressed', String(browserPage.expanded));
  expand.replaceChildren(icon(browserPage.expanded ? 'restore' : 'expand'));
  renderPanelTabs();
  const browser = tab && !tab.section && !tab.terminal;
  renderTerminalPanel(tab);
  $('#browser-bar').hidden = !browser || (tab.file && !tab.file.html);$('#browser-view').hidden = !browser;
  $('#activity-panel').hidden = !tab?.section;
  const reload = $('#browser-reload');
  reload.replaceChildren(browserIcon(tab?.loading ? 'X' : 'RotateCw'));
  const reloadLabel = t(tab?.loading ? 'browser.stop' : 'browser.reload');
  reload.title = reloadLabel;reload.setAttribute('aria-label', reloadLabel);
  ['#browser-back', '#browser-forward', '#browser-reload', '#browser-external'].forEach(id => {$(id).disabled = !browser || !tab.page;});
  const capture = $('#browser-capture');
  capture.hidden = !!tab?.file || !!(tab?.page && !tab.capture);
  capture.disabled = !browser || !tab.page || tab.busy || tab.loading || tab.oauth;
  capture.setAttribute('aria-pressed', String(!!browserAnnotate && browserAnnotate.tab === tab));
  const share = $('#browser-share');
  share.hidden = !(browser && tab.page && !tab.file && !tab.oauth);
  share.classList.toggle('is-shared', !!tab?.shared);
  $('#browser-share-label').textContent = t(tab?.shared ? 'browser.shared' : 'browser.share');
  share.title = t(tab?.shared ? 'browser.shared_tip' : 'browser.share_tip');
  panel.setAttribute('aria-busy', String(!!(browser && tab.loading)));
  $('#browser-progress').hidden = !browser || !tab.loading;
  $('#file-previews').hidden = !tab?.file;
  for (const view of $('#file-previews').children) {
    view.hidden = view !== tab?.file?.view;
    if (view.hidden || !open) for (const video of view.querySelectorAll('.video-player')) video.pause();
  }
  if (tab?.file) reload.disabled = !!tab.busy || !!tab.loading;
  $('#browser-empty').hidden = !browser || tab.file || tab.page || tab.opening;
  if (!$('#browser-empty').hidden) renderNewTab();
  const address = $('#browser-address');
  address.readOnly = !!(tab?.oauth || tab?.file);
  const value = tab?.address ?? tab?.url ?? '';
  if (address.value !== value) address.value = value;
  address.title = tab?.title || tab?.url || '';
  if (address.readOnly || $('#browser-bar').hidden || document.activeElement !== address) closeSuggestions();
  const git = $('#panel-open-git');
  git.disabled = !gitProject()?.source_folders?.length;
  $('#panel-git-note').hidden = !git.disabled;
  if (browserFind.tab && (browserFind.tab !== tab || browserFind.url !== tab?.url || !browser)) closeBrowserFind();
  syncBrowserAnnotate();
  renderBrowserMenu();
  syncBrowser();
}

// ===== New tab page =====
// History stays on this device, scoped to the signed-in account.
const BROWSER_HISTORY = {limit:60, page:5};
const newTabView = {page:0, signature:''};

function browserHistoryKey() { return `aurachat.browserHistory:${browserPage.owner || 'local'}`; }

function browserHistory() {
  try {
    const list = JSON.parse(localStorage.getItem(browserHistoryKey()) || '[]');
    return Array.isArray(list) ? list.filter(entry => typeof entry?.url === 'string' && /^https?:/i.test(entry.url)) : [];
  } catch (_) {return [];}
}

function saveBrowserHistory(list) {
  try {localStorage.setItem(browserHistoryKey(), JSON.stringify(list.slice(0, BROWSER_HISTORY.limit)));}
  catch (error) {console.warn('Browser history could not be saved:', error);}
}

function recordBrowserVisit(tab) {
  if (tab.oauth) return;
  if (!/^https?:/i.test(tab.url || '')) return;
  const list = browserHistory(), index = list.findIndex(entry => entry.url === tab.url);
  const entry = index >= 0 ? list.splice(index, 1)[0] : {url:tab.url, title:'', visits:0};
  if (tab.recordedUrl !== tab.url) entry.visits = (Number(entry.visits) || 0) + 1;
  entry.title = tab.title || entry.title || '';entry.last = Date.now();
  tab.recordedUrl = tab.url;
  saveBrowserHistory([entry, ...list]);
}

function pageHost(url) {
  try {return new URL(url).hostname.replace(/^www\./, '');} catch (_) {return url;}
}

// Only visited hosts are asked for a favicon; unvisited chat links get a monogram.
function pageIcon(url, visited) {
  const box = activityText('span', '', 'newtab-favicon');box.setAttribute('aria-hidden', 'true');
  const host = pageHost(url);
  box.append(activityText('span', (host[0] || '?').toUpperCase(), 'newtab-favicon__letter'));
  if (!visited) return box;
  let origin;
  try {origin = new URL(url).origin;} catch (_) {return box;}
  // The monogram stays until the favicon really loads, so slow or missing icons never leave an empty box.
  const img = new Image();img.alt = '';img.decoding = 'async';img.referrerPolicy = 'no-referrer';
  img.onload = () => {if (img.naturalWidth) box.replaceChildren(img);};
  img.src = `${origin}/favicon.ico`;
  return box;
}

function relativeTime(time) {
  const seconds = Math.round((time - Date.now()) / 1000);
  const format = new Intl.RelativeTimeFormat(document.documentElement.lang || undefined, {numeric:'auto'});
  for (const [unit, size] of [['day', 86400], ['hour', 3600], ['minute', 60]]) {
    if (Math.abs(seconds) >= size) return format.format(Math.round(seconds / size), unit);
  }
  return format.format(0, 'minute');
}

function panelToolInfo(section, items) {
  if (section === 'git') {
    const data = gitView.data;
    if (!gitProject()?.source_folders?.length) return '';
    if (!data) return gitView.loading ? t('git.loading') : '';
    return data.added || data.removed || data.files?.length ? gitStats(data) : t('panel.no_changes');
  }
  const list = items[section];
  if (!list.length) return t('panel.none_yet');
  if (section === 'plan') return t('panel.plan_done').replace('{done}', planDoneCount(list)).replace('{total}', list.length);
  if (['agents','shells'].includes(section)) {
    const active = list.filter(item => ['running','waiting'].includes(item.status)).length;
    return active ? t('panel.running').replace('{count}', String(active)) : t('panel.all_done');
  }
  return countLabel(section === 'outputs' ? 'panel.files' : 'panel.sources', list.length);
}

function renderNewTab() {
  renderGrillNewTab(); // v3:grill
  const items = activityItems();
  for (const info of document.querySelectorAll('[data-panel-info]')) {
    const value = panelToolInfo(info.dataset.panelInfo, items);
    const key = typeof value === 'string' ? value : value.textContent;
    if (info.dataset.value === key) continue;
    info.dataset.value = key;info.replaceChildren(value);
  }
  const history = browserHistory();
  const links = items.sources.filter(item => item.kind !== 'image' && /^https?:/.test(safeActivityURL(item.url) || ''));
  const visited = new Set(history.map(entry => pageHost(entry.url)));
  const suggested = [];
  for (const entry of [...links.map(item => ({url:item.url, title:item.title})), ...[...history].sort((a, b) => (b.visits || 0) - (a.visits || 0))]) {
    if (suggested.length < 4 && !suggested.some(item => item.url === entry.url)) suggested.push(entry);
  }
  const pages = Math.max(1, Math.ceil(history.length / BROWSER_HISTORY.page));
  newTabView.page = Math.min(newTabView.page, pages - 1);
  const recent = history.slice(newTabView.page * BROWSER_HISTORY.page, (newTabView.page + 1) * BROWSER_HISTORY.page);
  const signature = JSON.stringify([document.documentElement.lang, Math.floor(Date.now() / 60000), newTabView.page, suggested, recent, history.length]);
  if (signature === newTabView.signature) return;
  newTabView.signature = signature;
  $('#panel-suggested').hidden = !suggested.length;
  $('#panel-suggested-list').replaceChildren(...suggested.map(entry => {
    const tile = activityText('button', '', 'newtab-tile');tile.type = 'button';tile.title = entry.url;
    tile.onclick = () => openBrowser(entry.url);
    const text = activityText('span', '', 'newtab-tile__text');
    text.append(activityText('span', entry.title || pageHost(entry.url), 'newtab-tile__title'), activityText('span', pageHost(entry.url), 'newtab-tile__host'));
    tile.append(pageIcon(entry.url, visited.has(pageHost(entry.url))), text);
    return tile;
  }));
  $('#panel-recent-list').replaceChildren(...recent.map(entry => {
    const item = document.createElement('li');
    const row = activityText('button', '', 'newtab-recent__row');row.type = 'button';row.title = entry.url;
    row.onclick = () => openBrowser(entry.url);
    const text = activityText('span', '', 'newtab-recent__text');
    text.append(activityText('span', entry.title || pageHost(entry.url), 'newtab-recent__title'), activityText('span', pageHost(entry.url), 'newtab-recent__host'));
    const time = activityText('time', relativeTime(entry.last || Date.now()), 'newtab-recent__time');
    time.dateTime = new Date(entry.last || Date.now()).toISOString();
    row.append(pageIcon(entry.url, true), text, time);item.append(row);
    return item;
  }));
  $('#panel-recent-empty').hidden = !!history.length;
  $('#panel-recent-clear').hidden = !history.length;
  $('#panel-recent-newer').hidden = $('#panel-recent-older').hidden = pages < 2;
  $('#panel-recent-newer').disabled = newTabView.page === 0;
  $('#panel-recent-older').disabled = newTabView.page >= pages - 1;
}

function pageRecent(step) {
  newTabView.page = Math.max(0, newTabView.page + step);renderNewTab();
}

function setupNewTab() {
  $('#panel-open-terminal').onclick = event => {if (event.isTrusted) openTerminalTab();};
  for (const tool of document.querySelectorAll('[data-panel-tool]')) tool.onclick = () => openActivity(tool.dataset.panelTool);
  $('#panel-recent-newer').replaceChildren(browserIcon('ChevronUp'));
  $('#panel-recent-older').replaceChildren(browserIcon('ChevronDown'));
  $('#panel-recent-clear').replaceChildren(browserIcon('Trash2'));
  $('#panel-recent-newer').onclick = () => pageRecent(-1);
  $('#panel-recent-older').onclick = () => pageRecent(1);
  $('#panel-recent-clear').onclick = () => {
    clearBrowserHistory();
    newTabView.page = 0;renderNewTab();$('#browser-address').focus();
  };
  document.addEventListener('keydown', event => {
    if (!(event.ctrlKey || event.metaKey) || !event.shiftKey || event.altKey || event.repeat) return;
    // Synthetic and assistive input can arrive without a physical code.
    const letter = /^Key[A-Z]$/.test(event.code) ? event.code.slice(3) : event.key?.length === 1 ? event.key.toUpperCase() : '';
    const section = {G:'git', S:'shells', A:'agents', O:'outputs', F:'sources', P:'plan'}[letter];
    if (!section || $('#view-chat').hidden || !$('#settings-overlay').hidden || $('.main').inert || document.querySelector('dialog[open]')) return;
    if (section === 'git' && !gitProject()?.source_folders?.length) return;
    event.preventDefault();openActivity(section);
  });
}

function rememberPanelTab(tab) {
  if (!tab) return;
  if (tab.section) {
    Object.assign(tab, {selected:activity.selected, filter:activity.filter, scroll:$('#activity-panel-content').scrollTop});
  } else if (!tab.terminal) tab.address = $('#browser-address').value;
}

function selectPanelTab(tab, {focus = false} = {}) {
  if (!panelHasTab(tab)) return;
  const previous = activePanelTab(), wasOpen = browserPage.open;
  rememberPanelTab(previous);
  browserPage.active = tab.id;browserPage.open = true;
  activity.section = tab.section || null;activity.selected = tab.selected || null;activity.filter = tab.filter || 'all';
  renderActivity();
  if (!wasOpen) setBrowserWidth(Number(localStorage.getItem(BROWSER_WIDTH.key)) || document.querySelector('.workspace').clientWidth * 0.46, false);
  if (previous !== tab) {
    hideSnackbar('browser');
    $('#activity-panel-content').scrollTop = tab.scroll || 0;
    $('#browser-address').value = tab.address ?? tab.url;
    closeSuggestions();
  }
  if (focus) $(`#panel-tab-${tab.id}`).focus({preventScroll:true});
  else if (tab.terminal) tab.terminal.term.focus();
  $(`#panel-tab-${tab.id}`).parentElement.scrollIntoView({block:'nearest', inline:'nearest'});
}

function newPanelTab(section = null, id = crypto.randomUUID(), oauth = false, file = null) {
  const tab = {id, oauth, section, page:false, capture:false, url:'', address:'', title:'', loading:false, busy:false, opening:false, closing:false, stateVersion:0, shown:null, selected:null, filter:'all', scroll:0};
  if (file) Object.assign(tab, {file, title:pathName(file.path), address:file.url, url:file.url});
  browserPage.tabs.push(tab);
  selectPanelTab(tab);
  if (!section && !file) {$('#browser-address').focus();$('#browser-address').select();}
  return tab;
}

function openPanelSection(section, selected = null) {
  let tab = browserPage.tabs.find(tab => tab.section === section);
  if (!tab) {
    const blank = activePanelTab();
    if (blank && !blank.section && !blank.terminal && !blank.page && !blank.opening && !blank.address.trim()) {
      tab = blank;tab.section = section;
    } else tab = newPanelTab(section);
  }
  tab.auto = null; // v3:grill: a tab the user opens stays when the chat changes
  selectPanelTab(tab);
  if (tab.selected !== selected) tab.scroll = 0;
  tab.selected = selected;activity.selected = selected;
  if (section !== 'outputs') tab.filter = activity.filter = 'all';
  renderActivity();$('#activity-panel-content').scrollTop = tab.scroll;
  // List views are titled by their tab; a detail view has its own heading.
  if (selected) $('#activity-panel-title').focus();
  else $(`#panel-tab-${tab.id}`)?.focus({preventScroll:true});
}

async function closePanelTab(tab = activePanelTab()) {
  if (!panelHasTab(tab) || tab.busy || tab.closing) return;
  if (tab.file?.dirty && !confirm(t('preview.discard'))) return;
  if (tab.terminal && (!await confirmTerminalClose(tab.terminal) || !panelHasTab(tab) || tab.closing)) return;
  tab.closing = true;renderPanelTabs();
  if (tab.terminal) {
    try {await closeTerminal(tab.terminal);}
    catch (error) {tab.closing = false;composerStatus(localizeError(error));renderPanelTabs();return;}
  } else if (tab.file) disposeFilePreview(tab.file);
  else if (!tab.section) {
    try {await queueBrowser(() => invoke('browser_close', {tab_id:tab.id}));}
    catch (error) {
      tab.closing = false;tab.shown = null;
      browserError(error, tab);composerStatus(localizeError(error));renderBrowser();return;
    }
  }
  const index = browserPage.tabs.indexOf(tab), wasActive = tab.id === browserPage.active;
  if (index < 0) return;
  grillPanelRecordClosed(tab); // v3:grill
  browserPage.tabs.splice(index, 1);
  if (wasActive) {
    const next = browserPage.tabs[Math.min(index, browserPage.tabs.length - 1)];
    browserPage.active = null;
    if (next) selectPanelTab(next, {focus:true});
    else closeBrowser();
  }
  renderActivity();
}

function showBrowserPanel() {
  if (!browserPage.tabs.length) newPanelTab();
  else selectPanelTab(activePanelTab() || browserPage.tabs[0]);
  const saved = Number(localStorage.getItem(BROWSER_WIDTH.key));
  if (saved) setBrowserWidth(saved, false);
}

function closeBrowser() {
  rememberPanelTab(activePanelTab());
  browserPage.open = false;browserPage.expanded = false;
  grillPanelDeclined(); // v3:grill
  renderActivity();$('#panel-toggle').focus();
}

async function openBrowser(url, {focus = false, newTab = false} = {}) {
  let tab = activePanelTab();
  if (!tab?.oauth && typeof url === 'string' && /^(?:file:|[a-z]:[\\/]|[\\/])/i.test(url)) return openProjectFile(url);
  if (newTab || !tab || tab.section || tab.file || tab.terminal) tab = newPanelTab();
  else selectPanelTab(tab);
  if (!url) {
    if (focus) {$('#browser-address').focus();$('#browser-address').select();}
    return;
  }
  tab.address = url;tab.opening = true;tab.loading = true;setBrowserStatus('', tab);renderBrowser();
  await queueBrowser(async () => {
    if (!panelHasTab(tab)) return;
    try {
      const version = tab.stateVersion;
      const opened = await invoke('browser_open', {tab_id:tab.id, url, bounds:browserBounds()});
      tab.page = true;tab.capture = !!opened.capture;tab.shown = null;
      if (tab.stateVersion === version) tab.url = opened.url;
      if (tab.address === url) tab.address = tab.url;
    } catch (error) {
      tab.loading = false;browserError(error, tab);
      if (tab.oauth) {
        try {await invoke('browser_close', {tab_id:tab.id});}
        catch (cancelError) {browserError(cancelError, tab);}
      }
    }
    finally {tab.opening = false;}
  });
  if (panelHasTab(tab)) renderBrowser();
}

async function browserAction(action) {
  const tab = activePanelTab();
  if (!tab?.page) return;
  try {await queueBrowser(() => invoke('browser_action', {tab_id:tab.id, action}));}
  catch (error) {browserError(error, tab);}
}

async function openExternalBrowserPage() {
  const tab = activePanelTab();
  // OAuth restarts from its authorization URL; the 127.0.0.1 callback completes it from any browser.
  const url = tab?.oauth ? tab.authUrl : tab?.url;
  if (!url) return;
  try {
    await invoke('open_external_url', {url});
    if (tab.oauth) setBrowserStatus(t('mcp.external_note'), tab);
  } catch (error) {browserError(error, tab);}
}

function browserCaptureName(page) {
  let host = '';
  try {host = new URL(page.url).hostname.replace(/^www\./, '');} catch (_) {}
  const stamp = new Date().toISOString().slice(0, 19).replace(/[T:]/g, '-');
  return `${(host || 'page').replace(/[^\w.-]+/g, '-').slice(0, 60)}-${stamp}.png`;
}

async function captureBrowser() {
  const tab = activePanelTab();
  if (!tab?.page || tab.busy || tab.oauth) return;
  const conversationId = state.activeConversationId, projectId = state.pendingProjectId, owner = browserPage.owner;
  const current = () => panelHasTab(tab) && tab === activePanelTab() && !tab.closing && owner === browserPage.owner &&
    conversationId === state.activeConversationId && projectId === state.pendingProjectId;
  if (browserAnnotate) closeBrowserAnnotate();
  tab.busy = true;renderBrowser();
  try {
    const shot = await queueBrowser(() => invoke('browser_capture', {tab_id:tab.id}));
    if (!current()) throw new Error(t('browser.capture_context_changed'));
    const file = await prepareImage({data:shot.data, mime_type:shot.mime_type, name:browserCaptureName(shot)});
    if (!current()) throw new Error(t('browser.capture_context_changed'));
    await addImageAttachments([{prepared:true, file}], conversationId);
    if (state.attachments.includes(file)) setBrowserStatus(t('browser.attached'), tab);
  } catch (error) {browserError(error, tab);}
  finally {
    tab.busy = false;renderBrowser();
    if (document.activeElement === document.body) $('#browser-capture').focus();
  }
}

// Links get their own tab; modifier-click keeps the system browser.
async function openLink(url, event) {
  if (event?.ctrlKey || event?.metaKey || event?.shiftKey) {
    try {await invoke('open_external_url', {url});} catch (_) {composerStatus(t('chat.link_failed'));}
    return;
  }
  await openBrowser(url, {newTab:true});
}

function maxBrowserWidth() {
  const workspace = document.querySelector('.workspace').clientWidth;
  return Math.max(BROWSER_WIDTH.min, workspace - BROWSER_WIDTH.keep);
}

function setBrowserWidth(width, save = true) {
  const max = maxBrowserWidth();
  const next = Math.round(Math.min(max, Math.max(BROWSER_WIDTH.min, width)));
  $('#browser-panel').style.setProperty('--browser-width', `${next}px`);
  const handle = $('#browser-resize');
  handle.setAttribute('aria-valuenow', String(next));handle.setAttribute('aria-valuemin', String(BROWSER_WIDTH.min));handle.setAttribute('aria-valuemax', String(Math.round(max)));
  if (save) try {localStorage.setItem(BROWSER_WIDTH.key, String(next));} catch (error) {console.warn('Panel width could not be saved:', error);}
  requestAnimationFrame(() => {
    if (browserPage.open) $(`#panel-tab-${browserPage.active}`)?.parentElement.scrollIntoView({block:'nearest', inline:'nearest'});
  });
  syncBrowser();
}

function setupBrowserResize() {
  const handle = $('#browser-resize'), panel = $('#browser-panel');
  new ResizeObserver(() => {
    if (!panel.offsetWidth || !handle.offsetWidth) return;
    const max = maxBrowserWidth();
    if (panel.offsetWidth > max) setBrowserWidth(max, false);
    else handle.setAttribute('aria-valuemax', Math.round(max));
  }).observe($('#sidebar'));
  handle.addEventListener('pointerdown', event => {
    if (event.button !== 0) return;
    event.preventDefault();handle.setPointerCapture(event.pointerId);
    const right = panel.getBoundingClientRect().right;
    panel.classList.add('is-resizing');
    const move = moved => setBrowserWidth(right - moved.clientX, false);
    const end = () => {
      handle.removeEventListener('pointermove', move);panel.classList.remove('is-resizing');
      setBrowserWidth(panel.getBoundingClientRect().width);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', released => {if (handle.hasPointerCapture(released.pointerId)) handle.releasePointerCapture(released.pointerId);}, {once:true});
    handle.addEventListener('lostpointercapture', end, {once:true});
  });
  handle.addEventListener('keydown', event => {
    const step = event.shiftKey ? 80 : 24, width = panel.getBoundingClientRect().width;
    const next = {ArrowLeft:width + step, ArrowRight:width - step, Home:Number.MAX_SAFE_INTEGER, End:0}[event.key];
    if (next === undefined) return;
    event.preventDefault();setBrowserWidth(next);
  });
}

function resetPanelAccount() {
  const owner = state.config.firebase_auth_set ? (state.config.firebase_email || '') : null;
  if (owner === browserPage.owner) return;
  browserPage.owner = owner;
  closeBrowserAnnotate(undefined);
  if ($('#terminal-close-confirm').open) $('#terminal-close-confirm').close('cancel');
  const tabs = browserPage.tabs;
  browserPage.tabs = [];browserPage.active = null;browserPage.open = false;browserPage.expanded = false;
  activity.section = null;activity.selected = null;
  for (const tab of tabs.filter(tab => tab.file)) disposeFilePreview(tab.file);
  for (const tab of tabs.filter(tab => tab.terminal)) disposeTerminal(tab.terminal);
  for (const tab of tabs.filter(tab => !tab.section && !tab.file && !tab.terminal)) {
    queueBrowser(() => invoke('browser_close', {tab_id:tab.id})).catch(error => {
      console.error('Browser session could not close:', error);showError(localizeError(error));
    });
  }
}

async function setupBrowser() {
  $('#panel-toggle').onclick = () => browserPage.open ? closeBrowser() : showBrowserPanel();
  $('#browser-close').onclick = closeBrowser;
  $('#panel-add-tab').onclick = () => newPanelTab();
  $('#panel-expand').onclick = () => {browserPage.expanded = !browserPage.expanded;renderBrowser();};
  $('#terminal-confirm-close').checked = terminalConfirmEnabled();
  $('#terminal-confirm-close').onchange = event => setTerminalConfirm(event.target.checked);
  watchPanelTabDrag();
  setupNewTab();
  setupBrowserSuggest();
  setupBrowserMenu();
  setupBrowserAnnotate();
  $('#browser-back').onclick = () => browserAction('back');
  $('#browser-forward').onclick = () => browserAction('forward');
  $('#browser-reload').onclick = () => {
    const tab = activePanelTab();
    if (tab?.file) reloadFileTab(tab);
    else browserAction(tab?.loading ? 'stop' : 'reload');
  };
  $('#browser-capture').onclick = toggleBrowserAnnotate;
  $('#browser-share').onclick = async () => {
    const tab = activePanelTab();
    if (!tab?.page || tab.oauth || tab.file) return;
    const shared = !tab.shared;
    tab.shared = shared;renderBrowser();
    try {await queueBrowser(() => invoke('browser_share', {tab_id:tab.id, shared}));}
    catch (error) {tab.shared = !shared;renderBrowser();browserError(error, tab);}
  };
  $('#browser-external').onclick = openExternalBrowserPage;
  $('#browser-address').oninput = event => {const tab = activePanelTab();if (tab && !tab.section) tab.address = event.target.value;};
  $('#browser-bar').addEventListener('submit', event => {
    event.preventDefault();
    if (activePanelTab()?.oauth || activePanelTab()?.file) return;
    const value = $('#browser-address').value.trim();
    if (value) {$('#browser-address').blur();openBrowser(value);}
  });
  $('#browser-address').addEventListener('keydown', event => {
    if (event.key !== 'Escape') return;
    event.preventDefault();event.stopPropagation();
    if (closeSuggestions()) return;
    const tab = activePanelTab();event.target.value = tab?.url || '';if (tab) tab.address = event.target.value;event.target.select();
  });
  $('#browser-panel').addEventListener('keydown', event => {
    if (event.key === 'Escape' && !event.defaultPrevented) {event.preventDefault();event.stopPropagation();closeBrowser();}
  });
  setupBrowserResize();
  new ResizeObserver(syncBrowser).observe($('#browser-view'));
  window.addEventListener('resize', () => {
    const saved = Number(localStorage.getItem(BROWSER_WIDTH.key));
    if (browserPage.open) setBrowserWidth(saved || $('#browser-panel').getBoundingClientRect().width, false);
  });
  new MutationObserver(syncBrowser).observe(document.body, {subtree:true, attributes:true, attributeFilter:['open', 'hidden', 'inert']});
  await appWindow.listen('browser-state', ({payload}) => {
    const tab = browserPage.tabs.find(tab => tab.id === payload?.tab_id && !tab.section && !tab.terminal);
    if (!tab) return;
    tab.stateVersion++;
    if (typeof payload.url === 'string') {
      if (tab.address === tab.url) tab.address = payload.url;
      tab.url = payload.url;
    }
    tab.title = typeof payload.title === 'string' ? payload.title : '';
    tab.loading = !!payload.loading;
    if (typeof payload.shared === 'boolean') tab.shared = payload.shared;
    if (tab.loading) setBrowserStatus('', tab);
    else recordBrowserVisit(tab);
    renderBrowser();
  });
  await appWindow.listen('browser-blocked', ({payload}) => {
    const tab = browserPage.tabs.find(tab => tab.id === payload?.tab_id);
    if (tab) {tab.loading = false;setBrowserStatus(t('errors.browser_blocked_url'), tab);renderBrowser();}
  });
  // A tab opened by the model already exists natively and starts shared; this adds it to the panel.
  await appWindow.listen('browser-agent-tab', ({payload}) => {
    if (!payload || typeof payload.tab_id !== 'string') return;
    const visible = payload.conversation_id === state.activeConversationId;
    let tab = browserPage.tabs.find(tab => tab.id === payload.tab_id && !tab.section && !tab.terminal);
    if (!tab) {
      tab = {id:payload.tab_id, oauth:false, section:null, page:true, capture:true, shared:true, url:payload.url || '', address:payload.url || '', title:payload.title || '', loading:!!payload.loading, busy:false, opening:false, closing:false, stateVersion:0, shown:null, selected:null, filter:'all', scroll:0};
      browserPage.tabs.push(tab);
    }
    if (typeof payload.shared === 'boolean') tab.shared = payload.shared;
    if (payload.show && visible) selectPanelTab(tab);
    renderBrowser();
  });
  await appWindow.listen('browser-new-tab', ({payload}) => {
    if (browserPage.open && browserPage.active === payload?.tab_id && typeof payload.url === 'string') openBrowser(payload.url, {newTab:!activePanelTab()?.oauth});
  });
  await appWindow.listen('mcp-oauth-open', async ({payload}) => {
    if (!payload || payload.email !== state.config.firebase_email || !state.config.firebase_auth_set) return;
    if (!$('#settings-overlay').hidden) closeSettings();
    if (!$('#settings-overlay').hidden) {
      await invoke('browser_close', {tab_id:payload.tab_id});
      return;
    }
    const fromDashboard = !$('#view-dashboard').hidden;
    if ($('#view-chat').hidden) showView('chat');
    const previous = browserPage.active;
    const tab = newPanelTab(null, payload.tab_id, true);
    tab.returnTo = previous;tab.fromDashboard = fromDashboard;tab.authUrl = payload.url;
    tab.title = `${payload.server} · ${t('mcp.sign_in')}`;
    await openBrowser(payload.url);
    setBrowserStatus(t('mcp.browser_note'), tab);
  });
  await appWindow.listen('mcp-oauth-close', async ({payload}) => {
    const tab = browserPage.tabs.find(tab => tab.id === payload?.tab_id && tab.oauth);
    if (!tab) return;
    const restore = browserPage.tabs.find(item => item.id === tab.returnTo);
    const wasActive = activePanelTab() === tab;
    await closePanelTab(tab);
    if (wasActive && restore) selectPanelTab(restore);
    if (wasActive && tab.fromDashboard && !$('#view-chat').hidden && state.activeConversationId === null) window.dashboard.open();
  });
  renderBrowser();
}
