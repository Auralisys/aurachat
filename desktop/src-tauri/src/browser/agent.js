(command) => {
  'use strict';
  const NATIVE = ['A', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'SUMMARY'];
  // Native controls, ARIA controls, and anything a page wires by hand: the last groups catch the
  // custom list items, accordion headers and tree rows that single-page apps build out of plain divs.
  const CLICKABLE = 'a[href], button, input:not([type=hidden]), select, textarea, summary,'
    + ' [role=button], [role=link], [role=checkbox], [role=radio], [role=switch], [role=tab], [role=treeitem],'
    + ' [role=menuitem], [role=menuitemcheckbox], [role=menuitemradio], [role=option], [role=combobox],'
    + ' [role=textbox], [role=searchbox], [role=slider], [role=spinbutton], [role=gridcell],'
    + ' [contenteditable=""], [contenteditable=true], [onclick], [aria-expanded], [aria-controls], [tabindex]:not([tabindex="-1"])';
  const NO_TEXT = ['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'image', 'hidden', 'color', 'range'];
  const KEYS = { Enter: 13, Escape: 27, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Tab: 9, Backspace: 8, PageUp: 33, PageDown: 34, Home: 36, End: 35 };
  const SECRET = /password|passwd|cc-|one-time-code/i;
  const LIMIT = 150;
  const SCAN = 5000;
  const POOL = 600;
  const MEDIA = ['paused', 'ended', 'muted', 'currentTime', 'duration', 'readyState', 'networkState', 'playbackRate', 'volume', 'seeking', 'loop', 'autoplay', 'videoWidth', 'videoHeight'];
  const ARIA = ['expanded', 'selected', 'checked', 'current', 'disabled', 'hidden', 'level', 'valuenow', 'valuetext', 'busy', 'pressed'];

  const fail = (message) => { throw new Error(message); };
  const clip = (value, max) => {
    const text = String(value == null ? '' : value).replace(/\s+/g, ' ').trim();
    return text.length > max ? text.slice(0, max - 1) + '…' : text;
  };
  const secret = (el) => el.type === 'password' || SECRET.test([el.autocomplete, el.name, el.id].join(' '));

  const scroller = () => {
    const root = document.scrollingElement || document.documentElement;
    if (root.scrollHeight - root.clientHeight > 4) return root;
    let best = root;
    let area = 0.4 * innerWidth * innerHeight;
    for (const el of document.body ? document.body.querySelectorAll('*') : []) {
      if (el.scrollHeight - el.clientHeight <= 4) continue;
      const overflow = getComputedStyle(el).overflowY;
      if (overflow !== 'auto' && overflow !== 'scroll') continue;
      const size = el.clientWidth * el.clientHeight;
      if (size >= area) { best = el; area = size; }
    }
    return best;
  };
  const position = () => {
    const el = scroller();
    return { y: Math.round(el.scrollTop), height: el.scrollHeight, viewport: el.clientHeight };
  };

  // A drawn pointer only shows the user where the model acts: it never receives events. The chip
  // beside it says what the model is doing, so the pointer stays on screen for as long as it works.
  const CSS = ":host{all:initial;position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;transition:transform .3s cubic-bezier(.2,.8,.2,1),opacity .25s}"
    + "svg{display:block;filter:drop-shadow(0 2px 4px rgba(13,8,31,.55))}"
    + "i{position:absolute;left:-15px;top:-15px;width:30px;height:30px;box-sizing:border-box;border-radius:50%;border:2px solid #bb93fb;opacity:0}"
    + "i.on{animation:ring .5s ease-out .28s}@keyframes ring{from{opacity:1;transform:scale(.3)}to{opacity:0;transform:scale(1.5)}}"
    + "o{position:absolute;left:-19px;top:-19px;width:38px;height:38px;border-radius:50%;background:radial-gradient(circle,rgba(187,147,251,.38),rgba(187,147,251,0) 70%);opacity:0;transition:opacity .25s}"
    + ":host(.busy) o{opacity:1}"
    + "b{position:absolute;top:19px;display:none;align-items:center;gap:7px;max-width:300px;box-sizing:border-box;padding:5px 11px 5px 9px;border-radius:9999px;"
    + "background:linear-gradient(135deg,rgba(139,63,224,.97),rgba(187,147,251,.93));border:1px solid rgba(245,240,255,.3);"
    + "box-shadow:0 10px 28px rgba(13,8,31,.5),0 0 0 1px rgba(139,63,224,.25);color:#f5f0ff;"
    + "font:500 11.5px/1.45 'Segoe UI Variable','Segoe UI',system-ui,sans-serif;white-space:nowrap}"
    + "b.on{display:flex}em{font-style:normal;overflow:hidden;text-overflow:ellipsis;max-width:266px}"
    + "s{width:7px;height:7px;border-radius:50%;background:#f5f0ff;flex:none;text-decoration:none;opacity:.95}"
    + "b.think s{animation:beat 1.3s ease-in-out infinite}"
    + "@keyframes beat{0%,100%{opacity:.3;transform:scale(.75)}50%{opacity:1;transform:scale(1.2)}}"
    + "@media (prefers-reduced-motion:reduce){:host{transition:none}i.on{animation:none}b.think s{animation:none}}";

  const overlay = () => {
    let state = window.__aurachatCursor;
    if (state && state.host.isConnected) return state;
    const host = document.createElement('aurachat-cursor');
    host.setAttribute('aria-hidden', 'true');
    const root = host.attachShadow({ mode: 'closed' });
    root.innerHTML = '<style>' + CSS + '</style><o></o><i></i><b><s></s><em></em></b>'
      + '<svg width="18" height="24" viewBox="0 0 18 24"><path d="M1 1v19l5-5 4 8 3-1.5-4-8h7z" fill="#fff" stroke="#2a1458" stroke-width="1.5" stroke-linejoin="round"/></svg>';
    document.documentElement.appendChild(host);
    state = { host, ring: root.querySelector('i'), chip: root.querySelector('b'), text: root.querySelector('em'), timer: 0, mode: 'idle', x: Math.round(innerWidth / 2), y: Math.round(innerHeight / 2) };
    Object.defineProperty(window, '__aurachatCursor', { value: state, configurable: true, writable: true });
    return state;
  };

  // Keeps the pointer on screen while the model works, and lets it fade once it has stopped.
  const linger = (state) => {
    clearTimeout(state.timer);
    const busy = state.mode === 'think' || state.mode === 'act';
    state.timer = setTimeout(() => { state.host.style.opacity = '0'; }, busy ? 300000 : 30000);
  };

  const place = (state, x, y) => {
    state.x = x;
    state.y = y;
    state.host.style.transform = 'translate(' + (x - 1) + 'px, ' + (y - 1) + 'px)';
    const flip = x > innerWidth - 300;
    state.chip.style.left = flip ? 'auto' : '16px';
    state.chip.style.right = flip ? '6px' : 'auto';
  };

  const cursor = (x, y, press) => {
    const state = overlay();
    state.host.style.opacity = '1';
    place(state, x, y);
    if (press) {
      state.ring.classList.remove('on');
      void state.ring.offsetWidth;
      state.ring.classList.add('on');
    }
    linger(state);
  };

  // The app sets this from the turn in progress, so the chip reads in the user's own language.
  const status = (mode, label) => {
    const kind = { thinking: 'think', acting: 'act', done: 'done', idle: 'idle' }[mode || 'thinking'];
    if (!kind) fail('state must be thinking, acting, done or idle.');
    const state = overlay();
    state.mode = kind;
    if (typeof label === 'string') state.text.textContent = clip(label, 70);
    state.chip.classList.toggle('on', kind !== 'idle' && !!state.text.textContent);
    state.chip.classList.toggle('think', kind === 'think');
    state.host.classList.toggle('busy', kind === 'think' || kind === 'act');
    if (kind === 'idle') {
      state.host.style.opacity = '0';
    } else {
      state.host.style.opacity = '1';
      place(state, state.x, state.y);
    }
    linger(state);
    return { ok: true, state: kind, label: state.text.textContent };
  };

  // Marks an action the model is taking right now, without replacing the label the app set.
  const working = (press) => {
    const state = overlay();
    if (state.mode !== 'act') {
      state.mode = 'act';
      state.chip.classList.remove('think');
      state.host.classList.add('busy');
    }
    if (press) linger(state);
  };

  const hideCursor = () => {
    if (window.__aurachatCursor) window.__aurachatCursor.host.style.opacity = '0';
  };

  // Clamps a model point to the viewport and draws the pointer there; the host then sends the real input.
  const point = (x, y, press) => {
    if (typeof x !== 'number' || typeof y !== 'number') fail('x and y are required: viewport pixels from a read_browser_tab screenshot.');
    const at = { x: Math.round(Math.min(Math.max(x, 0), Math.max(innerWidth - 1, 0))), y: Math.round(Math.min(Math.max(y, 0), Math.max(innerHeight - 1, 0))) };
    working(press);
    cursor(at.x, at.y, press);
    return at;
  };

  const label = (el) => {
    const aria = el.getAttribute('aria-label');
    if (aria) return aria;
    const by = el.getAttribute('aria-labelledby');
    if (by) {
      const text = by.split(/\s+/).map((id) => { const ref = document.getElementById(id); return ref ? ref.innerText || ref.textContent : ''; }).join(' ');
      if (text.trim()) return text;
    }
    if (el.labels && el.labels.length) return el.labels[0].innerText;
    if (el.tagName === 'INPUT') {
      if (['submit', 'button', 'reset'].includes(el.type)) return el.value;
    } else if (el.tagName !== 'TEXTAREA' && el.tagName !== 'SELECT' && (el.innerText || '').trim()) {
      return el.innerText;
    }
    const img = el.querySelector('img[alt]');
    return el.getAttribute('placeholder') || el.title || (img && img.alt) || el.getAttribute('alt') || el.getAttribute('name') || '';
  };

  const describe = (el, number) => {
    const tag = el.tagName;
    let kind = el.getAttribute('role') || 'clickable';
    if (tag === 'INPUT') kind = 'input type=' + el.type;
    else if (tag === 'A') kind = el.getAttribute('role') || 'link';
    else if (['BUTTON', 'SELECT', 'TEXTAREA', 'SUMMARY'].includes(tag)) kind = tag.toLowerCase();
    else if (el.isContentEditable) kind = 'editable';
    let line = '[' + number + '] ' + kind;
    const name = clip(label(el), 80);
    if (name) line += ' "' + name + '"';
    let value = '';
    if (tag === 'SELECT') value = el.selectedOptions[0] ? el.selectedOptions[0].text : '';
    else if ((tag === 'INPUT' && !NO_TEXT.includes(el.type)) || tag === 'TEXTAREA') value = el.value;
    if (value) line += ' value="' + (secret(el) ? '••••' : clip(value, 60)) + '"';
    if (tag === 'A' && el.href) line += ' → ' + clip(el.href, 120);
    const flags = [];
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') flags.push('disabled');
    if (el.checked === true || el.getAttribute('aria-checked') === 'true') flags.push('checked');
    if (el.getAttribute('aria-selected') === 'true') flags.push('selected');
    const expanded = el.getAttribute('aria-expanded');
    if (expanded === 'true' || expanded === 'false') flags.push(expanded === 'true' ? 'expanded' : 'collapsed');
    const current = el.getAttribute('aria-current');
    if (current && current !== 'false') flags.push('current');
    return flags.length ? line + ' (' + flags.join(', ') + ')' : line;
  };

  const near = (rect) => rect.width >= 1 && rect.height >= 1 && rect.bottom > -innerHeight / 2 && rect.top < innerHeight * 1.5 && rect.right > 0 && rect.left < innerWidth;

  // A plain element the page made clickable itself: the outermost one carrying the hand cursor,
  // which is where a single-page app puts the handler for a list row or an accordion header.
  const handmade = (el, style) => {
    if (style.cursor !== 'pointer' || !el.parentElement) return false;
    if (getComputedStyle(el.parentElement).cursor === 'pointer') return false;
    const text = (el.innerText || '').trim();
    return text.length > 0 && text.length <= 300;
  };

  const candidates = () => {
    const seen = new Set();
    const list = [];
    for (const el of document.querySelectorAll(CLICKABLE)) {
      if (list.length >= POOL) break;
      if (seen.has(el) || !near(el.getBoundingClientRect()) || getComputedStyle(el).visibility === 'hidden') continue;
      seen.add(el);
      list.push(el);
    }
    let scanned = 0;
    for (const el of document.body ? document.body.querySelectorAll('*') : []) {
      if (list.length >= POOL || ++scanned > SCAN) break;
      if (seen.has(el) || !near(el.getBoundingClientRect())) continue;
      const style = getComputedStyle(el);
      if (style.visibility === 'hidden' || !handmade(el, style)) continue;
      seen.add(el);
      list.push(el);
    }
    list.sort((a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
    // A custom control that wraps another one is skipped: the inner control is the one to use.
    return list.filter((el) => NATIVE.includes(el.tagName) || !list.some((other) => other !== el && el.contains(other)));
  };

  const read = (max, limit, query) => {
    const found = candidates();
    const wanted = String(query == null ? '' : query).replace(/\s+/g, ' ').trim().toLowerCase();
    const matched = wanted ? found.filter((el) => describe(el, 0).toLowerCase().includes(wanted)) : found;
    const shown = matched.slice(0, limit);
    Object.defineProperty(window, '__aurachatRefs', { value: shown, configurable: true, writable: true });
    const result = {
      url: location.href,
      title: document.title,
      elements: shown.map((el, index) => describe(el, index + 1)).join('\n'),
      omitted: matched.length - shown.length,
      scroll: position(),
      viewport: { width: innerWidth, height: innerHeight },
    };
    if (wanted) {
      result.find = wanted;
      result.matches = matched.length;
      result.on_page = found.length;
      result.note = 'Element numbers count these matches only, from this read.';
    } else {
      const text = document.body ? document.body.innerText.replace(/\n{3,}/g, '\n\n').trim() : '';
      result.text = text.slice(0, max);
      result.truncated = text.length > max;
    }
    return result;
  };

  const target = (value) => {
    const number = Number(value);
    if (!Number.isInteger(number) || number < 1) fail('element must be a number from the latest read of this tab.');
    const refs = window.__aurachatRefs;
    const el = Array.isArray(refs) ? refs[number - 1] : null;
    if (!el || !el.isConnected) fail('Element ' + number + ' is gone: read the page again.');
    return el;
  };

  const mouse = (el, names, press) => {
    const rect = el.getBoundingClientRect();
    const at = { bubbles: true, cancelable: true, composed: true, view: window, button: 0, clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2 };
    working(press);
    cursor(at.clientX, at.clientY, press);
    for (const name of names) {
      const init = Object.assign({}, at, { buttons: name.endsWith('down') ? 1 : 0, cancelable: !name.endsWith('enter') });
      el.dispatchEvent(name.startsWith('pointer')
        ? new PointerEvent(name, Object.assign({}, init, { pointerId: 1, pointerType: 'mouse', isPrimary: true }))
        : new MouseEvent(name, init));
    }
  };

  const click = (value) => {
    const el = target(value);
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') fail('Element ' + value + ' is disabled.');
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    // The host denies popups, so anything that would open a new tab stays in this one.
    for (const node of [el.closest('a[href]'), el.form]) {
      if (node && node.target && node.target !== '_self') node.target = '_self';
    }
    el.focus({ preventScroll: true });
    mouse(el, ['pointerover', 'mouseover', 'pointerdown', 'mousedown', 'pointerup', 'mouseup'], true);
    el.click();
  };

  // Menus and tooltips that only open under the pointer: the events a real mouse sends on its way in.
  const hover = (value) => {
    const el = target(value);
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    mouse(el, ['pointerover', 'mouseover', 'pointerenter', 'mouseenter', 'pointermove', 'mousemove'], false);
  };

  const enter = (el) => {
    const init = { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true, composed: true };
    const down = new KeyboardEvent('keydown', init);
    el.dispatchEvent(down);
    el.dispatchEvent(new KeyboardEvent('keypress', init));
    if (!down.defaultPrevented) {
      if (el.tagName === 'INPUT' && el.form) el.form.requestSubmit();
      else if (el.tagName === 'A' || el.tagName === 'BUTTON') el.click();
    }
    el.dispatchEvent(new KeyboardEvent('keyup', init));
  };

  const choose = (el, text) => {
    const wanted = text.trim().toLowerCase();
    const options = [...el.options];
    const option = options.find((o) => o.text.trim().toLowerCase() === wanted || o.value.toLowerCase() === wanted)
      || options.find((o) => o.text.toLowerCase().includes(wanted));
    if (!wanted || !option) fail('No option matches "' + clip(text, 40) + '". Options: ' + options.slice(0, 15).map((o) => clip(o.text, 30)).join(' | '));
    option.selected = true;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };

  // The value goes in through the native setter and the events a framework listens for, so a
  // controlled field keeps the text instead of resetting it on the next render.
  const type = (value, input, clear, submit) => {
    const el = target(value);
    const text = String(input == null ? '' : input);
    const tag = el.tagName;
    if (text.length > 4000) fail('text is too long (limit 4000 characters).');
    if (el.disabled || el.readOnly) fail('Element ' + value + ' is read-only.');
    if (secret(el)) fail('Never type passwords or other secrets: ask the user to enter them.');
    if (tag === 'SELECT') return choose(el, text);
    if (tag === 'INPUT' && NO_TEXT.includes(el.type)) fail('Element ' + value + ' is a ' + el.type + ' control: click it instead.');
    const rect = el.getBoundingClientRect();
    working(true);
    cursor(rect.left + Math.min(rect.width / 2, 60), rect.top + rect.height / 2, false);
    if (el.isContentEditable) {
      el.focus({ preventScroll: true });
      const range = document.createRange();
      range.selectNodeContents(el);
      if (!clear) range.collapse(false);
      const selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      if (text) document.execCommand('insertText', false, text);
      else if (clear) document.execCommand('delete');
    } else if (tag === 'INPUT' || tag === 'TEXTAREA') {
      el.focus({ preventScroll: true });
      const setter = Object.getOwnPropertyDescriptor(tag === 'INPUT' ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype, 'value').set;
      setter.call(el, clear ? text : el.value + text);
      el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: text }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    } else {
      fail('Element ' + value + ' does not accept text: click it instead.');
    }
    if (submit) enter(el);
  };

  const scroll = (value, direction) => {
    if (value != null) {
      target(value).scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    } else {
      const el = scroller();
      const page = Math.max(120, Math.round(el.clientHeight * 0.8));
      const top = { down: el.scrollTop + page, up: el.scrollTop - page, top: 0, bottom: el.scrollHeight }[direction || 'down'];
      if (top === undefined) fail('direction must be up, down, top or bottom.');
      el.scrollTo({ top, behavior: 'instant' });
    }
    return position();
  };

  const press = (key) => {
    if (!(key in KEYS)) fail('Unsupported key. Use ' + Object.keys(KEYS).join(', ') + '.');
    const el = document.activeElement || document.body;
    if (key === 'Enter') return enter(el);
    const init = { key, code: key, keyCode: KEYS[key], which: KEYS[key], bubbles: true, cancelable: true, composed: true };
    el.dispatchEvent(new KeyboardEvent('keydown', init));
    el.dispatchEvent(new KeyboardEvent('keyup', init));
  };

  // Reading the page's own state and never changing it: what a picture cannot tell, such as whether
  // a video is really playing or a section is really open.
  const plain = (value) => {
    if (value === null) return null;
    if (typeof value === 'string') return clip(value, 300);
    if (typeof value === 'number' || typeof value === 'boolean') return value;
    return undefined;
  };

  const snapshot = (el, properties) => {
    const rect = el.getBoundingClientRect();
    const out = {
      tag: el.tagName.toLowerCase(),
      text: clip(el.innerText || el.textContent, 160),
      rect: { x: Math.round(rect.left), y: Math.round(rect.top), width: Math.round(rect.width), height: Math.round(rect.height) },
      visible: near(rect) && getComputedStyle(el).visibility !== 'hidden',
    };
    if (el.id) out.id = el.id;
    if (typeof el.className === 'string' && el.className) out.class = clip(el.className, 160);
    if (typeof el.disabled === 'boolean') out.disabled = el.disabled;
    if (typeof el.checked === 'boolean') out.checked = el.checked;
    if ('value' in el && el.value !== undefined && el.value !== '') out.value = secret(el) ? '••••' : clip(el.value, 120);
    if (el.href) out.href = clip(el.href, 200);
    const src = el.getAttribute ? el.getAttribute('src') : null;
    if (src) out.src = clip(src, 200);
    const aria = {};
    for (const name of ARIA) {
      const value = el.getAttribute('aria-' + name);
      if (value !== null) aria[name] = value;
    }
    if (Object.keys(aria).length) out.aria = aria;
    if (el.scrollHeight - el.clientHeight > 4) out.scroll = { y: Math.round(el.scrollTop), height: el.scrollHeight, viewport: el.clientHeight };
    if (el.tagName === 'VIDEO' || el.tagName === 'AUDIO') {
      const media = {};
      for (const name of MEDIA) {
        const value = el[name];
        if (value !== undefined) media[name] = typeof value === 'number' ? Math.round(value * 1000) / 1000 : value;
      }
      media.currentSrc = clip(el.currentSrc, 160);
      media.error = el.error ? el.error.code : null;
      media.buffered = el.buffered && el.buffered.length ? Math.round(el.buffered.end(el.buffered.length - 1) * 1000) / 1000 : 0;
      out.media = media;
    }
    const asked = Array.isArray(properties) ? properties.slice(0, 12) : [];
    if (asked.length) {
      const extra = {};
      for (const name of asked) {
        if (typeof name !== 'string' || !name || name.length > 40) continue;
        const value = plain(el[name]);
        extra[name] = value === undefined ? null : (name === 'value' && secret(el) ? '••••' : value);
      }
      out.properties = extra;
    }
    return out;
  };

  const inspect = (selector, properties, limit) => {
    const query = String(selector == null ? '' : selector).trim();
    if (!query) fail('selector is required: a CSS selector such as "video" or "#player .title".');
    let nodes;
    try {
      nodes = [...document.querySelectorAll(query)];
    } catch (_) {
      return fail('"' + clip(query, 60) + '" is not a valid CSS selector.');
    }
    const max = Math.min(Math.max(Number(limit) || 5, 1), 20);
    return { selector: query, count: nodes.length, elements: nodes.slice(0, max).map((el) => snapshot(el, properties)) };
  };

  // What the page itself asked the network for: often the JSON endpoint behind the screen, which is
  // cheaper and more exact to read than taking the interface apart click by click.
  const requests = (filter, limit) => {
    const wanted = String(filter == null ? '' : filter).trim().toLowerCase();
    const max = Math.min(Math.max(Number(limit) || 30, 1), 100);
    const entries = performance.getEntriesByType ? performance.getEntriesByType('resource') : [];
    const calls = entries.filter((entry) => ['xmlhttprequest', 'fetch'].includes(entry.initiatorType) && (!wanted || entry.name.toLowerCase().includes(wanted)));
    return {
      origin: location.origin,
      total: calls.length,
      requests: calls.slice(-max).map((entry) => ({
        url: clip(entry.name, 300),
        kind: entry.initiatorType,
        ms: Math.round(entry.duration),
        bytes: Math.round(entry.transferSize || 0),
      })),
      note: 'Addresses only, with no bodies. Read one with the fetch_url of inspect_browser_tab.',
    };
  };

  // A same-origin GET from inside the page, so its own session applies; the host polls for the answer.
  const start = (url) => {
    let address;
    try {
      address = new URL(String(url == null ? '' : url), location.href);
    } catch (_) {
      return fail('fetch_url is not a valid address.');
    }
    if (address.origin !== location.origin) fail("fetch_url must be on this page's origin (" + location.origin + ').');
    if (!['http:', 'https:'].includes(address.protocol)) fail('fetch_url must be http or https.');
    const pending = { done: false, url: address.href };
    Object.defineProperty(window, '__aurachatFetch', { value: pending, configurable: true, writable: true });
    fetch(address.href, { credentials: 'same-origin', headers: { accept: 'application/json, text/plain, */*' } })
      .then((response) => response.text().then((body) => {
        pending.status = response.status;
        pending.content_type = response.headers.get('content-type') || '';
        pending.truncated = body.length > 20000;
        pending.body = body.slice(0, 20000);
        pending.done = true;
      }))
      .catch((error) => {
        pending.error = String((error && error.message) || error);
        pending.done = true;
      });
    return { started: true, url: address.href };
  };

  const collect = () => {
    const pending = window.__aurachatFetch;
    if (!pending) fail('No request is in flight.');
    return pending.done ? Object.assign({}, pending) : { done: false };
  };

  try {
    switch (command.action) {
      case 'read': {
        // The screenshot that follows shows the page, not the drawn pointer over it.
        if (command.screenshot === true) hideCursor();
        const limit = Math.min(Math.max(Number(command.max_elements) || LIMIT, 10), 400);
        return read(Math.min(Math.max(Number(command.max_chars) || 8000, 500), 40000), limit, command.find);
      }
      case 'point': return point(command.x, command.y, command.press === true);
      case 'status': return status(command.state, command.label);
      case 'click': click(command.element); return { ok: true };
      case 'hover': hover(command.element); return { ok: true };
      case 'type': type(command.element, command.text, command.clear !== false, command.submit === true); return { ok: true };
      case 'scroll': return { ok: true, scroll: scroll(command.element, command.direction) };
      case 'press': press(command.key); return { ok: true };
      case 'inspect': return inspect(command.selector, command.properties, command.limit);
      case 'requests': return requests(command.filter, command.limit);
      case 'fetch': return start(command.url);
      case 'fetch_result': return collect();
      default: return fail('Unknown action.');
    }
  } catch (error) {
    return { error: String((error && error.message) || error) };
  }
}
