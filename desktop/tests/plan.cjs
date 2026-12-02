// The Plan view is derived from update_plan tool events. Nothing here touches real chats or the installed app.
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
    await page.addInitScript(({locales}) => {
      window.__events = {};
      const plan = [
        {id:'a', title:'Leggere il codice', status:'done'},
        {id:'b', title:'Scrivere il test', status:'done', depends_on:['a']},
        {id:'c', title:'Implementare la parte A', status:'in_progress', depends_on:['b']},
        {id:'d', title:'Implementare la parte B', status:'pending', depends_on:['b']},
        {id:'e', title:'Verifica finale', status:'blocked', depends_on:['c', 'd']},
      ];
      const tool = (id, extra) => ({kind:'tool', id, action:'update_plan', status:'completed', ...extra});
      const saved = [
        {role:'user', content:'Prepara tutto.'},
        // The newest list wins; a failed update carries no list and changes nothing.
        {role:'assistant', content:'Fatto.', activity:[tool('p0', {plan:[{id:'old', title:'Piano vecchio', status:'pending'}]}), tool('p1', {plan}), tool('p2', {status:'failed'})]},
      ];
      const chat = (id, messages) => ({id, title:`Chat ${id}`, created_at:1, updated_at:1, messages});
      window.__store = {conversations:[], projects:[{id:'p', name:'Fixture', source_folders:[], conversations:[chat('one', saved), chat('two', [{role:'user', content:'Ciao.'}, {role:'assistant', content:'Ciao.'}])]}]};
      window.__store.projects[0].conversations.push(chat('compact', [
        {role:'user', content:'Controlla il piano.', attachments:[{name:'documentazione'.repeat(10) + '.pdf', content:'Fixture'}]},
        {role:'assistant', content:'Piano pronto.', activity:[tool('compact', {plan:plan.map(item => ({
          ...item, title:item.id === 'c' ? 'Rivedere la logica di sincronizzazione dei documenti ricorrenti prima della pubblicazione' : 'AccountingRecurrencesView'.repeat(5),
        }))})]},
      ]));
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
    await page.getByRole('button', {name:'Chat compact', exact:true}).first().click();
    const card = page.locator('#activity-card');
    await card.locator('.activity-row--plan').first().waitFor();
    for (const width of [1440, 320]) {
      await page.setViewportSize({width, height:540});
      const {available, content, outside} = await card.evaluate(el => {
        const left = el.getBoundingClientRect().left + el.clientLeft;
        return {available:el.clientWidth, content:el.scrollWidth, outside:[...el.querySelectorAll('button')].filter(button => {
          const box = button.getBoundingClientRect();
          return box.width && (box.left < left - 1 || box.right > left + el.clientWidth + 1);
        }).map(button => button.textContent)};
      });
      assert.equal(content, available, `Compact summary must not scroll horizontally at viewport ${width}: ${content} > ${available}`);
      assert.deepEqual(outside, [], 'Actions stay inside the card, not merely clipped');
    }
    await page.setViewportSize({width:1440, height:900});
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();

    const settle = () => page.evaluate(async () => {await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await browserQueue;});
    const texts = selector => page.locator(selector).allTextContents();
    const dockGroup = page.locator('#activity-card [data-activity-group="plan"]');
    const panelRows = page.locator('#activity-panel-content .plan-row');
    await settle();

    // The sidebar card leads with the plan, needy items first, and links to the full view.
    assert.equal(await page.locator('#activity-card [data-activity-group]').first().getAttribute('data-activity-group'), 'plan');
    assert.equal(await dockGroup.locator('.plan-count').textContent(), '2 di 5');
    assert.equal(await dockGroup.locator('.pbar.mini i').count(), 5);
    assert.deepEqual(await texts('#activity-card [data-activity-group="plan"] .activity-row__title'), ['Implementare la parte A', 'Verifica finale', 'Implementare la parte B']);
    assert.equal(await dockGroup.locator('[data-activity-focus="all:plan"]').count(), 1, 'More items than fit offers the full view');

    // The new-tab tool list reports progress without opening anything.
    await page.click('#panel-toggle');
    await page.evaluate(() => newPanelTab());
    await settle();
    assert.equal(await page.locator('#browser-empty [data-panel-tool="plan"] .panel-tool__info').textContent(), '2 di 5 completati');

    // Ctrl+Shift+P and the dock title open the same single Plan tab.
    await page.keyboard.press('Control+Shift+P');
    await settle();
    assert.equal(await page.evaluate(() => activePanelTab().section), 'plan');
    await dockGroup.locator('.activity-group__title').click();
    await settle();
    assert.equal(await page.evaluate(() => browserPage.tabs.filter(tab => tab.section === 'plan').length), 1);
    const tab = page.locator('.panel-tab.is-active');
    assert.equal(await tab.locator('.panel-tab__label').textContent(), 'Piano');
    assert.equal(await tab.locator('.panel-tab__icon').getAttribute('data-icon'), 'plan');
    assert.equal(await page.locator('#activity-panel-content .plan-summary').textContent(), '2 di 5 completati');
    assert.deepEqual(await texts('#activity-panel-content .plan-title'), ['Leggere il codice', 'Scrivere il test', 'Implementare la parte A', 'Implementare la parte B', 'Verifica finale']);
    assert.deepEqual(await page.locator('#activity-panel-content .plan-mark').evaluateAll(marks => marks.map(mark => [mark.dataset.status, mark.getAttribute('aria-label')])),
      [['done', 'Completato'], ['done', 'Completato'], ['in_progress', 'In corso'], ['pending', 'Da fare'], ['blocked', 'Bloccato']]);
    assert.equal(await page.locator('#activity-panel-content [role=list] > [role=listitem], #activity-panel-content [role=list] > .plan-group > [role=listitem]').count(), 5);
    assert.equal(await panelRows.nth(4).getAttribute('title'), 'Dopo: Implementare la parte A, Implementare la parte B');
    assert.equal(await panelRows.nth(0).getAttribute('title'), null, 'A task with no prerequisite has no tooltip');

    // The head counts what is done, running and blocked, with one bar segment per item.
    assert.deepEqual(await page.locator('#activity-panel-content .plan-head .sum > span').allTextContents(), ['2 di 5 completati', '1 in corso · 1 bloccato']);
    assert.deepEqual(await page.locator('#activity-panel-content .plan-head .pbar i').evaluateAll(items => items.map(item => item.className)), ['ok', 'ok', 'now', '', 'warn']);
    assert.equal(await page.locator('#activity-panel-content .plan-mark.ring').count(), 1, 'The running item spins');
    assert.equal(await page.locator('#activity-panel-content .plan-legend > span').count(), 5);
    assert.match(await page.locator('#activity-panel-content .plan-box strong').textContent(), /^Aggiornato alle \d{2}:\d{2}$/);

    // Parallel tasks share a box; a line joins each step to the next and is green once the step is done (prototype .prow.link / .pgroup.link).
    assert.deepEqual(await page.locator('#activity-panel-content .plan-group .plan-row').allTextContents(), ['Implementare la parte A', 'Implementare la parte B']);
    assert.equal(await page.locator('#activity-panel-content .plan-group > small').textContent(), 'in parallelo · dopo «Scrivere il test»');
    const links = await panelRows.evaluateAll(rows => rows.map(row => {
      if (!row.classList.contains('link')) return null;
      const after = getComputedStyle(row, '::after'), next = row.nextElementSibling;
      const end = row.getBoundingClientRect().top + parseFloat(after.top) + parseFloat(after.height);
      const mark = row.querySelector('.plan-mark');
      return {done:row.classList.contains('ok'), toBox:row.classList.contains('to-box'), color:after.backgroundColor,
        left:parseFloat(after.left) + parseFloat(after.width) / 2 - (mark.offsetLeft + mark.offsetWidth / 2), below:parseFloat(after.top) - (mark.offsetTop + mark.offsetHeight),
        gap:next.classList.contains('plan-group') ? next.getBoundingClientRect().top - end : next.getBoundingClientRect().top + next.querySelector('.plan-mark').offsetTop - end};
    }));
    assert.deepEqual(links.map(link => link && [link.done, link.toBox]), [[true, false], [true, true], null, null, null]);
    for (const link of links.filter(Boolean)) {
      assert.ok(Math.abs(link.left) < 0.6 && Math.abs(link.below - 2) < 0.6, `The line leaves from under the mark: ${JSON.stringify(link)}`);
      assert.ok(Math.abs(link.gap - (link.toBox ? 0 : 2)) < 0.6, `The line meets the next mark, or the box border: ${JSON.stringify(link)}`);
    }
    assert.equal(links[0].color, 'rgba(134, 217, 160, 0.55)');
    const box = await page.locator('#activity-panel-content .plan-group').evaluate(node => ({link:node.classList.contains('link'), ok:node.classList.contains('ok'), color:getComputedStyle(node, '::after').backgroundColor}));
    assert.deepEqual(box, {link:true, ok:false, color:'rgb(65, 63, 86)'}, 'The box joins the item waiting for it, grey while it runs');
    const shots = resolve(__dirname, '../../.artifact/plan');mkdirSync(shots, {recursive:true});
    await page.screenshot({path:resolve(shots, 'plan-desktop.png')});
    await page.evaluate(() => setBrowserWidth(360, false));
    await settle();
    await page.locator('#browser-panel').screenshot({path:resolve(shots, 'plan-360.png')});
    assert.equal(await page.locator('#activity-panel-content').evaluate(node => node.scrollWidth <= node.clientWidth), true, 'No horizontal scroll at 360px');
    await page.evaluate(() => setBrowserWidth(640, false));

    // A turn that is still running updates the sidebar and the open view as the model plans.
    await page.evaluate(() => openConversation('two', false));
    await settle();
    assert.equal(await page.locator('#activity-panel-content .plan-panel .activity-empty').textContent(), locales['plan.empty'], 'A chat without a plan says how one appears');
    assert.equal(await dockGroup.count(), 0);
    const live = (id, extra) => page.evaluate(({id, extra}) => __emit('chat-progress', {conversation_id:'two', kind:'__activity', text:JSON.stringify({kind:'tool', id, action:'update_plan', ...extra})}), {id, extra});
    await page.evaluate(() => {window.__send = dispatchMessage('two', {content:'Pianifica il lavoro.', attachments:[], edit_index:null});});
    await page.waitForFunction(() => state.runs.get('two')?.pending);
    await live('q1', {status:'running'});
    await settle();
    assert.equal(await dockGroup.count(), 0, 'A running update has no list yet');
    const first = [{id:'x', title:'Raccogliere i requisiti', status:'done'}, {id:'y', title:'Scrivere il codice', status:'in_progress'}, {id:'z', title:'Provare', status:'pending'}];
    await live('q1', {status:'completed', plan:first});
    await settle();
    assert.equal(await dockGroup.locator('.plan-count').textContent(), '1 di 3');
    assert.equal(await panelRows.count(), 3);
    assert.equal(await page.locator('#activity-panel-content .plan-group, #activity-panel-content .is-linked').count(), 0, 'A list without prerequisites is plain');
    assert.equal(await dockGroup.locator('[data-activity-focus="all:plan"]').count(), 0, 'Three items fit the card');
    // While the turn runs the chat shows where the plan is, under the message that started it.
    const work = page.locator('#messages > .sa-work');
    await page.waitForFunction(() => /passo 2 di 3/.test(document.querySelector('#messages > .sa-work')?.textContent || ''));
    assert.equal(await work.locator('.sa-work__text').textContent(), 'Chat two · passo 2 di 3: Scrivere il codice');
    assert.match(await work.locator('time').textContent(), /^0:0\d$/);
    assert.equal(await work.evaluate(row => row.previousElementSibling?.querySelector('.msg__text')?.textContent), 'Pianifica il lavoro.');
    await live('q1', {status:'completed', plan:first.map(item => ({...item, status:item.id === 'z' ? 'in_progress' : 'done'}))});
    await settle();
    assert.equal(await dockGroup.locator('.plan-count').textContent(), '2 di 3', 'Later updates replace the list in place');
    assert.equal(await page.locator('#activity-panel-content .plan-summary').textContent(), '2 di 3 completati');
    await page.waitForFunction(() => /passo 3 di 3: Provare/.test(document.querySelector('#messages > .sa-work')?.textContent || ''));

    // The finished turn keeps it, and a newer empty list clears it.
    await page.evaluate(() => {
      window.__activity = [{kind:'tool', id:'q1', action:'update_plan', status:'completed', plan:[{id:'x', title:'Raccogliere i requisiti', status:'done'}, {id:'y', title:'Scrivere il codice', status:'done'}, {id:'z', title:'Provare', status:'in_progress'}]}];
      __finish();
    });
    await page.waitForFunction(() => !state.busy);
    await settle();
    assert.equal(await work.count(), 0, 'The row leaves with the turn');
    assert.equal(await dockGroup.locator('.plan-count').textContent(), '2 di 3', 'The saved turn is the source after the run');
    await page.evaluate(() => {
      state.messages.push({role:'assistant', content:'Piano chiuso.', activity:[{kind:'tool', id:'q2', action:'update_plan', status:'completed', plan:[]}]});
      renderMessages();
    });
    await settle();
    assert.equal(await dockGroup.count(), 0, 'A cleared plan leaves the sidebar');
    assert.equal(await page.locator('#activity-panel-content .plan-panel .activity-empty').count(), 1);

    assert.deepEqual(errors, []);
    console.log('PASS: the chat plan shows in the sidebar and the Plan tab, follows live updates and survives the turn.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
