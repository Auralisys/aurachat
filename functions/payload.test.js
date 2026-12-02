const { test } = require('node:test');
const assert = require('node:assert/strict');
const { notificationPayload, notificationExpired } = require('./payload');

test('retries recent events but drops expired and invalid events', () => {
  const now = Date.parse('2026-10-17T22:00:00Z');
  assert.equal(notificationExpired('2026-10-17T21:00:00Z', now), false);
  assert.equal(notificationExpired('2026-10-16T22:00:00Z', now), true);
  assert.equal(notificationExpired('invalid', now), true);
});
test('routes completion to the correct account and conversation, with stable retry tag', () => {
  const event = { kind: 'chat', title: 'Risposta pronta', body: 'Completata', conversation_id: 'chat1', device_id: 'pc1', api_key: 'never-copy-this' };
  const result = notificationPayload('owner', 'event1', event);
  assert.equal(result.data.uid, 'owner');
  assert.equal(result.data.kind, 'chat');
  assert.equal(result.data.conversation_id, 'chat1');
  assert.equal(result.data.device_id, 'pc1');
  assert.equal(result.android.notification.tag, 'event1');
  assert.equal(result.android.notification.channelId, 'aurachat_completion');
  assert.ok(!JSON.stringify(result).includes('never-copy-this'));
  assert.throws(() => notificationPayload('owner', 'event1', {}));
});
test('dictation completion from older desktops never sends a push, including failures', () => {
  for (const body of ['Il testo dettato è pronto.', 'La trascrizione non è riuscita.']) {
    assert.equal(notificationPayload('owner', 'event1', {kind:'transcription', title:'Trascrizione terminata', body}), null);
  }
});

const { watchAllows, WATCH_MS } = require('./payload');
const agentEvent = (extra = {}) => ({
  kind: 'question', agent_id: 'rodrigo', name: 'Rodrigo', title: 'Rodrigo', body: 'Quale branch uso?',
  avatar_text: 'RO', avatar_color: '#3F7BE0', via: 'pm', conversation_id: 'chat1', device_id: 'pc1',
  created_at: 1_000_000, watch: { until: 1_000_000 + 60_000, started: null }, api_key: 'never-copy-this', ...extra,
});
test('agent notices are data-only with the agent identity, so the phone draws the avatar and actions', () => {
  const result = notificationPayload('owner', 'event1', agentEvent());
  assert.equal(result.notification, undefined);
  assert.equal(result.android.notification, undefined);
  assert.equal(result.android.priority, 'high');
  assert.deepEqual(result.data, {
    uid: 'owner', event_id: 'event1', kind: 'question', agent_id: 'rodrigo', name: 'Rodrigo', body: 'Quale branch uso?',
    avatar_text: 'RO', avatar_color: '#3F7BE0', conversation_id: 'chat1', device_id: 'pc1', via: 'pm', created_at: '1000000',
  });
  for (const value of Object.values(result.data)) assert.equal(typeof value, 'string');
  assert.equal(result.apns.payload.aps['mutable-content'], 1);
  assert.equal(result.apns.payload.aps['thread-id'], 'agent:rodrigo');
  assert.deepEqual(result.apns.payload.aps.alert, { title: 'Rodrigo', body: 'Quale branch uso?' });
  assert.ok(!JSON.stringify(result).includes('never-copy-this'));
  const plain = notificationPayload('owner', 'event2', agentEvent({ via: null, kind: 'unknown', body: 'x'.repeat(900) }));
  assert.equal(plain.data.via, '');
  assert.equal(plain.data.kind, 'message');
  assert.equal(plain.data.body.length, 400);
  assert.throws(() => notificationPayload('owner', 'event3', agentEvent({ agent_id: '' })));
});
test('agent notices outside the phone watch are never sent', () => {
  const created = 1_000_000;
  assert.equal(notificationPayload('owner', 'e', agentEvent({ watch: undefined })), null);
  assert.equal(notificationPayload('owner', 'e', agentEvent({ watch: { until: created - 1, started: null } })), null);
  assert.equal(notificationPayload('owner', 'e', agentEvent({ watch: { until: 'later' } })), null);
  // A watch can never last more than 30 minutes past the notice.
  assert.equal(notificationPayload('owner', 'e', agentEvent({ watch: { until: created + WATCH_MS + 1 } })), null);
  assert.equal(notificationPayload('owner', 'e', agentEvent({ created_at: 'now' })), null);
  assert.equal(watchAllows({ until: created }, created, 'message'), true);
  // A turn started while the phone watched still notifies when it ends after the window, and what
  // it needs from the user while it runs; its other messages are not pushed.
  assert.equal(watchAllows({ until: created - 10, started: created - 20, finished: created - 1 }, created, 'report'), true);
  assert.equal(watchAllows({ until: created - 10, started: created - 20, finished: null }, created, 'question'), true);
  assert.equal(watchAllows({ until: created - 10, started: created - 20, finished: null }, created, 'message'), false);
  assert.ok(notificationPayload('owner', 'e', agentEvent({ kind: 'blocked', watch: { until: created - 10, started: created - 20, finished: null } })));
  assert.equal(notificationPayload('owner', 'e', agentEvent({ kind: 'report', watch: { until: created - 10, started: created - 20, finished: null } })), null);
});
test('the Function accepts every proof the desktop publishes and rejects forged ones (shared cases)', () => {
  const cases = require('./watch-window.cases.json');
  const proofs = cases.timeline.filter((step) => step.check && step.proof);
  assert.ok(proofs.length >= 8);
  for (const step of proofs) {
    assert.equal(watchAllows(step.proof, step.at, step.check.kind), true, JSON.stringify(step));
    const document = agentEvent({ kind: step.check.kind, created_at: step.at, watch: step.proof, conversation_id: step.check.conversation });
    assert.equal(notificationPayload('owner', 'e', document).data.kind, step.check.kind);
  }
  for (const forged of cases.forged) {
    assert.equal(watchAllows(forged.watch, forged.created_at, forged.kind), false, forged.about);
  }
});
