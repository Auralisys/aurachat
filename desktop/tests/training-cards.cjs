// v3:grill — training view (piano §8, contracts §4.6): the training chat is the common chat view with the
// «profile_proposal» and «training_exercise» cards and, only in training chats, the composer placeholder and chips.
// Cards draw the live state from the backend and forward Applica / Rifiuta / Torna / Rifai le prove to it.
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
      const fixture = window.__agentsFixture, at = (day, hour, minute) => new Date(2026, 10, day, hour, minute).getTime();
      fixture.grill.versions.rodrigo.unshift({id:'pv-rodrigo-9', agent_id:'rodrigo', version:9, state:'draft', rules:[], compiled:'', author:'agent:rodrigo',
        mandate_id:null, created_at:fixture.now, applied_at:null, diff:[{op:'add', rule_id:'r16', after:'Le PR piccole le apro senza chiedere.'}]});
      const handle = fixture.handle;
      fixture.handle = (cmd, args) => {
        if (cmd === 'agent_examples_run' && window.__failRun) {fixture.calls.push([cmd, structuredClone(args)]);return Promise.reject('agent_busy');}
        if (cmd === 'agent_examples_run' && window.__holdRun) return window.__holdRun.then(() => handle(cmd, args));
        return handle(cmd, args);
      };
      const card = (id, text, data) => ({role:'assistant', content:text, created_at:at(30, 18, 20), activity:[{kind:'card', id, offset:text.length, card:data}]});
      const messages = [
        {role:'user', content:'Giro 1 ok, applica le modifiche', created_at:at(30, 18, 19)},
        card('pp7', 'Giro 1 chiuso. Ecco cosa cambia nel profilo:', {type:'profile_proposal', agent_id:'rodrigo', version_id:'pv-rodrigo-7', version:7, state:'draft',
          diff:[{op:'add', text:'Snapshot superato dal dato vivo'}]}),
        {role:'user', content:'Se Codex si blocca preferisco continuare su Claude e non su DeepSeek', created_at:at(30, 18, 30)},
        card('pp8', 'Ecco la modifica che propongo:', {type:'profile_proposal', agent_id:'rodrigo', version_id:'pv-rodrigo-8', version:8, state:'draft', diff:[]}),
        {role:'user', content:'E per le PR piccole?', created_at:at(30, 18, 40)},
        card('pp9', 'Allora aggiungerei questa:', {type:'profile_proposal', agent_id:'rodrigo', version_id:'pv-rodrigo-9', version:9, state:'draft', diff:[]}),
        {role:'user', content:'Rifai le prove', created_at:at(30, 18, 50)},
        card('ex1', 'Ecco le prove salvate:', {type:'training_exercise', agent_id:'rodrigo', example_ids:['ex-r1', 'ex-r2', 'ex-r3', 'ex-r4', 'ex-r5', 'ex-r6']}),
      ];
      const data = {projects:[], conversations:[
        {id:'c1', title:'Pagina prezzi', created_at:1, updated_at:1, context_tokens:0, messages:[{role:'user', content:'Ciao'}, {role:'assistant', content:'Ciao!'}]},
        {id:'train-rodrigo', title:'Addestramento di Rodrigo', type:'training', agent_id:'rodrigo', created_at:1, updated_at:2, context_tokens:0, messages},
      ]};
      const config = {firebase_email:'demo@example.com', firebase_auth_set:true, api_key_set:true, models:['demo'], active_model:'demo'};
      window.__emit = (name, payload) => window.__events[name]?.({payload});
      window.__TAURI__ = {window:{getCurrentWindow:() => ({minimize(){}, close(){}, async listen(name, fn) {const old = window.__events[name];window.__events[name] = event => {old?.(event);fn(event);};return () => {};}})},
        core:{invoke:async (cmd, args) => {
          const fixed = window.__agentsFixture.handle(cmd, args);
          if (fixed !== undefined) return fixed;
          if (cmd === 'get_locale') return JSON.stringify(locales);
          if (['get_config', 'get_local_config'].includes(cmd)) return config;
          if (['get_data', 'refresh_data'].includes(cmd)) return structuredClone(data);
          if (cmd === 'save_data') return args.data;
          if (cmd === 'chat') {window.__sent = structuredClone(args);return new Promise(() => {});}
          if (['list_shells', 'list_approvals', 'list_questions'].includes(cmd)) return [];
          if (cmd === 'speech_model_status') return {ready:false, busy:false};
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    const settle = () => page.evaluate(async () => {for (let i = 0; i < 4; i++) await new Promise(requestAnimationFrame);});
    const open = async id => {await page.evaluate(id => openConversation(id, false), id);await settle();};
    const calls = cmd => page.evaluate(cmd => window.__agentsFixture.calls.filter(([name]) => name === cmd).map(([, args]) => args), cmd);
    const cardOf = version => page.locator(`.tcard[data-card-type="profile_proposal"]`).filter({has:page.locator('.pc-title', {hasText:new RegExp(`→ v${version}$`)})});
    const pill = card => card.locator('.pc-head .pill');
    const composer = page.locator('#composer-input'), chips = page.locator('#training-chips');
    const composerText = () => page.evaluate(() => composerText());
    const shots = resolve(__dirname, '../../.artifact/training-cards');mkdirSync(shots, {recursive:true});

    // A normal chat has the usual placeholder and no training chips.
    await open('c1');
    assert.equal(await chips.isHidden(), true);
    assert.equal(await composer.getAttribute('data-placeholder'), locales['chat.placeholder']);

    // The training chat is the common chat view: messages, cards inline, placeholder and chips in the composer.
    await open('train-rodrigo');
    await page.locator('.tcard .diff > div').first().waitFor();
    await page.waitForFunction(() => document.querySelector('#composer-input').dataset.placeholder === 'Insegna qualcosa a Rodrigo…');
    assert.equal(await chips.isVisible(), true);
    assert.deepEqual(await chips.locator('.chip').allTextContents(), ['Interrogami', 'Esercitazione']);
    assert.equal(await page.locator('#messages .msg--assistant .tcard').count(), 4, 'cards sit inside the assistant messages');
    assert.deepEqual(await page.evaluate(() => ['#composer-attach', '.composer__toolbar .model-select', '#composer-send'].map(sel => document.querySelector(sel).checkVisibility())),
      [false, false, true], 'as in screen-05 the training composer has the chips and send');
    // As in screen-05 the training chat opens without the summary dock; the toggle still opens it.
    assert.equal(await page.locator('#activity-dock').isHidden(), true);
    assert.equal(await page.locator('#activity-toggle').getAttribute('aria-expanded'), 'false');
    await page.click('#activity-toggle');
    assert.equal(await page.locator('#activity-dock').isVisible(), true);
    await page.click('#activity-toggle');
    assert.equal(await page.locator('#activity-dock').isHidden(), true);

    // v7, applied: the live diff wins over the snapshot, with the source of each rule and «Torna alla v6».
    const v7 = cardOf(7);
    assert.equal(await v7.locator('.pc-title').textContent(), 'Modifiche al profilo · v6 → v7');
    assert.equal(await pill(v7).textContent(), 'Applicate');
    assert.equal(await pill(v7).locator('svg').count(), 1, 'the applied pill carries the check icon');
    assert.equal(await v7.locator('.pc-head .link-btn').textContent(), 'Torna alla v6');
    assert.deepEqual(await v7.locator('.diff > div').evaluateAll(rows => rows.map(row => [row.className, row.querySelector('b').textContent, row.querySelector('small')?.textContent])),
      [['add', '+', 'Dalla tua risposta alla Q3 del giro 1'], ['chg', '~', 'Dalla tua risposta alla Q2 del giro 1']]);
    assert.equal(await v7.locator('.actions').count(), 0, 'an applied version has no Applica / Rifiuta');

    // v8, draft: the three kinds of change, the note and the three actions.
    const v8 = cardOf(8);
    assert.equal(await pill(v8).textContent(), 'Da approvare');
    assert.equal(await v8.locator('.pc-sub').textContent(), 'Finché non premi Applica non cambia niente.');
    assert.deepEqual(await v8.locator('.diff > div').evaluateAll(rows => rows.map(row => [row.className, row.querySelector('b').textContent, row.querySelector('small')?.textContent || ''])),
      [['add', '+', 'Dalla tua risposta alla Q2 del giro 2'], ['chg', '~', 'Prima: Avvisami quando i limiti finiscono.'], ['del', '−', '']]);
    assert.deepEqual(await v8.locator('.actions .btn').allTextContents(), ['Applica', 'Correggi', 'Rifiuta']);

    // The exercise: six saved tests, all passed on the applied profile.
    const exercise = page.locator('.tcard[data-card-type="training_exercise"]');
    assert.equal(await exercise.locator('.pc-title').textContent(), 'Esercitazione · 6 prove');
    assert.equal(await pill(exercise).textContent(), 'Tutte superate');
    assert.match(await exercise.locator('.pc-sub').textContent(), /^Profilo v7 · ultima prova \d+ \w+, \d\d:\d\d$/);
    assert.equal(await exercise.locator('.tex__row').count(), 6);
    assert.deepEqual([...new Set(await exercise.locator('.tex__row .pill').allTextContents())], ['Superata']);
    await page.screenshot({path:resolve(shots, '01-training-chat.png')});

    // «Correggi» and «Esercitazione» only prepare the composer; nothing is sent.
    await v8.getByRole('button', {name:'Correggi'}).click();
    assert.equal(await composerText(), 'Correggi la v8: ');
    await page.evaluate(() => {setComposerText('');updateComposerControls();});
    await chips.getByRole('button', {name:'Esercitazione'}).click();
    assert.equal(await composerText(), 'Esercitazione: ');
    await page.keyboard.type('cosa faresti se Codex si blocca alle 23?');
    assert.equal(await composerText(), 'Esercitazione: cosa faresti se Codex si blocca alle 23?');
    await chips.getByRole('button', {name:'Esercitazione'}).click();
    assert.equal(await composerText(), 'Esercitazione: cosa faresti se Codex si blocca alle 23?', 'the prefix is never doubled');
    assert.equal(await page.evaluate(() => window.__sent), undefined);
    await page.evaluate(() => {setComposerText('');updateComposerControls();});

    // Rifiuta: v9 is rejected in the backend, the card shows it and loses its actions.
    const v9 = cardOf(9);
    await v9.getByRole('button', {name:'Rifiuta'}).click();
    await pill(v9).filter({hasText:'Rifiutate'}).waitFor();
    assert.deepEqual(await calls('agent_profile_reject'), [{id:'rodrigo', version_id:'pv-rodrigo-9'}]);
    assert.equal(await v9.locator('.actions').count(), 0);

    // Applica: v8 becomes the applied version, v7 is replaced and offers to come back.
    await v8.getByRole('button', {name:'Applica'}).click();
    await pill(v8).filter({hasText:'Applicate'}).waitFor();
    assert.deepEqual(await calls('agent_profile_apply'), [{id:'rodrigo', version_id:'pv-rodrigo-8'}]);
    assert.equal(await v8.locator('.pc-head .link-btn').textContent(), 'Torna alla v7');
    await pill(v7).filter({hasText:'Sostituite'}).waitFor();
    assert.equal(await v7.locator('.pc-head .link-btn').textContent(), 'Ripristina la v7');

    // Ripristina: the backend makes a new version from v7; v8 is now replaced.
    await v7.locator('.pc-head .link-btn').click();
    await pill(v8).filter({hasText:'Sostituite'}).waitFor();
    assert.deepEqual(await calls('agent_profile_restore'), [{id:'rodrigo', version:7}]);
    assert.equal(await v8.locator('.pc-head .link-btn').textContent(), 'Ripristina la v8');

    // Rifai le prove: busy while it runs (focus stays on the button), then the new results.
    await page.evaluate(() => {
      window.__exampleStatus = {'ex-r2':'fail', 'ex-r3':'changed'};
      window.__exampleObserved = {'ex-r2':'Riassunto di ieri', 'ex-r3':'Continuo su DeepSeek'};
      window.__holdRun = new Promise(done => {window.__releaseRun = done;});
    });
    const run = exercise.locator('.actions .btn');
    await run.click();
    await exercise.locator('.actions .btn[aria-disabled="true"]', {hasText:'Prove in corso…'}).waitFor();
    assert.equal(await exercise.getAttribute('aria-busy'), 'true');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.tcard')?.dataset.cardType), 'training_exercise', 'focus stays in the card while it runs');
    await page.screenshot({path:resolve(shots, '02-exercise-running.png'), clip:await exercise.boundingBox()});
    await page.evaluate(() => {window.__holdRun = null;window.__releaseRun();});
    await pill(exercise).filter({hasText:'1 non superata'}).waitFor();
    assert.deepEqual(await calls('agent_examples_run'), [{id:'rodrigo', example_ids:['ex-r1', 'ex-r2', 'ex-r3', 'ex-r4', 'ex-r5', 'ex-r6']}]);
    const failed = exercise.locator('.tex__row[data-example="ex-r2"]');
    assert.equal(await failed.getAttribute('class'), 'tex__row is-fail');
    assert.deepEqual(await failed.locator('small').allTextContents(), ['Atteso: Come da profilo', 'Ottenuto: Riassunto di ieri']);
    assert.equal(await exercise.locator('.tex__row[data-example="ex-r3"] .pill').textContent(), 'Cambiata');
    assert.equal(await run.textContent(), 'Rifai le prove');
    assert.equal(await run.getAttribute('aria-disabled'), null);

    // A failed run says why and keeps the previous results.
    await page.evaluate(() => {window.__failRun = true;});
    await run.click();
    await exercise.locator('.g-error').waitFor();
    assert.equal(await exercise.locator('.tex__row').count(), 6);
    await page.evaluate(() => {window.__failRun = false;});
    await page.screenshot({path:resolve(shots, '03-after-actions.png')});

    // «Interrogami» with a draft only puts the request in front of it; on an empty composer it is sent at once.
    await composer.click();await page.keyboard.type('le PR');
    await chips.getByRole('button', {name:'Interrogami'}).click();
    assert.equal(await composerText(), 'Interrogami: le PR');
    assert.equal(await page.evaluate(() => window.__sent), undefined);
    await page.evaluate(() => {setComposerText('');updateComposerControls();});
    await chips.getByRole('button', {name:'Interrogami'}).click();
    await page.waitForFunction(() => window.__sent);
    const sent = await page.evaluate(() => window.__sent);
    assert.equal(sent.content, 'Interrogami: cosa non ti è chiaro?');
    assert.equal(sent.conversation_id, 'train-rodrigo');
    assert.equal(await composerText(), '');
    assert.equal(await chips.isVisible(), true, 'the chips stay while the turn runs');

    // Back to a normal chat: chips hidden, usual placeholder.
    await open('c1');
    assert.equal(await chips.isHidden(), true);
    assert.equal(await page.locator('#composer-attach').isVisible(), true);
    assert.equal(await composer.getAttribute('data-placeholder'), locales['chat.placeholder']);
    assert.deepEqual(errors, []);
    console.log('PASS: training cards (live diff, apply / reject / restore, exercise run with busy, results and error) and training composer (placeholder, chips).');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
