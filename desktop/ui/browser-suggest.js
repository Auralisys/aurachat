// Address-bar suggestions: this device's history and opened files, then Google's completions.
// Google only receives plain search text; browser_suggest (browser.rs) enforces that and the setting turns it off.
const BROWSER_SUGGEST = {delay:150, local:5, files:40, maxLength:100, setting:'aurachat.browserSuggest'};
const browserSuggest = {rows:[], active:0, request:0, timer:0, google:true};

function browserFilesKey() { return `aurachat.browserFiles:${browserPage.owner || 'local'}`; }

function browserFiles() {
  try {
    const list = JSON.parse(localStorage.getItem(browserFilesKey()) || '[]');
    return Array.isArray(list) ? list.filter(entry => typeof entry?.path === 'string' && typeof entry.projectId === 'string') : [];
  } catch (_) {return [];}
}

function recordBrowserFile(file) {
  if (typeof file.projectId !== 'string') return;
  const list = browserFiles().filter(entry => entry.path !== file.path || entry.projectId !== file.projectId);
  list.unshift({path:file.path, projectId:file.projectId, relative:file.relative || file.path, last:Date.now()});
  try {localStorage.setItem(browserFilesKey(), JSON.stringify(list.slice(0, BROWSER_SUGGEST.files)));}
  catch (error) {console.warn('Opened files could not be saved:', error);}
}

function clearBrowserHistory() {
  for (const key of [browserHistoryKey(), browserFilesKey()]) {
    try {localStorage.removeItem(key);} catch (_) {}
  }
}

// Mirrors is_search and suggestible in browser.rs. It only picks the label and skips needless calls; Rust decides what is opened or sent.
function browserSearchText(text) {
  if (text.includes('://') || /^(?:file:|[a-z]:[\\/]|[\\/])/i.test(text)) return false;
  if (/\s/.test(text)) return true;
  return !/^(?:localhost|127\.0\.0\.1|\[::1\])(?:[:/]|$)/.test(text) && !text.split(/[/:]/)[0].includes('.');
}

function googleCanSuggest(text) {
  return browserSearchText(text) && [...text].length <= BROWSER_SUGGEST.maxLength && (/\s/.test(text) || text.length <= 32);
}

// Keep in step with SEARCH in browser.rs. An explicit URL stops a suggestion such as "node.js" from being read as an address.
function googleSearchUrl(text) {
  const url = new URL('https://www.google.com/search');
  url.searchParams.set('q', text);
  return url.href;
}

function typedRow(text) {
  const address = !browserSearchText(text);
  return {icon:() => browserIcon(address ? 'Globe' : 'Search'), open:() => openBrowser(text),
    parts:[[text, 'strong'], [` — ${t(address ? 'browser.suggest_open' : 'browser.suggest_search')}`, 'dim']]};
}

function googleRow(completion, typed) {
  const same = completion.slice(0, typed.length).toLowerCase() === typed.toLowerCase();
  return {icon:() => browserIcon('Search'), open:() => openBrowser(googleSearchUrl(completion)),
    parts:same ? [[completion.slice(0, typed.length), ''], [completion.slice(typed.length), 'strong']] : [[completion, '']]};
}

function localSuggestions(text) {
  const words = text.toLowerCase().split(/\s+/), projectId = mentionProjectId();
  const matches = (...fields) => {const haystack = fields.join(' ').toLowerCase();return words.every(word => haystack.includes(word));};
  const rows = [
    ...browserHistory().filter(entry => matches(entry.title || '', entry.url)).map(entry => ({
      last:entry.last, icon:() => browserIcon('History'), open:() => openBrowser(entry.url),
      parts:[[entry.title || pageHost(entry.url), 'strong'], [` — ${entry.url}`, 'dim']]})),
    ...browserFiles().filter(entry => entry.projectId === projectId && matches(pathName(entry.path), entry.relative)).map(entry => ({
      last:entry.last, icon:() => fileIcon(entry.path), open:() => openProjectFile(entry.path, entry.projectId),
      parts:[[pathName(entry.path), 'strong'], [` — ${entry.relative}`, 'dim']]})),
  ];
  return rows.sort((a, b) => (b.last || 0) - (a.last || 0)).slice(0, BROWSER_SUGGEST.local);
}

function suggestionItem(row, index) {
  const item = document.createElement('div'), text = document.createElement('span');
  item.id = `browser-suggestion-${index}`;item.className = 'browser-suggestion';item.dataset.index = String(index);
  item.setAttribute('role', 'option');item.setAttribute('aria-selected', 'false');
  text.className = 'browser-suggestion__text';
  for (const [content, kind] of row.parts) {
    const part = document.createElement(kind === 'strong' ? 'b' : 'span');
    if (kind === 'dim') part.className = 'browser-suggestion__hint';
    part.textContent = content;
    text.append(part);
  }
  item.append(row.icon(), text);
  return item;
}

function highlightSuggestion(index) {
  browserSuggest.active = index;
  const box = $('#browser-suggestions');
  [...box.children].forEach((item, position) => {
    item.classList.toggle('is-active', position === index);
    item.setAttribute('aria-selected', String(position === index));
  });
  $('#browser-address').setAttribute('aria-activedescendant', `browser-suggestion-${index}`);
  // Scroll only the list: scrollIntoView would also move clipped ancestors, such as the panel.
  const item = box.children[index];
  box.scrollTop = Math.min(item.offsetTop, Math.max(box.scrollTop, item.offsetTop + item.offsetHeight - box.clientHeight));
}

function showSuggestions(rows, keepActive = false) {
  const active = keepActive ? Math.min(browserSuggest.active, rows.length - 1) : 0;
  browserSuggest.rows = rows;
  $('#browser-suggestions').replaceChildren(...rows.map(suggestionItem));
  $('#browser-suggestions').hidden = false;
  $('#browser-address').setAttribute('aria-expanded', 'true');
  highlightSuggestion(active);
}

// Returns whether a list was open, so Escape can close it before it restores the address.
function closeSuggestions() {
  const box = $('#browser-suggestions');
  if (box.hidden) return false;
  clearTimeout(browserSuggest.timer);browserSuggest.request++;
  box.hidden = true;box.replaceChildren();browserSuggest.rows = [];
  $('#browser-address').setAttribute('aria-expanded', 'false');
  $('#browser-address').removeAttribute('aria-activedescendant');
  return true;
}

function chooseSuggestion(row) {
  if (!row) return;
  closeSuggestions();
  $('#browser-address').blur();
  row.open();
}

function updateSuggestions() {
  const address = $('#browser-address'), text = address.value.trim();
  clearTimeout(browserSuggest.timer);
  const request = ++browserSuggest.request;
  if (!text || address.readOnly || $('#browser-bar').hidden) {closeSuggestions();return;}
  const rows = [typedRow(text), ...localSuggestions(text)];
  showSuggestions(rows);
  if (!browserSuggest.google || !googleCanSuggest(text)) return;
  // shortcut: no cache and no rate limit beyond this debounce; add one if Google starts throttling.
  browserSuggest.timer = setTimeout(async () => {
    try {
      const found = await invoke('browser_suggest', {query:text, lang:document.documentElement.lang});
      if (request !== browserSuggest.request || !Array.isArray(found)) return;
      const more = found.filter(item => typeof item === 'string' && item).map(item => googleRow(item, text));
      if (more.length) showSuggestions([...rows, ...more], true);
    } catch (error) {console.warn('Search suggestions are unavailable:', error);}
  }, BROWSER_SUGGEST.delay);
}

// The first row is what Enter does without a choice, so only a later row is chosen here.
function moveInSuggestions(event) {
  const size = browserSuggest.rows.length;
  if (!size || event.isComposing || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  const step = {ArrowDown:1, ArrowUp:-1}[event.key];
  if (step) {
    event.preventDefault();
    highlightSuggestion((browserSuggest.active + step + size) % size);
  } else if (event.key === 'Enter' && browserSuggest.active > 0) {
    event.preventDefault();
    chooseSuggestion(browserSuggest.rows[browserSuggest.active]);
  }
}

function setupBrowserSuggest() {
  const address = $('#browser-address'), box = $('#browser-suggestions'), toggle = $('#browser-suggest-google');
  try {browserSuggest.google = localStorage.getItem(BROWSER_SUGGEST.setting) !== '0';} catch (_) {}
  toggle.checked = browserSuggest.google;
  toggle.onchange = () => {
    browserSuggest.google = toggle.checked;
    try {localStorage.setItem(BROWSER_SUGGEST.setting, toggle.checked ? '1' : '0');}
    catch (error) {console.warn('Suggestion preference could not be saved:', error);}
  };
  address.addEventListener('input', updateSuggestions);
  address.addEventListener('keydown', moveInSuggestions);
  address.addEventListener('blur', closeSuggestions);
  // Keep the focus in the address field while a row is pressed.
  box.addEventListener('mousedown', event => event.preventDefault());
  box.addEventListener('click', event => {
    const item = event.target.closest('.browser-suggestion');
    if (item) chooseSuggestion(browserSuggest.rows[Number(item.dataset.index)]);
  });
}
