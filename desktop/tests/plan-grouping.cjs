// v3:grill — the Plan tab in Super agent and team chats: a map grouped by assignee (piano §9), with collapsible
// groups, «x di y» counts, the spinning ring with «adesso», «aspetta un'altra» and the agent's queue in a direct chat.
// A direct chat whose plan is all the agent's own and has nothing queued stays flat, as the prototype draws it.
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
    await page.addInitScript(() => {window.__agentsFixture.grill.queue.rodrigo = [];});
    await page.addInitScript(({locales}) => {
      window.__events = {};
      const tool = plan => ({kind:'tool', id:'p1', action:'update_plan', status:'completed', plan});
      const said = plan => [{role:'user', content:'Organizza il lavoro.'}, {role:'assistant', content:'Fatto.', created_at:Date.UTC(2026, 11, 1, 10, 52), activity:[tool(plan)]}];
      const team = [
        {id:'a', title:'Leggere la pagina prezzi', status:'done', assignee:'rodrigo'},
        {id:'b', title:'Screenshot su mobile', status:'in_progress', assignee:'rodrigo', depends_on:['a']},
        {id:'c', title:'Revisione PR #214', status:'done', assignee:'greta'},
        {id:'d', title:'Revisione del changelog', status:'done', assignee:'greta', note:'approvata'},
        {id:'e', title:'Test del selettore annuale', status:'pending', assignee:'bruno', depends_on:['b']},
        {id:'f', title:'Aggiornare il changelog', status:'pending'},
      ];
      const own = [
        {id:'a', title:'Leggere la pagina prezzi', status:'done'},
        {id:'b', title:'Togliere il piano Team', status:'done', depends_on:['a']},
        {id:'c', title:'Screenshot su mobile', status:'in_progress', depends_on:['b']},
        {id:'d', title:'Aggiornare il changelog', status:'pending'},
      ];
      const chat = (id, extra, messages) => ({id, title:`Chat ${id}`, created_at:1, updated_at:1, context_tokens:0, messages, ...extra});
      const data = {projects:[], conversations:[
        chat('team-chat', {type:'team_management', agent_id:null}, said(team)),
        chat('chat-rodrigo', {type:'chat', agent_id:'rodrigo'}, said(own)),
        chat('chat-bruno', {type:'chat', agent_id:'bruno'}, said([{id:'x', title:'Preparare i dati di prova', status:'in_progress', note:'quasi fatto'}])),
      ]};
      const config = {firebase_email:'demo@example.com', firebase_auth_set:true, api_key_set:true, models:['demo'], active_model:'demo'};
      window.__emit = (name, payload) => window.__events[name]?.({payload});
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
    const content = page.locator('#activity-panel-content');
    const open = async id => {await page.evaluate(id => openConversation(id, false), id);await settle();await page.evaluate(() => openActivity('plan'));await settle();};

    // Team chat: one group per assignee, in the order the plan names them; the rest waits to be assigned.
    await open('team-chat');
    await page.waitForFunction(() => document.querySelector('#activity-panel-content .plan-map .parent .grow')?.textContent === 'Rodrigo');
    const branches = content.locator('.plan-branch');
    assert.deepEqual(await branches.locator('.parent .grow').allTextContents(), ['Rodrigo', 'Greta', 'Bruno', 'Da assegnare']);
    assert.deepEqual(await branches.locator('.parent small').allTextContents(), ['1 di 2', '2 di 2', '0 di 1', '0 di 1']);
    assert.deepEqual(await content.locator('.plan-head .sum > span').allTextContents(), ['3 di 6 completati', '1 in corso']);
    assert.equal(await content.locator('.plan-head .pbar i').count(), 6);
    assert.equal(await content.locator('.plan-box span').textContent(), locales['plan.explain_map']);

    // A finished group starts closed, with its check; the running item spins and says «adesso».
    const greta = branches.nth(1).locator('.parent');
    assert.equal(await greta.getAttribute('aria-expanded'), 'false');
    assert.equal(await branches.nth(1).locator('.plan-branch__items').isHidden(), true);
    assert.equal(await greta.locator('.plan-branch__done').isVisible(), true);
    assert.equal(await branches.nth(0).locator('.parent').getAttribute('aria-expanded'), 'true');
    assert.equal(await branches.nth(0).locator('.parent .plan-branch__done').isVisible(), false, 'Open or unfinished groups show no check');
    const now = branches.nth(0).locator('.node.child').nth(1);
    assert.equal(await now.evaluate(node => node.classList.contains('is-now')), true);
    assert.equal(await now.locator('.plan-mark.ring').count(), 1);
    assert.equal(await now.locator('small').textContent(), 'adesso');
    const waiting = branches.nth(2).locator('.node.child');
    assert.equal(await waiting.locator('.plan-mark').getAttribute('aria-label'), "Aspetta un'altra");
    assert.equal(await waiting.locator('small').textContent(), 'dopo «Screenshot su mobile»');

    // Groups toggle with the chevron and keep their state when the panel redraws.
    await greta.click();
    assert.equal(await greta.getAttribute('aria-expanded'), 'true');
    assert.deepEqual(await branches.nth(1).locator('.node.child .grow').allTextContents(), ['Revisione PR #214', 'Revisione del changelog']);
    assert.equal(await branches.nth(1).locator('.node.child small').textContent(), 'approvata');
    await branches.nth(0).locator('.parent').click();
    await page.evaluate(() => {__emit('agents-changed', {ids:['rodrigo']});});
    await settle();
    assert.equal(await branches.nth(0).locator('.parent').getAttribute('aria-expanded'), 'false');
    assert.equal(await branches.nth(0).locator('.parent .plan-branch__done').isVisible(), false, 'A closed group that is not finished has no check');
    assert.equal(await greta.getAttribute('aria-expanded'), 'true');
    await page.keyboard.press('Tab');
    const shots = resolve(__dirname, '../../.artifact/plan');mkdirSync(shots, {recursive:true});
    await page.screenshot({path:resolve(shots, 'plan-team.png')});

    // A direct chat lists the agent's own plan and, below, what is queued for it.
    await open('chat-bruno');
    await page.waitForFunction(() => document.querySelectorAll('#activity-panel-content .plan-branch').length === 2);
    assert.deepEqual(await branches.locator('.parent .grow').allTextContents(), ['Bruno', 'In coda']);
    assert.deepEqual(await branches.nth(1).locator('.node.child .grow').allTextContents(), ['Screenshot della pagina prezzi su mobile', 'Test del selettore annuale']);
    assert.deepEqual(await branches.nth(1).locator('.node.child small').allTextContents(), ['dopo Greta', 'dopo Greta']);
    assert.equal(await branches.nth(0).locator('.node.child small').textContent(), 'quasi fatto', 'A note wins over «adesso»');

    // With nothing queued the agent's own plan reads flat, «adesso» on the running item.
    await open('chat-rodrigo');
    await page.waitForFunction(() => document.querySelector('#activity-panel-content .plan-list'));
    assert.equal(await content.locator('.plan-map').count(), 0);
    assert.deepEqual(await content.locator('.plan-row small').allTextContents(), ['adesso']);
    assert.deepEqual(await content.locator('.plan-row').evaluateAll(rows => rows.map(row => row.classList.contains('link') && (row.classList.contains('ok') ? 'ok' : 'link'))), ['ok', 'ok', false, false]);
    await page.screenshot({path:resolve(shots, 'plan-agent.png')});

    assert.deepEqual(errors, []);
    console.log('PASS: Super agent and team chats group the plan by assignee, with counts, «adesso», the queue and collapsible groups.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
