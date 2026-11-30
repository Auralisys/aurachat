(term, index) => {
  'use strict';
  const ALL = 'aurachat-find';
  const ACTIVE = 'aurachat-find-active';
  const LIMIT = 9999;
  const SKIP = 'script, style, noscript, template, textarea, [hidden]';

  // Every call starts clean, so the page keeps no search state between calls.
  CSS.highlights.delete(ALL);
  CSS.highlights.delete(ACTIVE);
  document.adoptedStyleSheets = document.adoptedStyleSheets.filter((sheet) => !sheet.aurachatFind);
  const words = String(term).trim().split(/\s+/).filter(Boolean);
  if (!words.length || !document.body) return { total: 0, index: 0 };

  const nodes = [];
  const starts = [];
  let text = '';
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!node.parentElement || node.parentElement.closest(SKIP)) continue;
    nodes.push(node);
    starts.push(text.length);
    text += node.data;
  }
  // The node holding a character offset: the last one that starts at or before it.
  const locate = (offset) => {
    let low = 0;
    let high = starts.length - 1;
    while (low < high) {
      const mid = (low + high + 1) >> 1;
      if (starts[mid] <= offset) low = mid; else high = mid - 1;
    }
    return low;
  };

  // Whitespace in the search matches any run of whitespace, as it renders; matches may span inline elements.
  const pattern = new RegExp(words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('\\s+'), 'gi');
  const ranges = [];
  for (let match = pattern.exec(text); match && ranges.length < LIMIT; match = pattern.exec(text)) {
    const end = match.index + match[0].length;
    const first = locate(match.index);
    const last = locate(end - 1);
    const range = document.createRange();
    range.setStart(nodes[first], match.index - starts[first]);
    range.setEnd(nodes[last], end - starts[last]);
    if (range.getClientRects().length) ranges.push(range);
  }
  if (!ranges.length) return { total: 0, index: 0 };

  const current = ((Math.trunc(Number(index)) || 0) % ranges.length + ranges.length) % ranges.length;
  const sheet = new CSSStyleSheet();
  sheet.aurachatFind = true;
  sheet.replaceSync(`::highlight(${ALL}){background-color:#ffe066;color:#111}::highlight(${ACTIVE}){background-color:#ff9f43;color:#111}`);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  const active = new Highlight(ranges[current]);
  active.priority = 1;
  CSS.highlights.set(ALL, new Highlight(...ranges));
  CSS.highlights.set(ACTIVE, active);

  ranges[current].startContainer.parentElement.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const box = ranges[current].getBoundingClientRect();
  if (box.top < 0 || box.bottom > innerHeight) scrollBy(0, box.top + box.height / 2 - innerHeight / 2);
  return { total: ranges.length, index: current + 1 };
}
