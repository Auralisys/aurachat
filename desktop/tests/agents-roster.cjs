// «Tutti i Super agents»: list, counts, filters (with arrow keys), search, states (loading error, empty, no
// results, paused) and the row actions (Riattiva, Apri chat, Addestramento).
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const calls = (page, cmd) => page.evaluate(name => window.__agentsFixture.calls.filter(([n]) => n === name).map(([, args]) => args), cmd);

(async () => {
  // agents_list fails once: the sidebar and the page show the error with «Riprova».
  {
    const {browser, page, errors, locales} = await openAgentsApp({ready:false, setup:() => {
      const fx = window.__agentsFixture, handle = fx.handle;
      let fail = true;
      fx.handle = (cmd, args) => {
        if (cmd === 'agents_list' && fail) {fail = false;return Promise.reject('boom');}
        return handle(cmd, args);
      };
    }});
    const note = page.locator('#sa-agent-list .sa-sidebar-note.is-error');
    await note.waitFor();
    assert.match(await note.textContent(), new RegExp(locales['agents.error.load']));
    await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
    const pageError = page.locator('#sa-body .sa-empty.is-error');
    await pageError.waitFor();
    assert.equal(await pageError.locator('b').textContent(), locales['agents.error.load']);
    assert.equal(await page.locator('#sa-bar .sa-num').count(), 0, 'no counts before the list has loaded');
    await page.click('[data-sa-key="page-retry"]');
    await page.locator('#sa-body .sa-member').first().waitFor();
    assert.equal(await page.locator('#sa-body .sa-member').count(), 6);
    assert.equal(await page.locator('#sa-agent-list .sa-agent').count(), 3);
    assert.deepEqual(errors, []);
    await browser.close();
  }

  // No agents yet: the sidebar and the page invite to create the first one.
  {
    const {browser, page, errors, locales} = await openAgentsApp({ready:false, setup:() => {window.__agentsFixture.agents.length = 0;}});
    await page.locator('#sa-agent-list [data-sa-key="hire-first"]').waitFor();
    assert.match(await page.locator('#sa-agent-list .sa-sidebar-note').textContent(), new RegExp(locales['agents.sidebar.empty']));
    await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
    await page.locator('#sa-body [data-sa-key="empty-create"]').waitFor();
    assert.equal(await page.locator('#sa-body .sa-empty b').textContent(), locales['agents.empty.title']);
    await page.click('[data-sa-key="empty-create"]');
    await page.locator('#sa-side.is-settings #sa-set-name').waitFor();
    assert.equal(await page.locator('#sa-set-title').textContent(), locales['agents.settings.create_title']);
    assert.deepEqual(errors, []);
    await browser.close();
  }

  const {browser, page, errors, locales} = await openAgentsApp();
  const members = () => page.locator('#sa-body .sa-member .sa-member__name b').allTextContents();
  const tab = key => page.locator(`[data-sa-key="filter-${key}"]`);

  await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
  await page.locator('#view-agents').waitFor();
  assert.equal(await page.locator('#view-chat').isHidden(), true);
  assert.equal(await page.getAttribute('#sa-all', 'aria-pressed'), 'true');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'sa-page-title');
  assert.equal(await page.locator('#sa-page-count').textContent(), '6 agenti · 5 attivi');
  assert.deepEqual(await members(), ['Olga', 'Rodrigo', 'Greta', 'Bruno', 'Lia', 'Ettore']);
  for (const [key, n] of [['all', 6], ['active', 5], ['waiting', 1], ['paused', 1]]) assert.equal(await tab(key).locator('.sa-num').textContent(), String(n), key);
  const greta = page.locator('.sa-member[data-agent-id="greta"]');
  assert.equal(await greta.locator('.sa-member__status').textContent(), 'Tu: Controlla la PR #214 prima di stasera');
  assert.equal(await greta.locator('.sa-member__meta').textContent(), 'Riporta a Rodrigo · 3 chat · 9 regole');
  assert.equal(await page.locator('.sa-member[data-agent-id="olga"] .sa-member__meta').textContent(), 'Riporta a te · 2 chat · 6 regole');

  // Filters are tabs: click and arrow keys.
  await tab('waiting').click();
  assert.deepEqual(await members(), ['Lia']);
  assert.equal(await tab('waiting').getAttribute('aria-selected'), 'true');
  await page.keyboard.press('ArrowRight');
  assert.deepEqual(await members(), ['Ettore']);
  assert.equal(await page.evaluate(() => document.activeElement.dataset.saKey), 'filter-paused');
  const ettore = page.locator('.sa-member[data-agent-id="ettore"]');
  assert.equal(await ettore.getAttribute('class'), 'sa-member is-paused');
  assert.match(await ettore.locator('.sa-member__status').textContent(), /in pausa/);

  // A paused agent offers «Riattiva» instead of «Apri chat».
  assert.equal(await ettore.locator('[data-sa-key="open-ettore"]').textContent(), locales['agents.reactivate']);
  await ettore.locator('[data-sa-key="open-ettore"]').click();
  await page.locator('#sa-body [data-sa-key="show-all"]').waitFor();
  assert.deepEqual(await calls(page, 'agent_set_state'), [{id:'ettore', state:'active'}]);
  assert.equal(await page.locator('#sa-body .sa-empty b').textContent(), locales['agents.empty.no_results']);
  assert.equal(await tab('paused').locator('.sa-num').textContent(), '0');
  await page.click('[data-sa-key="show-all"]');
  assert.equal(await members().then(list => list.length), 6);
  assert.equal(await tab('all').getAttribute('aria-selected'), 'true');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'sa-search');

  // Search by name or role; Escape clears it.
  await page.fill('#sa-search', 'revisione');
  assert.deepEqual(await members(), ['Greta']);
  await page.press('#sa-search', 'Escape');
  assert.equal(await page.inputValue('#sa-search'), '');
  assert.equal((await members()).length, 6);
  await page.fill('#sa-search', 'zzz');
  assert.equal(await page.locator('#sa-body .sa-empty b').textContent(), locales['agents.empty.no_results']);
  await page.fill('#sa-search', '');

  // Row actions open the direct or the training chat and close the page.
  await page.click('[data-sa-key="open-greta"]');
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Greta');
  assert.equal(await page.locator('#view-agents').isHidden(), true);
  assert.equal(await page.getAttribute('#sa-all', 'aria-pressed'), 'false');
  await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
  await page.click('[data-sa-key="train-lia"]');
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Addestramento · Lia');
  assert.deepEqual((await calls(page, 'agent_open_chat')).slice(-2), [{id:'greta', kind:'direct'}, {id:'lia', kind:'training'}]);

  assert.deepEqual(errors, []);
  await browser.close();
  console.log('PASS: Tutti i Super agents lists, counts, filters, searches and shows loading error, empty, no-results and paused states.');
})().catch(error => {console.error(error);process.exit(1);});
