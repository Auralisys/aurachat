'use strict';
// A phone follows an agent (or a chat) for 30 minutes after opening it there; desktop companion.rs PUSH_WATCH_MS.
const WATCH_MS = 30 * 60 * 1000;
const text = (value, max) => (typeof value === 'string' ? value.slice(0, max) : '');
function notificationExpired(time, now = Date.now()) {
  const created = Date.parse(time);
  return !Number.isFinite(created) || now - created >= 24 * 60 * 60 * 1000;
}
// Same decision as the desktop `PushWatches::allows`, taken when the notice was created: the watch
// covers that moment, or the turn behind the notice started while the watch was still open.
function watchAllows(watch, createdAt) {
  if (!watch || typeof watch !== 'object' || !Number.isFinite(createdAt)) return false;
  const { until, started } = watch;
  if (!Number.isFinite(until) || until > createdAt + WATCH_MS) return false;
  const from = Number.isFinite(started) ? Math.min(started, createdAt) : createdAt;
  return until >= from;
}
// Agent notices are data-only on Android: the app draws a conversation notification with the
// agent avatar and the reply actions. iOS gets an alert a Notification Service Extension can enrich.
function agentPayload(uid, eventId, event) {
  const agentId = text(event.agent_id, 128);
  if (!agentId) throw new Error('Invalid agent event');
  if (!watchAllows(event.watch, event.created_at)) return null;
  const name = text(event.name, 120) || text(event.title, 120);
  const body = text(event.body, 400);
  const kind = ['message', 'question', 'report', 'blocked'].includes(event.kind) ? event.kind : 'message';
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
module.exports = { notificationPayload, notificationExpired, watchAllows, WATCH_MS };
