// v3:grill — ask_user card in the grill design: title, steps, recommended badge, reason, round, «1 di 2» selector,
// «Accetta tutte le consigliate» (fills, never sends), recommended choices pre-selected (plan §8.3), " | " for multi-select
// recommendations and 1–9 keys.
const {chromium}=require('playwright');
const {readFileSync,mkdirSync}=require('node:fs');
const {resolve}=require('node:path');
const {pathToFileURL}=require('node:url');
const assert=require('node:assert/strict');
(async()=>{
 const browser=await chromium.launch({channel:'msedge',headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1440,height:1100},reducedMotion:'reduce'});
  const errors=[];page.on('pageerror',error=>errors.push(error.message));
  const locales=JSON.parse(readFileSync(resolve(__dirname,'../ui/locales/it.json'),'utf8'));
  await page.addInitScript(({locales})=>{
   window.__events={};window.__questions=[];window.__answers=[];
   const chat=id=>({id,title:`Chat ${id}`,created_at:1,updated_at:id==='a'?2:1,context_tokens:0,messages:[]});
   const data={projects:[],conversations:[chat('a'),chat('b')]};
   const config={firebase_email:'demo@example.com',firebase_auth_set:true,api_key_set:true,models:['test'],active_model:'test'};
   window.__TAURI__={window:{getCurrentWindow:()=>({async listen(name,fn){window.__events[name]=fn;return()=>{};}})},core:{invoke:async(cmd,args)=>{
    if(cmd==='get_locale')return JSON.stringify(locales);
    if(['get_config','get_local_config'].includes(cmd))return config;
    if(['get_data','refresh_data'].includes(cmd))return structuredClone(data);
    if(cmd==='save_data')return args.data;
    if(['list_shells','list_approvals'].includes(cmd))return [];
    if(cmd==='list_questions')return structuredClone(window.__questions.filter(item=>item.conversation_id===args.conversation_id&&item.status==='pending'));
    if(cmd==='answer_question'){
     const item=window.__questions.find(item=>item.id===args.id&&item.status==='pending');
     window.__answers.push(args);item.status='answered';window.__events['question-activity']({payload:structuredClone(item)});
    }
   }}};
   window.__ask=item=>{item={conversation_id:'a',status:'pending',...item};window.__questions.push(item);window.__events['question-activity']({payload:structuredClone(item)});};
  },{locales});
  await page.goto(pathToFileURL(resolve(__dirname,'../ui/index.html')).href);await page.locator('#boot-splash').waitFor({state:'hidden'});
  await page.evaluate(()=>openConversation('a',false));
  const tray=page.locator('#question-requests'),card=tray.locator('.question-card');
  const shots=resolve(__dirname,'../../.artifact/grill');mkdirSync(shots,{recursive:true});
  const why='Le regole di brand vincono sempre sui gusti personali: è scritto nel profilo, regola 3. '.repeat(4);
  await page.evaluate(why=>window.__ask({id:'round',round:2,questions:[
   {title:'Pagamenti',question:'Quale gateway usiamo per i pagamenti?',choices:['Stripe','PayPal','Adyen'],recommended:'Stripe',why},
   {title:'Canali',question:'Su quali canali notifichiamo?',choices:['Email','Push','SMS'],multi_select:true,recommended:'Email | Push'},
   {title:'Tono',question:'Che tono usiamo nei messaggi?',choices:[],recommended:'Diretto e cordiale'},
   {title:'Lingue',question:'Quali lingue al lancio?',choices:['Italiano','Inglese']},
  ]}),why);
  await tray.waitFor({state:'visible'});
  assert.equal(await card.locator('.grill__head .t').innerText(),'Giro 2');
  assert.equal(await card.locator('.grill__head .s').innerText(),'4 domande · 0 risposte','Pre-selected recommendations are not answers yet');
  assert.deepEqual(await card.locator('.steps > span').allInnerTexts(),['Q1 · Pagamenti','Q2 · Canali','Q3 · Tono','Q4 · Lingue']);
  assert.equal(await card.locator('.question-step').innerText(),'Q1 di 4');
  assert.equal(await card.getByRole('progressbar').getAttribute('aria-valuetext'),'Q1 di 4');
  // The recommended option is marked, described to assistive tech, and already selected (plan §8.3).
  const stripe=card.getByRole('radio',{name:'Stripe',exact:true});
  assert.equal(await stripe.getAttribute('aria-description'),'Consigliata');
  assert.equal(await stripe.isChecked(),true);
  assert.equal(await card.locator('.opt.is-on').innerText().then(text=>text.split('\n')[0]),'Stripe');
  assert.equal(await card.getByRole('button',{name:'Avanti',exact:true}).isEnabled(),true);
  assert.equal(await card.locator('.opt').filter({hasText:'Stripe'}).locator('.pill.acc').innerText(),'Consigliata');
  assert.equal(await card.locator('.opt .pill.acc').count(),1);
  assert.equal(await card.locator('.hint').innerText(),'Una risposta · 1–3 per scegliere');
  // A long reason is clamped to three lines until the user expands it.
  const more=card.getByRole('button',{name:'Mostra altro',exact:true});
  await more.waitFor();
  const clamped=await card.locator('.why__text').evaluate(el=>el.clientHeight);
  await more.click();
  assert.ok(await card.locator('.why__text').evaluate(el=>el.clientHeight)>clamped,'Show more expands the reason');
  assert.equal(await card.getByRole('button',{name:'Mostra meno',exact:true}).getAttribute('aria-expanded'),'true');
  await page.screenshot({path:resolve(shots,'card-round.png')});
  // Number keys pick an option, but not while typing a note.
  await card.locator('legend').focus();
  await page.keyboard.press('2');
  assert.equal(await card.getByRole('radio',{name:'PayPal',exact:true}).isChecked(),true);
  assert.equal(await card.locator('.opt.is-on').innerText().then(text=>text.split('\n')[0]),'PayPal');
  await card.locator('textarea').fill('');await card.locator('textarea').press('3');
  assert.equal(await card.locator('textarea').inputValue(),'3');
  assert.equal(await card.getByRole('radio',{name:'PayPal',exact:true}).isChecked(),true);
  await card.locator('textarea').fill('');
  // Accept all fills every draft without sending: single, " | " multi and free text.
  await card.getByRole('button',{name:'Accetta tutte le consigliate',exact:true}).click();
  assert.equal(await page.evaluate(()=>window.__answers.length),0);
  assert.equal(await card.getByRole('radio',{name:'Stripe',exact:true}).isChecked(),true);
  assert.equal(await card.locator('.grill__head .s').innerText(),'4 domande · 2 risposte','The current question is not counted twice');
  await card.getByRole('button',{name:'Avanti',exact:true}).click();
  assert.equal(await card.getByRole('checkbox',{name:'Email',exact:true}).isChecked(),true);
  assert.equal(await card.getByRole('checkbox',{name:'Push',exact:true}).isChecked(),true);
  assert.equal(await card.getByRole('checkbox',{name:'SMS',exact:true}).isChecked(),false);
  assert.equal(await card.locator('.hint').innerText(),'Più risposte · 1–3 per spuntare');
  await page.evaluate(()=>document.activeElement.blur());await page.keyboard.press('3');
  assert.equal(await card.getByRole('checkbox',{name:'SMS',exact:true}).isChecked(),false,'Keys act only when focus is inside the card');
  await card.locator('legend').focus();await page.keyboard.press('3');
  assert.equal(await card.getByRole('checkbox',{name:'SMS',exact:true}).isChecked(),true);
  await page.keyboard.press('3');
  assert.equal(await card.getByRole('checkbox',{name:'SMS',exact:true}).isChecked(),false);
  assert.deepEqual(await card.locator('.steps > span').evaluateAll(spans=>spans.map(span=>span.className)),['done','now','','']);
  await card.getByRole('button',{name:'Avanti',exact:true}).click();
  assert.equal(await card.locator('textarea').inputValue(),'Diretto e cordiale');
  assert.equal(await card.locator('.hint').count(),0,'No key hint without options');
  await card.getByRole('button',{name:'Avanti',exact:true}).click();
  assert.equal(await card.locator('.pill.acc').count(),0);
  assert.equal(await card.getByRole('button',{name:'Invia risposte',exact:true}).isDisabled(),true);
  // A second request: the selector moves between them and the draft of the first one survives.
  await page.evaluate(()=>window.__ask({id:'second',question:'Pubblichiamo oggi?',choices:['Sì','No'],recommended:'No'}));
  assert.equal(await card.getAttribute('data-request-id'),'round','The card being answered stays on screen');
  assert.equal(await card.locator('.req').innerText(),'1 di 2');
  await card.getByRole('button',{name:'Richiesta successiva',exact:true}).click();
  assert.equal(await card.getAttribute('data-request-id'),'second');
  assert.equal(await card.locator('.grill__head .t').innerText(),'Domanda');
  assert.equal(await card.locator('.steps').count(),0);
  assert.equal(await card.locator('.req').innerText(),'2 di 2');
  await page.screenshot({path:resolve(shots,'card-request-switch.png')});
  await card.getByRole('button',{name:'Richiesta precedente',exact:true}).click();
  assert.equal(await card.getByRole('radio',{name:'Italiano',exact:true}).count(),1);
  assert.equal(await card.locator('.question-step').innerText(),'Q4 di 4');
  await card.getByRole('radio',{name:'Italiano',exact:true}).check();
  await card.getByRole('button',{name:'Invia risposte',exact:true}).click();
  assert.deepEqual(await page.evaluate(()=>window.__answers.at(-1).answer),{action:'answer',answers:[
   {action:'answer',selected:['Stripe'],custom:''},
   {action:'answer',selected:['Email','Push'],custom:''},
   {action:'answer',selected:[],custom:'Diretto e cordiale'},
   {action:'answer',selected:['Italiano'],custom:''},
  ]});
  // After an answer the next pending request takes the card, without its selector.
  await page.waitForFunction(()=>document.querySelector('#question-requests .question-card')?.dataset.requestId==='second');
  assert.equal(await card.getAttribute('data-request-id'),'second');
  assert.equal(await card.locator('.req').count(),0);
  // An untouched pre-selected recommendation is sent as it is.
  assert.equal(await card.getByRole('radio',{name:'No',exact:true}).isChecked(),true);
  await card.getByRole('button',{name:'Invia risposta',exact:true}).click();await tray.waitFor({state:'hidden'});
  assert.deepEqual(await page.evaluate(()=>window.__answers.at(-1).answer),{action:'answer',selected:['No'],custom:''});
  // Compact width: Back and Accept collapse to icons, nothing overflows.
  await page.evaluate(()=>window.__ask({id:'compact',questions:[
   {question:'Uno',choices:['A','B'],recommended:'A'},{question:'Due',choices:['C','D']},
  ]}));
  await card.getByRole('radio',{name:'A',exact:true}).check();
  await card.getByRole('button',{name:'Avanti',exact:true}).click();
  await tray.evaluate(el=>el.style.width='440px');
  assert.equal(await card.locator('.grill-back span').isHidden(),true);
  assert.equal(await card.locator('.grill-accept span').isHidden(),true);
  assert.equal(await card.getByRole('button',{name:'Indietro',exact:true}).isVisible(),true);
  await tray.evaluate(el=>el.style.width='');
  await page.setViewportSize({width:720,height:680});
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  await page.screenshot({path:resolve(shots,'card-compact.png')});
  assert.deepEqual(errors,[]);
  console.log('PASS: grill card title/round/steps, recommended badge pre-selected but not counted as an answer, reason clamp, 1-9 keys, accept-all fills only, " | " multi, request selector, compact layout.');
 } finally {await browser.close();}
})().catch(error=>{console.error(error);process.exit(1)});
