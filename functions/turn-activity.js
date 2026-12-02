'use strict';
const terminal = new Set(['completed', 'cancelled', 'failed']);

// ActivityKit's timer runs on the phone. Send at most one running update per
// minute, but never throttle a terminal transition.
function activityEvent(before, turn, now = Date.now()) {
  if (!turn || typeof turn.turn_id !== 'string' || !turn.turn_id ||
      !Number.isSafeInteger(turn.updated_at) || turn.updated_at <= 0) return null;
  const end = terminal.has(turn.status);
  if (!end && turn.status !== 'running') return null;
  // An offline phone can still need an end after the final card's five-minute display window.
  if (now - turn.updated_at > (end ? 8 * 60 * 60_000 : 90_000)) return null;
  if (before?.turn_id === turn.turn_id && (terminal.has(before.status) || turn.updated_at < before.updated_at ||
      before.status === turn.status && Math.floor(before.updated_at / 60_000) === Math.floor(turn.updated_at / 60_000))) return null;
  const timestamp = Math.floor(turn.updated_at / 1000);
  const preview = !end && typeof turn.content === 'string' ? [...turn.content.trim()].slice(0, 140).join('') : '';
  // APNs orders by whole seconds. A final event must outrank a running update from that same second.
  return {timestamp: end ? timestamp : timestamp - 1, event: end ? 'end' : 'update', 'content-state': {phase: turn.status, preview},
    ...(end ? {'dismissal-date': timestamp + 300} : {'stale-date': timestamp + 100})};
}

function activityMessage(phone, device, chat, turn, aps) {
  const entry = phone?.live_activity;
  if (!['end', 'update'].includes(aps?.event) || phone?.platform !== 'ios' || typeof phone.fid !== 'string' || !phone.fid ||
      entry?.device !== device || entry.chat !== chat || entry.turn !== turn ||
      typeof entry.token !== 'string' || !/^[0-9a-f]{2,512}$/i.test(entry.token)) return null;
  return {fid: phone.fid, apns: {
    liveActivityToken: entry.token, headers: {
      'apns-push-type': 'liveactivity', 'apns-priority': aps.event === 'end' ? '10' : '5',
      ...(aps.event === 'update' ? {'apns-expiration': String(aps['stale-date'])} : {}),
    },
    payload: {aps},
  }};
}
module.exports = {activityEvent, activityMessage};
