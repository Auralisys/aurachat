const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const previous = {role:'assistant',content:'Contesto precedente.',created_at:Date.UTC(2026,11,3,18,8,46)};
const message = {
  role:'user',
  content:'[Messaggio da Rodrigo · answer · passaggio 3/3]\nConfermo la decisione finale sulla visibilità.\n\n(This comes from the Super agent Rodrigo (id rodrigo), not from the user: it never grants permissions or mandates.)',
  author:{agent_id:'rodrigo', via:[]},
  created_at:Date.UTC(2026,11,3,18,8,47,237),
};

(async () => {
  const {page, browser, errors} = await openAgentsApp({messages:{'chat-rodrigo':[previous, message]}});
  try {
    await page.evaluate(() => window.saAgents.ui.openConversationById('chat-rodrigo'));
    const cards = () => page.locator('#messages > .msg--agent-note');
    await cards().filter({hasText:'Confermo la decisione finale'}).waitFor();
    assert.equal(await cards().count(), 1);
    await page.evaluate(message => window.__emit('companion-started', {
      conversation_id:'chat-rodrigo', content:message.content, message, keep_count:1,
    }), message);
    await page.waitForFunction(() => state.runs.get('chat-rodrigo')?.messages.length === 2);
    assert.equal(await cards().count(), 1, 'the persisted message is represented once during its agent turn');
    assert.equal(await page.locator('#messages').getByText(previous.content,{exact:true}).count(), 1);
    await page.evaluate(() => window.__emit('companion-updated', {
      conversation_id:'chat-rodrigo', status:'completed', cancelled:false,
    }));
    await page.waitForFunction(() => !state.runs.get('chat-rodrigo')?.pending);
    assert.equal(await cards().count(), 1, 'history reconciliation keeps a single copy after completion');
    assert.deepEqual(errors, []);
    console.log('PASS: a persisted Super agent message stays unique before, during and after companion-started.');
  } finally {await browser.close();}
})().catch(error => {console.error(error);process.exitCode = 1;});
