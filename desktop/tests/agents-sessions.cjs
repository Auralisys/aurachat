// A Super agent's direct chat split into sessions (super_agents/sessions.rs): earlier days and closed sessions fold
// into cards that scroll with the text, a card opens only its session with its own usage, «Chiudi sessione» ends one.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const at = (month, day, h, m) => Date.UTC(2026, month, day, h, m);
const usage = (tokens, cost, when) => ({kind:'usage', at:when, prompt_tokens:tokens * .8, completion_tokens:tokens * .2, total_tokens:tokens, requests:1, cost_usd:cost});
const user = (content, created_at) => ({role:'user', content, created_at});
const reply = (content, created_at, ...activity) => ({role:'assistant', content, created_at, activity});
const messages = {
  'chat-rodrigo':[
    user('Prepara il listino di novembre', at(10, 29, 9, 0)),
    reply('Fatto.', at(10, 29, 9, 2), usage(1000, .01, at(10, 29, 9, 2))),
    user('Controlla le fatture   di ottobre', at(10, 30, 10, 0)),
    reply('Tutte pagate.', at(10, 30, 10, 4), usage(2000, .02, at(10, 30, 10, 4)), {kind:'session', action:'close', at:at(10, 30, 10, 5)}),
    user('Ora il riepilogo per Stefano', at(10, 30, 15, 0)),
    reply('Eccolo.', at(10, 30, 15, 5), usage(3000, .03, at(10, 30, 15, 5))),
    user('Buongiorno, novità?', at(11, 1, 11, 40)),
    reply('Nessuna.', at(11, 1, 11, 41), usage(500, .005, at(11, 1, 11, 41))),
  ],
  'recent-1':[user('Prezzi annuali?', at(10, 29, 10, 0)), reply('Ecco.', at(11, 1, 10, 1))],
};
const now = at(11, 1, 12, 0);

(async () => {
  const {browser, page, errors} = await openAgentsApp({messages, align:true, now});
  const box = page.locator('#messages');
  const cards = box.locator(':scope > .sa-session');
  const bar = box.locator(':scope > .sa-session-bar');
  const close = page.locator('.sa-chat-head [data-sa-key="session-close"]');
  const summary = page.locator('#context-summary');
  const shown = () => box.locator(':scope > article.msg[data-message-index]').evaluateAll(rows => rows.filter(row => row.checkVisibility()).map(row => Number(row.dataset.messageIndex)));
  const usageText = (tokens, cost) => page.evaluate(([tokens, cost]) => `${formatTokens(tokens)} · ${formatUsd(cost)}`, [tokens, cost]);

  await page.evaluate(() => window.saAgents.ui.openAgentChat('rodrigo', 'direct'));
  await cards.nth(2).waitFor();

  // One chat: two days and a session closed by hand become cards placed where each session starts.
  assert.deepEqual(await cards.locator('strong').allTextContents(), ['29 novembre', '30 novembre · 10:00–10:04', '30 novembre · 15:00–15:05']);
  assert.deepEqual(await cards.locator('.sa-session__meta').allTextContents(),
    [`2 messaggi · ${await usageText(1000, .01)}`, `2 messaggi · ${await usageText(2000, .02)}`, `2 messaggi · ${await usageText(3000, .03)}`]);
  assert.equal(await cards.nth(1).locator('.sa-session__text').textContent(), 'Controlla le fatture di ottobre');
  // Earlier sessions are cards only: their messages are never built, so the chat opens with the session on screen alone.
  assert.deepEqual(await box.evaluate(node => [...node.children].map(child => child.className.includes('sa-session') ? 'card' : child.dataset.messageIndex).filter(Boolean)),
    ['card', 'card', 'card', '6', '7']);
  assert.equal(await cards.first().evaluate(card => getComputedStyle(card).position), 'static', 'earlier sessions scroll with the text');
  assert.deepEqual(await shown(), [6, 7]);
  assert.deepEqual(await box.locator('.sa-day:visible').allTextContents(), ['Oggi']);

  // The usage chip follows the session on screen.
  assert.equal(await summary.textContent(), await usageText(500, .005));
  assert.match(await page.locator('#context-info summary').getAttribute('aria-label'), /· Oggi:/);
  await page.locator('#context-info summary').click();
  assert.deepEqual(await page.locator('#context-details .usage-section__title').allTextContents(), ['Questa sessione · Oggi']);
  await page.keyboard.press('Escape');

  // A card opens only its session, from its start, with what it cost.
  await cards.nth(2).click();
  await bar.waitFor();
  assert.deepEqual(await shown(), [4, 5]);
  assert.equal(await cards.count(), 0);
  assert.equal(await bar.locator('strong').textContent(), '30 novembre · 15:00–15:05');
  assert.equal(await bar.locator('button').evaluate(button => button === document.activeElement), true);
  assert.equal(await box.evaluate(node => node.scrollTop), 0);
  assert.deepEqual(await box.locator('.sa-day:visible').allTextContents(), ['30 novembre']);
  assert.equal(await summary.textContent(), await usageText(3000, .03));
  assert.match(await page.locator('#context-info summary').getAttribute('aria-label'), /· 30 novembre · 15:00–15:05:/);
  assert.equal(await close.count(), 0, 'an earlier session cannot be closed again');

  // Back to the chat: the cards return and focus goes back to the card that was opened.
  await bar.locator('button').click();
  await bar.waitFor({state:'detached'});
  assert.equal(await cards.count(), 3);
  assert.equal(await cards.nth(2).evaluate(card => card === document.activeElement), true);
  assert.deepEqual(await shown(), [6, 7]);
  assert.equal(await summary.textContent(), await usageText(500, .005));

  // A full session closes by itself: its reply stays in view until the next message.
  await page.evaluate(() => {state.messages.at(-1).activity.push({kind:'session', action:'close', auto:true, at:Date.now()});renderMessages();});
  assert.equal(await cards.count(), 3);
  assert.deepEqual(await shown(), [6, 7]);
  await page.evaluate(() => {state.messages.at(-1).activity.pop();renderMessages();});

  // «Chiudi sessione»: today's session folds too and the chat waits for the next message.
  await page.evaluate(() => state.messages.at(-1).activity.push({kind:'tool', id:'old-plan', action:'update_plan', status:'completed',
    plan:[{id:'a', title:'Passo vecchio', status:'in_progress'}]}));
  assert.equal(await page.evaluate(() => planItems().length), 1);
  await close.click();
  await cards.nth(3).waitFor();
  assert.deepEqual(await page.evaluate(() => planItems()), [], 'a closed session keeps its plan to itself');
  assert.deepEqual(await page.evaluate(() => window.__agentsFixture.calls.filter(([cmd]) => cmd === 'agent_close_session')), [['agent_close_session', {conversation_id:'chat-rodrigo'}]]);
  assert.equal(await cards.nth(3).locator('strong').textContent(), 'Oggi');
  assert.deepEqual(await shown(), []);
  assert.equal(await close.count(), 0);
  assert.match(await summary.textContent(), /^0 token/);

  // A new message of yours starts the new session and leaves an open earlier one.
  await cards.first().click();
  await bar.waitFor();
  await page.evaluate(() => {state.messages.push({role:'user', content:'Nuovo giro', created_at:Date.now()});renderMessages();});
  await bar.waitFor({state:'detached'});
  assert.equal(await cards.count(), 4);
  assert.deepEqual(await shown(), [8]);

  // Only a Super agent's direct chat is split.
  await page.evaluate(() => openConversation('recent-1', false));
  await box.locator(':scope > article.msg').first().waitFor();
  assert.equal(await cards.count(), 0);
  assert.deepEqual(await shown(), [0, 1]);

  assert.deepEqual(errors, []);
  await browser.close();
  console.log('PASS: direct chat sessions fold into scrolling cards, open alone with their usage and close on demand.');
})().catch(error => {console.error(error);process.exit(1);});
