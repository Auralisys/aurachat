() => {
  'use strict';
  const KEEP = 1500;
  const VISIT = 150000;
  const BUDGET = 800;
  const SKIP = new Set(['script', 'style', 'noscript', 'template', 'head', 'link', 'meta']);
  // Their children are not boxes the user can point at, and what the user typed in them is never read.
  const LEAF = new Set(['svg', 'math', 'select', 'textarea', 'input', 'canvas', 'video', 'audio', 'object', 'embed', 'iframe', 'img']);
  const width = innerWidth;
  const height = innerHeight;
  const nodes = [];
  if (!document.body) return { width, height, nodes };

  // A form exposes its named controls as properties (form.id may be an input), so these read from the prototypes.
  const attr = (el, name) => Element.prototype.getAttribute.call(el, name);
  const contains = (el, other) => Node.prototype.contains.call(el, other);
  // Half a surrogate pair (a cut, or a malformed page) would make the native side refuse the whole snapshot as JSON.
  const whole = (text) => text.replace(/[\ud800-\udbff]$/, '').toWellFormed();
  const clean = (value, limit) => {
    const text = String(value ?? '').replace(/[\s\u0000-\u001f\u007f-\u009f]+/g, ' ').trim();
    return text.length > limit ? `${whole(text.slice(0, limit - 1))}…` : whole(text);
  };
  const meet = (a, b) => [Math.max(a[0], b[0]), Math.max(a[1], b[1]), Math.min(a[2], b[2]), Math.min(a[3], b[3])];

  const ownText = (el) => {
    let text = '';
    for (let node = el.firstChild; node && text.length < 400; node = node.nextSibling) {
      if (node.nodeType === 3) text += ` ${node.data.slice(0, 400)}`;
    }
    return clean(text, 80);
  };
  // A wrapper with one child shows that child's text: <button><span>Save</span></button>.
  const textOf = (el) => {
    for (let depth = 0; el && depth < 4; depth += 1) {
      if (LEAF.has(el.localName)) return el.localName === 'input' && /^(submit|button|reset)$/.test(el.type) ? clean(el.value, 80) : '';
      const text = ownText(el);
      if (text || el.childElementCount !== 1) return text;
      el = el.firstElementChild;
    }
    return '';
  };
  const labelOf = (el) => (el.localName === 'input' && el.type === 'password'
    ? ''
    : clean(attr(el, 'aria-label') || attr(el, 'alt') || attr(el, 'title') || attr(el, 'placeholder'), 80));

  const anchors = new Map();
  const anchored = (node) => {
    const id = attr(node, 'id');
    if (!id) return false;
    let unique = anchors.get(node);
    if (unique === undefined) {
      unique = document.getElementById(id) === node && document.querySelectorAll(`#${CSS.escape(id)}`).length === 1;
      anchors.set(node, unique);
    }
    return unique;
  };
  const segment = (node) => {
    const tag = node.localName;
    if (anchored(node)) return `${tag}#${CSS.escape(attr(node, 'id'))}`;
    let index = 1;
    let same = false;
    for (let sibling = node.previousElementSibling; sibling; sibling = sibling.previousElementSibling) {
      if (sibling.localName === tag) { index += 1; same = true; }
    }
    for (let sibling = node.nextElementSibling; sibling && !same; sibling = sibling.nextElementSibling) {
      if (sibling.localName === tag) same = true;
    }
    return same ? `${tag}:nth-of-type(${index})` : tag;
  };
  // Climbs to the nearest unique id (or the body) once, then builds the paths downwards and remembers them.
  const paths = new Map();
  const pathOf = (el) => {
    const chain = [];
    let path = '';
    for (let node = el; node && node !== document.body && node !== document.documentElement; node = node.parentElement) {
      if (paths.has(node)) { path = paths.get(node); break; }
      chain.push(node);
      if (anchored(node)) break;
    }
    for (let i = chain.length - 1; i >= 0; i -= 1) {
      path = anchored(chain[i]) ? segment(chain[i]) : `${path ? `${path} > ` : ''}${segment(chain[i])}`;
      paths.set(chain[i], path);
    }
    return path;
  };
  const shorten = (path) => {
    if (path.length <= 200) return path;
    const cut = path.indexOf(' > ', path.length - 190);
    return cut < 0 ? `…${path.slice(-190)}` : `… > ${path.slice(cut + 3)}`;
  };

  // Something drawn over the element (a dialog, a sticky bar) hides it from the hit test; any open corner counts.
  const exposed = (el, rect) => [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].some(([x, y]) => {
    const hit = document.elementFromPoint(rect[0] + (rect[2] - rect[0]) * x, rect[1] + (rect[3] - rect[1]) * y);
    return hit && contains(el, hit);
  });

  // Document order, iterative so a deep page cannot overflow the stack. Each entry carries the area an
  // overflow container leaves visible; fixed and absolute elements are measured against the viewport.
  const stack = [[document.body, -1, [0, 0, width, height]]];
  const started = Date.now();
  let visited = 0;
  while (stack.length && nodes.length < KEEP) {
    visited += 1;
    if (visited > VISIT || (visited % 256 === 0 && Date.now() - started > BUDGET)) break;
    const [el, parent, clip] = stack.pop();
    if (SKIP.has(el.localName)) continue;
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.opacity === '0' || style.contentVisibility === 'hidden') continue;
    const base = style.position === 'fixed' || style.position === 'absolute' ? [0, 0, width, height] : clip;
    const box = el.getBoundingClientRect();
    const own = [box.left, box.top, box.right, box.bottom];
    let index = parent;
    if (style.visibility === 'visible') {
      const rect = meet(own, base);
      if (rect[2] - rect[0] >= 2 && rect[3] - rect[1] >= 2 && exposed(el, rect)) {
        nodes.push({
          parent,
          tag: el.localName,
          id: clean(attr(el, 'id'), 64),
          classes: clean(attr(el, 'class'), 400).split(' ').filter(Boolean).slice(0, 6).map((name) => whole(name.slice(0, 40))),
          text: textOf(el),
          label: labelOf(el),
          rect: [Math.round(rect[0]), Math.round(rect[1]), Math.round(rect[2] - rect[0]), Math.round(rect[3] - rect[1])],
          selector: whole(shorten(pathOf(el) || el.localName)),
        });
        index = nodes.length - 1;
      }
    }
    if (LEAF.has(el.localName)) continue;
    const clips = el !== document.body && style.display !== 'inline' && style.display !== 'contents'
      && (style.overflowX !== 'visible' || style.overflowY !== 'visible');
    const inner = clips ? meet(base, own) : base;
    for (let child = el.lastElementChild; child; child = child.previousElementSibling) stack.push([child, index, inner]);
  }
  return { width, height, nodes };
}
