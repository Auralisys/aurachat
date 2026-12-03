// Super agents cards in the chat flow: dossier (pm_continue), report (opens the agent), agent_thread (opens
// agent_messages), team_package (persisted decisions and per-change errors) and mandate (revoke).
// Snapshots are the last known state: live data comes from the backend and names repaint on agents-changed.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

const calls = (page, cmd) => page.evaluate(name => window.__agentsFixture.calls.filter(([n]) => n === name).map(([, args]) => args), cmd);
const at = (h, m) => Date.UTC(2026, 11, 1, h, m);
const card = (id, body) => ({kind:'card', id, at:at(11, 52), card:body});
const dossier = (id, session_id) => card(id, {type:'dossier', session_id, source:'codex', title:'Spalletta e ganci', status:'bloccata_limite',
  quota:{source:'codex', window:'7d', used_percent:99, resets_at:Date.UTC(2026, 11, 2, 17, 47)}, text:'Spalletta e ganci è ferma'});

const messages = {
  'team-chat':[{role:'assistant', content:'Prima della proposta. Dopo la proposta: **nota aggiuntiva**.', activity:[
    {...card('org', {type:'team_package', package_id:'org', state:'proposed', changes:[
      {op:'create', ref:'lead', draft:{name:'Ada', role:'Coordinamento', report_cadence:'on_decision'}},
      {op:'create', ref:'tech', draft:{name:'Leo', role:'Tecnologia', reports_to:'ref:lead', report_cadence:'daily@09:30'}},
      {op:'update', agent_id:'bruno', patch:{role:'Prodotto', reports_to:'ref:tech'}},
      {op:'pause', agent_id:'lia'}, {op:'resume', agent_id:'ettore'},
    ]}), offset:'Prima della proposta. '.length},
  ]}, {role:'assistant', content:'Una risposta normale.', activity:[]}],
  'chat-rodrigo':[{role:'assistant', created_at:at(11, 48), content:'Ho preparato il passaggio:',
    activity:[dossier('d-here', 'codex:spalletta'), dossier('d-wait', 'codex:spalletta'), dossier('d-claude', 'codex:spalletta'), dossier('d-gone', 'codex:gone')]}],
  'chat-olga':[{role:'assistant', created_at:at(11, 52), content:'', activity:[
    card('rep-1', {type:'report', agent_id:'rodrigo', to_agent:'olga', period:'day', title:'Resoconto per Olga', text:'3 righe',
      rows:[{agent_id:'greta', done:'ha rivisto la PR #214.'}, {agent_id:'bruno', doing:'ha 2 test in coda.'}, {agent_id:'lia', blocked:'chiede una decisione sulla palette.'}]}),
    card('th-1', {type:'agent_thread', from:'greta', to:'bruno', count:3, last_at:at(11, 31), title:'Greta ↔ Bruno', text:'3 messaggi'}),
    card('pk-1', {type:'team_package', package_id:'pkg-1', state:'proposed', changes:[{op:'create', name:'Nadia', role:'Copy', reports_to:'rodrigo'}, {op:'update', agent_id:'bruno', reports_to:'greta'}], errors:[]}),
    card('pk-2', {type:'team_package', package_id:'pkg-partial', state:'proposed', changes:[{op:'update', agent_id:'lia', reports_to:'olga'}, {op:'update', agent_id:'ettore', reports_to:'bruno'}], errors:[]}),
    card('md-1', {type:'mandate', mandate_id:'md-1', grantee:'rodrigo', scope:{actions:['create', 'train'], roles:['Test']}, limits:{max_agents:2}, state:'active'}),
  ]}],
  // Plan §12: agents mentioned with @ in an ordinary chat answer there with an agent_reply card each.
  'recent-1':[{role:'user', created_at:at(11, 40), content:'@Olga @Bruno @Rodrigo @Ettore @Nadia @Lia che ne pensate?',
    mentions:['olga', 'bruno', 'rodrigo', 'ettore', 'nadia', 'lia'].map(agent_id => ({kind:'agent', agent_id}))},
  {role:'assistant', created_at:at(11, 41), content:'', activity:[
    reply('olga', 'answered', {text:'Va bene **prima** il mensile.'}), reply('bruno', 'running'),
    reply('rodrigo', 'handed_off', {text:'Preparo il confronto dei prezzi.'}), reply('ettore', 'paused'),
    reply('nadia', 'deleted', {name:'Nadia', role:'Copy', avatar_text:'NA', avatar_color:'#3F7BE0'}), reply('lia', 'failed', {error:'agent_not_found'}),
  ]}],
};

function reply(agent_id, status, extra = {}) {
  return card(`mention:${agent_id}`, {type:'agent_reply', agent_id, name:agent_id, role:'', avatar_text:'', avatar_color:'#888888', status, text:'',
    conversation_id:`${agent_id}-direct`, ...extra});
}

(async () => {
  const {browser, page, errors, locales} = await openAgentsApp({messages});
  const cardBy = (type, n = 0) => page.locator(`#messages .sa-card[data-sa-card="${type}"]`).nth(n);
  await page.evaluate(card => {window.__agentsFixture.packages.org = {...card, id:'org'};}, messages['team-chat'][0].activity[0].card);
  await page.evaluate(() => window.saAgents.ui.openConversationById('team-chat'));
  const proposal = cardBy('team_package');
  await proposal.waitFor();
  assert.deepEqual(await proposal.locator('.sa-changes li b').allTextContents(),
    ['Crea Ada','Crea Leo','Aggiorna Bruno','Metti in pausa Lia','Riattiva Ettore']);
  const teamRows = await proposal.locator('.sa-changes li').allInnerTexts();
  assert.match(teamRows[0], /Coordinamento[\s\S]+Riporta a te · Resoconti: Solo quando serve una decisione/);
  assert.match(teamRows[1], /Tecnologia[\s\S]+Riporta a Ada · Resoconti: Ogni giorno alle 09:30/);
  assert.match(teamRows[2], /Prodotto[\s\S]+Riporta a Leo/);
  const comment = page.locator('#messages details.team-comment');
  assert.equal(await comment.count(), 1);
  assert.equal(await comment.locator('strong').isVisible(), false);
  assert.equal(await page.getByText('Prima della proposta.', {exact:true}).isVisible(), true);
  assert.equal(await page.getByText('Una risposta normale.', {exact:true}).isVisible(), true);
  await comment.locator('summary').focus();
  await page.keyboard.press('Enter');
  assert.equal(await comment.locator('strong').innerText(), 'nota aggiuntiva');
  assert.equal(await comment.locator('strong').isVisible(), true);
  const preserved = await comment.evaluate((node, source) => {
    const body = node.parentElement;
    const end = source.content.length;
    renderTurnBody(body, {...source, content:source.content + ' Risposta al nuovo strumento.', activity:[
      ...source.activity, {kind:'tool', id:'other', action:'list_agents', offset:end, status:'completed'},
    ]});
    return node.isConnected && node.open && body.lastElementChild.classList.contains('turn-text')
      && body.lastElementChild.textContent.trim() === 'Risposta al nuovo strumento.';
  }, messages['team-chat'][0]);
  assert.ok(preserved, 'a new tool keeps earlier commentary open and starts an ordinary reply');
  assert.deepEqual(await calls(page,'agent_package_apply'), []);
  await proposal.locator('[data-sa-key="agent_package_apply"]').click();
  await proposal.getByText('Proposta accettata', {exact:true}).waitFor();
  assert.equal(await proposal.locator('button').count(), 0);

  await page.evaluate(() => window.saAgents.ui.openAgentChat('olga', 'direct'));
  await cardBy('mandate').waitFor();

  // Report: one row per agent, the name opens the agent later on.
  const report = cardBy('report');
  assert.equal(await report.locator('.sa-pc-title').textContent(), 'Resoconto per Olga');
  assert.deepEqual(await report.locator('.sa-rep li').evaluateAll(rows => rows.map(li => li.lastElementChild.textContent)),
    ['Greta ha rivisto la PR #214.', 'Bruno ha 2 test in coda.', 'Lia chiede una decisione sulla palette.']);
  assert.equal(await report.locator('.sa-pc-foot').textContent(), 'Riassume 3 resoconti · nessuna notifica per te');

  // Thread: collapsed row, opens agent_messages between the two agents.
  const thread = cardBy('agent_thread');
  const toggle = thread.locator('[data-sa-key="thread"]');
  assert.equal(await toggle.getAttribute('aria-expanded'), 'false');
  assert.match(await toggle.textContent(), /Greta ↔ Bruno · 3 messaggi/);
  assert.equal(await thread.locator('.sa-tmsg').count(), 0);
  await toggle.click();
  await thread.locator('.sa-tmsg').nth(2).waitFor();
  assert.equal(await toggle.getAttribute('aria-expanded'), 'true');
  assert.deepEqual(await calls(page, 'agent_messages').then(list => list.filter(args => args.id === 'greta' && args.with === 'bruno')), [{id:'greta', with:'bruno', limit:50}]);
  assert.deepEqual(await thread.locator('.sa-tmsg').first().evaluate(row => [row.querySelector('.sa-tmsg__head b').textContent, row.querySelector('.sa-note__body').textContent.trim()]),
    ['Greta', 'La PR #214 tocca il login: puoi rifare i test end-to-end?']);
  assert.equal(await thread.locator('.sa-pc-foot').textContent(), locales['agents.card.thread.colleagues']);
  await thread.locator('[data-sa-key="thread"]').click();
  assert.equal(await thread.locator('.sa-tmsg').count(), 0);

  // Rejection and partial application are both final decisions in the backend.
  const pk1 = cardBy('team_package', 0);
  assert.match(await pk1.locator('.sa-changes li').first().innerText(), /Crea Nadia · Copy[\s\S]+Riporta a Rodrigo/);
  assert.match(await pk1.locator('.sa-changes li').last().innerText(), /Aggiorna Bruno[\s\S]+Riporta a Greta/);
  assert.equal(await pk1.locator('.sa-pill').textContent(), 'Proposta');
  await pk1.locator('[data-sa-key="agent_package_reject"]').click();
  await pk1.getByText('Proposta rifiutata', {exact:true}).waitFor();
  assert.equal(await pk1.locator('button').count(), 0);
  const pk2 = cardBy('team_package', 1);
  await pk2.locator('[data-sa-key="agent_package_apply"]').click();
  await page.waitForFunction(() => document.querySelectorAll('#messages .sa-card[data-sa-card="team_package"]')[1].querySelector('.sa-pill').textContent === 'Applicata in parte');
  assert.equal(await pk2.locator('.sa-changes li').nth(1).locator('.sa-change-err').textContent(), locales['errors.agent_depth']);
  assert.equal(await pk2.locator('.sa-changes li').nth(0).locator('.sa-sdot.ok').count(), 1);
  assert.equal(await pk2.locator('.sa-changes li').nth(1).locator('.sa-sdot.err').count(), 1);
  assert.equal(await pk2.locator('button').count(), 0);
  assert.deepEqual([...await calls(page, 'agent_package_reject'), ...await calls(page, 'agent_package_apply')],
    [{package_id:'pkg-1'}, {package_id:'org'}, {package_id:'pkg-partial'}]);

  // Mandate: live state from agent_get(grantee).mandates, then revoke.
  const mandate = cardBy('mandate');
  await page.waitForFunction(() => /8 dicembre/.test(document.querySelector('#messages .sa-card[data-sa-card="mandate"] .sa-facts').textContent));
  assert.equal(await mandate.locator('.sa-pc-title').textContent(), locales['agents.card.mandate.title'].replace('{name}', 'Rodrigo'));
  assert.equal(await mandate.locator('.sa-pill').textContent(), 'Attivo');
  assert.match(await mandate.locator('.sa-facts').textContent(), /Ruolo Test|Test/);
  await mandate.locator('[data-sa-key="mandate-revoke"]').click();
  await page.waitForFunction(() => document.querySelector('#messages .sa-card[data-sa-card="mandate"] .sa-pill').textContent === 'Revocato');
  assert.equal(await mandate.locator('[data-sa-key="mandate-revoke"]').count(), 0);
  assert.deepEqual(await calls(page, 'agent_mandate_revoke'), [{id:'md-1'}]);

  await page.evaluate(() => window.saAgents.ui.openConversationById('team-chat'));
  await proposal.getByText('Proposta accettata', {exact:true}).waitFor();
  assert.equal(await proposal.locator('button').count(), 0, 'remounting the historical proposal must not offer a second decision');
  await page.evaluate(() => window.saAgents.ui.openAgentChat('olga', 'direct'));
  await pk1.getByText('Proposta rifiutata', {exact:true}).waitFor();
  assert.equal(await pk1.locator('button').count(), 0);

  // Snapshots repaint with live names when agents change.
  await page.evaluate(() => {
    window.__agentsFixture.agents.find(agent => agent.id === 'greta').name = 'Greta B';
    window.__emit('agents-changed', {ids:['greta']});
  });
  await page.waitForFunction(() => document.querySelector('#messages [data-sa-key="rep-greta"]')?.textContent === 'Greta B');
  assert.match(await toggle.textContent(), /Greta B ↔ Bruno/);
  await report.locator('[data-sa-key="rep-greta"]').click();
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Greta B');

  // Dossier: live session from ext_sessions, then each choice goes through pm_continue.
  await page.evaluate(() => window.saAgents.ui.openAgentChat('rodrigo', 'direct'));
  await cardBy('dossier', 3).waitFor();
  const here = cardBy('dossier', 0), wait = cardBy('dossier', 1), claude = cardBy('dossier', 2), gone = cardBy('dossier', 3);
  await page.waitForFunction(() => /Trascrizione/.test(document.querySelector('#messages .sa-card[data-sa-card="dossier"] .sa-facts')?.textContent || ''));
  assert.equal(await here.locator('.sa-tool-tag').textContent(), 'Codex');
  assert.equal(await here.locator('.sa-pill').textContent(), 'Ferma · limite d’uso');
  assert.match(await here.locator('.sa-pc-sub').textContent(), /^Cartella Bambu studio · ultimo tentativo il /);
  assert.deepEqual(await here.locator('.sa-facts dt').allTextContents(), ['Limite settimanale', 'Il tuo ultimo messaggio', 'Contesto']);
  assert.match(await here.locator('.sa-facts dd').first().textContent(), /^99% · si azzera mer 2 dic alle 17:47$/);
  assert.equal(await here.locator('.sa-facts dd').nth(1).textContent(), '«continua», senza risposta');
  assert.equal(await here.locator('.sa-facts dd').nth(2).textContent(), 'Trascrizione di 4,1 MB');
  assert.equal(await wait.locator('[data-sa-key="pm-wait"]').textContent(), 'Riprendi su Codex mercoledì alle 17:47');
  assert.equal(await gone.locator('.sa-facts dt').count(), 1, 'an unknown session keeps the snapshot');

  await here.locator('[data-sa-key="pm-aurachat"]').click();
  await here.locator('.sa-decided').waitFor();
  assert.equal(await here.locator('.sa-decided').textContent(), locales['agents.card.dossier.done_here']);
  assert.equal(await here.locator('[data-sa-key="pm-open"]').count(), 0, 'already in the continuing chat');
  await wait.locator('[data-sa-key="pm-wait"]').click();
  await wait.locator('.sa-decided').waitFor();
  assert.equal(await wait.locator('.sa-decided').textContent(), 'Riprende su Codex mercoledì alle 17:47');
  await claude.locator('[data-sa-key="pm-claude"]').click();
  await claude.locator('.sa-decided').waitFor();
  assert.equal(await claude.locator('.sa-decided').textContent(), locales['agents.card.dossier.done_claude']);
  await gone.locator('[data-sa-key="pm-aurachat"]').click();
  await gone.locator('.sa-field-err').waitFor();
  assert.match(await gone.locator('.sa-field-err').textContent(), /session_not_found/);
  assert.equal(await gone.locator('[data-sa-key="pm-aurachat"]').isEnabled(), true, 'the choice stays available after an error');
  assert.deepEqual(await calls(page, 'pm_continue'), [
    {id:'codex:spalletta', target:'aurachat'}, {id:'codex:spalletta', target:'wait'}, {id:'codex:spalletta', target:'claude'}, {id:'codex:gone', target:'aurachat'}]);
  assert.ok((await calls(page, 'ext_sessions')).every(args => args.query === 'Spalletta e ganci' && args.source === 'codex' && args.limit === 20));

  // Live: a registry scan rereads only the cards showing a changed session, keeping them on screen meanwhile.
  const reads = (await calls(page, 'ext_sessions')).length;
  await page.evaluate(() => window.__emit('ext-sessions-changed', {ids:['claude:other']}));
  await page.waitForTimeout(100);
  assert.equal((await calls(page, 'ext_sessions')).length, reads, 'an unrelated session rereads nothing');
  await page.evaluate(() => {window.__agentsFixture.sessions[0].status = 'in_corso';window.__emit('ext-sessions-changed', {ids:['codex:spalletta']});});
  await page.waitForFunction(label => [...document.querySelectorAll('#messages .sa-card[data-sa-card="dossier"]')].slice(0, 3)
    .every(node => node.querySelector('.sa-pc-head .sa-pill')?.textContent === label), locales['agents.card.dossier.status.in_corso']);
  assert.equal((await calls(page, 'ext_sessions')).length, reads + 3);
  assert.equal(await here.locator('.sa-decided').textContent(), locales['agents.card.dossier.done_here'], 'the decision stays');
  assert.equal(await gone.locator('.sa-facts dt').count(), 1);

  // @ mentions (§12): the sent bubble names roster agents, each reply is a card with live name, state and a way to its chat.
  await page.evaluate(() => window.saAgents.ui.openConversationById('recent-1'));
  await cardBy('agent_reply', 5).waitFor();
  const bubble = page.locator('#messages .msg--user').last();
  assert.deepEqual(await bubble.locator('.mnp').allTextContents(), ['@Olga', '@Bruno', '@Rodrigo', '@Ettore', '@Lia'], 'a deleted agent stays plain text');
  assert.equal(await bubble.locator('.mnp').nth(3).getAttribute('title'), locales['mentions.agent_paused'].replace('{name}', 'Ettore'));
  assert.equal(await bubble.locator('.mnp').first().getAttribute('title'), null);
  const replyBy = id => page.locator(`#messages .sa-card[data-sa-card="agent_reply"][data-part-key="card-mention:${id}"]`);
  const [olga, bruno, rodrigoReply, ettore, nadia, lia] = [0, 1, 2, 3, 4, 5].map(n => cardBy('agent_reply', n));
  assert.deepEqual(await olga.locator('.sa-reply-who').evaluate(who => [...who.children].map(node => node.textContent)), ['Olga', 'Product Owner']);
  assert.equal(await olga.locator('.sa-reply-text strong').textContent(), 'prima');
  assert.equal(await olga.locator('.sa-reply-note').count(), 0);
  assert.equal(await olga.getAttribute('aria-busy'), 'false');
  assert.equal(await bruno.getAttribute('aria-busy'), 'true');
  assert.equal(await bruno.locator('.sa-reply-note.acc').textContent(), 'Bruno sta rispondendo');
  assert.equal(await bruno.locator('.sa-reply-note .agent-dots i').count(), 3);
  assert.equal(await rodrigoReply.locator('.sa-reply-note.acc').textContent(), 'Continua nella chat di Rodrigo');
  assert.equal(await ettore.locator('.sa-reply-note').textContent(), locales['agents.card.reply.paused'].replace('{name}', 'Ettore'));
  assert.deepEqual(await nadia.locator('.sa-reply-who').evaluate(who => [...who.children].map(node => node.textContent)), ['Nadia', 'Copy']);
  assert.equal(await nadia.locator('.sa-reply-note').textContent(), 'Nadia è stato eliminato');
  assert.equal(await nadia.locator('[data-sa-key="reply-open"]').count(), 0, 'no chat to open for a deleted agent');
  assert.equal(await lia.locator('.sa-reply-note').getAttribute('role'), 'alert');
  assert.equal(await lia.locator('.sa-reply-note').textContent(), `Lia non ha potuto rispondere · ${locales['agents.error.not_found']}`);
  assert.equal(await page.locator('#messages [data-sa-key="reply-open"]').count(), 5);
  assert.equal(await replyBy('olga').count(), 1);
  // The live name follows renames; the snapshot only covers agents no longer in the roster.
  await page.evaluate(() => {
    window.__agentsFixture.agents.find(agent => agent.id === 'bruno').name = 'Bruno T';
    window.__emit('agents-changed', {ids:['bruno']});
  });
  await page.waitForFunction(() => document.querySelectorAll('#messages .sa-card[data-sa-card="agent_reply"]')[1]?.querySelector('.sa-reply-who b')?.textContent === 'Bruno T');
  assert.equal(await bruno.locator('[data-sa-key="reply-open"]').textContent(), 'Apri chat con Bruno T');
  await olga.locator('[data-sa-key="reply-open"]').click();
  await page.waitForFunction(() => document.querySelector('#view-chat .sa-chat-head strong')?.textContent === 'Olga');

  assert.deepEqual(errors, []);
  await browser.close();
  // Cold start with an already accepted proposal and a failed first read: never act on the old snapshot.
  const cold = await openAgentsApp({messages, setup:() => {
    const fx = window.__agentsFixture, handle = fx.handle;
    fx.packages.org = {id:'org', state:'applied'};
    let fail = true;
    fx.handle = (cmd, args) => {
      if (cmd === 'agent_package_get' && args.package_id === 'org' && fail) {fail = false;throw new Error('test read failed');}
      return handle(cmd, args);
    };
  }});
  await cold.page.evaluate(() => window.saAgents.ui.openConversationById('team-chat'));
  const restored = cold.page.locator('#messages [data-sa-card="team_package"]');
  await restored.getByText(locales['agents.card.package.unavailable']).waitFor();
  assert.equal(await restored.locator('[data-sa-key^="agent_package_"]').count(), 0);
  await restored.getByRole('button', {name:locales['agents.retry']}).click();
  await restored.getByText('Proposta accettata', {exact:true}).waitFor();
  assert.equal(await restored.locator('button').count(), 0);
  assert.deepEqual(await calls(cold.page, 'agent_package_apply'), []);
  assert.deepEqual(cold.errors, []);
  await cold.browser.close();
  console.log('PASS: Super agents cards render live dossier, report, thread, package and mandate cards and run their backend actions.');
})().catch(error => {console.error(error);process.exit(1);});
