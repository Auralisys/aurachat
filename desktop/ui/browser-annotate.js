// Comments made directly on the in-app browser. The page is frozen as a screenshot plus a snapshot of
// its elements (browser.rs `Snapshot`), so every comment can name the element it points at.
// Everything derived from the page is untrusted: it reaches the DOM only through textContent.
const ANNOTATE_TAG = /^[A-Za-z][A-Za-z0-9:-]{0,31}$/;
const ANNOTATE_PAD = 12;
const ANNOTATE_MOVES = {ArrowUp:'up', ArrowDown:'down', ArrowLeft:'prev', ArrowRight:'next'};
let browserAnnotate = null;
let annotateDetails = false;
let annotateStrip = null;

const annotateEl = name => $(`#browser-annotate-${name}`);

// Control characters (also U+0080-U+009F, which CSS.escape leaves raw) and runs of white space become one space.
function annotatePlain(value, max) {
  if (typeof value !== 'string') return '';
  return Array.from(value.replace(/[\u0000-\u001f\u007f-\u009f]+/g, ' ').replace(/\s+/g, ' ').trim()).slice(0, max).join('').trim();
}

// Keeps every snapshot index (parents refer to indexes); boxes become fractions of the page.
function annotateNodes(snapshot) {
  const width = Number(snapshot?.width), height = Number(snapshot?.height);
  if (!(width > 0 && height > 0) || !Array.isArray(snapshot.nodes)) return [];
  return snapshot.nodes.map((raw, index) => {
    const parent = Number.isInteger(raw?.parent) && raw.parent >= -1 && raw.parent < index ? raw.parent : -1;
    const [x, y, w, h] = Array.isArray(raw?.rect) && raw.rect.length === 4 ? raw.rect.map(Number) : [NaN, NaN, NaN, NaN];
    const left = Math.max(0, x / width), top = Math.max(0, y / height);
    const right = Math.min(1, (x + w) / width), bottom = Math.min(1, (y + h) / height);
    if (!(right > left && bottom > top)) return {dead:true, parent};
    const tag = typeof raw.tag === 'string' && ANNOTATE_TAG.test(raw.tag) ? raw.tag : 'element';
    return {parent, tag, id:annotatePlain(raw.id, 64),
      classes:(Array.isArray(raw.classes) ? raw.classes.slice(0, 6) : []).map(name => annotatePlain(name, 40)).filter(Boolean),
      text:annotatePlain(raw.text, 120), label:annotatePlain(raw.label, 120), selector:annotatePlain(raw.selector, 240) || tag,
      x:left, y:top, w:right - left, h:bottom - top, pw:Math.round(w), ph:Math.round(h)};
  });
}

// "tag#id.class": how the page names an element.
function annotateLabel(node) {
  return `${node.tag}${node.id ? `#${node.id}` : ''}${node.classes.slice(0, 3).map(name => `.${name}`).join('')}`;
}

// What the model receives for a comment (llm.rs `AnnotationElement`).
function annotateElement(node) {
  const element = {tag:node.tag, selector:node.selector, rect:[node.x, node.y, node.w, node.h].map(roundUnit)};
  if (node.id) element.id = node.id;
  if (node.classes.length) element.classes = node.classes;
  if (node.text) element.text = node.text;
  if (node.label) element.label = node.label;
  return element;
}

// Nodes come in document order: a later node that contains the point is nested in, or painted over, an earlier one.
function annotateHit(nodes, x, y) {
  for (let index = nodes.length - 1; index >= 0; index--) {
    const node = nodes[index];
    if (!node.dead && x >= node.x && x <= node.x + node.w && y >= node.y && y <= node.y + node.h) return index;
  }
  return -1;
}

function annotateParent(nodes, index) {
  let parent = nodes[index]?.parent ?? -1;
  while (parent >= 0 && nodes[parent]?.dead) parent = nodes[parent].parent;
  return parent;
}

// move: up (parent), down (first child), prev / next (sibling). -1 when there is none.
function annotateKin(nodes, index, move) {
  if (!nodes[index] || nodes[index].dead) return -1;
  if (move === 'up') return annotateParent(nodes, index);
  if (move === 'down') return nodes.findIndex((node, at) => at > index && !node.dead && annotateParent(nodes, at) === index);
  const parent = annotateParent(nodes, index);
  const siblings = [];
  nodes.forEach((node, at) => {if (!node.dead && annotateParent(nodes, at) === parent) siblings.push(at);});
  return siblings[siblings.indexOf(index) + (move === 'next' ? 1 : -1)] ?? -1;
}

// A comment on an element sits just inside its top-right corner.
function annotateAnchor(s, node) {
  const {width, height} = s.frame;
  return {x:node.x + node.w - Math.min(width ? 13 / width : 0, node.w / 2), y:node.y + Math.min(height ? 13 / height : 0, node.h / 2)};
}

function annotatePoint(s, draft) { return draft.node >= 0 ? annotateAnchor(s, s.nodes[draft.node]) : draft.point; }

function annotateDictating(s) {
  const draft = s.draft;
  return !!draft && !!fieldVoicePhase(target => target.draft === draft);
}

// ===== Painting =====
// The screenshot is fitted into the stage; the frame is its box, in stage pixels.
function layoutAnnotate() {
  const s = browserAnnotate;
  if (!s) return;
  const stage = annotateEl('stage');
  const room = {width:stage.clientWidth - 2 * ANNOTATE_PAD, height:stage.clientHeight - 2 * ANNOTATE_PAD};
  if (room.width > 0 && room.height > 0) {
    const scale = Math.min(room.width / s.size.width, room.height / s.size.height);
    const width = Math.max(1, Math.floor(s.size.width * scale)), height = Math.max(1, Math.floor(s.size.height * scale));
    s.frame = {width, height, left:Math.round((stage.clientWidth - width) / 2), top:Math.round((stage.clientHeight - height) / 2)};
    Object.assign(annotateEl('frame').style, {width:`${width}px`, height:`${height}px`, left:`${s.frame.left}px`, top:`${s.frame.top}px`});
  }
  paintAnnotate();
}

function paintAnnotate() {
  const s = browserAnnotate;
  if (!s) return;
  paintAnnotateMarkers(s);paintAnnotateBox(s);paintAnnotatePill(s);paintAnnotateFoot(s);
}

// The outline of the element being looked at, and where its comment will sit until it is saved.
function paintAnnotateBox(s) {
  const index = s.draft ? s.draft.node : s.hover, node = s.nodes[index], box = annotateEl('box'), ghost = annotateEl('ghost');
  box.hidden = !node;
  if (node) {
    Object.assign(box.style, {left:`${node.x * 100}%`, top:`${node.y * 100}%`, width:`${node.w * 100}%`, height:`${node.h * 100}%`});
    const tag = annotateEl('tag');
    tag.textContent = `${annotateLabel(node)} · ${node.pw}×${node.ph}`;
    tag.classList.toggle('is-inside', node.y * s.frame.height < 26);tag.classList.toggle('is-end', node.x > 0.6);
  }
  const point = s.draft ? annotatePoint(s, s.draft) : node && annotateAnchor(s, node);
  // A comment that exists already shows its own numbered marker instead.
  const saved = s.draft ? !!s.draft.comment : !!node && s.comments.some(comment => comment.node === index);
  ghost.hidden = !point || saved;
  if (point) {ghost.style.left = `${point.x * 100}%`;ghost.style.top = `${point.y * 100}%`;}
}

function paintAnnotateMarkers(s) {
  const layer = annotateEl('markers'), ghost = annotateEl('ghost');
  layer.querySelectorAll('.annotation-marker').forEach(marker => marker.remove());
  s.comments.forEach((comment, index) => {
    const marker = annotationMarker(index + 1);
    marker.style.left = `${comment.x * 100}%`;marker.style.top = `${comment.y * 100}%`;
    marker.classList.toggle('is-active', s.draft?.comment === comment);
    marker.setAttribute('aria-label', `${t('annotations.comment')} ${index + 1}: ${comment.text}`);
    marker.onclick = () => editAnnotate(comment);
    layer.insertBefore(marker, ghost);
  });
}

function paintAnnotateFoot(s) {
  const total = s.comments.length;
  annotateEl('count').textContent = total ? `${total} ${t(total === 1 ? 'annotations.count_one' : 'annotations.count_many')}`
    : t(s.nodes.some(node => !node.dead) ? 'browser.annotate_empty' : 'browser.annotate_empty_points');
}

function paintAnnotatePill(s) {
  const pill = annotateEl('pill');
  pill.hidden = !s.draft;
  if (!s.draft) return;
  annotateEl('delete').hidden = !s.draft.comment;
  paintAnnotateDetails(s);syncAnnotateSubmit();placeAnnotatePill();
}

function syncAnnotateSubmit() {
  const s = browserAnnotate;
  annotateEl('submit').disabled = !s?.draft || !s.draft.text.trim() || annotateDictating(s);
}

// Under the element, else above it, else inside its lower edge; always inside the stage.
function placeAnnotatePill() {
  const s = browserAnnotate, draft = s?.draft, pill = annotateEl('pill');
  if (!draft || pill.hidden) return;
  const stage = annotateEl('stage'), text = annotateEl('text'), {frame} = s, node = s.nodes[draft.node];
  const width = Math.max(1, Math.min(380, stage.clientWidth - 16));
  pill.style.width = `${width}px`;
  text.style.height = 'auto';text.style.height = `${Math.min(text.scrollHeight, 120)}px`;
  const height = pill.offsetHeight, point = annotatePoint(s, draft);
  const target = node ? {left:frame.left + node.x * frame.width, top:frame.top + node.y * frame.height,
    right:frame.left + (node.x + node.w) * frame.width, bottom:frame.top + (node.y + node.h) * frame.height}
    : {left:frame.left + point.x * frame.width - 16, top:frame.top + point.y * frame.height - 16,
      right:frame.left + point.x * frame.width + 16, bottom:frame.top + point.y * frame.height + 16};
  let top = target.bottom + 8;
  if (top + height > stage.clientHeight - 8) top = target.top - (node ? 34 : 8) - height;
  if (top < 8) top = Math.max(8, Math.min(stage.clientHeight - height - 8, target.bottom - height - 8));
  pill.style.left = `${Math.round(Math.min(Math.max(target.left, 8), Math.max(8, stage.clientWidth - width - 8)))}px`;
  pill.style.top = `${Math.round(top)}px`;
}

function annotateRow(list, name, value) {
  if (!value) return;
  const term = document.createElement('dt'), detail = document.createElement('dd');
  term.textContent = name;detail.textContent = value;list.append(term, detail);
}

// The ancestors of the element, outermost first: a new comment can move up the HTML from here.
function annotatePath(s) {
  const chain = [];
  for (let index = s.draft.node; index >= 0; index = annotateParent(s.nodes, index)) chain.unshift(index);
  const items = chain.slice(-8).map(index => {
    const current = index === s.draft.node;
    const item = document.createElement(current || s.draft.comment ? 'span' : 'button');
    item.textContent = annotateLabel(s.nodes[index]);
    if (current) item.setAttribute('aria-current', 'true');
    else if (item.tagName === 'BUTTON') {
      item.type = 'button';
      item.onclick = () => {retargetAnnotate(index);annotateEl('text').focus();};
    }
    return item;
  });
  if (chain.length > 8) items.unshift(Object.assign(document.createElement('span'), {textContent:'…'}));
  const nav = document.createElement('nav');nav.setAttribute('aria-label', t('browser.annotate_path'));
  items.forEach((item, at) => {
    if (at) nav.append(Object.assign(document.createElement('span'), {textContent:'›', ariaHidden:'true'}));
    nav.append(item);
  });
  return nav;
}

function paintAnnotateDetails(s) {
  const card = annotateEl('details'), node = s.nodes[s.draft.node];
  annotateEl('info').setAttribute('aria-expanded', String(annotateDetails));
  card.hidden = !annotateDetails;
  if (!annotateDetails) return;
  card.replaceChildren();
  if (!node) {
    const note = document.createElement('p');note.textContent = t('browser.annotate_free');card.append(note);
    return;
  }
  const name = document.createElement('code'), list = document.createElement('dl'), keys = document.createElement('p');
  name.textContent = annotateLabel(node);keys.className = 'browser-annotate__keys';keys.textContent = t('browser.annotate_keys');
  annotateRow(list, t('browser.annotate_size'), `${node.pw} × ${node.ph} px`);
  annotateRow(list, t('browser.annotate_text'), node.text);
  annotateRow(list, t('browser.annotate_label'), node.label);
  annotateRow(list, t('browser.annotate_selector'), node.selector);
  card.append(name, list, annotatePath(s), keys);
}

function announceAnnotate(index) {
  const node = browserAnnotate.nodes[index];
  annotateEl('live').textContent = node ? `${t('browser.annotate_element')}: ${annotateLabel(node)}${node.text ? `. ${node.text}` : ''}` : '';
}

// ===== Comments =====
function openAnnotateDraft(s, comment, node, point) {
  s.draft = {id:comment?.id ?? randomId('c'), comment, node, point, text:comment?.text ?? ''};
  s.hover = node;s.phase = null;
  const text = annotateEl('text');
  text.value = s.draft.text;
  paintAnnotate();
  text.focus();text.setSelectionRange(text.value.length, text.value.length);
  if (node >= 0) announceAnnotate(node);
}

function closeAnnotateDraft(s) {
  const draft = s.draft;
  if (!draft) return;
  cancelFieldVoice(target => target.draft === draft);
  const inPill = annotateEl('pill').contains(document.activeElement);
  s.draft = null;s.phase = null;
  paintAnnotate();
  if (inPill) annotateEl('stage').focus();
}

function saveAnnotate(s, draft, text) {
  if (draft.comment) {draft.comment.text = text;return;}
  const node = s.nodes[draft.node], point = annotatePoint(s, draft);
  s.comments.push({id:draft.id, x:point.x, y:point.y, text, node:draft.node, element:node && annotateElement(node)});
}

// Saves the open comment (an empty one is dropped). False while a dictation has still to land.
function commitAnnotate() {
  const s = browserAnnotate, draft = s.draft;
  if (!draft) return true;
  if (annotateDictating(s)) {showSnackbar(t('annotations.dictation_wait'), 'annotate');return false;}
  const text = draft.text.trim();
  if (text) saveAnnotate(s, draft, text);
  closeAnnotateDraft(s);
  return true;
}

function newAnnotate(node, point) {
  const s = browserAnnotate;
  if (s.comments.length >= ANNOTATION_LIMIT.comments) {showSnackbar(t('annotations.limit'), 'annotate');return;}
  openAnnotateDraft(s, null, node, point);
}

function editAnnotate(comment) {
  const s = browserAnnotate;
  if (!s) return;
  if (s.draft?.comment === comment) {annotateEl('text').focus();return;}
  if (!commitAnnotate()) return;
  openAnnotateDraft(s, comment, comment.node, {x:comment.x, y:comment.y});
}

function submitAnnotate() {
  const s = browserAnnotate;
  if (!s?.draft?.text.trim()) return;
  if (commitAnnotate()) annotateEl('stage').focus();
}

// A new comment can move to another element; a saved one stays where it is.
function retargetAnnotate(index) {
  const s = browserAnnotate, draft = s.draft;
  if (draft.comment || draft.node < 0 || index === draft.node) return;
  if (s.comments.some(comment => comment.node === index)) {showSnackbar(t('browser.annotate_has_comment'), 'annotate');return;}
  draft.node = index;s.hover = index;
  paintAnnotate();announceAnnotate(index);
}

function moveAnnotate(move) {
  const s = browserAnnotate, from = s.draft ? s.draft.node : s.hover;
  if (s.draft && (s.draft.comment || from < 0)) return;
  const next = from < 0 ? s.nodes.findIndex(node => !node.dead) : annotateKin(s.nodes, from, move);
  if (next < 0) return;
  if (s.draft) {retargetAnnotate(next);return;}
  s.hover = next;paintAnnotateBox(s);announceAnnotate(next);
}

function enterAnnotate() {
  const s = browserAnnotate;
  if (s.draft) {annotateEl('text').focus();return;}
  if (!s.nodes[s.hover]) return;
  const existing = s.comments.find(comment => comment.node === s.hover);
  if (existing) editAnnotate(existing);else newAnnotate(s.hover);
}

// ===== Pointer and keyboard =====
function annotateAt(event) {
  const rect = annotateEl('frame').getBoundingClientRect();
  return {x:(event.clientX - rect.left) / rect.width, y:(event.clientY - rect.top) / rect.height};
}

function annotateInside(point) { return point.x >= 0 && point.x <= 1 && point.y >= 0 && point.y <= 1; }

function setAnnotateHover(index) {
  const s = browserAnnotate;
  if (index === s.hover) return;
  s.hover = index;paintAnnotateBox(s);
}

function annotateMove(event) {
  const s = browserAnnotate;
  if (!s || s.draft) return;
  const point = annotateAt(event);
  setAnnotateHover(annotateInside(point) ? annotateHit(s.nodes, point.x, point.y) : -1);
}

function annotateClick(event) {
  const s = browserAnnotate;
  // The path, not the target: a click on a marker or a breadcrumb repaints them, so the target is detached by now.
  if (!s || event.composedPath().some(node => node.id === 'browser-annotate-pill' || node.classList?.contains('annotation-marker'))) return;
  if (!commitAnnotate()) return;
  const point = annotateAt(event);
  if (!annotateInside(point)) {annotateEl('stage').focus();return;}
  const index = annotateHit(s.nodes, point.x, point.y);
  const existing = index >= 0 && s.comments.find(comment => comment.node === index);
  if (existing) editAnnotate(existing);else newAnnotate(index, point);
}

function annotateKeys(event) {
  const s = browserAnnotate;
  if (!s || event.isComposing) return;
  if (event.key === 'Escape') {event.preventDefault();event.stopPropagation();escapeAnnotate();return;}
  const onStage = event.target === annotateEl('stage'), move = ANNOTATE_MOVES[event.key];
  if (move && (event.altKey || (onStage && !event.ctrlKey && !event.metaKey && !event.shiftKey))) {
    event.preventDefault();moveAnnotate(move);
  } else if (onStage && (event.key === 'Enter' || event.key === ' ')) {
    event.preventDefault();enterAnnotate();
  }
}

// One step back per press: the dictation, then the open comment, then the whole annotation.
function escapeAnnotate() {
  const s = browserAnnotate, draft = s.draft;
  if (draft && annotateDictating(s)) {cancelFieldVoice(target => target.draft === draft);return;}
  if (draft) {closeAnnotateDraft(s);return;}
  exitAnnotate();
}

function confirmAnnotateDiscard() {
  const dialog = annotateEl('discard');
  return new Promise(resolve => {
    dialog.returnValue = '';
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'discard'), {once:true});
    dialog.showModal();
  });
}

async function exitAnnotate() {
  const s = browserAnnotate;
  if (!s || s.confirming) return;
  if (s.comments.length || s.draft?.text.trim()) {
    s.confirming = true;
    const discard = await confirmAnnotateDiscard();
    if (browserAnnotate !== s) return;
    s.confirming = false;
    if (!discard) return;
  }
  closeBrowserAnnotate(undefined);
}

function attachAnnotate() {
  const s = browserAnnotate;
  if (!s || !commitAnnotate()) return;
  closeBrowserAnnotate(buildAnnotation(s.comments, s.size, s.meta));
}

function annotateShortcut(event) {
  if (event.code !== 'Period' || !(event.ctrlKey || event.metaKey) || !event.shiftKey || event.altKey || event.repeat) return;
  const button = $('#browser-capture');
  if (browserAnnotate || !browserPage.open || !button.offsetParent || button.disabled) return;
  if ($('#view-chat').hidden || !$('#settings-overlay').hidden || $('.main').inert || document.querySelector('dialog[open]')) return;
  event.preventDefault();button.click();
}

// ===== Dictation =====
// The pipeline is voice.js's field dictation. A target pins one open comment: a transcript that arrives
// after the comment, or the whole annotation, was closed is dropped.
function annotateVoiceTarget(s, draft) {
  const live = () => browserAnnotate === s && s.draft === draft;
  return fieldDictationTarget({annotate:s, draft, valid:live, status(message) {if (live()) showSnackbar(message, 'annotate');}},
    () => annotateEl('text'), () => draft.text, text => {draft.text = text;}, ANNOTATION_LIMIT.text, 'annotations.text_limit');
}

function paintAnnotateWave(s) {
  const canvas = browserAnnotate === s && annotateStrip.classList.contains('is-recording') && annotateStrip.querySelector('canvas');
  if (!canvas) {s.waveFrame = null;return;}
  paintWave(canvas);
  s.waveFrame = requestAnimationFrame(() => paintAnnotateWave(s));
}

// Mirrors the shared dictation state onto the comment; called by voiceUi() on every change.
function syncBrowserAnnotateVoice() {
  const s = browserAnnotate;
  if (!s) return;
  const draft = s.draft, mic = annotateEl('mic'), strip = annotateStrip, active = document.activeElement;
  const phase = draft ? fieldVoicePhase(target => target.draft === draft) : null;
  const blocker = fieldVoiceBlocker(), busy = blocker === 'loading' ? t('voice.loading_model') : t('annotations.dictate_busy');
  const ownsFocus = !!active && (mic.contains(active) || strip.contains(active)), label = t('annotations.dictate');
  mic.hidden = !!phase;mic.disabled = !!blocker;
  mic.setAttribute('aria-label', blocker ? `${label}. ${busy}` : label);mic.title = blocker ? busy : label;
  strip.hidden = !phase;
  strip.classList.toggle('is-recording', phase === 'recording');strip.classList.toggle('is-busy', !!phase && phase !== 'recording');
  const status = strip.querySelector('.annotator__voice-status');
  status.textContent = {preparing:voice.field?.message || t('voice.preparing'), recording:t('voice.recording'), transcribing:t('voice.transcribing'), queued:t('voice.queued')}[phase] || '';
  status.classList.toggle('sr-only', phase === 'recording');
  strip.querySelector('canvas').hidden = phase !== 'recording';
  strip.querySelector('.annotator__voice-stop').hidden = phase !== 'recording';
  // The control that had focus may have just been hidden: hand focus to what comes next.
  const was = s.phase;
  s.phase = phase;
  if (ownsFocus && phase !== was) {
    (phase === 'recording' ? strip.querySelector('.annotator__voice-stop')
      : phase === 'preparing' || (phase && was !== 'recording') ? strip.querySelector('.annotator__voice-cancel') : annotateEl('text')).focus();
  }
  if (phase === 'recording' && !s.waveFrame) paintAnnotateWave(s);
  if (phase !== 'recording') {cancelAnimationFrame(s.waveFrame);s.waveFrame = null;}
  syncAnnotateSubmit();placeAnnotatePill();
}

// ===== Session =====
// Resolves with the annotation to attach, null to attach the plain screenshot, or undefined when dismissed.
function openBrowserAnnotate(file, shot, {tab, conversationId, projectId}) {
  const entry = imageEntry(file);
  if (!entry?.url || !entry.width || !entry.height || browserAnnotate) return Promise.resolve(undefined);
  return new Promise(resolve => {
    browserAnnotate = {tab, conversationId, projectId, resolve, size:{width:entry.width, height:entry.height},
      meta:{source:'browser', url:shot.url, title:shot.title, captured_at:Date.now()}, nodes:annotateNodes(shot.snapshot),
      comments:[], draft:null, hover:-1, frame:{left:0, top:0, width:0, height:0}, phase:null, waveFrame:null, confirming:false};
    annotateEl('image').src = entry.url;
    $('#browser-annotate').hidden = false;$('#browser-bar').inert = true;
    layoutAnnotate();syncBrowserAnnotateVoice();syncBrowser();
    annotateEl('stage').focus();
  });
}

function closeBrowserAnnotate(result) {
  const s = browserAnnotate;
  if (!s) return;
  cancelFieldVoice(target => target.annotate === s);
  cancelAnimationFrame(s.waveFrame);
  browserAnnotate = null;
  if (annotateEl('discard').open) annotateEl('discard').close();
  $('#browser-annotate').hidden = true;$('#browser-bar').inert = false;
  annotateEl('image').removeAttribute('src');
  annotateEl('markers').querySelectorAll('.annotation-marker').forEach(marker => marker.remove());
  annotateEl('pill').hidden = true;
  syncBrowser();
  s.resolve(result);
}

// Switching tab or closing the panel drops the annotation quietly; a different chat or account also says so.
function syncBrowserAnnotate() {
  const s = browserAnnotate;
  if (!s) return;
  const moved = $('#view-chat').hidden || s.conversationId !== state.activeConversationId || s.projectId !== state.pendingProjectId;
  if (!moved && browserPage.open && panelHasTab(s.tab) && activePanelTab() === s.tab) return;
  closeBrowserAnnotate(undefined);
  if (moved) showSnackbar(t('browser.capture_context_changed'), 'browser');
}

function setupBrowserAnnotate() {
  const section = $('#browser-annotate'), stage = annotateEl('stage'), pill = annotateEl('pill'), text = annotateEl('text');
  for (const mark of section.querySelectorAll('[data-lucide]')) {
    const svg = annotationIcon(mark.dataset.lucide);svg.classList.add(...mark.classList);mark.replaceWith(svg);
  }
  annotateStrip = fieldVoiceStrip(() => cancelFieldVoice(target => target.annotate === browserAnnotate));
  pill.querySelector('.browser-annotate__row').after(annotateStrip);
  stage.addEventListener('pointermove', annotateMove);
  stage.addEventListener('pointerleave', () => {if (browserAnnotate && !browserAnnotate.draft) setAnnotateHover(-1);});
  stage.addEventListener('click', annotateClick);
  section.addEventListener('keydown', annotateKeys);
  pill.addEventListener('submit', event => {event.preventDefault();submitAnnotate();});
  text.addEventListener('input', () => {
    const s = browserAnnotate;
    if (!s?.draft) return;
    s.draft.text = text.value;syncAnnotateSubmit();placeAnnotatePill();
  });
  text.addEventListener('keydown', event => {
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {event.preventDefault();pill.requestSubmit();}
  });
  annotateEl('info').onclick = () => {annotateDetails = !annotateDetails;if (browserAnnotate?.draft) paintAnnotatePill(browserAnnotate);};
  annotateEl('mic').onclick = () => {const s = browserAnnotate;if (s?.draft) startFieldVoice(annotateVoiceTarget(s, s.draft));};
  annotateEl('delete').onclick = () => {
    const s = browserAnnotate, comment = s?.draft?.comment;
    if (!comment) return;
    s.comments = s.comments.filter(other => other !== comment);
    closeAnnotateDraft(s);
  };
  annotateEl('cancel').onclick = exitAnnotate;
  annotateEl('attach').onclick = attachAnnotate;
  new ResizeObserver(layoutAnnotate).observe(stage);
  document.addEventListener('keydown', annotateShortcut);
}
