const test = require('node:test');
const assert = require('node:assert/strict');
const {activityEvent, activityMessage} = require('./turn-activity');
const run = {turn_id:'t', updated_at:120_001, status:'running', content:'Risposta', reasoning:'privato'};

test('running updates follow the minute boundary and expose only public reply text', () => {
  const aps = activityEvent({...run, updated_at:119_000}, run, 120_003);
  assert.deepEqual(aps, {timestamp:119,event:'update','content-state':{phase:'running',preview:'Risposta'},'stale-date':220});
  assert.equal(activityEvent(run, {...run, updated_at:120_002}, 120_003), null);
});
test('all terminal states stop the timer and retain a short final card without preview', () => {
  for (const phase of ['completed','cancelled','failed']) {
    const end = {...run, status:phase};
    assert.deepEqual(activityEvent(run, end, 120_003), {
      timestamp:120,event:'end','content-state':{phase,preview:''},'dismissal-date':420,
    });
    assert.equal(activityEvent(end, end, 120_003), null);
    assert.equal(activityEvent(end, {...run, updated_at:180_001}, 180_001), null);
    assert.ok(activityEvent(run, end, 120_003).timestamp > activityEvent(null, run, 120_003).timestamp);
    assert.equal(activityEvent(null, end, 600_000)['dismissal-date'], 420);
    assert.equal(activityEvent(null, end, 30_000_000), null);
  }
});
test('a live update only addresses the registered iPhone, PC, chat and turn', () => {
  const phone = {fid:'installation',platform:'ios',live_activity:{token:'ab'.repeat(32),device:'pc',chat:'c',turn:'t'}};
  const aps = activityEvent(null,run,120_003);
  assert.equal(activityMessage(phone,'pc','c','t',aps).apns.liveActivityToken,phone.live_activity.token);
  for (const args of [['other','c','t'],['pc','other','t'],['pc','c','other']]) assert.equal(activityMessage(phone,...args,aps),null);
  assert.equal(activityMessage({...phone,platform:'android'},'pc','c','t',aps),null);
  assert.equal(activityMessage({platform:'ios', fid:'unopened-phone'},'pc','c','t',aps),null);
  assert.equal(activityMessage(phone,'pc','c','t',{...aps,event:'start'}),null);
});
