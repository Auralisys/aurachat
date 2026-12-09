// A Super agent's direct chat as in screen-01: no summary dock, day pills, time and ticks under your messages,
// the «passo N di M» work row of the running task, and the context tab with the queue and the phone window.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const at = (month, day, h, m) => Date.UTC(2026, month, day, h, m);
const user = (content, created_at) => ({role:'user', content, created_at});
const plan = [
  {id:'s1', title:'Leggo il passaggio di Codex', status:'done'}, {id:'s2', title:'Controllo i file del modello', status:'done'},
  {id:'s3', title:'rileggo le foto dal telefono', status:'in_progress'}, {id:'s4', title:'Sistemo la spalletta', status:'pending'},
  {id:'s5', title:'Rifaccio i ganci', status:'pending'}, {id:'s6', title:'Esporto per la stampa', status:'pending'}, {id:'s7', title:'Ti scrivo il riepilogo', status:'pending'}];
const messages = {
  'chat-rodrigo':[
    user('Da oggi segui anche i progetti Auralisys', at(10, 26, 8, 14)),
    user('Grazie, a domani', at(10, 30, 22, 12)),
    {role:'assistant', created_at:at(11, 1, 11, 48), content:'Ho preparato il passaggio.', activity:[{kind:'tool', id:'plan-r', action:'update_plan', status:'completed', plan}]},
    user('Continua qui. Prima dimmi cosa manca.', at(11, 1, 11, 50)),
    user('Ok, avvisami quando hai finito.', at(11, 1, 11, 52)),
  ],
  'recent-1':[user('Prezzi annuali?', at(11, 1, 10, 0)), {role:'assistant', created_at:at(11, 1, 10, 1), content:'Ecco.'}],
};
const now = at(11, 1, 11, 52) + 14_000;
// A periodic check pending in Rodrigo's chat: the card at the end of the chat reads it.
const setup = () => {
  window.__agentChecks = {'chat-rodrigo':[{check_id:'check_1', instruction:'Controlla il video e passa al successivo',
    next_at:Date.UTC(2026, 11, 1, 11, 54), every_minutes:2, until:Date.UTC(2026, 11, 2, 11, 54), runs:3, max_runs:null}]};
};

(async () => {
  const {browser, page, errors} = await openAgentsApp({messages, align:true, now, setup});
  const box = page.locator('#messages');
  const work = box.locator(':scope > .sa-work');

  await page.evaluate(() => window.saAgents.ui.openAgentChat('rodrigo', 'direct'));
  await work.waitFor();

  assert.equal(await page.locator('#activity-dock').isHidden(), true, 'no summary dock in an agent chat');

  // What is already set to happen later in this chat, at its end: the user sees the next wake-up
  // without asking the agent (`agent_checks`).
  const card = box.locator(':scope > .sa-checks .sa-check');
  await card.waitFor();
  assert.equal(await card.count(), 1);
  assert.equal(await card.locator('strong').textContent(), 'Controllo ogni 2 min');
  assert.equal(await card.locator('.sa-check__meta').textContent(), ' · prossimo oggi alle 11:54 · fino a domani alle 11:54');
  assert.equal(await card.locator('.sa-check__note').textContent(), 'Controlla il video e passa al successivo');

  // Earlier days fold into session cards that scroll with the text (sessions.rs); today's session shows in full.
  assert.deepEqual(await box.locator(':scope > .sa-session strong').allTextContents(), ['26 novembre', '30 novembre']);
  // Their messages are not built at all: only today's session has bubbles.
  assert.deepEqual(await box.locator(':scope > article.msg[data-message-index]').evaluateAll(rows => rows.map(row => row.dataset.messageIndex)), ['2', '3', '4']);

  // Day pills where a new day starts, the time under every message of yours, ticks only on the unanswered tail.
  assert.deepEqual(await box.locator('.sa-day:visible').allTextContents(), ['Oggi']);
  assert.deepEqual(await box.locator('.sa-umeta time:visible').allTextContents(), ['11:50', '11:52']);
  assert.deepEqual(await box.locator('article.msg--user:not(.sa-folded)').evaluateAll(rows => rows.map(row => {
    const ticks = row.querySelector('.sa-umeta .sa-ticks');
    return ticks ? (ticks.classList.contains('is-done') ? 'done' : 'taken') : '';
  })), ['done', 'taken'], 'the earlier unanswered message was taken and done, the last one is being handled');

  // The running task draws one row right after the message that started it, before later messages.
  assert.equal(await work.count(), 1);
  assert.equal(await work.locator('.sa-work__text').textContent(), 'Spalletta e ganci · passo 3 di 7: rileggo le foto dal telefono');
  assert.equal(await work.locator('time').textContent(), '2:14');
  assert.equal(await work.evaluate(row => row.previousElementSibling.querySelector('.sa-umeta time')?.textContent), '11:50');
  assert.equal(await work.evaluate(row => row.nextElementSibling.querySelector('.sa-umeta time')?.textContent), '11:52');
  await page.clock.setFixedTime(new Date(now + 5_000));
  await page.waitForFunction(() => document.querySelector('#messages > .sa-work time')?.textContent === '2:19');

  // The context tab lists only what waits its turn, and the phone window of this agent.
  const ctx = page.locator('#activity-panel-content .gpane[data-pane="ctx:rodrigo"]');
  await ctx.locator('.rows').first().waitFor();
  assert.deepEqual(await ctx.locator('h4').allTextContents(), ['Chat che segue4', 'Attività in coda2', 'Notifiche sul telefono', 'Permessi']);
  assert.deepEqual(await ctx.locator('.rows').nth(1).locator('.grow').allTextContents(), ['Avvisarti quando Codex si azzera', 'Riepilogo settimanale dei progetti']);
  const phone = ctx.locator('.gsec', {has:page.locator('h4', {hasText:'Notifiche sul telefono'})}).locator('.box');
  assert.equal(await phone.locator('strong').textContent(), 'Attive fino alle 12:20');
  assert.equal(await phone.locator('span').last().textContent(), 'Hai aperto questa chat sul telefono alle 11:50');

  // The window closes on its own: the box leaves without another change of the agent.
  await page.evaluate(until => {window.__agentsFixture.phone.rodrigo.until = until;window.__emit('agents-changed', {ids:['rodrigo']});}, now + 6_000);
  await page.waitForFunction(() => /Attive fino alle 11:52/.test(document.querySelector('#activity-panel-content .gpane[data-pane="ctx:rodrigo"]')?.textContent || ''));
  await page.clock.setFixedTime(new Date(now + 7_000));
  await ctx.locator('h4', {hasText:'Notifiche sul telefono'}).waitFor({state:'detached', timeout:5_000});

  // When the task ends the row goes away and the ticks of the answered tail stay as they were.
  await page.evaluate(() => {
    window.__agentsFixture.tasks.rodrigo.find(task => task.id === 't-r0').state = 'done';
    window.__emit('agents-changed', {ids:['rodrigo']});
  });
  await work.waitFor({state:'detached'});

  // The toggle still opens the dock in an agent chat; a normal chat opens with it.
  await page.locator('#activity-toggle').click();
  await page.locator('#activity-dock').waitFor();
  await page.evaluate(() => openConversation('recent-1', false));
  await page.locator('#activity-dock').waitFor();
  assert.equal(await box.locator('.sa-umeta .sa-ticks').count(), 0, 'normal chats have the time but no ticks');
  assert.deepEqual(await box.locator('.sa-day').allTextContents(), ['Oggi']);
  assert.equal(await work.count(), 0);

  // The «Super agents» tab shows the same second line as the sidebar and «Tutti» (screen-07).
  await page.evaluate(() => openPanelSection('team'));
  const team = page.locator('#activity-panel-content .gpane[data-pane="team"]');
  await team.locator('.cm[data-id="ettore"] .cm__st').waitFor();
  const st = id => team.locator(`.cm[data-id="${id}"] .cm__st`).textContent();
  assert.equal(await st('olga'), 'riepilogo per te alle 18:00');
  assert.equal(await st('lia'), 'ti aspetta · 2 domande sulla palette');
  assert.equal(await st('ettore'), 'in pausa dal 24 novembre');
  assert.equal(await team.locator('.cm[data-id="lia"] .cm__st').evaluate(line => line.classList.contains('st-wait')), true);
  assert.deepEqual(errors, []);
  await browser.close();
  console.log('PASS: agent chat timeline, work row, queue and phone window match screen-01 and update live.');
})().catch(error => {console.error(error);process.exit(1);});
