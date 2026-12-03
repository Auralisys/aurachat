// v3:grill — the Super agents tabs of the side panel (piano §11): «Super agents», «Contesto di X», «Decisioni di X».
// Agent tabs open by chat type; left untouched they close when the chat changes, once opened or used they stay, never
// duplicate, and answer to Ctrl+Shift+U (Super agents) and Ctrl+Shift+T (reopen the last closed tab). «Decisioni» lists
// the saved grill nodes.
const {chromium} = require('playwright');
const {readFileSync, mkdirSync} = require('node:fs');
const {resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const assert = require('node:assert/strict');

(async () => {
  const browser = await chromium.launch({channel:'msedge', headless:true});
  try {
    const page = await browser.newPage({viewport:{width:1440, height:1100}});
    const errors = [];page.on('pageerror', error => errors.push(error.message));
    const locales = JSON.parse(readFileSync(resolve(__dirname, '../ui/locales/it.json'), 'utf8'));
    await page.addInitScript({path:resolve(__dirname, 'fixtures/agents-fixture.js')});
    await page.addInitScript(({locales}) => {
      window.__events = {};
      const said = text => [{role:'user', content:text}, {role:'assistant', content:'Fatto.', created_at:Date.UTC(2026, 11, 1, 10, 52)}];
      const chat = (id, title, extra) => ({id, title, created_at:1, updated_at:1, context_tokens:0, messages:said('Ciao'), ...extra});
      const data = {projects:[], conversations:[
        chat('c1', 'Pagina prezzi', {}),
        chat('chat-rodrigo', 'Rodrigo', {type:'chat', agent_id:'rodrigo'}),
        chat('train-rodrigo', 'Addestramento di Rodrigo', {type:'training', agent_id:'rodrigo'}),
        chat('chat-greta', 'Greta', {type:'chat', agent_id:'greta'}),
        chat('team-chat', 'Gestione squadra', {type:'team_management', agent_id:null}),
      ]};
      const config = {firebase_email:'demo@example.com', firebase_auth_set:true, api_key_set:true, models:['demo'], active_model:'demo'};
      window.__emit = (name, payload) => window.__events[name]?.({payload});
      window.__data = data;
      window.__TAURI__ = {window:{getCurrentWindow:() => ({minimize(){}, close(){}, async listen(name, fn) {const old = window.__events[name];window.__events[name] = event => {old?.(event);fn(event);};return () => {};}})},
        core:{invoke:async (cmd, args) => {
          const fixture = window.__agentsFixture.handle(cmd, args);
          if (fixture !== undefined) return fixture;
          if (cmd === 'get_locale') return JSON.stringify(locales);
          if (['get_config', 'get_local_config'].includes(cmd)) return config;
          if (['get_data', 'refresh_data'].includes(cmd)) return structuredClone(data);
          if (cmd === 'save_data') return args.data;
          if (['list_shells', 'list_approvals', 'list_questions'].includes(cmd)) return [];
          if (cmd === 'speech_model_status') return {ready:false, busy:false};
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    const settle = () => page.evaluate(async () => {for (let i = 0; i < 4; i++) await new Promise(requestAnimationFrame);await browserQueue;});
    const open = async id => {await page.evaluate(id => openConversation(id, false), id);await settle();};
    const content = page.locator('#activity-panel-content');
    const pane = section => content.locator(`.gpane[data-pane="${section}"]`);
    const sections = () => page.evaluate(() => browserPage.tabs.map(tab => tab.section || 'new'));
    const active = () => page.evaluate(() => activePanelTab()?.section || null);
    const tab = section => page.locator('#panel-tabs .panel-tab').filter({has:page.locator(`[title="${section}"]`)});
    const calls = cmd => page.evaluate(cmd => window.__agentsFixture.calls.filter(([name]) => name === cmd).map(([, args]) => args), cmd);
    const shots = resolve(__dirname, '../../.artifact/grill-panel');mkdirSync(shots, {recursive:true});

    // A normal chat leaves the panel alone.
    await open('c1');
    assert.deepEqual(await sections(), []);

    // A Super agent's direct chat opens only «Contesto di X»: «Super agents» would be one tab too many.
    await open('chat-rodrigo');
    await pane('ctx:rodrigo').locator('.who-card').waitFor();
    assert.deepEqual(await sections(), ['ctx:rodrigo']);
    assert.equal(await active(), 'ctx:rodrigo');
    const ctxTab = tab('Contesto di Rodrigo');
    assert.equal(await ctxTab.locator('.panel-tab__label').textContent(), 'Rodrigo');
    assert.equal(await ctxTab.evaluate(node => node.classList.contains('is-grill')), true);
    assert.equal(await ctxTab.locator('.panel-tab__icon .agent-avatar.xs').textContent(), 'R');
    const ctx = pane('ctx:rodrigo');
    assert.equal(await ctx.locator('.who-card__t b').textContent(), 'Rodrigo');
    assert.equal(await ctx.locator('.who-card__t span').textContent(), 'Project Manager · riporta a Olga · 14 regole');
    assert.equal(await ctx.locator('.actions').count(), 0, 'In his own chat the context has no «Apri chat»');
    await ctx.locator('.rows').first().waitFor();
    assert.deepEqual(await ctx.locator('h4').allTextContents(), ['Chat che segue4', 'Attività in coda2', 'Permessi']);
    assert.deepEqual(await ctx.locator('.tool-tag').allTextContents(), ['Codex', 'AuraChat', 'Claude', 'Copilot']);
    assert.deepEqual(await ctx.locator('.rows').first().locator('.row > :last-child').evaluateAll(dots => dots.map(dot => `${dot.className}:${dot.title}`)),
      ['sdot err:Ferma', 'spin:In corso', 'sdot:Conclusa', 'sdot ok:Conclusa oggi']);
    assert.deepEqual(await ctx.locator('.rows').nth(1).locator('.row').allTextContents(), ['Avvisarti quando Codex si azzeramar 17:47', 'Riepilogo settimanale dei progettiven 18:00']);
    assert.equal(await ctx.locator('.box strong').last().textContent(), 'Accesso completo');
    assert.equal(await ctx.locator('.pane-note').textContent(), locales['panel.ctx.note'].replace('{name}', 'Rodrigo'));

    // A registry scan that changes an external session refreshes the followed chats in place.
    await page.evaluate(() => {window.__agentsFixture.grill.follows.rodrigo[0].state = 'running';window.__emit('ext-sessions-changed', {ids:['codex:spalletta']});});
    await page.waitForFunction(() => document.querySelector('[data-pane="ctx:rodrigo"] .rows .row > :last-child')?.className === 'spin');
    assert.deepEqual(await ctx.locator('.tool-tag').allTextContents(), ['Codex', 'AuraChat', 'Claude', 'Copilot']);
    await page.evaluate(() => {window.__agentsFixture.grill.follows.rodrigo[0].state = 'failed';window.__emit('ext-sessions-changed', {ids:['codex:spalletta']});});
    await page.waitForFunction(() => document.querySelector('[data-pane="ctx:rodrigo"] .rows .row > :last-child')?.className === 'sdot err');

    // Left untouched, the tab opened for the chat closes with it and the panel goes back to closed.
    await open('c1');
    assert.deepEqual(await sections(), []);
    assert.equal(await page.evaluate(() => browserPage.open), false);

    // Closing it with × in a chat keeps it closed there, even when you come back.
    await open('chat-greta');
    assert.deepEqual(await sections(), ['ctx:greta']);
    await tab('Contesto di Greta').locator('.panel-tab__close').click();
    await settle();
    assert.deepEqual(await sections(), []);
    await open('c1');
    await open('chat-greta');
    assert.deepEqual(await sections(), []);
    assert.equal(await page.evaluate(() => browserPage.open), false);

    // A tab you use belongs to you: it stays through a normal chat and never duplicates.
    await open('chat-rodrigo');
    assert.deepEqual(await sections(), ['ctx:rodrigo']);
    await ctx.locator('.pane-note').click();
    await open('c1');
    assert.deepEqual(await sections(), ['ctx:rodrigo']);
    await ctx.locator('h4', {hasText:'Adesso'}).waitFor();
    assert.deepEqual(await ctx.locator('h4').allTextContents(), ['Adesso', 'Chat che segue4', 'Attività in coda2'], 'in another chat «Adesso» replaces the permissions, as in screen-07');
    await open('chat-rodrigo');
    assert.deepEqual(await sections(), ['ctx:rodrigo']);

    // His training chat opens «Decisioni» first, beside the existing context tab.
    await open('train-rodrigo');
    const dec = pane('dec:rodrigo');
    await dec.locator('.map').waitFor();
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo']);
    assert.equal(await active(), 'dec:rodrigo');
    assert.equal(await tab('Decisioni di Rodrigo').locator('.panel-tab__label').textContent(), 'Decisioni');
    assert.deepEqual(await dec.locator('.legend > span').allTextContents(), ['decisa', 'aperta', 'rimandata', "aspetta un'altra"]);
    assert.deepEqual(await dec.locator('.plan-head .sum > span').allTextContents(), ['5 di 9 decise', 'giro 2 in corso']);
    assert.equal(await dec.locator('.plan-head .sum b').textContent(), '5');
    assert.deepEqual(await dec.locator('.pbar i').evaluateAll(bars => bars.map(bar => bar.className)), ['ok', 'ok', 'ok', 'now', '', '', 'ok', 'ok', 'warn']);
    assert.deepEqual(await dec.locator('.node.parent .grow').allTextContents(), ['Compiti', "Limiti d'uso", 'Pull request', 'Notifiche']);
    assert.deepEqual(await dec.locator('.node.parent small').allTextContents(), ['2 di 2', '1 di 2', '0 di 2', '2 di 3']);
    const tasks = dec.locator('.node.parent').first();
    assert.equal(await tasks.getAttribute('aria-expanded'), 'false', 'A finished topic starts closed');
    assert.equal(await tasks.locator('.s-ok').count(), 1);
    const rows = async () => dec.locator('.plan-branch__items:not([hidden]) .node.child').evaluateAll(nodes => nodes.map(node =>
      [node.querySelector('.grow').textContent, node.querySelector('small')?.textContent || '', node.querySelector('.ring') ? 'ring' : [...node.querySelector('.gi').classList].find(name => name.startsWith('s-'))]));
    assert.deepEqual(await rows(), [
      ['Avviso prima del blocco', 'al 90%', 's-ok'], ['Dove continuare', 'adesso', 'ring'],
      ['Aprire PR senza chiedere', 'giro 2', 's-open'], ['Chi le revisiona', 'dopo «Aprire PR senza chiedere»', 's-blocked'],
      ['Finestra di 30 minuti', '', 's-ok'], ['Lingua e tono', '', 's-ok'], ['Orari di silenzio', 'rimandata', 's-later'],
    ]);
    assert.deepEqual(await dec.locator('.box > *').allTextContents(), ['Profilo v7 · 14 regole', 'Prove: 6 su 6 superate · aggiornato il 30 novembre']);
    await page.screenshot({path:resolve(shots, 'dec-rodrigo.png')});

    // An answer saved as a grill decision redraws the map: the next open question becomes «adesso».
    await tasks.click();
    assert.equal(await tasks.getAttribute('aria-expanded'), 'true');
    await page.evaluate(() => invoke('grill_node_update', {id:'g-l2', patch:{answer:'Claude', state:'decided'}}));
    await page.waitForFunction(() => document.querySelector('#activity-panel-content .plan-head .sum b')?.textContent === '6');
    assert.equal(await tasks.getAttribute('aria-expanded'), 'true', 'A topic the user opened stays open');
    assert.equal(await dec.locator('.node.parent').nth(1).getAttribute('aria-expanded'), 'false', 'A topic that is now complete closes, with its check');
    assert.equal(await dec.locator('.node.parent').nth(1).locator('small').textContent(), '2 di 2');
    assert.deepEqual((await rows()).slice(2, 4), [['Aprire PR senza chiedere', 'adesso', 'ring'], ['Chi le revisiona', 'dopo «Aprire PR senza chiedere»', 's-blocked']]);

    // The team chat opens «Super agents» as an org chart, with «Tu» on top.
    await open('team-chat');
    const team = pane('team');
    await team.locator('.clist').waitFor();
    assert.equal(await active(), 'team');
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo', 'team']);
    assert.equal(await tab('Super agents').locator('.panel-tab__icon .ui-icon').count(), 1);
    assert.equal(await team.locator('.team-head span').textContent(), '6 agenti · 5 attivi');
    assert.equal(await team.locator('.clist').evaluate(list => list.classList.contains('is-org')), true);
    assert.equal(await team.locator('.cm.me').isVisible(), true);
    assert.equal(await team.locator('.cm.me .cm__name').textContent(), 'Turicevi i riepiloghi di Olga');
    assert.deepEqual(await team.locator('[data-view]').evaluateAll(buttons => buttons.map(button => button.getAttribute('aria-selected'))), ['false', 'true']);
    const visible = () => team.locator('.cm[data-id]').evaluateAll(rows => rows.filter(row => row.checkVisibility()).sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top).map(row => row.dataset.id));
    assert.deepEqual(await visible(), ['olga', 'rodrigo', 'greta', 'bruno', 'lia', 'ettore']);
    const branch = id => team.locator(`.cm-branch:has(> .cm[data-id="${id}"])`);
    assert.deepEqual(await branch('olga').locator(':scope > ul > li > .cm').evaluateAll(rows => rows.map(row => row.dataset.id)), ['rodrigo','ettore']);
    assert.deepEqual(await branch('rodrigo').locator(':scope > ul > li > .cm').evaluateAll(rows => rows.map(row => row.dataset.id)), ['greta','bruno','lia']);
    const rail = item => item.evaluate(el => [getComputedStyle(el, '::before').borderLeftWidth, getComputedStyle(el.firstElementChild, '::before').borderBottomWidth]);
    assert.deepEqual(await rail(branch('rodrigo')), ['1px','1px'], 'the trunk to the next sibling continues past a nested team');
    assert.deepEqual(await rail(branch('lia')), ['0px','1px'], 'the last child ends with an elbow rather than a dangling trunk');
    await page.screenshot({path:resolve(shots, 'team-org.png')});

    // Filters and the list view; the list hides «Tu» and follows the agents' order.
    assert.deepEqual(await team.locator('.chip').allTextContents(), ['Tutti 6', 'Attivi 5', 'Ti aspettano 1', 'In pausa 1']);
    await team.locator('[data-f="wait"]').click();
    assert.deepEqual(await visible(), ['lia']);
    assert.equal(await branch('lia').locator('..').evaluate(el => el.classList.contains('clist')), true, 'do not connect Lia to Tu when Rodrigo is filtered out');
    assert.equal(await team.locator('[data-f="wait"]').getAttribute('aria-selected'), 'true');
    await page.keyboard.press('ArrowRight');
    assert.equal(await team.locator('[data-f="paused"]').getAttribute('aria-selected'), 'true');
    assert.deepEqual(await visible(), ['ettore']);
    assert.equal(await page.evaluate(() => document.activeElement.dataset.f), 'paused');
    await team.locator('[data-f="all"]').click();
    await team.locator('[data-view="list"]').click();
    assert.equal(await team.locator('.cm.me').isVisible(), false);
    assert.equal(await team.locator('.cm[data-id="greta"] .cm__st').textContent(), 'Tu: Controlla la PR #214 prima di stasera');
    assert.equal(await team.locator('.cm[data-id="greta"] .cm__st .ticks').count(), 1);
    assert.equal(await team.locator('.cm[data-id="rodrigo"] .cm__st').evaluate(line => line.classList.contains('st-typing')), true);
    assert.equal(await team.locator('.cm[data-id="lia"] .cm__st').evaluate(line => line.classList.contains('st-wait')), true);
    assert.equal(await team.locator('.cm[data-id="ettore"]').evaluate(row => row.classList.contains('is-paused')), true);
    await team.locator('.cm[data-id="rodrigo"]').hover();
    await page.screenshot({path:resolve(shots, 'team-list.png')});

    // Live activity from the backend updates the list without a reload.
    await page.evaluate(() => {
      const activity = {kind:'waiting', reason:'question'};
      __agentsFixture.agents.find(agent => agent.id === 'olga').activity = activity;
      __emit('super-agent-activity', {id:'olga', activity});
    });
    await settle();
    assert.equal(await team.locator('[data-f="wait"]').textContent(), 'Ti aspettano 2');

    // Settings inside the tab: back with the button or Escape, pause and resume through the backend.
    await team.locator('.cm[data-id="ettore"]').hover();
    await team.locator('.cm[data-id="ettore"] [aria-label="Impostazioni di Ettore"]').click();
    await team.locator('.set-back').waitFor();
    assert.equal(await team.locator('.set-back b').textContent(), 'Impostazioni di Ettore');
    assert.deepEqual(await team.locator('.set-fields > div').evaluateAll(rows => rows.map(row => [row.firstElementChild.textContent, row.lastElementChild.textContent])),
      [['Nome', 'Ettore'], ['Ruolo', 'Documentazione'], ['Colore', '#3F7BE0'], ['Sigla, massimo 2 caratteri', 'E'], ['Riporta a', 'Olga']]);
    assert.equal(await page.evaluate(() => document.activeElement.dataset.activityFocus), 'grill:back');
    await page.screenshot({path:resolve(shots, 'team-settings.png')});
    await team.locator('.actions .btn.secondary').click();
    await page.waitForFunction(() => document.querySelector('#activity-panel-content .actions .btn.secondary')?.textContent === 'Metti in pausa');
    assert.deepEqual(await calls('agent_set_state'), [{id:'ettore', state:'active'}]);
    await page.keyboard.press('Escape');
    await team.locator('.clist').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.dataset.activityFocus), 'grill:set:ettore');
    assert.equal(await team.locator('.cm[data-id="ettore"]').evaluate(row => row.classList.contains('is-paused')), false);
    await team.locator('.cm[data-id="ettore"]').hover();
    await team.locator('.cm[data-id="ettore"] [aria-label="Impostazioni di Ettore"]').click();
    await team.locator('[aria-label="Torna ai Super agents"]').click();
    await team.locator('.clist').waitFor();

    // A row opens the agent's context; «Decisioni» and chat buttons work from the row too, without duplicates.
    await team.locator('.cm[data-id="greta"] .cm__open').click();
    const greta = pane('ctx:greta');
    await greta.locator('.box').first().waitFor();
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo', 'team', 'ctx:greta']);
    assert.deepEqual(await greta.locator('.actions .btn').allTextContents(), ['Apri chat', 'Decisioni']);
    assert.equal(await greta.locator('h4').first().textContent(), 'Adesso');
    assert.equal(await greta.locator('.box strong').first().textContent(), 'Tu: Controlla la PR #214 prima di stasera');
    assert.match(await greta.locator('.box span').first().textContent(), /^Ha letto il tuo messaggio alle \d\d:\d\d$/);
    await page.screenshot({path:resolve(shots, 'ctx-greta.png')});
    await greta.locator('.actions .btn.primary').click();
    await page.waitForFunction(() => state.activeConversationId === 'chat-greta');
    await settle();
    assert.equal(await active(), 'ctx:greta');
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo', 'team', 'ctx:greta'], 'Opening the chat reuses the context tab');
    assert.equal(await greta.locator('.actions').count(), 0);
    assert.deepEqual(await calls('agent_open_chat'), [{id:'greta', kind:'direct'}]);

    // Shortcuts: Ctrl+Shift+U shows «Super agents», Ctrl+Shift+T reopens the last closed tab.
    await page.evaluate(() => closePanelTab(browserPage.tabs.find(tab => tab.section === 'ctx:greta')));
    await settle();
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo', 'team']);
    await page.locator('#composer-input').focus();
    await page.keyboard.press('Control+Shift+U');
    await settle();
    assert.equal(await active(), 'team');
    await page.keyboard.press('Control+Shift+T');
    await settle();
    assert.equal(await active(), 'ctx:greta');
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo', 'team', 'ctx:greta']);

    // «Nuova scheda» offers the Super agents tool and the avatars; the six standard tools stay as they are.
    await page.evaluate(() => newPanelTab());
    await settle();
    const tool = page.locator('#panel-open-team');
    await tool.waitFor();
    assert.equal(await page.locator('#browser-empty [data-panel-tool]').count(), 6);
    assert.deepEqual(await page.locator('#browser-empty .panel-tools > button').evaluateAll(tiles => tiles.slice(0, 3).map(tile => tile.id || tile.dataset.panelTool)),
      ['panel-open-team', 'plan', 'panel-open-git'], 'prototype order: Super agents, Piano, then the standard tools');
    assert.equal(await tool.locator('.panel-tool__title').textContent(), 'Super agents');
    assert.equal(await tool.locator('.panel-tool__info').textContent(), 'Nuovo · 6 agenti · 2 ti aspettano');
    assert.equal(await tool.locator('kbd').textContent(), 'Ctrl+Shift+U');
    assert.deepEqual(await page.locator('#panel-team-section .avrow button').allTextContents(), ['OOlga', 'RRodrigo', 'GGreta', 'BBruno', 'LLia', 'EEttore']);
    await page.screenshot({path:resolve(shots, 'new-tab.png')});
    await page.locator('#panel-team-section [title="Contesto di Bruno"]').click();
    await pane('ctx:bruno').locator('.who-card').waitFor();
    assert.deepEqual(await sections(), ['ctx:rodrigo', 'dec:rodrigo', 'team', 'ctx:greta', 'ctx:bruno'], 'The blank tab becomes the context tab');

    // A tab whose agent no longer exists says so and offers to close it.
    await page.evaluate(() => openPanelSection('ctx:ghost'));
    await pane('ctx:ghost').locator('.empty').waitFor();
    assert.equal(await pane('ctx:ghost').locator('p').textContent(), 'Questo agente non esiste più.');
    await pane('ctx:ghost').locator('button').click();
    await settle();
    assert.equal((await sections()).includes('ctx:ghost'), false);

    // The context of an agent seen from another chat, as the prototype draws it.
    await open('c1');
    await page.evaluate(() => openPanelSection('ctx:rodrigo'));
    await ctx.locator('.rows').first().waitFor();
    assert.deepEqual(await ctx.locator('.actions .btn').allTextContents(), ['Apri chat', 'Decisioni']);
    assert.equal(await ctx.locator('h4').first().textContent(), 'Adesso');
    await page.screenshot({path:resolve(shots, 'ctx-rodrigo.png')});

    // The panel hands off to the agents page (agents.js): «Vedi tutti», «Modifica tutto», and a chat created after the
    // sidebar data was loaded, which is fetched before opening and keeps its context tab.
    await page.evaluate(() => openPanelSection('team'));
    await team.locator('.clist').waitFor();
    await team.locator('[data-activity-focus="grill:all"]').click();
    await page.locator('#view-agents').waitFor();
    assert.equal(await page.locator('#view-chat').isHidden(), true);
    await page.evaluate(() => saAgents.closePage());
    await team.locator('.cm[data-id="ettore"]').hover();
    await team.locator('.cm[data-id="ettore"] [aria-label="Impostazioni di Ettore"]').click();
    await team.locator('[data-activity-focus="grill:edit:ettore"]').click();
    await page.locator('#sa-side.is-settings').waitFor();
    assert.equal(await page.locator('#sa-set-title').textContent(), 'Impostazioni di Ettore');
    await page.evaluate(() => saAgents.closePage());
    await page.evaluate(() => {
      __agentsFixture.agents.find(agent => agent.id === 'bruno').direct_chat_id = 'chat-bruno';
      __data.conversations.push({id:'chat-bruno', title:'Bruno', created_at:1, updated_at:1, context_tokens:0, type:'chat', agent_id:'bruno', messages:[{role:'user', content:'Ciao'}]});
    });
    assert.equal(await page.evaluate(() => !!findConversation('chat-bruno')), false);
    await page.evaluate(() => openPanelSection('ctx:bruno'));
    await pane('ctx:bruno').locator('[data-activity-focus="grill:ctx-chat:bruno"]').click();
    await page.waitForFunction(() => state.activeConversationId === 'chat-bruno');
    await settle();
    assert.equal(await active(), 'ctx:bruno');
    assert.equal((await sections()).filter(section => section === 'ctx:bruno').length, 1);

    // An untouched tab opened for a chat hands the panel back on the tab you were using.
    await page.evaluate(() => closePanelTab(browserPage.tabs.find(tab => tab.section === 'ctx:rodrigo')));
    await page.evaluate(() => openPanelSection('team'));
    await open('chat-rodrigo');
    assert.equal(await active(), 'ctx:rodrigo');
    await open('c1');
    assert.equal(await active(), 'team');
    assert.equal((await sections()).includes('ctx:rodrigo'), false);

    assert.deepEqual(errors, []);
    console.log('PASS: Super agents tabs open per chat type, close when untouched, persist once used, dedup, answer to shortcuts and show context and decisions.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
