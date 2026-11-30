// A context compaction is a step of the turn: running, then how much it freed, with the summary behind it.
const {chromium} = require('playwright');
const {readFileSync, mkdirSync} = require('node:fs');
const {resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const assert = require('node:assert/strict');

(async () => {
  const browser = await chromium.launch({channel:'msedge', headless:true});
  try {
    const page = await browser.newPage({viewport:{width:1440, height:900}});
    const errors = [];page.on('pageerror', error => errors.push(error.message));
    const locales = JSON.parse(readFileSync(resolve(__dirname, '../ui/locales/it.json'), 'utf8'));
    const english = JSON.parse(readFileSync(resolve(__dirname, '../ui/locales/en.json'), 'utf8'));
    for (const key of ['progress.compact_context', 'progress.compacted', 'progress.compact_failed']) assert.ok(english[key], `${key} is translated`);
    assert.ok(['{count}', '{tokens}'].every(slot => english['progress.compacted'].includes(slot) && locales['progress.compacted'].includes(slot)));
    await page.addInitScript(({locales}) => {
      window.__events = {};
      const saved = [
        {role:'user', content:'Continua il lavoro.'},
        {role:'assistant', content:'Fatto.', activity:[
          {kind:'tool', id:'c1', action:'compact_context', status:'completed', removed:28, tokens:52300, from:4, summary:'## Obiettivo\nMigrare il database.'},
          {kind:'tool', id:'c2', action:'compact_context', status:'failed', output:'summarizer unavailable'},
        ]},
      ];
      const chat = (id, messages) => ({id, title:`Chat ${id}`, created_at:1, updated_at:1, messages});
      window.__store = {conversations:[], projects:[{id:'p', name:'Fixture', source_folders:[], conversations:[chat('one', saved), chat('two', [{role:'user', content:'Ciao.'}, {role:'assistant', content:'Ciao.'}])]}]};
      const config = {firebase_email:'demo@example.com', firebase_auth_set:true, api_key_set:true, models:['demo'], active_model:'demo'};
      window.__emit = (name, payload) => window.__events[name]?.({payload});
      window.__TAURI__ = {window:{getCurrentWindow:() => ({minimize(){}, close(){}, async listen(name, fn) {const old = window.__events[name];window.__events[name] = event => {old?.(event);fn(event);};return () => {};}})},
        core:{invoke:async (cmd, args) => {
          if (cmd === 'get_locale') return JSON.stringify(locales);
          if (['get_config', 'get_local_config'].includes(cmd)) return config;
          if (['get_data', 'refresh_data'].includes(cmd)) return structuredClone(window.__store);
          if (cmd === 'save_data') return args.data;
          if (cmd === 'project_permission_mode') return 'auto';
          if (['list_shells', 'list_approvals', 'list_questions', 'project_folder_access'].includes(cmd)) return [];
          if (cmd === 'speech_model_status') return {ready:false, busy:false};
          if (cmd === 'project_git') return {repositories:[], truncated:false};
          if (cmd === 'chat') return await new Promise(resolve => {window.__finish = () => {
            const conversation = window.__store.projects[0].conversations.find(c => c.id === args.conversation_id);
            conversation.messages.push({role:'user', content:args.content}, {role:'assistant', content:'Fatto.', activity:window.__activity});
            resolve({data:structuredClone(window.__store), messages:structuredClone(conversation.messages), usage:{total_tokens:42}});
          };});
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    const settle = () => page.evaluate(async () => {await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await browserQueue;});
    const steps = page.locator('#messages .turn-history .turn-step');
    const label = index => steps.nth(index).locator('.turn-step__label');

    // A saved turn says how much the compaction freed, and a failed one says it failed.
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();
    await settle();
    assert.equal(await steps.count(), 2);
    assert.equal((await label(0).textContent()).trim(), 'Conversazione compattata. Rimossi 28 messaggi, ~52k token');
    assert.equal((await label(1).textContent()).trim(), locales['progress.compact_failed']);
    assert.equal(await steps.nth(0).locator('summary > svg.ui-icon').count(), 1, 'FoldVertical exists in the bundled icon set');
    assert.deepEqual(await page.locator('#activity-card [data-activity-group]').evaluateAll(groups => groups.map(group => group.dataset.activityGroup)), ['outputs', 'sources'], 'The dock card does not list a compaction');

    // Opening a step shows the summary that replaced the old messages, or the reason it failed.
    await page.locator('#messages .turn-history > summary').click();
    await steps.nth(0).locator('summary').click();
    await steps.nth(1).locator('summary').click();
    assert.equal(await steps.nth(0).locator('.turn-step__body').textContent(), '## Obiettivo\nMigrare il database.');
    assert.equal(await steps.nth(1).locator('.turn-step__body').textContent(), 'summarizer unavailable');
    const shots = resolve(__dirname, '../../.artifact/compaction');mkdirSync(shots, {recursive:true});
    await page.locator('#messages').screenshot({path:resolve(shots, 'saved-turn.png')});

    // While the model works the step is "in corso", then the same step reports the result.
    await page.evaluate(() => openConversation('two', false));
    await settle();
    const live = (extra) => page.evaluate(extra => __emit('chat-progress', {conversation_id:'two', kind:'__activity', text:JSON.stringify({kind:'tool', id:'k1', action:'compact_context', ...extra})}), extra);
    await page.evaluate(() => {window.__send = requestChat({conversation_id:'two', content:'Lavora a lungo.'});});
    await page.waitForFunction(() => state.runs.get('two')?.pending);
    await live({status:'running'});
    await settle();
    assert.equal(await steps.count(), 1);
    assert.equal((await label(0).textContent()).trim(), locales['progress.compact_context']);
    assert.equal(await steps.nth(0).getAttribute('data-status'), 'running');
    assert.equal(await label(0).evaluate(node => node.classList.contains('is-working-text')), true);
    await page.screenshot({path:resolve(shots, 'running.png')});
    await live({status:'completed', removed:3, tokens:1200, from:2, summary:'Riassunto.'});
    await settle();
    assert.equal(await steps.count(), 1, 'The result replaces the running step');
    assert.equal((await label(0).textContent()).trim(), 'Conversazione compattata. Rimossi 3 messaggi, ~1k token');
    assert.equal(await label(0).evaluate(node => node.classList.contains('is-working-text')), false);
    await page.evaluate(() => {
      window.__activity = [{kind:'tool', id:'k1', action:'compact_context', status:'completed', removed:3, tokens:1200, from:2, summary:'Riassunto.'}];
      __finish();
    });
    await page.waitForFunction(() => !state.busy);
    await settle();
    assert.equal((await label(0).textContent()).trim(), 'Conversazione compattata. Rimossi 3 messaggi, ~1k token');

    assert.deepEqual(errors, []);
    console.log('PASS: a compaction shows as running, then as a step with its size and summary, and failures say so.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
