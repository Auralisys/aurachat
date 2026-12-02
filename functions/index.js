'use strict';
const { initializeApp } = require('firebase-admin/app');
const { getFirestore, FieldValue } = require('firebase-admin/firestore');
const { getMessaging } = require('firebase-admin/messaging');
const { onDocumentCreated, onDocumentWritten } = require('firebase-functions/v2/firestore');
const { createHash } = require('node:crypto');
const { notificationPayload, notificationExpired } = require('./payload');
const { activityEvent, activityMessage } = require('./turn-activity');
initializeApp();

const activityOptions = {region: 'europe-west3', retry: true, minInstances: 0, maxInstances: 3, memory: '256MiB'};
async function deliverActivity(phone, device, chat, turn, aps) {
  const message = activityMessage(phone.data(), device, chat, turn, aps);
  if (!message) return;
  try {
    await getMessaging().send(message);
    if (aps.event !== 'end') return;
  } catch (error) {
    if (!['messaging/registration-token-not-registered', 'messaging/installation-id-not-registered',
      'messaging/invalid-registration-token'].includes(error.code)) throw error;
  }
  // An expired Live Activity does not invalidate normal notifications or a newer turn.
  await getFirestore().runTransaction(async tx => {
    const data = (await tx.get(phone.ref)).data();
    const current = data?.live_activity;
    if (data?.fid === message.fid && current?.turn === turn && current.device === device && current.chat === chat &&
        current.token === message.apns.liveActivityToken) {
      tx.update(phone.ref, {live_activity: FieldValue.delete()});
    }
  });
}

exports.turnActivityPush = onDocumentWritten({
  ...activityOptions, document: 'users/{uid}/devices/{device}/live_turns/{chat}',
}, async event => {
  const turn = event.data?.after.data(), aps = activityEvent(event.data?.before.data(), turn);
  if (!aps) return;
  const {uid, device, chat} = event.params;
  const phones = await getFirestore().collection(`users/${uid}/phones`).where('live_activity.turn', '==', turn.turn_id).get();
  if (phones.empty) return;
  if (aps.event === 'update') {
    const latest = (await event.data.after.ref.get()).data();
    if (latest?.turn_id !== turn.turn_id || latest.status !== 'running') return;
  }
  await Promise.all(phones.docs.map(phone => deliverActivity(phone, device, chat, turn.turn_id, aps)));
});

// The first ActivityKit token (or the FCM installation registration) may arrive
// just after completion. Deliver that final state too, not a forever-running timer.
exports.turnActivityRegistration = onDocumentWritten({
  ...activityOptions, document: 'users/{uid}/phones/{phone}',
}, async event => {
  const phone = event.data?.after, data = phone?.data(), old = event.data?.before.data();
  const reg = data?.live_activity;
  if (!reg || data.platform !== 'ios' || !data.fid ||
      (old?.fid === data.fid && old?.live_activity?.token === reg.token && old?.live_activity?.turn === reg.turn)) return;
  if (![reg.device, reg.chat].every(id => typeof id === 'string' && id.length > 0 && id.length <= 256 && !id.includes('/'))) return;
  const live = (await getFirestore().doc(`users/${event.params.uid}/devices/${reg.device}/live_turns/${reg.chat}`).get()).data();
  if (live?.turn_id === reg.turn && live.status !== 'running') {
    const aps = activityEvent(null, live);
    if (aps) await deliverActivity(phone, reg.device, reg.chat, reg.turn, aps);
  }
});

exports.completionPush = onDocumentCreated({
  document: 'users/{uid}/notifications/{eventId}', region: 'europe-west3', retry: true,
  minInstances: 0, maxInstances: 3, concurrency: 1,
  memory: '256MiB', cpu: 'gcf_gen1', timeoutSeconds: 60,
}, async (event) => {
  // Stop retrying after a day, including persistent provider errors.
  if (notificationExpired(event.time)) return;
  const { uid, eventId } = event.params;
  let payload;
  try {
    payload = notificationPayload(uid, eventId, event.data?.data());
  } catch {
    // Invalid documents cannot succeed on retry.
    console.warn('Ignoring invalid completion event', eventId);
    return;
  }
  if (payload === null) return;
  const db = getFirestore();
  const phones = await db.collection(`users/${uid}/phones`).get();
  if (phones.empty) console.warn('Push has no registered devices', { eventId });
  await Promise.all(phones.docs.map(async (phone) => {
    const fid = phone.get('fid');
    if (typeof fid !== 'string' || !fid) return;
    const fingerprint = createHash('sha256').update(fid).digest('hex');
    const delivery = event.data.ref.collection('deliveries').doc(fingerprint);
    if ((await delivery.get()).exists) return;
    try {
      const messageId = await getMessaging().send({ ...payload, fid });
      // FCM is at-least-once. The stable Android tag replaces a possible retry
      // notification if the process dies between send and this receipt.
      await delivery.set({ sent_at: Date.now(), message_id: messageId, platform: phone.get('platform') || 'unknown' });
      console.info('Push accepted by FCM', { eventId, platform: phone.get('platform') || 'unknown' });
    } catch (error) {
      console.error('Push delivery failed', { eventId, platform: phone.get('platform') || 'unknown', code: error.code || 'unknown' });
      if (['messaging/installation-id-not-registered', 'messaging/registration-token-not-registered', 'messaging/invalid-registration-token'].includes(error.code)) {
        await db.runTransaction(async (transaction) => {
          const current = await transaction.get(phone.ref);
          if (current.get('fid') === fid) transaction.delete(phone.ref);
        });
        return;
      }
      throw error;
    }
  }));
});
