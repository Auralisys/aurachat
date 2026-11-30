// Browser options menu: find in page, zoom, device sizes, history, password saving and clearing browsing data.
// An open menu hides the native page (BROWSER_FLOATING), so actions that need the page wait for it to come back.
const BROWSER_ZOOM_STEPS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5];
// A device only sizes the page (scaled down to fit the panel); touch, user agent and pixel ratio are not emulated.
const BROWSER_DEVICES = {phone:{width:390, height:844}, tablet:{width:820, height:1180}, laptop:{width:1280, height:800}};
const BROWSER_MENU = {caption:28, findDelay:150, history:8};
const browserFind = {tab:null, url:'', text:'', total:0, index:0, timer:0, run:0};
const browserPasswords = {saved:false, supported:false, busy:false};

function browserMenuNative(tab) { return !!(tab?.page && !tab.oauth); }

function browserPopups() {
  return [[$('#browser-menu'), $('#browser-menu-button')], [$('#browser-extensions-popover'), $('#browser-extensions')]];
}

// The page is sized like the chosen device and zoomed out by the same factor, so it keeps the device's CSS pixels.
function browserFrame(tab, area) {
  const device = BROWSER_DEVICES[tab.device], zoom = tab.zoom || 1;
  if (!device) return {bounds:area, zoom};
  const height = Math.max(1, area.height - BROWSER_MENU.caption);
  const scale = Math.min(1, area.width / device.width, height / device.height);
  const width = Math.max(1, Math.round(device.width * scale));
  return {
    bounds:{x:area.x + Math.round((area.width - width) / 2), y:area.y + BROWSER_MENU.caption, width, height:Math.max(1, Math.round(device.height * scale))},
    zoom:Math.min(5, Math.max(0.25, Math.round(scale * zoom * 1000) / 1000))
  };
}

function collapseBrowserSubs() {
  for (const toggle of $('#browser-menu').querySelectorAll('[aria-controls^="browser-menu-"]')) {
    toggle.setAttribute('aria-expanded', 'false');$(`#${toggle.getAttribute('aria-controls')}`).hidden = true;
  }
}

function closeBrowserMenu({focus = false} = {}) {
  let closed = false;
  for (const [panel, button] of browserPopups()) {
    if (panel.hidden) continue;
    panel.hidden = true;button.setAttribute('aria-expanded', 'false');closed = true;
    if (focus) button.focus({preventScroll:true});
  }
  collapseBrowserSubs();
  return closed;
}

function browserMenuItems(menu) {
  return [...menu.querySelectorAll('[role^="menuitem"]')].filter(item => !item.disabled && item.offsetParent !== null);
}

function toggleBrowserPopup(panel, button) {
  const opening = panel.hidden;
  closeBrowserMenu();
  if (!opening) return;
  panel.hidden = false;button.setAttribute('aria-expanded', 'true');
  if (panel.id !== 'browser-menu') return panel.focus({preventScroll:true});
  renderBrowserMenu();
  (browserMenuItems(panel)[0] || panel).focus({preventScroll:true});
  refreshBrowserPasswords().then(renderBrowserMenu);
}

function toggleBrowserSub(button) {
  const sub = $(`#${button.getAttribute('aria-controls')}`), open = sub.hidden;
  collapseBrowserSubs();
  sub.hidden = !open;button.setAttribute('aria-expanded', String(open));
}

function renderBrowserHistory() {
  const box = $('#browser-menu-history'), entries = browserHistory().slice(0, BROWSER_MENU.history);
  const signature = JSON.stringify(entries.map(entry => [entry.url, entry.title]));
  if (box.dataset.signature === signature) return;
  box.dataset.signature = signature;
  if (!entries.length) return box.replaceChildren(activityText('p', t('browser.history_empty'), 'browser-menu__empty'));
  const row = () => {
    const button = document.createElement('button');
    button.type = 'button';button.setAttribute('role', 'menuitem');
    return button;
  };
  const rows = entries.map(entry => {
    const button = row();
    button.dataset.url = entry.url;button.title = entry.url;
    button.append(activityText('span', entry.title || pageHost(entry.url)), activityText('small', pageHost(entry.url)));
    return button;
  });
  const all = row();
  all.dataset.menu = 'history-all';all.append(activityText('span', t('browser.history_all')));
  box.replaceChildren(...rows, all);
}

function renderBrowserMenu() {
  const tab = activePanelTab(), menu = $('#browser-menu');
  if ($('#browser-bar').hidden || $('#browser-panel').hidden) closeBrowserMenu();
  const device = BROWSER_DEVICES[tab?.device], caption = $('#browser-device-caption');
  caption.hidden = !device;
  caption.textContent = device ? `${t(`browser.device_${tab.device}`)} · ${device.width} × ${device.height}` : '';
  if (menu.hidden) return;
  const native = browserMenuNative(tab), zoom = tab?.zoom || 1, capture = $('#browser-capture');
  const disabled = {
    find:!native, print:!native, downloads:!native, device:!native,
    'zoom-out':!native || zoom <= BROWSER_ZOOM_STEPS[0], 'zoom-in':!native || zoom >= BROWSER_ZOOM_STEPS.at(-1), 'zoom-reset':!native || zoom === 1,
    capture:!native || capture.hidden || capture.disabled,
    autofill:!browserPasswords.supported || browserPasswords.busy
  };
  for (const [name, value] of Object.entries(disabled)) menu.querySelector(`[data-menu="${name}"]`).disabled = value;
  $('#browser-zoom-value').textContent = `${Math.round(zoom * 100)}%`;
  for (const row of menu.querySelectorAll('[data-device]')) {
    row.disabled = !native;row.setAttribute('aria-checked', String(row.dataset.device === (tab?.device || '')));
  }
  menu.querySelector('[data-menu="autofill"]').setAttribute('aria-checked', String(browserPasswords.saved));
  renderBrowserHistory();
}

async function refreshBrowserPasswords(change) {
  try {
    const preferences = await invoke('browser_preferences', change);
    Object.assign(browserPasswords, {saved:!!preferences?.save_passwords, supported:!!preferences?.passwords_supported});
  } catch (error) {
    if (change) setBrowserStatus(localizeError(error));
    else console.warn('Browser preferences could not be read:', error);
  }
}

async function toggleBrowserPasswords() {
  browserPasswords.busy = true;renderBrowserMenu();
  await refreshBrowserPasswords({save_passwords:!browserPasswords.saved});
  browserPasswords.busy = false;
  $('#browser-save-passwords').checked = browserPasswords.saved;
  renderBrowserMenu();
}

async function afterBrowserMenu(work) {
  closeBrowserMenu({focus:true});
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  await browserQueue;
  return work();
}

function nativeBrowserAction(command) {
  const tab = activePanelTab();
  return afterBrowserMenu(async () => {
    if (!panelHasTab(tab) || tab !== activePanelTab()) return;
    try {await queueBrowser(() => invoke(command, {tab_id:tab.id}));}
    catch (error) {browserError(error, tab);}
  });
}

function stepBrowserZoom(direction) {
  const tab = activePanelTab();
  if (!browserMenuNative(tab)) return;
  const zoom = tab.zoom || 1;
  const next = direction === 0 ? 1 : direction > 0
    ? BROWSER_ZOOM_STEPS.find(step => step > zoom + 1e-6)
    : [...BROWSER_ZOOM_STEPS].reverse().find(step => step < zoom - 1e-6);
  if (next === undefined) return;
  tab.zoom = next;
  renderBrowserMenu();syncBrowser();
}

function setBrowserDevice(device) {
  const tab = activePanelTab();
  if (!browserMenuNative(tab)) return;
  tab.device = BROWSER_DEVICES[device] ? device : undefined;
  closeBrowserMenu({focus:true});renderBrowser();
}

async function clearBrowserData() {
  const dialog = $('#browser-clear-confirm');
  const confirmed = await new Promise(resolve => {
    dialog.returnValue = 'cancel';
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'clear'), {once:true});
    dialog.showModal();
  });
  if (!confirmed) return;
  clearBrowserHistory();
  try {
    const cleared = await queueBrowser(() => invoke('browser_clear_data'));
    setBrowserStatus(t(cleared ? 'browser.cleared' : 'browser.cleared_history_only'));
  } catch (error) {browserError(error, activePanelTab());}
  renderBrowser();
}

// ===== Find in page =====
function renderBrowserFind() {
  const state = browserFind;
  $('#browser-find-count').textContent = !state.text ? '' : state.total
    ? t('browser.find_count').replace('{index}', state.index).replace('{total}', state.total) : t('browser.find_none');
  $('#browser-find-prev').disabled = $('#browser-find-next').disabled = !state.total;
}

function openBrowserFind() {
  const tab = activePanelTab();
  if (!browserMenuNative(tab)) return;
  closeBrowserMenu();
  Object.assign(browserFind, {tab, url:tab.url});
  $('#browser-find').hidden = false;
  $('#browser-find-input').focus();$('#browser-find-input').select();
}

// The script wraps the index, so -1 is the last match and the total is the first.
async function runBrowserFind(step) {
  const state = browserFind, tab = state.tab, text = $('#browser-find-input').value;
  if (!tab || !panelHasTab(tab) || !tab.page) return;
  const run = ++state.run;
  try {
    const found = await queueBrowser(() => invoke('browser_find', {tab_id:tab.id, text, index:step}));
    if (run !== state.run) return;
    Object.assign(state, {text, total:found.total, index:found.index});
    renderBrowserFind();
  } catch (error) {
    if (run === state.run) browserError(error, tab);
  }
}

function stepBrowserFind(direction) {
  const state = browserFind;
  clearTimeout(state.timer);
  const fresh = $('#browser-find-input').value !== state.text || !state.total;
  runBrowserFind(fresh ? 0 : direction > 0 ? state.index : state.index - 2);
}

function closeBrowserFind({focus = false} = {}) {
  const state = browserFind, tab = state.tab;
  clearTimeout(state.timer);state.run++;
  Object.assign(state, {tab:null, url:'', text:'', total:0, index:0});
  $('#browser-find').hidden = true;$('#browser-find-input').value = '';
  renderBrowserFind();
  if (tab && panelHasTab(tab) && tab.page) queueBrowser(() => invoke('browser_find', {tab_id:tab.id, text:'', index:0})).catch(() => {});
  if (focus) $('#browser-menu-button').focus({preventScroll:true});
}

function onBrowserMenuClick(event) {
  const item = event.target.closest('button'), menu = $('#browser-menu');
  if (!item || item.disabled || !menu.contains(item)) return;
  if (item.dataset.url) {closeBrowserMenu();openBrowser(item.dataset.url);return;}
  if ('device' in item.dataset) return setBrowserDevice(item.dataset.device);
  const name = item.dataset.menu;
  if (name === 'device' || name === 'history') toggleBrowserSub(item);
  else if (name?.startsWith('zoom-')) {
    stepBrowserZoom(name === 'zoom-in' ? 1 : name === 'zoom-out' ? -1 : 0);
    if (item.disabled) menu.focus({preventScroll:true});
  } else if (name === 'find') openBrowserFind();
  else if (name === 'print' || name === 'downloads') nativeBrowserAction(`browser_${name}`);
  else if (name === 'capture') afterBrowserMenu(captureBrowser);
  else if (name === 'autofill') toggleBrowserPasswords();
  else if (name === 'history-all') {closeBrowserMenu();newPanelTab();}
  else if (name === 'clear') {closeBrowserMenu({focus:true});clearBrowserData();}
  else if (name === 'settings') {closeBrowserMenu({focus:true});openSettings();selectSettingsTab('mcp');}
}

function setupBrowserMenu() {
  // The markup names Lucide glyphs; app.js only replaces its own [data-icon] ones.
  for (const mark of document.querySelectorAll('#browser-bar [data-lucide], #browser-find [data-lucide]')) {
    const glyph = browserIcon(mark.dataset.lucide);
    glyph.classList.add(...mark.classList);mark.replaceWith(glyph);
  }
  const menu = $('#browser-menu'), menuButton = $('#browser-menu-button');
  menuButton.onclick = () => toggleBrowserPopup(menu, menuButton);
  $('#browser-extensions').onclick = () => toggleBrowserPopup($('#browser-extensions-popover'), $('#browser-extensions'));
  menuButton.addEventListener('keydown', event => {
    if (event.key === 'ArrowDown' && menu.hidden) {event.preventDefault();toggleBrowserPopup(menu, menuButton);}
  });
  for (const [panel, button] of browserPopups()) {
    panel.addEventListener('keydown', event => {
      if (event.key !== 'Escape' && event.key !== 'Tab') return;
      // Tab keeps its default move, which now starts from the button.
      if (event.key === 'Escape') {event.preventDefault();event.stopPropagation();}
      closeBrowserMenu({focus:true});
    });
    // A null relatedTarget is a click on plain content or a window switch; pointerdown handles the click.
    panel.addEventListener('focusout', event => {
      if (event.relatedTarget && !panel.contains(event.relatedTarget) && event.relatedTarget !== button) closeBrowserMenu();
    });
  }
  document.addEventListener('pointerdown', event => {
    if (!event.target.closest('#browser-menu, #browser-extensions-popover, #browser-menu-button, #browser-extensions')) closeBrowserMenu();
  });
  menu.addEventListener('keydown', event => {
    const items = browserMenuItems(menu), at = items.indexOf(document.activeElement);
    const to = {ArrowDown:at + 1, ArrowUp:at < 0 ? items.length - 1 : at - 1, Home:0, End:items.length - 1}[event.key];
    if (to === undefined || !items.length) return;
    event.preventDefault();items[(to + items.length) % items.length].focus();
  });
  menu.addEventListener('click', onBrowserMenuClick);
  const find = $('#browser-find'), input = $('#browser-find-input');
  find.addEventListener('submit', event => event.preventDefault());
  input.addEventListener('input', () => {
    clearTimeout(browserFind.timer);
    browserFind.timer = setTimeout(() => runBrowserFind(0), BROWSER_MENU.findDelay);
  });
  input.addEventListener('keydown', event => {
    if (event.key === 'Enter') {event.preventDefault();stepBrowserFind(event.shiftKey ? -1 : 1);}
  });
  find.addEventListener('keydown', event => {
    if (event.key !== 'Escape') return;
    event.preventDefault();event.stopPropagation();closeBrowserFind({focus:true});
  });
  $('#browser-find-prev').onclick = () => stepBrowserFind(-1);
  $('#browser-find-next').onclick = () => stepBrowserFind(1);
  $('#browser-find-close').onclick = () => closeBrowserFind({focus:true});
  renderBrowserFind();
}
