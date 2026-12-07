(command) => {
  'use strict';
  const NATIVE = ['A', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'SUMMARY'];
  const CLICKABLE = 'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link], [role=checkbox], [role=radio], [role=switch], [role=tab], [role=menuitem], [role=option], [role=combobox], [role=textbox], [contenteditable=""], [contenteditable=true], [onclick]';
  const NO_TEXT = ['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'image', 'hidden', 'color', 'range'];
  const KEYS = { Enter: 13, Escape: 27, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40 };
  const SECRET = /password|passwd|cc-|one-time-code/i;
  const LIMIT = 120;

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

  // A drawn pointer only shows the user where the model acts: it never receives events.
  const cursor = (x, y, press) => {
    let state = window.__aurachatCursor;
    if (!state || !state.host.isConnected) {
      const host = document.createElement('aurachat-cursor');
      host.setAttribute('aria-hidden', 'true');
      const root = host.attachShadow({ mode: 'closed' });
      root.innerHTML = '<style>:host{all:initial;position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;transition:transform .3s cubic-bezier(.2,.8,.2,1),opacity .2s}'
        + 'svg{display:block;filter:drop-shadow(0 1px 2px rgba(0,0,0,.45))}i{position:absolute;left:-13px;top:-13px;width:26px;height:26px;box-sizing:border-box;border-radius:50%;border:2px solid #8b5cf6;opacity:0}'
        + 'i.on{animation:ring .45s ease-out .28s}@keyframes ring{from{opacity:1;transform:scale(.3)}to{opacity:0;transform:scale(1.4)}}@media (prefers-reduced-motion:reduce){:host{transition:none}i.on{animation:none}}</style>'
        + '<i></i><svg width="18" height="24" viewBox="0 0 18 24"><path d="M1 1v19l5-5 4 8 3-1.5-4-8h7z" fill="#fff" stroke="#111" stroke-width="1.5" stroke-linejoin="round"/></svg>';
      document.documentElement.appendChild(host);
      state = { host, ring: root.querySelector('i'), timer: 0 };
      Object.defineProperty(window, '__aurachatCursor', { value: state, configurable: true, writable: true });
    }
    state.host.style.opacity = '1';
    state.host.style.transform = `translate(${x - 1}px, ${y - 1}px)`;
    if (press) {
      state.ring.classList.remove('on');
      void state.ring.offsetWidth;
      state.ring.classList.add('on');
    }
    clearTimeout(state.timer);
    state.timer = setTimeout(() => { state.host.style.opacity = '0'; }, 30000);
  };
  const hideCursor = () => {
    if (window.__aurachatCursor) window.__aurachatCursor.host.style.opacity = '0';
  };

  // Clamps a model point to the viewport and draws the pointer there; the host then sends the real input.
  const point = (x, y, press) => {
    if (typeof x !== 'number' || typeof y !== 'number') fail('x and y are required: viewport pixels from a read_browser_tab screenshot.');
    const at = { x: Math.round(Math.min(Math.max(x, 0), Math.max(innerWidth - 1, 0))), y: Math.round(Math.min(Math.max(y, 0), Math.max(innerHeight - 1, 0))) };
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
    if (tag === 'INPUT') kind = `input type=${el.type}`;
    else if (tag === 'A') kind = el.getAttribute('role') || 'link';
    else if (['BUTTON', 'SELECT', 'TEXTAREA', 'SUMMARY'].includes(tag)) kind = tag.toLowerCase();
    else if (el.isContentEditable) kind = 'editable';
    let line = `[${number}] ${kind}`;
    const name = clip(label(el), 60);
    if (name) line += ` "${name}"`;
    let value = '';
    if (tag === 'SELECT') value = el.selectedOptions[0] ? el.selectedOptions[0].text : '';
    else if ((tag === 'INPUT' && !NO_TEXT.includes(el.type)) || tag === 'TEXTAREA') value = el.value;
    if (value) line += ` value="${secret(el) ? '••••' : clip(value, 60)}"`;
    if (tag === 'A' && el.href) line += ` → ${clip(el.href, 120)}`;
    const flags = [];
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') flags.push('disabled');
    if (el.checked === true || el.getAttribute('aria-checked') === 'true') flags.push('checked');
    if (el.getAttribute('aria-selected') === 'true') flags.push('selected');
    if (el.getAttribute('aria-expanded') === 'true') flags.push('expanded');
    return flags.length ? `${line} (${flags.join(', ')})` : line;
  };

  const read = (max) => {
    const near = [...document.querySelectorAll(CLICKABLE)].filter((el) => {
      const rect = el.getBoundingClientRect();
      return rect.width >= 1 && rect.height >= 1 && rect.bottom > -innerHeight / 2 && rect.top < innerHeight * 1.5
        && rect.right > 0 && rect.left < innerWidth && getComputedStyle(el).visibility !== 'hidden';
    }).slice(0, 600);
    // A custom control that wraps another one is skipped: the inner control is the one to use.
    const found = near.filter((el) => NATIVE.includes(el.tagName) || !near.some((other) => other !== el && el.contains(other)));
    const shown = found.slice(0, LIMIT);
    Object.defineProperty(window, '__aurachatRefs', { value: shown, configurable: true, writable: true });
    const text = document.body ? document.body.innerText.replace(/\n{3,}/g, '\n\n').trim() : '';
    return {
      url: location.href,
      title: document.title,
      text: text.slice(0, max),
      truncated: text.length > max,
      elements: shown.map((el, index) => describe(el, index + 1)).join('\n'),
      omitted: found.length - shown.length,
      scroll: position(),
      viewport: { width: innerWidth, height: innerHeight },
    };
  };

  const target = (value) => {
    const number = Number(value);
    if (!Number.isInteger(number) || number < 1) fail('element must be a number from the latest read of this tab.');
    const refs = window.__aurachatRefs;
    const el = Array.isArray(refs) ? refs[number - 1] : null;
    if (!el || !el.isConnected) fail(`Element ${number} is gone: read the page again.`);
    return el;
  };

  const click = (value) => {
    const el = target(value);
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') fail(`Element ${value} is disabled.`);
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    // The host denies popups, so anything that would open a new tab stays in this one.
    for (const node of [el.closest('a[href]'), el.form]) {
      if (node && node.target && node.target !== '_self') node.target = '_self';
    }
    el.focus({ preventScroll: true });
    const rect = el.getBoundingClientRect();
    const point = { bubbles: true, cancelable: true, composed: true, view: window, button: 0, clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2 };
    cursor(point.clientX, point.clientY, true);
    for (const name of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) {
      const init = { ...point, buttons: name.endsWith('down') ? 1 : 0 };
      el.dispatchEvent(name.startsWith('pointer')
        ? new PointerEvent(name, { ...init, pointerId: 1, pointerType: 'mouse', isPrimary: true })
        : new MouseEvent(name, init));
    }
    el.click();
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
    if (!wanted || !option) fail(`No option matches "${clip(text, 40)}". Options: ${options.slice(0, 15).map((o) => clip(o.text, 30)).join(' | ')}`);
    option.selected = true;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };

  const type = (value, input, clear, submit) => {
    const el = target(value);
    const text = String(input == null ? '' : input);
    const tag = el.tagName;
    if (text.length > 4000) fail('text is too long (limit 4000 characters).');
    if (el.disabled || el.readOnly) fail(`Element ${value} is read-only.`);
    if (secret(el)) fail('Never type passwords or other secrets: ask the user to enter them.');
    if (tag === 'SELECT') return choose(el, text);
    if (tag === 'INPUT' && NO_TEXT.includes(el.type)) fail(`Element ${value} is a ${el.type} control: click it instead.`);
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
      fail(`Element ${value} does not accept text: click it instead.`);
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
    if (!(key in KEYS)) fail(`Unsupported key. Use ${Object.keys(KEYS).join(', ')}.`);
    const el = document.activeElement || document.body;
    if (key === 'Enter') return enter(el);
    const init = { key, code: key, keyCode: KEYS[key], which: KEYS[key], bubbles: true, cancelable: true, composed: true };
    el.dispatchEvent(new KeyboardEvent('keydown', init));
    el.dispatchEvent(new KeyboardEvent('keyup', init));
  };

  try {
    switch (command.action) {
      case 'read':
        // The screenshot that follows shows the page, not the drawn pointer over it.
        if (command.screenshot === true) hideCursor();
        return read(Math.min(Math.max(Number(command.max_chars) || 8000, 500), 40000));
      case 'point': return point(command.x, command.y, command.press === true);
      case 'click': click(command.element); return { ok: true };
      case 'type': type(command.element, command.text, command.clear !== false, command.submit === true); return { ok: true };
      case 'scroll': return { ok: true, scroll: scroll(command.element, command.direction) };
      case 'press': press(command.key); return { ok: true };
      default: return fail('Unknown action.');
    }
  } catch (error) {
    return { error: String((error && error.message) || error) };
  }
}
