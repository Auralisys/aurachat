// «Clienti» on the agents page: the registry the agents' observer keeps. The user browses, searches by project,
// opens a profile, corrects name and role, deletes an observation, unlinks a project, deletes the client and adds
// one by hand with «Nuovo cliente»; `clients-changed` refreshes the list, «nuova» marks what arrived since the last visit.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const calls = (page, cmd) => page.evaluate(name => window.__agentsFixture.calls.filter(([n]) => n === name).map(([, args]) => args), cmd);

(async () => {
  const {browser, page, errors, locales} = await openAgentsApp({setup:() => {
    const fx = window.__agentsFixture, now = fx.now, min = 60_000;
    localStorage.setItem('aurachat.clientsSeenAt', String(now - 30 * min));
    const trait = (id, aspect, body, ago, extra = {}) => ({id, aspect, body, example:'', agent_id:'rodrigo', observed_at:now - ago * min, source_ref:{conversation_id:'proj-1'}, ...extra});
    fx.clients.push(
      {id:'c1', name:'Arianna Bassi', role:'Titolare', created_by:'rodrigo', created_at:now - 9000 * min, updated_at:now - 10 * min, projects:['p'], traits:[
        trait('t1', 'decisions', 'Decide solo dopo aver visto un esempio concreto', 10),
        trait('t2', 'irritates', 'Si irrita se le si propone più di un’opzione', 120, {example:'Ha chiesto «dimmi tu quale»'}),
        trait('t3', 'decisions', 'Chiede sempre il parere del socio', 900)]},
      {id:'c2', name:'Stefano Ricci', role:'', created_by:null, created_at:now - 4000 * min, updated_at:now - 3000 * min, projects:[], traits:[]});
  }});
  try {
    const rows = page.locator('#sa-body .sa-client'), side = page.locator('#sa-side');
    const names = () => rows.locator('.sa-member__name b').allTextContents();
    await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
    await page.click('[data-sa-key="view-clients"]');
    await rows.nth(1).waitFor();
    assert.equal(await page.getAttribute('[data-sa-key="view-clients"]', 'aria-selected'), 'true');
    assert.equal(await page.textContent('#sa-page-count'), '2 clienti');
    assert.equal(await page.textContent('#sa-create > span'), locales['agents.clients.add']);
    assert.equal(await page.textContent('#sa-bar .sa-bar-note'), locales['agents.clients.note']);
    assert.deepEqual(await names(), ['Arianna Bassi', 'Stefano Ricci']);

    // The row: newest observation, projects, count; only what arrived after the last visit is new.
    const arianna = rows.nth(0), stefano = rows.nth(1);
    assert.equal(await arianna.locator('.sa-client-new').textContent(), '1 nuova');
    assert.equal(await arianna.locator('.sa-member__status').textContent(), 'Decide solo dopo aver visto un esempio concreto');
    assert.match(await arianna.locator('.sa-member__meta').textContent(), /^AuraChat · 3 osservazioni · aggiornato /);
    assert.equal(await stefano.locator('.sa-client-new').count(), 0);
    assert.equal(await stefano.locator('.sa-member__status').textContent(), locales['agents.clients.no_traits']);
    assert.match(await stefano.locator('.sa-member__meta').textContent(), /^Nessun progetto · 0 osservazioni/);

    // Search reaches the project name; no match offers «Mostra tutti».
    await page.fill('#sa-search', 'aurachat');
    await page.waitForFunction(() => document.querySelectorAll('#sa-body .sa-client').length === 1);
    assert.deepEqual(await names(), ['Arianna Bassi']);
    await page.fill('#sa-search', 'zzz');
    await page.click('[data-sa-key="clients-show-all"]');
    await rows.nth(1).waitFor();
    assert.equal(await page.inputValue('#sa-search'), '');

    // The profile: aspects with their observations, example, author and projects.
    await arianna.click();
    await side.locator('#sa-cl-title').waitFor();
    assert.equal(await arianna.getAttribute('aria-pressed'), 'true');
    assert.equal(await side.locator('.sa-org-who b').textContent(), 'Arianna Bassi');
    assert.match(await side.locator('.sa-org-who').textContent(), /creato da Rodrigo · aggiornato /);
    assert.deepEqual(await side.locator('.sa-aspect h4').evaluateAll(hs => hs.map(h => [h.firstChild.textContent, h.lastChild.textContent])),
      [['Come decide', '2'], ['Cosa lo irrita', '1']]);
    assert.equal(await side.locator('.sa-trait__ex').textContent(), 'Es.: Ha chiesto «dimmi tu quale»');
    assert.equal(await side.locator('.sa-trait.is-new').count(), 1);
    assert.deepEqual(await side.locator('.sa-rows .sa-row .sa-grow').allTextContents(), ['AuraChat']);

    // Rename: a taken name is refused in place, a free one is saved and shows in the list.
    await page.fill('#sa-cl-name', 'stefano ricci');await page.press('#sa-cl-name', 'Tab');
    await page.locator('#sa-cl-name-err').filter({hasText:locales['errors.client_exists']}).waitFor();
    assert.equal(await page.locator('#sa-cl-name').evaluate(input => input.closest('.sa-input').classList.contains('is-bad')), true);
    await page.fill('#sa-cl-name', 'Arianna B.');await page.press('#sa-cl-name', 'Enter');
    await page.waitForFunction(() => document.querySelector('#sa-body .sa-client .sa-member__name b')?.textContent === 'Arianna B.');
    await side.locator('.sa-saved').filter({hasText:locales['agents.settings.saved']}).waitFor();
    assert.equal(await page.textContent('#sa-cl-name-err'), '');
    await page.fill('#sa-cl-role', 'Responsabile');await page.press('#sa-cl-role', 'Enter');
    await page.waitForFunction(() => document.querySelector('#sa-body .sa-client .sa-member__name span')?.textContent === 'Responsabile');
    assert.deepEqual(await calls(page, 'client_update'), [{id:'c1', name:'stefano ricci'}, {id:'c1', name:'Arianna B.'}, {id:'c1', role:'Responsabile'}]);

    // Deleting an observation moves focus to the next one in its aspect.
    await side.locator('[data-sa-key="trait-t1"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-sa-key="trait-t1"]'));
    assert.deepEqual(await calls(page, 'client_trait_delete'), [{id:'t1'}]);
    assert.equal(await page.evaluate(() => document.activeElement?.dataset.saKey), 'trait-t3');
    assert.equal(await arianna.locator('.sa-client-new').count(), 0);

    // Unlinking the last project leaves the note; the row says so too.
    await side.locator('[data-sa-key="unlink-p"]').click();
    await side.locator('.sa-note-s').filter({hasText:locales['agents.clients.no_projects']}).waitFor();
    assert.deepEqual(await calls(page, 'client_unlink'), [{id:'c1', project_id:'p'}]);
    assert.match(await arianna.locator('.sa-member__meta').textContent(), /^Nessun progetto · 2 osservazioni/);

    // An observer write elsewhere refreshes the list without closing the profile.
    await page.evaluate(() => {
      const fx = window.__agentsFixture;
      fx.clients.push({id:'c3', name:'Luca Neri', role:'', created_by:'greta', created_at:fx.now, updated_at:fx.now, projects:[], traits:[]});
      window.__emit('clients-changed', {ids:['c3']});
    });
    await page.waitForFunction(() => document.querySelectorAll('#sa-body .sa-client').length === 3);
    assert.equal(await page.textContent('#sa-page-count'), '3 clienti');
    assert.equal(await side.isVisible(), true);

    // Delete asks first; Esc backs out, «Sì, elimina» removes the client and closes the profile.
    await side.locator('[data-sa-key="cl-delete"]').click();
    await side.locator('[data-sa-key="cl-yes"]').waitFor();
    assert.match(await side.locator('.sa-danger-zone').textContent(), /Eliminare Arianna B\.\? I Super agents non lo ricreeranno\./);
    await page.keyboard.press('Escape');
    assert.equal(await side.locator('[data-sa-key="cl-yes"]').isHidden(), true);
    assert.equal(await page.evaluate(() => document.activeElement?.dataset.saKey), 'cl-delete');
    await side.locator('[data-sa-key="cl-delete"]').click();
    await side.locator('[data-sa-key="cl-yes"]').click();
    await page.waitForFunction(() => document.querySelector('#sa-side').hidden);
    assert.deepEqual(await calls(page, 'client_delete'), [{id:'c1'}]);
    assert.deepEqual(await names(), ['Stefano Ricci', 'Luca Neri']);

    // Esc closes a profile and gives focus back to its row.
    await rows.nth(0).click();
    await side.locator('#sa-cl-title').waitFor();
    await side.locator('[data-sa-key="cl-close"]').focus();
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.querySelector('#sa-side').hidden);
    assert.equal(await page.evaluate(() => document.activeElement?.dataset.saKey), 'client-c2');

    // «Nuovo cliente»: a taken name is refused in place, Esc backs out to the button, a free name opens its profile.
    await page.click('#sa-create');
    await side.locator('#sa-cl-title').filter({hasText:locales['agents.clients.create_title']}).waitFor();
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'sa-cl-name');
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.querySelector('#sa-side').hidden);
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'sa-create');
    await page.click('#sa-create');
    await side.locator('[data-sa-key="cl-create"]').waitFor();
    await side.locator('[data-sa-key="cl-create"]').click();
    await page.locator('#sa-cl-name-err').filter({hasText:locales['errors.invalid_name']}).waitFor();
    await page.fill('#sa-cl-name', 'luca neri');await page.press('#sa-cl-name', 'Enter');
    await page.locator('#sa-cl-name-err').filter({hasText:locales['errors.client_exists']}).waitFor();
    await page.fill('#sa-cl-name', 'Mario Rossi');await page.fill('#sa-cl-role', 'Direttore');await page.press('#sa-cl-role', 'Enter');
    await side.locator('.sa-org-who b').filter({hasText:'Mario Rossi'}).waitFor();
    assert.deepEqual(await calls(page, 'client_create'), [{name:'', role:''}, {name:'luca neri', role:''}, {name:'Mario Rossi', role:'Direttore'}]);
    assert.deepEqual(await names(), ['Stefano Ricci', 'Luca Neri', 'Mario Rossi']);
    assert.equal(await page.evaluate(() => document.activeElement?.dataset.saKey), 'client-c-new-4');
    assert.equal(await page.inputValue('#sa-cl-role'), 'Direttore');
    assert.equal(await side.locator('.sa-note-s').filter({hasText:locales['agents.clients.no_projects']}).count(), 1);

    // Leaving the view records the visit; «Nuovo agente» comes back on the other views.
    await page.click('[data-sa-key="view-list"]');
    assert.equal(await page.evaluate(() => localStorage.getItem('aurachat.clientsSeenAt')), String(Date.UTC(2026, 11, 1, 11, 52)));
    assert.equal(await page.textContent('#sa-create > span'), locales['agents.new']);

    // No clients yet: the empty state explains the agents create them and points to «Nuovo cliente».
    await page.evaluate(() => {window.__agentsFixture.clients.forEach(c => {c.deleted = true;});window.__emit('clients-changed', {ids:[]});});
    await page.click('[data-sa-key="view-clients"]');
    await page.locator('#sa-body .sa-empty').filter({hasText:locales['agents.clients.empty_title']}).waitFor();
    assert.match(await page.textContent('#sa-body .sa-empty'), /Puoi anche aggiungerlo tu con «Nuovo cliente»\./);
    assert.equal(await page.textContent('#sa-page-count'), '0 clienti');

    assert.deepEqual(errors, []);
    console.log('PASS: Clienti lists the agents’ client profiles, searches by project, corrects, unlinks, deletes, adds by hand and refreshes on clients-changed.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
