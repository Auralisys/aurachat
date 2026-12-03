// Organigramma: tree from reports_to, flows on the links, side panel «Posizione in squadra» with boss options
// (disabled reasons from agent_boss_options), backend errors (agent_cycle) reverting the select, moves, cadence,
// «Può scrivere a» from agent_route, and «Gestisci squadra» opening the team management chat.
const assert = require('node:assert/strict');
const {openAgentsApp, choose} = require('./fixtures/agents-app.cjs');

const calls = (page, cmd) => page.evaluate(name => window.__agentsFixture.calls.filter(([n]) => n === name).map(([, args]) => args), cmd);

(async () => {
  const {browser, page, errors, locales} = await openAgentsApp();
  const kids = id => page.locator(`.sa-org li[data-id="${id}"] > ul > li`).evaluateAll(items => items.map(li => li.dataset.id));
  const side = page.locator('#sa-side');

  await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
  await page.click('[data-sa-key="view-org"]');
  await page.locator('.sa-org').waitFor();
  assert.equal(await page.getAttribute('[data-sa-key="view-org"]', 'aria-selected'), 'true');
  assert.equal(await page.locator('.sa-org > li > .sa-onode.me b').textContent(), locales['agents.you']);
  assert.deepEqual(await page.locator('.sa-org > li > ul > li').evaluateAll(items => items.map(li => li.dataset.id)), ['olga']);
  assert.deepEqual(await kids('olga'), ['rodrigo', 'ettore']);
  assert.deepEqual(await kids('rodrigo'), ['greta', 'bruno', 'lia']);
  assert.match(await page.getAttribute('[data-sa-key="node-ettore"]', 'class'), /is-paused/);

  // Flows: ↓ open tasks from the boss, otherwise ↑ the time of the last report.
  const flow = id => page.locator(`.sa-org li[data-id="${id}"] > .sa-flow`);
  await page.waitForFunction(() => document.querySelectorAll('.sa-org .sa-flow').length >= 4);
  assert.equal(await flow('bruno').getAttribute('class'), 'sa-flow down');
  assert.equal(await flow('bruno').textContent(), '2');
  assert.equal(await flow('bruno').getAttribute('aria-label'), '2 attività affidate da Rodrigo, ancora aperte');
  assert.equal(await flow('greta').getAttribute('class'), 'sa-flow up');
  assert.equal(await flow('greta').textContent(), '11:40');
  assert.equal(await flow('rodrigo').textContent(), '11:52');
  assert.equal(await flow('olga').textContent(), 'ieri');
  assert.match(await flow('olga').getAttribute('aria-label'), /^Ultimo riepilogo per te: /);

  // The most recently used agent is selected by default.
  await side.locator('#sa-org-side-title').waitFor();
  assert.equal(await page.getAttribute('[data-sa-key="node-rodrigo"]', 'aria-pressed'), 'true');
  assert.equal(await side.locator('.sa-org-who b').textContent(), 'Rodrigo');
  assert.deepEqual(await side.locator('.sa-org-who > div > span').allTextContents(), ['Project Manager', 'Livello 2 · 3 collaboratori']);
  assert.deepEqual(await side.locator('.sa-tags li').allTextContents(), ['pianificazione', 'consegne']);
  assert.deepEqual(await side.locator('[data-sa-known] .sa-grow').allTextContents(), ['Spalletta e ganci']);
  assert.deepEqual(await side.locator('.sa-rows:not([data-sa-known]) .sa-row .sa-grow').allTextContents(), ['Greta', 'Bruno', 'Lia']);
  await page.waitForFunction(() => !document.querySelector('#sa-org-boss').disabled);
  const options = await page.locator('#sa-org-boss-native option').evaluateAll(list => list.map(o => [o.value, o.textContent, o.disabled]));
  assert.deepEqual(options.filter(([, , disabled]) => disabled).map(([value, label]) => [value, label]),
    [['greta', 'Greta · Revisione codice · nel suo ramo'], ['bruno', `Bruno · ${await page.evaluate(() => window.__agentsFixture.agents.find(a => a.id === 'bruno').role)} · nel suo ramo`],
      ['lia', `Lia · ${await page.evaluate(() => window.__agentsFixture.agents.find(a => a.id === 'lia').role)} · nel suo ramo`]]);
  assert.equal(await page.inputValue('#sa-org-boss-native'), 'olga');
  assert.equal(options[0][1], locales['agents.boss.none']);
  // «Riporta a» opens as an in-app list that stays inside the window, with avatars and the disabled branch greyed out.
  await page.click('#sa-org-boss');
  const bossMenu = page.locator(`#${await page.getAttribute('#sa-org-boss', 'aria-controls')}`);
  await bossMenu.waitFor();
  const fit = await bossMenu.evaluate(el => {const r = el.getBoundingClientRect();return [r.left >= 0, r.top >= 0, r.right <= innerWidth, r.bottom <= innerHeight];});
  assert.deepEqual(fit, [true, true, true, true]);
  assert.equal(await bossMenu.locator('[role="option"]').count(), options.length);
  assert.equal(await bossMenu.locator('[aria-selected="true"]').getAttribute('data-value'), 'olga');
  assert.equal(await bossMenu.locator('[role="option"][data-value="greta"]').getAttribute('aria-disabled'), 'true');
  assert.equal(await bossMenu.locator('[role="option"] .agent-avatar').count(), options.length);
  await bossMenu.locator('[role="option"][data-value="greta"]').click({force:true});
  assert.equal(await bossMenu.isVisible(), true, 'a disabled option does not pick');
  await side.locator('#sa-org-side-title').click();
  await bossMenu.waitFor({state:'hidden'});
  assert.equal((await calls(page, 'agent_update')).length, 0);
  await page.waitForFunction(() => document.querySelectorAll('#sa-side .sa-peer').length === 5);
  assert.deepEqual(await side.locator('.sa-peer').evaluateAll(list => list.map(el => el.lastChild.textContent)), ['Olga', 'Greta', 'Bruno', 'Lia', 'Ettore']);
  assert.equal(await side.locator('.sa-peer').first().getAttribute('title'), locales['agents.peer.boss']);
  assert.equal(await side.locator('.sa-peers + .sa-note-s').textContent(), locales['agents.org.direct_all']);
  assert.match(await side.locator('.sa-box').textContent(), /«Rodrigo, via Olga»/);

  const metrics = page.locator('.sa-org-legend .sa-flow');
  assert.deepEqual(await metrics.allTextContents(), ['11:52', '2']);
  await page.evaluate(() => {
    const fx = window.__agentsFixture;
    fx.messages.push({kind:'report', from_agent:'bruno', to_agent:'rodrigo', created_at:Date.UTC(2026, 11, 1, 13, 17)});
    fx.tasks.bruno.push({...fx.tasks.bruno[0], id:'t3', state:'running'});
    window.__emit('agent-message', {id:'bruno'});
  });
  await page.waitForFunction(() => document.querySelector('.sa-org-legend .up')?.textContent === '13:17');
  assert.deepEqual(await metrics.allTextContents(), ['13:17', '3'], 'a report counts even if the same link is showing open tasks');
  await page.evaluate(() => {
    const fx = window.__agentsFixture;fx.messages.length = 0;fx.tasks.bruno.forEach(t => {t.state = 'done';});
    window.__emit('agents-changed', {ids:['bruno']});
  });
  await page.waitForFunction(() => document.querySelector('.sa-org-legend .down')?.textContent === '0');
  assert.deepEqual(await metrics.allTextContents(), [locales['agents.legend.none'], '0']);

  // The backend rejects a cycle even if a disabled option is forced: the select reverts and shows errors.agent_cycle.
  await page.evaluate(() => {document.querySelector('#sa-org-boss-native option[value="greta"]').disabled = false;});
  await choose(page, '#sa-org-boss', 'greta');
  await page.locator('#sa-org-boss-err').waitFor();
  assert.equal(await page.locator('#sa-org-boss-err').textContent(), locales['errors.agent_cycle']);
  assert.equal(await page.inputValue('#sa-org-boss-native'), 'olga');
  assert.equal(await page.locator('#sa-org-boss .sa-pick__main').textContent(), 'Olga', 'the trigger follows the rollback');
  assert.deepEqual(await kids('rodrigo'), ['greta', 'bruno', 'lia']);

  // Greta: colleagues direct, everyone else via her boss.
  await page.click('[data-sa-key="node-greta"]');
  await page.waitForFunction(() => document.querySelector('#sa-side .sa-org-who b')?.textContent === 'Greta');
  await page.waitForFunction(() => /passa da/.test(document.querySelector('#sa-side .sa-peers + .sa-note-s')?.textContent || ''));
  assert.deepEqual(await side.locator('.sa-peer').evaluateAll(list => list.map(el => el.lastChild.textContent)), ['Rodrigo', 'Bruno', 'Lia']);
  assert.equal(await side.locator('.sa-peers + .sa-note-s').textContent(), 'Con Olga ed Ettore passa da Rodrigo.');
  assert.equal(await side.locator('.sa-rows').count(), 0);
  assert.equal(await side.locator('.sa-note-s').filter({hasText:'Nessuno.'}).count(), 1);

  // Move Ettore under Rodrigo: the tree follows; then change his cadence.
  await page.click('[data-sa-key="node-ettore"]');
  await page.waitForFunction(() => document.querySelector('#sa-side .sa-org-who b')?.textContent === 'Ettore' && !document.querySelector('#sa-org-boss').disabled);
  await choose(page, '#sa-org-boss', 'rodrigo');
  await page.waitForFunction(() => document.querySelectorAll('.sa-org li[data-id="rodrigo"] > ul > li').length === 4);
  assert.deepEqual(await kids('olga'), ['rodrigo']);
  assert.ok((await kids('rodrigo')).includes('ettore'));
  assert.deepEqual((await calls(page, 'agent_update')).map(({id, patch}) => [id, patch]), [['rodrigo', {reports_to:'greta'}], ['ettore', {reports_to:'rodrigo'}]]);
  await page.waitForFunction(() => /Rodrigo/.test(document.querySelector('#sa-side .sa-cadence-to')?.textContent || ''));
  await choose(page, '#sa-org-cadence', 'on_decision');
  await page.waitForFunction(() => window.__agentsFixture.calls.some(([n, a]) => n === 'agent_update' && a.patch.report_cadence === 'on_decision'));
  assert.deepEqual((await calls(page, 'agent_update')).at(-1), {id:'ettore', patch:{report_cadence:'on_decision'}});

  // Double click opens the direct chat; close returns to the list.
  await page.click('[data-sa-key="org-close"]');
  await page.locator('#sa-body .sa-member').first().waitFor();
  assert.equal(await side.isHidden(), true);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'sa-page-title');
  await page.click('[data-sa-key="view-org"]');
  await page.dblclick('[data-sa-key="node-lia"]');
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Lia');

  // «Gestisci squadra» opens the team management chat (no agent header, not in Recenti).
  await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
  await page.click('#sa-team');
  await page.waitForFunction(() => document.querySelector('#view-agents')?.hidden);
  assert.equal((await calls(page, 'team_chat_open')).length, 1);
  const teamTitle = await page.evaluate(() => window.__agentsData.conversations.find(c => c.id === 'team-chat').title);
  await page.waitForFunction(title => document.querySelector('#conversation-title')?.textContent.includes(title), teamTitle);
  assert.equal(await page.locator('#view-chat .sa-chat-head').count(), 0);
  assert.equal((await page.locator('#recent-chats').textContent()).includes(teamTitle), false);

  assert.deepEqual(errors, []);
  await browser.close();
  console.log('PASS: Organigramma shows the tree, flows, boss options with backend errors, routes, moves, cadence and opens the team chat.');
})().catch(error => {console.error(error);process.exit(1);});
