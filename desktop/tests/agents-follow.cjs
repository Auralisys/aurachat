// Flow A: a project chat handed to an agent with `@` stays in its project and in Recenti, keeps its title beside
// «Seguita da …» and «Rilascia», names who wrote each message (also a boss asking for changes, which arrives as a
// user message), shows a boss reviewing there as typing, and draws each review outcome as one strip.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const at = minute => Date.UTC(2026, 11, 1, 11, minute);
const by = agent_id => ({agent_id, via:[]});
const review = (id, agent_id, name, status, extra = {}) =>
  [{kind:'card', id, at:at(40), card:{type:'review', id, agent_id, name, status, round:2, max_rounds:3, ...extra}}];
const chat = {id:'proj-follow', title:'Fix login centro cinofilo', type:'chat', agent_id:'bruno', updated_at:at(45), messages:[
  {role:'user', content:'@Bruno sistema il login, poi fallo rivedere', created_at:at(30)},
  {role:'assistant', content:'Fatto: il login ora regge il refresh.', created_at:at(32), author:by('bruno')},
  {role:'user', content:'[Revisione di Rodrigo · giro 1/3] Da rivedere.\nManca il test.', created_at:at(34), author:by('rodrigo')},
  {role:'assistant', content:'Approvato.', created_at:at(38), author:by('rodrigo'), activity:review('rv-1', 'rodrigo', 'Rodrigo', 'approved')},
  {role:'assistant', content:'Pronto per il tuo controllo.', created_at:at(40), author:by('bruno'),
    activity:review('rv-2', 'bruno', 'Bruno', 'ready', {approved_by:['Rodrigo'], skipped:['Ettore']})},
  {role:'assistant', content:'La revisione non ha un esito chiaro: serve la tua decisione.', created_at:at(44), author:by('olga'),
    activity:review('rv-3', 'olga', 'Olga', 'stuck', {reason:'unclear'})},
]};

(async () => {
  const {browser, page, errors} = await openAgentsApp({projectChats:[chat], setup:() => {
    window.__agentsFixture.agents.find(agent => agent.id === 'rodrigo').activity = {kind:'typing', conversation_id:'proj-follow'};
  }});
  const title = 'Fix login centro cinofilo';

  // Still a project chat: listed under its project and in Recenti, not hidden as an agent's own chat.
  await page.locator('.tree-project[data-project-id="p"]').getByText(title).first().waitFor();
  assert.ok(await page.locator('#recent-chats').getByText(title).count() >= 1, 'a followed chat stays in Recenti');

  await page.evaluate(() => window.saAgents.ui.openConversationById('proj-follow'));
  const follow = page.locator('.sa-chat-head.sa-follow');
  await follow.waitFor();
  assert.equal(await page.locator('#conversation-title').isVisible(), true, 'the chat keeps its own title');
  assert.equal(await page.locator('#conversation-title').textContent(), title);
  assert.equal(await page.locator('#view-chat').evaluate(view => view.classList.contains('sa-agent-chat')), false);
  assert.equal(await follow.locator('.sa-follow__who').textContent(), 'Seguita da Bruno');
  assert.equal(await page.locator('#activity-dock').isVisible(), true, 'the summary dock shows as in any project chat');

  // Who wrote what: your messages stay plain, the boss's request for changes carries its name.
  const box = page.locator('#messages');
  assert.deepEqual(await box.locator(':scope > article').evaluateAll(rows => rows.map(row => row.querySelector(':scope > .sa-mhead strong')?.textContent || '')),
    ['', 'Bruno', 'Rodrigo', 'Rodrigo', 'Bruno', 'Olga']);
  await box.locator(':scope > .sa-typing', {hasText:'Rodrigo sta scrivendo'}).waitFor();

  // Each review outcome is one strip; the words stay in the message.
  assert.deepEqual(await box.locator('.sa-card.sa-review').evaluateAll(cards => cards.map(card => [...card.children].map(part => part.textContent.trim()))), [
    ['Approvato', 'giro 2 di 3'],
    ['Revisione completata', 'Approvato da Rodrigo', 'Saltati: Ettore (in pausa o senza budget)', 'giro 2 di 3'],
    ['Esito non chiaro', 'giro 2 di 3'],
  ]);

  // «Rilascia» gives the chat back: the header goes, the authors of past messages stay.
  await follow.getByRole('button', {name:'Rilascia'}).click();
  await follow.waitFor({state:'detached'});
  assert.deepEqual(await page.evaluate(() => window.__agentsFixture.calls.filter(([cmd]) => cmd === 'agent_release_chat')),
    [['agent_release_chat', {conversation_id:'proj-follow'}]]);
  assert.equal(await box.locator(':scope > article .sa-mhead').count(), 5);
  assert.equal(await box.locator(':scope > .sa-typing').count(), 0, 'nobody follows the chat any more');

  assert.deepEqual(errors, []);
  await browser.close();
  console.log('PASS: a followed project chat keeps its place and title, names its authors, shows reviews and can be released.');
})().catch(error => {console.error(error);process.exit(1);});
