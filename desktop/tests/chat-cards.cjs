// Cards in the chat flow: an activity event {kind:'card'} is shown inline at its text offset,
// through the renderer registered for its type, with a readable fallback for unknown types.
const {chromium}=require('playwright');const {readFileSync}=require('node:fs');const {resolve}=require('node:path');const {pathToFileURL}=require('node:url');const assert=require('node:assert/strict');
(async()=>{
 const browser=await chromium.launch({channel:'msedge',headless:true});
 try {
 const page=await browser.newPage();const errors=[];page.on('pageerror',e=>errors.push(e.message));
 const locales=JSON.parse(readFileSync(resolve(__dirname,'../ui/locales/it.json'),'utf8'));
 await page.addInitScript(({locales})=>{
  const config={firebase_email:'demo@example.com',firebase_auth_set:true,api_key_set:true,models:['test'],active_model:'test'};
  const activity=[
   {kind:'card',id:'k1',offset:6,card:{type:'test_card',label:'Dossier pronto'}},
   {kind:'card',id:'k2',offset:14,card:{type:'from_a_newer_app',title:'Titolo nuovo',text:'Testo leggibile'}},
  ];
  const chat={id:'a',title:'Chat a',created_at:1,updated_at:2,context_tokens:0,messages_loaded:true,revision:'r1',
   messages:[{role:'user',content:'Ciao'},{role:'assistant',content:'Prima Seconda Terza',activity}]};
  window.__TAURI__={window:{getCurrentWindow:()=>({minimize(){},close(){},async listen(){return()=>{};}})},core:{invoke:async(cmd)=>{
   if(cmd==='get_locale')return JSON.stringify(locales);if(['get_config','get_local_config'].includes(cmd))return config;
   if(['get_data','refresh_data'].includes(cmd))return {projects:[],conversations:[{...chat,messages:[],messages_loaded:false}]};
   if(cmd==='get_conversation')return structuredClone(chat);
   if(cmd==='save_data')return null;
  }}};
  window.__renders=0;
  addEventListener('DOMContentLoaded',()=>agentCards.register('test_card',(event,existing)=>{
   window.__renders++;const node=existing||document.createElement('section');node.textContent=event.card.label;return node;}));
 },{locales});
 await page.goto(pathToFileURL(resolve(__dirname,'../ui/index.html')).href);await page.locator('#boot-splash').waitFor({state:'hidden'});
 const body=page.locator('#messages .msg--assistant .msg__text');
 await page.evaluate(()=>openConversation('a'));
 await body.locator('[data-card-type="test_card"]').waitFor();
 const parts=await body.evaluate(el=>[...el.children].map(c=>c.dataset.cardType||c.textContent.trim()));
 assert.deepEqual(parts,['Prima','test_card','Seconda','from_a_newer_app','Terza'],'cards sit at their offset inside the text');
 assert.equal(await body.locator('.chat-card').count(),2);
 assert.equal(await body.locator('[data-card-type="test_card"]').textContent(),'Dossier pronto');
 assert.equal(await body.locator('.chat-card--fallback b').textContent(),'Titolo nuovo');
 assert.equal(await body.locator('.chat-card--fallback p').textContent(),'Testo leggibile');
 assert.equal(await body.locator('.turn-history').count(),0,'cards are never listed among the progress steps');
 assert.deepEqual(errors,[]);
 console.log('PASS: inline cards at their offset, registered renderer, fallback for unknown types, not in progress steps.');
 }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1)});
