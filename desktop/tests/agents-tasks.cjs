const assert = require('node:assert/strict');
const {mkdirSync} = require('node:fs');
const {join} = require('node:path');
const {openAgentsApp, choose} = require('./fixtures/agents-app.cjs');

function seedTaskBoard() {
  const fixture = window.__agentsFixture, now = fixture.now;
  const plan = [
    {id:'read', title:'Individuare la causa', status:'done', depends_on:[]},
    {id:'verify', title:'Verificare il risultato', status:'in_progress', depends_on:['read']},
  ];
  const task = (id, agent, title, state, extra = {}) => ({
    id, agent_id:agent, title, state, stage:state === 'done' ? 'review' : state === 'queued' ? 'todo' : 'active',
    review:'pending', revision:1, project_id:'p', project_name:'AuraChat', conversation_id:`chat-${agent}`,
    source_ref:{conversation_id:'chat-rodrigo', message_index:0}, activity:{kind:state === 'running' ? 'working' : state === 'queued' ? 'queued' : 'idle'},
    plan:[], children:[], needs_input:state === 'failed', note:`Obiettivo: ${title}.`, result:'', performer_id:id,
    deletable:state !== 'running' && !(state === 'done' && extra.review !== 'accepted'),
    created_at:now - 7200000, updated_at:now,
    events:[{id:1, task_id:id, kind:'created', actor:agent, body:'', created_at:now - 7200000}], ...extra,
  });
  fixture.objectives.push(
    task('goal-notifications', 'rodrigo', 'Mostrare la foto nelle notifiche desktop', 'running', {
      plan, activity:{kind:'waiting', reason:'delegation'}, performer_id:'child-notifications',
      chat_links:[{conversation_id:'native-child',title:'Prova notifica nativa'},{conversation_id:'fallback-child',title:'Prova senza foto'}],
      children:[task('child-notifications', 'greta', 'Collegare l’immagine al canale nativo', 'running', {
        parent_id:'goal-notifications', from_agent:'rodrigo', plan:[{id:'native', title:'Controllare il fallback della foto', status:'in_progress', depends_on:[]}],
      })],
    }),
    task('goal-palette', 'lia', 'Definire i contrasti della pagina clienti', 'running', {stage:'review',activity:{kind:'waiting', reason:'question'}, needs_input:true}),
    task('goal-tables', 'bruno', 'Rendere consultabili le tabelle su mobile', 'done', {
      estimate_minutes:12,elapsed_ms:190000,plan:plan.map(item => ({...item, status:'done'})),
      events:['created', 'started', ...Array(8).fill(['waiting', 'resumed']).flat(), 'delivered'].map((kind, i) =>
        ({id:i + 1, task_id:'goal-tables', kind, actor:'bruno', body:'', created_at:now - (20 - i) * 60000})),
      result:'## Consegna\n\nLe righe si leggono su schermi stretti. Lo scorrimento della conversazione non si blocca sulle tabelle.\n\n- Vista compatta per ogni riga\n- Copia del contenuto come testo\n- Intestazioni mantenute nella vista completa',
    }),
    task('goal-picker', 'olga', 'Uniformare i selettori degli agenti', 'done', {review:'accepted', stage:'done'}),
    task('goal-docs', 'rodrigo', 'Aggiornare la guida ai progetti', 'queued',{interrupted:true}),
    task('goal-failed', 'greta', 'Verificare il collegamento al browser', 'failed', {stage:'review',result:'Il browser non era disponibile.'}),
  );
}

async function run() {
  const projectChats = ['native-child','fallback-child'].map(id=>({id,title:id,origin:'agent',agent_id:'rodrigo',type:'chat',messages:[]}));
  const app = await openAgentsApp({height:1000, setup:seedTaskBoard, projectChats, reducedMotion:'reduce'});
  const {page, browser, errors, locales} = app;
  const card = id => page.locator(`#at-board [data-task-id="${id}"]`);
  const emit = async fn => {await page.evaluate(fn);};
  const board = () => page.locator('#at-board .at-card');
  const shots = process.env.AURACHAT_TEST_ARTIFACTS;
  if (shots) mkdirSync(shots, {recursive:true});
  try {
    const actions = page.locator('#at-sidebar .section-actions');
    await page.mouse.move(800, 900);await page.locator('#composer-input').focus();
    assert.equal(await actions.evaluate(el => getComputedStyle(el).opacity), '0');
    await page.locator('#at-sidebar summary').hover();
    assert.equal(await actions.evaluate(el => getComputedStyle(el).opacity), '1');
    assert.equal(await page.locator('#at-all').textContent(), locales['tasks.all']);
    assert.equal(await page.locator('#at-new').getAttribute('aria-label'), locales['tasks.new']);
    await page.locator('#at-new').focus();await page.mouse.move(800, 900);
    assert.equal(await actions.evaluate(el => getComputedStyle(el).opacity), '1', 'keyboard focus reveals the same actions');
    await page.keyboard.press('Enter');
    await page.locator('#at-create').waitFor();
    assert.equal(await page.locator('#at-name').evaluate(el=>el===document.activeElement),true);
    assert.equal(await page.locator('#at-new-agent option[value=ettore]').count(),0);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('#at-sidebar').evaluate(el => el.open), true, 'header actions never collapse their section');
    assert.equal(await page.evaluate(() => window.__agentsFixture.objectives.length),6,'dismissing the form creates nothing');
    await page.locator('#at-sidebar summary').hover();await page.click('#at-all');
    await page.waitForFunction(() => document.querySelectorAll('#at-board .at-card').length === 6);
    assert.equal(await page.locator('#at-refresh').textContent(), locales['tasks.refresh']);
    assert.equal(await page.locator('#sa-agent-list [aria-current="page"]').count(), 0);
    assert.equal(await board().evaluateAll(nodes => nodes.some(node => [...node.childNodes].some(child => child.nodeType === 3 && child.textContent === 'null'))), false);
    assert.equal(await page.evaluate(() => !!(document.getElementById('at-sidebar').compareDocumentPosition(document.getElementById('sa-sidebar')) & Node.DOCUMENT_POSITION_FOLLOWING)), true);
    assert.equal(await page.locator('#at-count-active').textContent(), '1');
    assert.equal(await page.locator('#at-count-review').textContent(), '3');
    assert.equal(await page.locator('#at-view-board').textContent(),'Board');
    assert.equal(await card('goal-notifications').locator('[data-agent-avatar="greta"].is-working').count(), 1);
    assert.match(await card('goal-notifications').textContent(), /Controllare il fallback/);
    assert.equal(await card('goal-docs').locator('.is-working').count(), 0, 'same agent, different objective: no borrowed activity');
    assert.equal(await card('goal-palette').locator('.agent-presence.wait').count(), 1);
    assert.equal(await card('goal-failed').locator('.is-working').count(), 0);
    assert.equal(await card('goal-notifications').locator('progress').getAttribute('max'), '2');
    assert.equal(await card('goal-notifications').locator('progress').evaluate(el => el.value), 1);
    await card('goal-notifications').click();
    assert.equal(await page.locator('#at-pane-goal [data-sa-key^=work-]').count(),2);
    await page.getByRole('button',{name:'Prova senza foto'}).click();
    await page.waitForFunction(()=>state.activeConversationId==='fallback-child');
    await page.evaluate(()=>window.saTasks.open());
    assert.equal(await board().count(),6,'working chats stay in the objective, not separate cards');

    await page.route('https://avatars.example.test/greta.svg', route => route.fulfill({contentType:'image/svg+xml',
      body:'<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#276579"/><circle cx="16" cy="16" r="9" fill="#fff"/></svg>'}));
    await emit(() => {
      Object.assign(window.__agentsFixture.agents.find(a => a.id === 'greta'), {avatar_text:'GX', avatar_color:'#2F9FD0', avatar_url:'https://avatars.example.test/greta.svg'});
      window.__emit('agents-changed', {ids:['greta']});
    });
    await card('goal-notifications').locator('.agent-avatar__img').waitFor();
    await page.waitForFunction(() => document.querySelector('#at-board [data-task-id="goal-notifications"] .agent-avatar__img')?.naturalWidth > 0);
    const appearance = await page.evaluate(() => {
      const selector = '[data-agent-avatar="greta"]';
      const existing = document.querySelector(`#sa-agent-list ${selector}`);
      const task = document.querySelector(`#at-board [data-task-id="goal-notifications"] ${selector}`);
      return [existing, task].map(el => ({text:el.textContent, fill:getComputedStyle(el).backgroundImage, image:el.querySelector('img').src, fit:getComputedStyle(el.querySelector('img')).objectFit}));
    });
    assert.deepEqual(appearance[1], appearance[0], 'the actual avatar renderer, text, gradient and photo are identical');

    for (const [width, height] of [[1440,1000],[768,1024],[390,844]]) {
        await page.setViewportSize({width, height});
        if (shots) await page.screenshot({path:join(shots, `board-${width}.png`)});
        assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false, `no page overflow at ${width}`);
        const cols = await page.locator('#at-board').evaluate(el => getComputedStyle(el).gridTemplateColumns.split(' ').length);
        assert.equal(cols, width === 1440 ? 4 : width === 768 ? 2 : 1);
    }
    await page.locator('#sidebar-collapse[aria-expanded=false]').click();
    await page.locator('#at-sidebar summary').hover();await page.click('#at-new');
    await page.locator('#at-create').waitFor();
    assert.equal(await page.locator('#sidebar-collapse').getAttribute('aria-expanded'),'false','the sidebar does not cover the Board after adding a task');
    await page.keyboard.press('Escape');
    await page.setViewportSize({width:1440, height:1000});

    await emit(() => {
      const root = window.__agentsFixture.objectives[0], child = root.children[0];
      child.activity = {kind:'waiting', reason:'approval'};child.needs_input = true;root.needs_input = true;root.revision++;
      window.__emit('agent-tasks-changed', {});
    });
    await page.waitForFunction(() => !!document.querySelector('#at-board [data-task-id="goal-notifications"] .agent-presence.wait'));
    assert.equal(await card('goal-notifications').locator('.is-working').count(), 0, 'waiting stops the ring');
    await emit(() => {
      const root = window.__agentsFixture.objectives[0];
      Object.assign(root, {state:'done', stage:'review', activity:{kind:'idle'}, performer_id:root.id, needs_input:false, result:'Immagine e fallback verificati.'});
      root.plan.forEach(item => {item.status = 'done';});
      Object.assign(root.children[0], {state:'done', stage:'review', activity:{kind:'idle'}, needs_input:false});
      root.revision++;window.__emit('agent-tasks-changed', {});
    });
    await page.waitForFunction(() => document.querySelector('#at-count-review').textContent === '4');
    assert.equal(await page.locator('#at-count-done').textContent(), '1', 'delivery is not human acceptance');
    assert.equal(await card('goal-notifications').locator('.is-working').count(), 0);

    await choose(page, '#at-agent', 'greta');
    assert.equal(await board().count(), 2, 'filter includes the real delegate as well as the owner');
    await page.click('#at-clear');
    await page.fill('#at-search', 'tabelle');
    assert.equal(await board().count(), 1);
    await page.click('#at-view-list');
    assert.equal(await page.locator('#at-list .at-card').count(), 1);
    await page.click('#at-clear');await page.click('#at-view-board');
    await page.fill('#at-search', 'tabelle');
    await page.locator('#at-sidebar summary').hover();await page.click('#at-all');
    assert.equal(await page.locator('#at-search').inputValue(), '');
    assert.equal(await board().count(), 6, 'the header opens all activities without retaining filters');
    await page.evaluate(() => {
      const f = window.__agentsFixture, base = f.handle.bind(f);
      f.failRequest = true;
      f.handle = (cmd, args) => cmd === 'agent_task_add' && f.failRequest ? Promise.reject('project_not_found') : base(cmd, args);
    });
    await page.click('#at-add');await page.fill('#at-name','Orari estivi');await page.selectOption('#at-new-project','p');
    await page.click('#at-create-submit');await page.locator('#at-create-error').waitFor();
    assert.equal(await page.locator('#at-name').inputValue(),'Orari estivi','failed creation preserves input');
    await page.evaluate(() => {window.__agentsFixture.failRequest = false;});
    await page.click('#at-create-submit');await page.locator('#at-assignee').waitFor();
    assert.equal(await page.locator('#at-open-chat').isVisible(),false,'unassigned work has no chat yet');
    await page.selectOption('#at-assignee','lia');await page.click('#at-assign');await page.locator('#at-open-chat').waitFor();
    await page.click('#at-detail-close');await page.locator('#at-lane-todo').getByText('Orari estivi').waitFor();
    await card('goal-docs').click();await page.click('#at-resume');
    await page.locator('#at-lane-active [data-task-id="goal-docs"]').waitFor();await page.click('#at-detail-close');
    const restingShadow = await page.locator('#at-project').evaluate(el => getComputedStyle(el.closest('.sa-input')).boxShadow);
    await page.click('#at-project');
    assert.equal(await page.locator('#at-project').getAttribute('aria-expanded'), 'true');
    const pickerFocus = await page.locator('#at-project').evaluate(el => ({outline:getComputedStyle(el).outlineStyle, shadow:getComputedStyle(el.closest('.sa-input')).boxShadow}));
    assert.equal(pickerFocus.outline, 'none');
    assert.equal(pickerFocus.shadow, restingShadow, 'opening the picker adds no colored ring');
    await page.keyboard.press('Escape');

    await page.setViewportSize({width:1440, height:520});
    await page.locator('#at-scroll').evaluate(el => {el.scrollTop = 60;});
    await card('goal-tables').scrollIntoViewIfNeeded();
    const before = await page.locator('#at-board').evaluate(el => ({x:el.getBoundingClientRect().x, width:el.getBoundingClientRect().width, scroll:document.getElementById('at-scroll').scrollTop}));
    assert.ok(before.scroll > 0, 'exercise a genuinely scrolled board');
    await card('goal-tables').click();
    await page.locator('#at-detail-title').filter({hasText:'Rendere consultabili'}).waitFor();
    const after = await page.locator('#at-board').evaluate(el => ({x:el.getBoundingClientRect().x, width:el.getBoundingClientRect().width, scroll:document.getElementById('at-scroll').scrollTop}));
    assert.deepEqual(after, before, 'the drawer overlays without moving the board or its scroll');
    assert.equal(Math.round((await page.locator('#at-detail').boundingBox()).x + (await page.locator('#at-detail').boundingBox()).width), 1440);
    await page.setViewportSize({width:1440, height:1000});
    if (shots) await page.screenshot({path:join(shots, 'detail-desktop.png')});
    assert.equal(await page.locator('#at-detail').getByRole('button',{name:'Apri chat',exact:true}).count(),1);
    assert.equal(await page.locator('#at-detail').getByRole('button',{name:'Richiedi modifiche'}).count(),0);
    assert.match(await page.locator('#at-pane-goal').textContent(),/Stima: ~12 min.*Lavoro effettivo: 3m 10s/);
    await page.click('#at-tab-history');
    await page.locator('#at-detail-scroll').evaluate(el => {el.scrollTop = 120;});
    const detailScroll = await page.locator('#at-detail-scroll').evaluate(el => el.scrollTop);
    assert.ok(detailScroll > 0, 'exercise a genuinely scrolled detail');
    await page.locator('#at-tab-history').focus();
    await emit(() => {
      const task = window.__agentsFixture.objectives.find(task => task.id === 'goal-tables');
      task.revision++;task.result += '\n\nConsegna aggiornata mentre scrivi.';
      window.__emit('agent-tasks-changed', {});
    });
    await page.waitForFunction(() => document.querySelector('#at-pane-goal').textContent.includes('Consegna aggiornata'));
    assert.equal(await page.locator('#at-tab-history').evaluate(el => document.activeElement === el),true);
    assert.equal(await page.locator('#at-tab-history').getAttribute('aria-selected'), 'true');
    assert.equal(await page.locator('#at-detail-scroll').evaluate(el => el.scrollTop), detailScroll, 'live updates retain detail scroll');
    await page.evaluate(()=>window.__agentsFixture.objectives.find(t=>t.id==='goal-tables').revision++);
    await page.click('#at-accept');await page.locator('#at-review-error').waitFor();
    assert.match(await page.locator('#at-review-error').textContent(), /attività è cambiata/i);
    await page.click('#at-open-chat');await page.locator('#view-chat').waitFor();
    assert.equal(await page.evaluate(()=>window.__agentsFixture.calls.filter(([cmd])=>cmd==='agent_task_anchor').at(-1)?.[1].id),'goal-tables','continue the chosen objective rather than the newest one');
    await page.evaluate(()=>window.saTasks.open());
    await page.locator('#at-detail').waitFor({state:'hidden'});
    await card('goal-palette').click();await page.locator('#at-open-chat').waitFor();
    assert.equal(await page.locator('#at-accept').isVisible(),false,'an unanswered question is not a delivery');
    await page.click('#at-detail-close');
    await card('goal-notifications').click();
    await page.locator('#at-accept').waitFor({state:'visible'});
    assert.equal(await page.locator('#at-accept').textContent(), locales['tasks.accept']);
    await page.click('#at-accept');
    await page.waitForFunction(() => document.querySelector('#at-detail-status').textContent.includes('Completate'));
    await page.click('#at-detail-close');
    await page.locator('#at-detail').waitFor({state:'hidden'});
    await page.evaluate(() => {window.saTasks.close();window.saTasks.open();});
    await page.waitForFunction(() => document.querySelector('#at-lane-done [data-task-id="goal-notifications"]'));
    await card('goal-notifications').click();await page.click('#at-delete');
    await page.locator('#at-delete-dialog button[value=cancel]').click();await page.click('#at-delete');
    await page.locator('#at-delete-dialog button[value=delete]').click();
    await card('goal-notifications').waitFor({state:'detached'});

    await emit(() => {
      const f = window.__agentsFixture;
      f.objectives.push({...structuredClone(f.objectives.find(task => task.id === 'goal-docs')), id:'new-live', title:'Nuovo obiettivo ricevuto'});
      window.__emit('agent-tasks-changed', {});
    });
    await card('new-live').waitFor();
    await emit(() => {
      const f = window.__agentsFixture, original = f.handle.bind(f);
      f.handle = (cmd, args) => cmd === 'agent_tasks_list' && f.failTasks ? Promise.reject('task_list_unavailable') : original(cmd, args);
      f.failTasks = true;window.__emit('agent-tasks-changed', {});
    });
    await page.locator('#at-notice').waitFor({state:'visible'});
    assert.equal(await board().count(), 7, 'failed refresh keeps the last good data');
    await page.evaluate(() => {window.__agentsFixture.failTasks = false;});
    await page.click('#at-refresh');await page.locator('#at-notice').waitFor({state:'hidden'});

    // The cleanup confirmation names every target and never offers a blanket/session grant.
    await page.evaluate(async () => {
      await window.saAgents.ui.openConversationById('chat-rodrigo');
      window.__emit('approval-activity', {id:'cleanup', conversation_id:'chat-rodrigo', status:'pending', revision:1, action:{kind:'delete_project_chats', project:'Progetto di prova',
        chats:[{id:'one', title:'Analisi turni'}, {id:'two', title:'Revisione finale'}]}});
    });
    await page.locator('.approval-details').waitFor({state:'visible'});
    assert.deepEqual(await page.locator('.approval-details li').allTextContents(), ['Analisi turni (one)', 'Revisione finale (two)']);
    assert.equal(await page.locator('.approval-details').evaluate(el => el.open), true);
    assert.match(await page.locator('.approval-details').textContent(), /Non è un'archiviazione/);
    assert.deepEqual(await page.locator('.approval-card__actions button').allTextContents(), [locales['permissions.deny'], locales['permissions.delete_chats_confirm']]);
    await page.evaluate(() => {
      const f = window.__agentsFixture, base = f.handle.bind(f);
      f.handle = (cmd, args) => {
        if (cmd === 'resolve_approval') {f.calls.push([cmd, structuredClone(args)]);return Promise.resolve(null);}
        return base(cmd, args);
      };
    });
    await page.click('.approval-allow');
    await page.locator('.approval-card[data-request-id="cleanup"]').waitFor({state:'hidden'});
    const consent = await page.evaluate(() => window.__agentsFixture.calls.find(([cmd]) => cmd === 'resolve_approval')[1]);
    assert.equal(consent.allow, true);assert.equal(consent.id, 'cleanup');assert.equal(consent.conversation_id, 'chat-rodrigo');
    assert.equal(consent.scope, undefined, 'destructive consent never becomes a session grant');

    await page.evaluate(() => window.saTasks.open());
    await card('goal-picker').click();await page.locator('#at-detail-title').filter({hasText:'Uniformare'}).waitFor();
    await page.click('#at-tab-source');await page.click('#at-open-chat');
    await page.locator('#view-chat').waitFor({state:'visible'});
    assert.equal(await page.locator('#view-agent-tasks').isVisible(), false);
    assert.equal(await page.locator('#at-detail').isVisible(), false);
    await page.evaluate(() => window.saTasks.open());
    await card('goal-failed').click();
    await page.locator('#at-open-chat').waitFor();
    // A failed attempt cannot be «completed», because it was not: deleting it is the only way it
    // ever leaves the board.
    assert.equal(await page.locator('#at-accept').isVisible(),false);
    assert.equal(await page.locator('#at-delete').isVisible(),true);
    await page.evaluate(() => {
      const f = window.__agentsFixture, base = f.handle.bind(f);
      f.oldObjectives = structuredClone(f.objectives);
      f.delayTasks = true;
      f.handle = (cmd, args) => {
        if (f.delayTasks && cmd === 'agent_tasks_list') return new Promise(resolve => {f.releaseTasks = resolve;});
        if (f.delayTasks && cmd === 'agent_task_get') return new Promise(resolve => {f.releaseDetail = resolve;});
        return base(cmd, args);
      };
      window.saTasks.refresh();window.saTasks.openTask('goal-failed');
    });
    await page.waitForFunction(() => window.__agentsFixture.releaseTasks && window.__agentsFixture.releaseDetail);
    await page.evaluate(() => {
      const f = window.__agentsFixture;
      f.delayTasks = false;f.objectives.splice(0);
      state.config.firebase_email = 'other@example.test';window.saTasks.sync();
      f.releaseTasks(f.oldObjectives);f.releaseDetail(f.oldObjectives.find(task => task.id === 'goal-failed'));
      window.saTasks.open();
    });
    await page.waitForFunction(() => document.querySelector('#at-summary').textContent === t('tasks.first_run'));
    assert.equal(await board().count(), 0, 'late responses from the old account cannot repopulate the board');
    assert.equal(await page.locator('#at-detail').isVisible(), false);
    assert.equal(await page.locator('#at-count-todo').textContent(), '0');
    await page.evaluate(() => {
      const f = window.__agentsFixture;f.objectives.push(...f.oldObjectives);
      delete state.config.firebase_email;window.saTasks.sync();window.saTasks.open();
    });
    await card('goal-failed').waitFor();
    await card('goal-failed').click();
    await page.locator('#at-open-chat').waitFor();
    assert.equal(await page.locator('#at-accept').isVisible(),false);
    await page.click('#at-detail-close');
    await page.locator('#at-detail').waitFor({state:'hidden'});

    // «Elimina le non riuscite» does in one confirmation what each failed card does alone.
    assert.equal(await page.locator('#at-clear-failed').isVisible(), true);
    await page.click('#at-clear-failed');
    assert.equal(await page.locator('#at-delete-title').textContent(), locales['tasks.clear_failed_title'].replace('{n}', '1'));
    await page.locator('#at-delete-dialog button[value=cancel]').click();
    await card('goal-failed').waitFor();
    await page.click('#at-clear-failed');
    await page.locator('#at-delete-dialog button[value=delete]').click();
    await card('goal-failed').waitFor({state:'detached'});
    await page.locator('#at-clear-failed').waitFor({state:'hidden'});
    assert.deepEqual(errors, []);
    console.log('PASS: manual creation, assignment, resume, active time, review, deletion consent, failed clean-up, linked chats, filters, focus/scroll and account isolation.');
  } finally {await browser.close();}
}
module.exports = {seedTaskBoard};
if (require.main === module) run().catch(error => {console.error(error);process.exitCode = 1;});
