// Super agents: primitives shared by sidebar, «Tutti», settings, org chart, panel tabs, chat header and
// notifications. Pure DOM helpers, no backend calls; geometry and colours follow the approved prototype.
const AGENT_SWATCHES = [
  ['red', '#E0473F'], ['orange', '#E0813F'], ['yellow', '#E0B33F'], ['green', '#5AA83F'],
  ['teal', '#2FA79A'], ['sky', '#2F9FD0'], ['blue', '#3F7BE0'], ['indigo', '#5B55E0'],
  ['violet', '#8B3FE0'], ['magenta', '#C23FCF'], ['pink', '#D9467A'], ['graphite', '#6B7280'],
];
const AGENT_DEFAULT_COLOR = '#8B3FE0';
const AGENT_MONOGRAM_MAX = 2;
// Status glyphs drawn exactly as in the prototype (24px viewBox, outline).
const AGENT_GLYPHS = {
  clock: '<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>',
  alert: '<circle cx="12" cy="12" r="10"/><path d="M12 8v4"/><path d="M12 16h.01"/>',
  ban: '<circle cx="12" cy="12" r="10"/><path d="m4.9 4.9 14.2 14.2"/>',
  pause: '<rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  checks: '<path d="M18 6 7 17l-5-5"/><path d="m22 10-7.5 7.5L13 16"/>',
};

function agentGlyph(name, className = 'ui-icon') {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  svg.setAttribute('class', className);
  svg.innerHTML = AGENT_GLYPHS[name] || '';
  return svg;
}

// Visible characters: an emoji or a letter with accents counts as one.
function agentGraphemes(text) {
  const value = String(text || '');
  if (typeof Intl !== 'undefined' && Intl.Segmenter) return [...new Intl.Segmenter(undefined, {granularity:'grapheme'}).segment(value)].map(part => part.segment);
  return [...value];
}

function agentMonogram(text, max = AGENT_MONOGRAM_MAX) {
  return agentGraphemes(String(text || '').trim()).slice(0, max).join('');
}

function agentDefaultMonogram(name) {
  return agentMonogram(agentGraphemes(String(name || '').trim())[0]?.toLocaleUpperCase() || '?', 1);
}

// `#abc`, `abc`, `#AABBCC` or `aabbcc` -> `#AABBCC`; anything else -> null.
function parseAgentColor(value) {
  let hex = String(value || '').trim().replace(/^#/, '');
  if (/^[0-9a-f]{3}$/i.test(hex)) hex = [...hex].map(c => c + c).join('');
  return /^[0-9a-f]{6}$/i.test(hex) ? `#${hex.toUpperCase()}` : null;
}

function mixAgentColor(hex, to, amount) {
  return '#' + [1, 3, 5].map(i => {
    const channel = parseInt(hex.slice(i, i + 2), 16);
    return Math.round(channel + (to - channel) * amount).toString(16).padStart(2, '0');
  }).join('');
}

// 45% toward white at the top left, 45% toward black at the bottom right, as in the prototype.
function agentGradient(color) {
  const hex = parseAgentColor(color) || AGENT_DEFAULT_COLOR;
  return `radial-gradient(circle at 30% 25%,${mixAgentColor(hex, 255, .45)} 0,${hex} 50%,${mixAgentColor(hex, 0, .45)} 100%)`;
}

// Green while the agent works, yellow while it waits for the user, nothing when idle.
function agentPresence(activity) {
  const kind = activity?.kind;
  if (kind === 'waiting') return 'wait';
  if (kind === 'typing' || kind === 'working') return 'on';
  return '';
}

/** @param size '' (40px) | 'xs' (16) | 'sm' (24) | 'md' (30) | 'lg' (48) */
function agentAvatar(agent, {size = '', presence = true, tag = 'span'} = {}) {
  const avatar = document.createElement(tag);
  avatar.className = ['agent-avatar', size, agent?.state && agent.state !== 'active' ? 'is-paused' : ''].filter(Boolean).join(' ');
  avatar.style.setProperty('--av', agentGradient(agent?.avatar_color));
  avatar.dataset.agentAvatar = agent?.id || '';
  avatar.setAttribute('aria-hidden', 'true');
  avatar.textContent = agent?.avatar_text ? agentMonogram(agent.avatar_text) : agentDefaultMonogram(agent?.name);
  // The image covers the monogram; if it fails to load the monogram on its colour shows again.
  if (/^https?:\/\//i.test(agent?.avatar_url || '')) {
    const img = document.createElement('img');
    img.className = 'agent-avatar__img';
    img.alt = '';
    img.decoding = 'async';
    img.referrerPolicy = 'no-referrer';
    img.addEventListener('error', () => img.remove(), {once:true});
    img.src = agent.avatar_url;
    avatar.classList.add('has-img');
    avatar.append(img);
  }
  const dot = presence && agent?.state === 'active' ? agentPresence(agent.activity) : '';
  if (dot) {
    avatar.classList.add(dot === 'on' ? 'is-working' : 'is-waiting');
    const mark = document.createElement('i');
    mark.className = dot === 'wait' ? 'agent-presence wait' : 'agent-presence';
    avatar.append(mark);
  }
  return avatar;
}

function agentTranslate(key, fallback, values = {}) {
  const raw = typeof t === 'function' ? t(key) : key;
  const text = raw === key ? fallback : raw;
  return text.replace(/\{(\w+)\}/g, (_, name) => values[name] ?? '');
}

/**
 * Second line of an agent card (sidebar, «Tutti», panel). Returns `{tone, glyph, text, typing}` with
 * tone `accent` (typing/working), `warning` (waits for you), `danger` (blocked), `quiet` or `muted`.
 */
function agentStatus(agent) {
  const activity = agent?.activity || {kind:'idle'};
  if (agent?.state === 'paused') return {tone:'quiet', glyph:'pause', text:agentTranslate('agents.status.paused', 'in pausa')};
  if (agent?.state === 'stopped') return {tone:'quiet', glyph:'ban', text:agentTranslate('agents.status.stopped', 'fermato')};
  const reason = activity.reason ? agentTranslate(`agents.reason.${activity.reason}`, activity.reason) : '';
  switch (activity.kind) {
  case 'typing': return {tone:'accent', text:agentTranslate('agents.status.typing', 'sta scrivendo'), typing:true};
  case 'working': return {tone:'accent', spin:true, text:activity.steps
    ? agentTranslate('agents.status.working_step', 'sta lavorando · passo {step} di {steps}', activity)
    : agentTranslate('agents.status.working', 'sta lavorando')};
  case 'queued': return {tone:'muted', glyph:'clock', text:agentTranslate('agents.status.queued', 'in coda · {queued} attività', {queued:activity.queued ?? 1})};
  case 'waiting': return {tone:'warning', glyph:'alert', text:reason
    ? agentTranslate('agents.status.waiting_for', 'ti aspetta · {reason}', {reason})
    : agentTranslate('agents.status.waiting', 'ti aspetta')};
  case 'blocked': return {tone:'danger', glyph:'ban', text:reason
    ? agentTranslate('agents.status.blocked_for', 'fermo · {reason}', {reason})
    : agentTranslate('agents.status.blocked', 'fermo')};
  default: return null;
  }
}

/** Renders `agentStatus()` (or a fallback text such as the last message) as a status span. */
function agentStatusElement(agent, fallbackText = '') {
  const status = agentStatus(agent);
  const element = document.createElement('span');
  element.className = `agent-status is-${status?.tone || 'muted'}`;
  if (status?.glyph) element.append(agentGlyph(status.glyph));
  if (status?.spin) {
    const spin = document.createElement('span');
    spin.className = 'agent-spin';
    element.append(spin, ' ');
  }
  const text = document.createElement('span');
  text.className = 'agent-status__text';
  text.textContent = status?.text ?? fallbackText;
  if (status?.typing) {
    const dots = document.createElement('span');
    dots.className = 'agent-dots';
    dots.append(document.createElement('i'), document.createElement('i'), document.createElement('i'));
    text.append(dots);
  }
  element.append(text);
  return element;
}

/** Swatch whose colour this agent uses, or null when the colour is custom. */
function agentSwatch(color) {
  const hex = parseAgentColor(color);
  return AGENT_SWATCHES.find(([, value]) => value === hex) || null;
}

/**
 * Cards inside the chat flow (dossier, profile proposal, team package, report, agent thread...).
 * A card is an activity event `{kind:'card', id, card:{type, ...}}` saved in the assistant message:
 * it holds references and a snapshot, and its renderer reads the live state from the backend.
 * Renderers receive `(event, existing)` and return the element to show (reusing `existing` when
 * possible); unknown types get a plain readable fallback so older apps never lose the text.
 */
const agentCards = {
  renderers: new Map(),
  register(type, render) {
    this.renderers.set(type, render);
    // Renderers may load after the first paint: upgrade fallbacks already in the chat.
    if (typeof document === 'undefined') return;
    document.querySelectorAll('.chat-card--fallback').forEach(node => {
      if (node.dataset.cardType !== type || !node._cardEvent) return;
      const next = this.render(node._cardEvent);
      if (node.dataset.partKey) next.dataset.partKey = node.dataset.partKey;
      node.replaceWith(next);
    });
  },
  render(event, existing = null) {
    const type = event?.card?.type;
    const render = this.renderers.get(type);
    const reusable = existing && !existing.classList.contains('chat-card--fallback') && existing.dataset.cardType === type ? existing : null;
    if (render) {
      try {
        const node = render(event, reusable);
        if (node) { node.classList.add('chat-card'); node.dataset.cardType = type; node._cardEvent = event; return node; }
      } catch (error) { console.error('Card render failed', type, error); }
    }
    const node = existing?.classList.contains('chat-card--fallback') && existing.dataset.cardType === String(type || 'unknown') ? existing : document.createElement('div');
    node.replaceChildren();
    node._cardEvent = event;
    node.className = 'chat-card chat-card--fallback';
    node.dataset.cardType = String(type || 'unknown');
    const title = document.createElement('b');
    title.textContent = event?.card?.title || '';
    const text = document.createElement('p');
    text.textContent = event?.card?.text || event?.card?.summary || '';
    node.append(title, text);
    return node;
  },
};

if (typeof module !== 'undefined') module.exports = {agentGraphemes, agentMonogram, agentDefaultMonogram, parseAgentColor, agentGradient, agentPresence, agentStatus, agentSwatch, AGENT_SWATCHES, agentCards};
