// A Super agent's direct chat grows for months: twelve sessions and hundreds of messages. Opening it must build
// only the session on screen — the earlier ones are cards — and opening a card must not read the chat again.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const DAYS = 12, PER_DAY = 40;
const at = (day, h, m) => Date.UTC(2026, 10, day, h, m);
const history = [];
for (let day = 0; day < DAYS; day++) {
  for (let i = 0; i < PER_DAY / 2; i++) {
    const when = at(1 + day, 9, i * 2);
    history.push({role:'user', content:`Richiesta ${day}-${i}`, created_at:when});
    history.push({role:'assistant', content:`Risposta ${day}-${i}`, created_at:when + 60_000,
      activity:[{kind:'usage', at:when + 60_000, prompt_tokens:80, completion_tokens:20, total_tokens:100, requests:1, cost_usd:.01}]});
  }
}
const now = at(DAYS, 20, 0);

(async () => {
  const {browser, page, errors} = await openAgentsApp({messages:{'chat-rodrigo':history}, align:true, now});
  const box = page.locator('#messages');
  const cards = box.locator(':scope > .sa-session');
  const bubbles = box.locator(':scope > article.msg[data-message-index]');
  const indexes = () => bubbles.evaluateAll(rows => rows.map(row => Number(row.dataset.messageIndex)));

  await page.evaluate(() => window.saAgents.ui.openAgentChat('rodrigo', 'direct'));
  await cards.first().waitFor();

  // Eleven earlier days are cards; only the last day's messages exist in the DOM.
  assert.equal(await cards.count(), DAYS - 1);
  assert.deepEqual(await indexes(), Array.from({length:PER_DAY}, (_, i) => (DAYS - 1) * PER_DAY + i),
    'opening the chat builds the current session only, never the whole history');
  assert.equal(await page.evaluate(() => state.messages.length), DAYS * PER_DAY, 'the history itself is all there');
  assert.deepEqual(await box.evaluate((node, days) => [...node.children].slice(0, days).map(child => child.className.includes('sa-session') ? 'card' : child.dataset.messageIndex), DAYS),
    [...Array(DAYS - 1).fill('card'), String((DAYS - 1) * PER_DAY)], 'the cards keep their order above the session on screen');

  // Opening an earlier session shows that session alone, read from what is already in memory.
  const reads = () => page.evaluate(() => window.__reads);
  await page.evaluate(() => {
    window.__reads = 0;
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = (cmd, args) => {if (cmd === 'get_conversation') window.__reads++;return invoke(cmd, args);};
  });
  await cards.nth(3).click();
  await box.locator(':scope > .sa-session-bar').waitFor();
  assert.deepEqual(await indexes(), Array.from({length:PER_DAY}, (_, i) => 3 * PER_DAY + i), 'a card opens its own session, and nothing else');
  assert.equal(await reads(), 0, 'an earlier session is already in memory: no second read of the chat');

  await page.locator('.sa-session-bar button').first().click();
  await cards.first().waitFor();
  assert.deepEqual(await indexes(), Array.from({length:PER_DAY}, (_, i) => (DAYS - 1) * PER_DAY + i));
  assert.equal(await reads(), 0);

  assert.deepEqual(errors, []);
  console.log(`PASS: ${DAYS * PER_DAY} messages in ${DAYS} sessions open as ${PER_DAY} bubbles plus cards, and a card opens its session without reading the chat again.`);
  await browser.close();
})().catch(error => {console.error(error);process.exit(1);});
