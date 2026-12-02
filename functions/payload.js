'use strict';
// A phone follows an agent (or a chat) for 30 minutes after opening it there; desktop companion.rs PUSH_WATCH_MS.
const WATCH_MS = 30 * 60 * 1000;
// Past the window a finished turn reports within this delay; desktop companion.rs TURN_NOTICE_GRACE_MS.
const TURN_GRACE_MS = 2 * 60 * 1000;
// Agent notices a running turn may still send past the window: what needs the user.
const NEEDS_USER = ['question', 'blocked'];
const AGENT_KINDS = ['message', 'question', 'report', 'blocked'];
const text = (value, max) => (typeof value === 'string' ? value.slice(0, max) : '');
function notificationExpired(time, now = Date.now()) {
  const created = Date.parse(time);
  return !Number.isFinite(created) || now - created >= 24 * 60 * 60 * 1000;
}
// Same decision as the desktop `PushWatches::proof`, checked on the proof it publishes: the watch
// covers the moment of the notice, or the notice comes from a turn that started while the watch was
// open and either still runs (only what needs the user) or ended at most TURN_GRACE_MS before.
function watchAllows(watch, createdAt, kind) {
  if (!watch || typeof watch !== 'object' || !Number.isFinite(createdAt)) return false;
  const { until, started, finished } = watch;
  if (!Number.isFinite(until) || until > createdAt + WATCH_MS) return false;
  if (until >= createdAt) return true;
  if (!Number.isFinite(started) || started > until) return false;
  if (finished === null || finished === undefined) return NEEDS_USER.includes(kind);
  return Number.isFinite(finished) && finished >= started && createdAt - finished <= TURN_GRACE_MS;
}
// Agent notices are data-only on Android: the app draws a conversation notification with the
// agent avatar and the reply actions. iOS gets an alert a Notification Service Extension can enrich.
function agentPayload(uid, eventId, event) {
  const agentId = text(event.agent_id, 128);
  if (!agentId) throw new Error('Invalid agent event');
  const kind = AGENT_KINDS.includes(event.kind) ? event.kind : 'message';
  if (!watchAllows(event.watch, event.created_at, kind)) return null;
  const name = text(event.name, 120) || text(event.title, 120);
  const body = text(event.body, 400);
  return {
    data: {
      uid, event_id: eventId, kind, agent_id: agentId, name, body,
      avatar_text: text(event.avatar_text, 8), avatar_color: text(event.avatar_color, 16),
      conversation_id: text(event.conversation_id, 128), device_id: text(event.device_id, 128),
      via: text(event.via, 128), created_at: String(event.created_at),
    },
    android: { priority: 'high' },
    apns: {
      headers: { 'apns-push-type': 'alert', 'apns-priority': '10' },
      payload: { aps: { alert: { title: name, body }, sound: 'default', 'mutable-content': 1, 'thread-id': `agent:${agentId}` } },
    },
  };
}
function notificationPayload(uid, eventId, event) {
  if (!uid || !eventId || !event || typeof event.title !== 'string' || typeof event.body !== 'string') {
    throw new Error('Invalid completion event');
  }
  // Older desktops/outboxes may still publish dictation completion events.
  if (event.kind === 'transcription') return null;
  if (event.agent_id !== undefined) return agentPayload(uid, eventId, event);
  return {
    notification: { title: event.title.slice(0, 120), body: event.body.slice(0, 400) },
    data: { uid, event_id: eventId, kind: String(event.kind || ''), conversation_id: String(event.conversation_id || ''), device_id: String(event.device_id || '') },
    android: { priority: 'high', notification: { channelId: 'aurachat_completion', tag: eventId, icon: 'ic_notification', sound: 'default' } },
    apns: { payload: { aps: { sound: 'default' } } },
  };
}
module.exports = { notificationPayload, notificationExpired, watchAllows, WATCH_MS, TURN_GRACE_MS };
