// Super agent settings panel: monogram (max 2 graphemes), hex field + swatches + in-app picker, image URL with monogram
// fallback, per-field saves
// with backend error codes shown as errors.<code>, pause/stop/resume, delete with preview, and create.
const assert = require('node:assert/strict');
const {openAgentsApp, choose} = require('./fixtures/agents-app.cjs');

const calls = (page, cmd) => page.evaluate(name => window.__agentsFixture.calls.filter(([n]) => n === name).map(([, args]) => args), cmd);
const waitCall = (page, cmd, fragment = '') => page.waitForFunction(([name, part]) =>
  window.__agentsFixture.calls.some(([n, args]) => n === name && JSON.stringify(args).includes(part)), [cmd, fragment]);

(async () => {
  const {browser, page, errors, locales} = await openAgentsApp({setup:() => {
    // The backend owns validation: an empty name comes back as a code.
    const fx = window.__agentsFixture, handle = fx.handle;
    fx.handle = (cmd, args = {}) => cmd === 'agent_update' && args.patch?.name === '' ? (fx.calls.push([cmd, args]), Promise.reject('name_required')) : handle(cmd, args);
  }});
  const updates = async () => (await calls(page, 'agent_update')).map(({patch}) => patch);

  await page.hover('#sa-sidebar > summary');await page.click('#sa-all');
  await page.click('[data-sa-key="gear-greta"]');
  const side = page.locator('#sa-side.is-settings');
  await side.waitFor();
  assert.equal(await page.locator('#sa-set-title').textContent(), 'Impostazioni di Greta');
  assert.equal(await page.getAttribute('[data-sa-key="gear-greta"]', 'aria-pressed'), 'true');
  assert.equal(await page.inputValue('#sa-set-name'), 'Greta');
  assert.equal(await page.inputValue('#sa-set-hex'), '#2FA79A');
  assert.equal(await page.inputValue('#sa-set-boss-native'), 'rodrigo');
  assert.equal(await page.locator('#sa-set-boss .sa-pick__main').textContent(), 'Rodrigo');
  assert.equal(await page.locator('#sa-set-boss .agent-avatar').count(), 1);
  // At rest the panel matches screen 02: the other settings wait in a closed group and the footer stays in view.
  assert.equal(await page.getAttribute('#sa-set-more', 'open'), null);
  assert.equal(await page.locator('#sa-set-tokens').isVisible(), false);
  assert.equal(await side.evaluate(el => el.querySelector('.sa-danger-zone').getBoundingClientRect().bottom <= el.getBoundingClientRect().bottom), true);

  // Monogram: at most 2 graphemes, emoji with modifiers count as one.
  await page.fill('#sa-set-mono', 'ABC');
  assert.equal(await page.inputValue('#sa-set-mono'), 'AB');
  assert.match(await side.locator('label[for="sa-set-mono"]').textContent(), /2\/2$/);
  await page.press('#sa-set-mono', 'Tab');
  await waitCall(page, 'agent_update', '"avatar_text":"AB"');
  await page.waitForFunction(() => document.querySelector('[data-sa-key="row-greta"] .agent-avatar')?.textContent.includes('AB'));
  await page.fill('#sa-set-mono', '👩🏽‍💻🚀x');
  assert.equal(await page.inputValue('#sa-set-mono'), '👩🏽‍💻🚀');

  // Hex: invalid stays red, is not sent and keeps the last valid colour; 3 digits normalise on blur.
  const before = (await updates()).length;
  await page.fill('#sa-set-hex', '#12');
  await page.press('#sa-set-hex', 'Tab');
  const hexWrap = side.locator('.sa-input:has(#sa-set-hex)');
  assert.match(await hexWrap.getAttribute('class'), /is-bad/);
  assert.equal(await page.getAttribute('#sa-set-hex', 'aria-invalid'), 'true');
  assert.equal(await page.locator('#sa-set-hex-err').textContent(), locales['errors.invalid_color']);
  assert.equal((await updates()).filter(patch => 'avatar_color' in patch).length, 0);
  assert.equal(before, (await updates()).length - 1, 'only the monogram change on blur was sent since');
  assert.equal(await side.locator('.sa-swatch-pick').evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(47, 167, 154)');
  await page.fill('#sa-set-hex', 'abc');
  await page.press('#sa-set-hex', 'Tab');
  assert.equal(await page.inputValue('#sa-set-hex'), '#AABBCC');
  await waitCall(page, 'agent_update', '"avatar_color":"#AABBCC"');
  assert.doesNotMatch(await hexWrap.getAttribute('class'), /is-bad/);
  assert.equal(await page.locator('#sa-set-hex-err').isHidden(), true);

  // Image URL: http(s) only, saved on blur, drawn over the monogram; a broken image falls back to the monogram.
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
  await page.route('https://img.test/**', route => route.request().url().endsWith('/ok.png')
    ? route.fulfill({status:200, contentType:'image/png', body:png}) : route.fulfill({status:404, body:''}));
  await page.fill('#sa-set-url', 'ftp://img.test/ok.png');
  await page.press('#sa-set-url', 'Tab');
  assert.equal(await page.locator('#sa-set-url-err').textContent(), locales['errors.invalid_avatar_url']);
  assert.equal((await updates()).filter(patch => 'avatar_url' in patch).length, 0);
  await page.fill('#sa-set-url', 'https://img.test/ok.png');
  await page.press('#sa-set-url', 'Tab');
  await waitCall(page, 'agent_update', '"avatar_url":"https://img.test/ok.png"');
  assert.equal(await page.locator('#sa-set-url-err').isHidden(), true);
  await page.waitForFunction(() => document.querySelector('[data-sa-key="row-greta"] .agent-avatar__img')?.naturalWidth === 1);
  await page.waitForFunction(() => document.querySelector('#sa-side .sa-avatar-edit .agent-avatar__img')?.naturalWidth === 1);
  await page.fill('#sa-set-url', 'https://img.test/broken.png');
  await page.press('#sa-set-url', 'Tab');
  await waitCall(page, 'agent_update', '"avatar_url":"https://img.test/broken.png"');
  await page.waitForFunction(() => {const av = document.querySelector('[data-sa-key="row-greta"] .agent-avatar');return av && !av.querySelector('img') && av.textContent.trim() !== '';});
  await page.fill('#sa-set-url', '');
  await page.press('#sa-set-url', 'Tab');
  await waitCall(page, 'agent_update', '"avatar_url":null');

  // Swatches: used colours name their agents; a click saves.
  const bruno = side.locator('.sa-swatches button[data-hex="#E0813F"]');
  if (await bruno.count()) assert.match(await bruno.getAttribute('aria-label'), /Bruno/);
  const swatch = side.locator('.sa-swatches button').first();
  const swatchHex = await swatch.getAttribute('data-hex');
  await swatch.click();
  await waitCall(page, 'agent_update', `"avatar_color":"${swatchHex}"`);
  assert.equal(await swatch.getAttribute('aria-pressed'), 'true');
  assert.equal(await page.inputValue('#sa-set-hex'), swatchHex);

  // In-app picker: arrow keys move saturation/value, Escape closes and saves.
  const paletteButton = side.locator('[aria-controls="sa-set-pop"]');
  await paletteButton.click();
  assert.equal(await page.locator('#sa-set-pop').isVisible(), true);
  assert.equal(await paletteButton.getAttribute('aria-expanded'), 'true');
  assert.equal(await page.evaluate(() => document.activeElement.classList.contains('sa-sv')), true);
  await page.keyboard.press('Shift+ArrowLeft');
  await page.keyboard.press('Shift+ArrowLeft');
  const picked = await page.inputValue('#sa-set-hex');
  assert.notEqual(picked, swatchHex);
  assert.match(picked, /^#[0-9A-F]{6}$/);
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#sa-set-pop').isHidden(), true);
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute('aria-controls')), 'sa-set-pop');
  await waitCall(page, 'agent_update', `"avatar_color":"${picked}"`);

  // Field errors come back as codes and show errors.<code> under the field.
  await page.fill('#sa-set-name', '');
  await page.press('#sa-set-name', 'Tab');
  await page.locator('#sa-set-name-err').waitFor();
  assert.equal(await page.locator('#sa-set-name-err').textContent(), locales['errors.name_required']);
  assert.equal(await page.getAttribute('#sa-set-name', 'aria-invalid'), 'true');
  await page.fill('#sa-set-name', 'Greta B');
  await page.press('#sa-set-name', 'Tab');
  await page.waitForFunction(() => document.querySelector('[data-sa-key="row-greta"] .sa-agent__name')?.textContent === 'Greta B');
  assert.equal(await page.locator('#sa-set-name-err').isHidden(), true);
  await page.fill('#sa-set-tags', 'revisione, #sicurezza');
  await page.press('#sa-set-tags', 'Tab');
  await waitCall(page, 'agent_update', '"tags":"revisione, #sicurezza"');
  await page.click('#sa-set-more > summary');
  assert.equal(await page.locator('#sa-set-tokens').isVisible(), true);
  await choose(page, '#sa-set-cadence', 'on_decision');
  await waitCall(page, 'agent_update', '"report_cadence":"on_decision"');
  await page.fill('#sa-set-tokens', '50000');
  await page.press('#sa-set-tokens', 'Tab');
  await waitCall(page, 'agent_update', '"budget":{"daily_tokens":50000,"monthly_cost":null}');
  await page.waitForFunction(() => !document.querySelector('#sa-set-perm').disabled);
  await choose(page, '#sa-set-perm', 'auto');
  await waitCall(page, 'set_agent_permission_mode', '"mode":"auto"');

  // Keyboard on the custom dropdown: arrows open it, End/Enter pick, Escape closes only the list, not the panel.
  await page.focus('#sa-set-cadence');
  await page.keyboard.press('ArrowDown');
  const cadenceMenu = page.locator(`#${await page.getAttribute('#sa-set-cadence', 'aria-controls')}`);
  await cadenceMenu.waitFor();
  assert.equal(await cadenceMenu.locator('.is-active').getAttribute('data-value'), 'on_decision');
  await page.keyboard.press('Home');
  await page.keyboard.press('Enter');
  await waitCall(page, 'agent_update', '"report_cadence":"on_task"');
  assert.equal(await page.inputValue('#sa-set-cadence-native'), 'on_task');
  assert.equal(await page.locator('#sa-set-cadence').textContent(), locales['agents.cadence.on_task']);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'sa-set-cadence');
  await page.keyboard.press('ArrowDown');
  await cadenceMenu.waitFor();
  await page.keyboard.press('Escape');
  await cadenceMenu.waitFor({state:'hidden'});
  assert.equal(await page.getAttribute('#sa-set-cadence', 'aria-expanded'), 'false');
  assert.equal(await page.locator('#sa-side.is-settings').isVisible(), true);

  // Pause, stop (only while paused), resume.
  const pause = side.locator('[data-sa-key="set-pause"]');
  const stop = side.locator('[data-sa-key="set-stop"]');
  assert.equal(await stop.isHidden(), true);
  await pause.click();
  await page.waitForFunction(() => document.querySelector('[data-sa-key="set-pause"]').textContent === 'Riattiva');
  assert.equal(await stop.isVisible(), true);
  await stop.click();
  await page.waitForFunction(() => document.querySelector('[data-sa-key="set-stop"]').hidden);
  await pause.click();
  await page.waitForFunction(label => document.querySelector('[data-sa-key="set-pause"]').textContent === label, locales['agents.settings.pause']);
  assert.deepEqual((await calls(page, 'agent_set_state')).map(({state}) => state), ['paused', 'stopped', 'active']);

  // Escape closes the panel and returns focus to the gear.
  await page.locator('#sa-set-role').focus();
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.querySelector('#sa-side').hidden || !document.querySelector('#sa-side').classList.contains('is-settings'));
  assert.equal(await page.evaluate(() => document.activeElement.dataset.saKey), 'gear-greta');

  // Delete: preview names who moves where; Escape cancels; confirm deletes.
  await page.click('[data-sa-key="gear-rodrigo"]');
  await page.click('[data-sa-key="set-delete"]');
  await waitCall(page, 'agent_delete_preview', '"id":"rodrigo"');
  const confirm = side.locator('.sa-danger-zone__row:has(.is-confirm)');
  await confirm.waitFor();
  assert.match(await confirm.textContent(), /Eliminare Rodrigo\?/);
  assert.equal(await side.locator('.sa-move-note').textContent(), 'Greta B, Bruno e Lia passano a Olga.');
  await page.keyboard.press('Escape');
  assert.equal(await confirm.isHidden(), true);
  assert.equal(await page.evaluate(() => document.activeElement.dataset.saKey), 'set-delete');
  await page.click('[data-sa-key="set-delete"]');
  await side.locator('.is-confirm').click();
  await waitCall(page, 'agent_delete', '"id":"rodrigo"');
  await page.waitForFunction(() => !document.querySelector('.sa-member[data-agent-id="rodrigo"]'));
  assert.equal(await page.locator('#sa-body .sa-member').count(), 5);
  assert.equal(await page.locator('.sa-member[data-agent-id="bruno"] .sa-member__meta').textContent().then(text => text.startsWith('Riporta a Olga')), true);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'sa-create');

  // Create from the sidebar +: the backend rejects an empty name, then the new agent opens in its training chat.
  await page.evaluate(() => {
    const fx = window.__agentsFixture, handle = fx.handle;
    fx.handle = async (cmd, args) => {
      const result = await handle(cmd, args);
      if (cmd === 'agent_create') window.__agentsData.conversations.push(
        {id:result.direct_chat_id, title:result.name, type:'chat', agent_id:result.id, updated_at:result.last_used_at, messages:[]},
        {id:result.training_chat_id, title:`Addestramento · ${result.name}`, type:'training', agent_id:result.id, updated_at:result.last_used_at, messages:[]});
      return result;
    };
  });
  await page.hover('#sa-sidebar > summary');await page.click('#sa-hire');
  await page.waitForFunction(() => document.activeElement?.id === 'sa-set-name');
  assert.equal(await page.locator('#sa-set-title').textContent(), locales['agents.settings.create_title']);
  await page.click('#sa-set-create');
  await page.locator('#sa-set-name-err').waitFor();
  assert.equal(await page.locator('#sa-set-name-err').textContent(), locales['errors.name_required']);
  await page.fill('#sa-set-name', 'Nadia');
  await page.fill('#sa-set-role', 'Copy');
  await page.fill('#sa-set-tags', 'testi, newsletter');
  await choose(page, '#sa-set-boss', 'olga');
  await page.click('#sa-set-create');
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Addestramento · Nadia');
  const [, created] = await calls(page, 'agent_create');
  assert.equal(created.draft.name, 'Nadia');
  assert.equal(created.draft.role, 'Copy');
  assert.equal(created.draft.tags, 'testi, newsletter');
  assert.equal(created.draft.reports_to, 'olga');
  assert.match(created.draft.avatar_color, /^#[0-9A-F]{6}$/);
  assert.equal(typeof created.idempotency_key, 'string');
  assert.deepEqual((await calls(page, 'agent_open_chat')).at(-1), {id:'a_6', kind:'training'});
  assert.equal(await page.locator('#sa-agent-list .sa-agent .sa-agent__name').first().textContent(), 'Nadia');

  // Only the deliberately broken avatar image may log a 404.
  assert.deepEqual(errors.filter(e => !/status of 404/.test(e)), []);
  await browser.close();
  console.log('PASS: Super agent settings save per field, validate monogram/hex/picker/image URL with fallback, map backend codes, pause/stop/resume, delete with preview and create.');
})().catch(error => {console.error(error);process.exit(1);});
