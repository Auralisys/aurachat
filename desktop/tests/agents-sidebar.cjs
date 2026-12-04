// Super agents in the sidebar: the 3 most recently used, live rows (typing, activity, unread, ticks), agent
// chats kept out of Progetti/Recenti, «Nuova chat» as the + of Recenti, the agent chat header and message authors.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

(async () => {
  const now = Date.UTC(2026, 11, 1, 11, 52);
  const messages = {
    'chat-rodrigo':[{role:'user', content:'Come va?', created_at:now - 120_000}, {role:'assistant', content:'Riprendo «Spalletta e ganci».', created_at:now - 60_000}],
    'recent-1':[{role:'user', content:'Chiedi a Greta', created_at:now - 300_000},
      {role:'assistant', content:'La PR #214 è a posto.', created_at:now - 240_000, author:{agent_id:'greta', via:['rodrigo']}}],
  };
  const projectChats = ['active', 'finished'].map(id => ({
    id, title:`Project child ${id}`, origin:'agent', task_id:'same-root', type:'chat', agent_id:'rodrigo', messages:[],
  }));
  const {browser, page, errors, locales} = await openAgentsApp({messages, projectChats, reducedMotion:'reduce',
    setup:() => {
      Object.defineProperty(document, 'hasFocus', {configurable:true, value:() => false});
      window.__agentsFixture.agents.find(a => a.id === 'rodrigo').active_chat_ids = ['active'];
    }});
  const rows = page.locator('#sa-agent-list .sa-agent');
  const names = () => rows.locator('.sa-agent__name').allTextContents();
  const row = id => page.locator(`[data-sa-key="row-${id}"]`);

  assert.deepEqual(await names(), ['Rodrigo', 'Greta', 'Lia'], 'the 3 most recently used agents');
  assert.match(await row('rodrigo').locator('.sa-agent__sub').textContent(), /sta scrivendo/);
  assert.equal(await row('rodrigo').locator('.sa-badge').textContent(), '2');
  assert.equal(await row('rodrigo').locator('.sa-agent__time').textContent(), '11:52');
  assert.equal(await row('greta').locator('.sa-ticks').count(), 1, 'the user\'s last message shows its ticks');
  assert.match(await row('lia').locator('.sa-agent__sub').textContent(), /^ti aspetta · Due domande sulla palette/);
  assert.equal(await row('rodrigo').locator('.agent-avatar .agent-presence').count(), 1, 'avatar with status dot');
  assert.equal(await row('lia').locator('.agent-avatar .agent-presence.wait').count(), 1);

  const section = page.locator('#sa-sidebar'), header = section.locator('summary');
  const actions = header.locator('.section-actions');
  const opacity = () => actions.evaluate(el => getComputedStyle(el).opacity);
  const fill = id => row(id).evaluate(el => getComputedStyle(el).backgroundColor);
  await page.locator('.sidebar__brand').hover();
  assert.equal(await opacity(), '0');
  assert.equal(await fill('greta'), 'rgba(0, 0, 0, 0)');
  await row('greta').hover();
  assert.equal(await fill('greta'), 'rgba(255, 255, 255, 0.027)');
  assert.equal(await fill('lia'), 'rgba(0, 0, 0, 0)');
  await header.hover();assert.equal(await opacity(), '1');
  assert.equal(await fill('greta'), 'rgba(0, 0, 0, 0)');
  await page.locator('.sidebar__brand').hover();
  await header.focus();await page.keyboard.press('Tab');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'sa-all');
  assert.equal(await opacity(), '1');
  assert.equal(await page.locator('.sidebar__actions').count(), 0);
  assert.equal(await page.locator('#recents-section .section-actions #btn-new-chat').count(), 1);

  // Agent chats (direct, training, team) stay out of Recenti and Progetti.
  const recents = await page.locator('#recent-chats').textContent();
  assert.equal(await page.locator('#recent-chats, #sidebar-tree').getByText(/Project child/).count(), 0);
  assert.deepEqual(await page.locator('.sa-child').allTextContents(), ['Project child active']);
  assert.match(recents, /Prezzi annuali/);
  for (const hidden of ['Rodrigo', 'Addestramento', 'Gestione squadra']) assert.equal(recents.includes(hidden), false, hidden);

  // Live: activity events change one row in place, agents-changed reorders.
  await page.evaluate(() => window.__emit('super-agent-activity', {id:'greta', activity:{kind:'typing'}}));
  await page.waitForFunction(() => /sta scrivendo/.test(document.querySelector('[data-sa-key="row-greta"] .sa-agent__sub').textContent));
  await page.evaluate(() => window.__emit('super-agent-activity', {id:'rodrigo', activity:{kind:'working', step:2, steps:5}}));
  await page.waitForFunction(() => /passo 2 di 5/.test(document.querySelector('[data-sa-key="row-rodrigo"] .sa-agent__sub').textContent));
  assert.equal(await row('rodrigo').locator('.agent-dots i').count(), 3);
  assert.equal(await row('rodrigo').locator('.agent-dots i').first().evaluate(el => getComputedStyle(el).animationName), 'none');
  await header.locator('.section-label').click();
  assert.equal(await row('greta').isVisible(), false);
  await page.evaluate(() => {
    const bruno = window.__agentsFixture.agents.find(agent => agent.id === 'bruno');
    Object.assign(bruno, {last_used_at:window.__agentsFixture.now + 60_000, unread:3});
    window.__emit('agents-changed', {ids:['bruno']});
  });
  await page.waitForFunction(() => document.querySelector('#sa-agent-list .sa-agent .sa-agent__name')?.textContent === 'Bruno');
  assert.deepEqual(await names(), ['Bruno', 'Rodrigo', 'Greta']);
  assert.equal(await row('bruno').locator('.sa-badge').textContent(), '3');
  assert.equal(await row('bruno').locator('.sa-agent__time').textContent(), '11:53');
  assert.equal(await section.evaluate(el => el.open), false, 'a roster refresh leaves the section closed');
  await header.hover();await page.click('#sa-all');await page.locator('#view-agents').waitFor();
  assert.equal(await section.evaluate(el => el.open), false);
  await header.hover();await page.click('#sa-hire');await page.locator('#sa-set-name').waitFor();
  assert.equal(await section.evaluate(el => el.open), false);
  await header.focus();await page.keyboard.press('Enter');
  assert.equal(await row('rodrigo').isVisible(), true);

  // Direct chat: header with role and follows, «Addestramento» switches to the training chat and back.
  await page.evaluate(() => {delete document.hasFocus;});
  await row('rodrigo').click();
  const head = page.locator('#view-chat .sa-chat-head');
  await head.waitFor();
  assert.equal(await head.locator('strong').textContent(), 'Rodrigo');
  assert.match(await head.locator('.sa-who > span').textContent(), /^Project Manager · segue 3 chat/);
  assert.equal(await row('rodrigo').getAttribute('aria-current'), 'page');
  await row('rodrigo').locator('.sa-badge').waitFor({state:'detached'});
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', {configurable:true, get:() => true});
    const agent = window.__agentsFixture.agents.find(a => a.id === 'rodrigo');
    agent.unread = 1;agent.active_chat_ids = [];
    window.__emit('agent-tasks-changed', {});
  });
  await row('rodrigo').locator('.sa-badge').waitFor();
  assert.equal(await page.locator('.sa-child').count(), 0);
  assert.equal(await page.locator('.sa-project-links [data-card-type="agent_project_chat"]').count(), 2);
  await page.evaluate(() => {delete document.hidden;document.dispatchEvent(new Event('visibilitychange'));});
  await row('rodrigo').locator('.sa-badge').waitFor({state:'detached'});
  const author = page.locator('#messages article.msg--assistant .sa-mhead');
  await author.first().waitFor();
  assert.equal(await author.first().locator('strong').textContent(), 'Rodrigo');
  assert.equal(await page.locator('#messages article.msg--assistant').first().getAttribute('aria-label'), 'Rodrigo');
  // Rodrigo is typing in this chat: the row sits under the last message; the composer addresses him.
  const typing = page.locator('#messages > .sa-typing');
  await typing.waitFor();
  assert.equal(await typing.textContent(), 'RRodrigo sta scrivendo');
  assert.equal(await page.evaluate(() => document.querySelector('#messages').lastElementChild.classList.contains('sa-typing')), true);
  assert.equal(await page.locator('#composer-input').getAttribute('data-placeholder'), 'Scrivi a Rodrigo…');
  await page.evaluate(() => window.__emit('super-agent-activity', {id:'rodrigo', activity:{kind:'idle'}}));
  await page.waitForFunction(() => !document.querySelector('#messages > .sa-typing'));
  await head.locator('[data-sa-key="head-chip"]').click();
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Addestramento · Rodrigo');
  assert.equal(await page.locator('#composer-input').getAttribute('data-placeholder'), 'Insegna qualcosa a Rodrigo…');
  assert.equal(await head.locator('[data-sa-key="head-chip"]').textContent(), locales['agents.chat.back']);
  assert.equal(await row('rodrigo').getAttribute('aria-current'), 'page', 'the training chat belongs to the same agent');
  await head.locator('[data-sa-key="head-chip"]').click();
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Rodrigo');

  // A normal chat has no agent header; an authored reply shows its author and the route.
  await page.locator('#recents-section > summary').click();
  await page.locator('#recent-chats').getByText('Prezzi annuali').click();
  await page.waitForFunction(() => !document.querySelector('#view-chat .sa-chat-head') && document.querySelector('#messages .sa-mhead'));
  assert.equal(await author.first().locator('strong').textContent(), 'Greta');
  assert.equal(await author.first().locator('small').textContent(), 'via Rodrigo');
  assert.equal(await row('rodrigo').getAttribute('aria-current'), null);
  assert.equal(await page.locator('#composer-input').getAttribute('data-placeholder'), locales['chat.placeholder']);

  await page.evaluate(() => {
    window.__agentsFixture.agents.find(a => a.id === 'rodrigo').unread = 1;
    window.__emit('agents-changed', {});
  });
  await row('rodrigo').locator('.sa-badge').waitFor();
  await page.evaluate(() => window.__emit('open-conversation', 'chat-rodrigo'));
  await row('rodrigo').locator('.sa-badge').waitFor({state:'detached'});
  await page.locator('.sa-project-links .sa-card').filter({hasText:'Project child finished'}).getByRole('button').click();
  assert.equal(await page.evaluate(() => state.activeConversationId), 'finished');

  // The + of Recenti opens a new empty chat.
  await page.locator('#recents-section > summary').hover();
  await page.click('#btn-new-chat');
  await page.waitForFunction(() => !document.querySelector('#messages article'));
  assert.equal(await page.locator('#view-chat .sa-chat-head').count(), 0);

  assert.deepEqual(errors, []);
  await browser.close();
  console.log('PASS: Super agents sidebar shows the last 3 agents live, hides agent chats from Progetti/Recenti and decorates agent chats.');
})().catch(error => {console.error(error);process.exit(1);});
