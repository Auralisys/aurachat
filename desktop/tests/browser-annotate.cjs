// The app and a live site are separate documents. Only native IPC and CapturePreview are fixtures.
const {chromium}=require('playwright');
const {readFileSync,mkdirSync}=require('node:fs');
const {resolve}=require('node:path');
const {pathToFileURL}=require('node:url');
const assert=require('node:assert/strict');
const picker=readFileSync(resolve(__dirname,'../src-tauri/src/browser/annotate.js'),'utf8');
const locales=JSON.parse(readFileSync(resolve(__dirname,'../ui/locales/it.json'),'utf8'));

(async()=>{
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try {
    const page=await browser.newPage({viewport:{width:1440,height:900}});
    const errors=[];page.on('pageerror',e=>{errors.push(e.message);console.error(e.message);});page.on('console',m=>{if (m.type()==='error') console.error(m.text());});page.setDefaultTimeout(7500);
    await page.addInitScript(({locales})=>{
      if (top!==self) return;
      window.__calls=[];window.__events={};window.__shots=0;
      const config={firebase_email:'fixture@example.invalid',firebase_auth_set:true,api_key_set:true,models:['demo'],active_model:'demo'};
      const data={projects:[],conversations:['one','two'].map(id=>({id,title:`Fixture ${id}`,created_at:1,updated_at:1,messages:[{role:'user',content:'Fixture'}]}))};
      window.__TAURI__={window:{getCurrentWindow:()=>({minimize(){},close(){},async listen(k,f){__events[k]=f;return ()=>{};}})},core:{invoke:async(cmd,a)=>{
        if (cmd==='get_locale') return JSON.stringify(locales);
        if (['get_config','get_local_config'].includes(cmd)) return config;
        if (['get_data','refresh_data'].includes(cmd)) return structuredClone(data);
        if (cmd==='save_data') return a.data;
        if (cmd==='get_conversation') return {...data.conversations.find(c=>c.id===a.conversation_id),messages_loaded:true};
        if (cmd==='project_permission_mode') return 'auto';
        if (cmd.startsWith('list_')||cmd==='project_folder_access') return [];
        if (cmd==='speech_model_status') return {ready:false,busy:false};
        if (cmd==='project_git') return {repositories:[],truncated:false};
        if (cmd==='browser_open') {
          const url='https://fixture.invalid/page?private=1#private';
          __events['browser-state']({payload:{tab_id:a.tab_id,url,title:'Fixture',loading:false}});
          return {url,capture:true};
        }
        if (cmd==='browser_bounds') {__calls.push({cmd,...a});return;}
        if (cmd==='browser_picker') {
          __calls.push({cmd,...a});
          const w=document.querySelector('#fixture-site')?.contentWindow;
          if (a.action==='focus-editor') {window.focus();return;}
          if (a.action==='focus-page') {w.focus();return;}
          if (a.action==='start') return w.startPicker(`__auraPicker_${a.session}`,a.arg);
          return w?.[`__auraPicker_${a.session}`]?.(a.action,a.arg) ?? null;
        }
        if (cmd==='browser_capture') {
          __shots++;
          if (window.__delay) await new Promise(r=>window.__release=r);
          const canvas=document.createElement('canvas');canvas.width=800;canvas.height=600;
          const ctx=canvas.getContext('2d');ctx.fillStyle='#eee';ctx.fillRect(0,0,800,600);
          ctx.fillStyle='#222';ctx.fillText(String(document.querySelector('#fixture-site').contentWindow.scrollY),20,60);
          return {url:'https://fixture.invalid/page?private=1#private',title:'Fixture',mime_type:'image/png',data:canvas.toDataURL().slice(22)};
        }
        if (cmd==='chat') {window.__sent=structuredClone(a);return new Promise(()=>{});}
      }}};
    },{locales});
    await page.goto(pathToFileURL(resolve(__dirname,'../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.locator('#recents-section > summary').click();
    await page.getByRole('button',{name:'Fixture one',exact:true}).first().click();
    await page.click('#panel-toggle');await page.fill('#browser-address','fixture.invalid/page');await page.locator('#browser-address').press('Enter');
    await page.waitForFunction(()=>activePanelTab()?.page);
    await page.evaluate(()=>{
      const iframe=document.createElement('iframe');iframe.id='fixture-site';iframe.style.cssText='position:absolute;inset:0;width:100%;height:100%;border:0';
      iframe.srcdoc=`<!doctype html><meta charset=utf-8><style>body{margin:0;background:#f8f8fb;color:#292833;font:17px system-ui}main{padding:42px;min-height:1800px}button{padding:10px 24px}#later{margin-top:920px}</style>
        <main><h1>Pagina di prova</h1><p>Un elemento cambia senza ricaricare la pagina.</p><button id="first" role="combobox">Scegli</button>
        <input id="pass" type="password" value="not-for-metadata"><div id="later"><button id="second">Secondo punto</button></div></main>`;
      document.querySelector('#browser-view').prepend(iframe);
    });
    const frame=await page.locator('#fixture-site').contentFrame(), site=page.frames().find(f=>f.parentFrame());
    await frame.locator('#first').waitFor();
    await site.evaluate(`window.startPicker=(${picker})`);
    const btn=page.locator('#browser-capture'), tools=page.locator('#browser-annotate-tools'), text=page.locator('#browser-annotate-text');
    const chip=page.locator('.browser-note-chip__open'), drafts=()=>page.evaluate(()=>state.attachments);
    const open=async()=>{await btn.click();await page.waitForFunction(()=>browserAnnotate?.ready);};
    const save=async words=>{await text.fill(words);await text.press('Enter');await text.waitFor({state:'hidden'});};
    const shots=resolve(__dirname,'../../.artifact/live-annotations');mkdirSync(shots,{recursive:true});
    await open();assert.equal(await page.evaluate(()=>__shots),0,'Opening the picker needs no screenshot');
    await site.evaluate(()=>{const b=document.querySelector('#first');b.textContent='Aggiornato';b.onclick=()=>window.activated=true;});
    await frame.locator('#first').click();await text.waitFor();await page.click('#browser-annotate-info');
    assert.match(await page.locator('#browser-annotate-details').innerText(),/Aggiornato/);
    assert.equal(await site.evaluate(()=>window.activated),undefined,'Picking does not activate the site button');
    await page.waitForFunction(()=>__calls.some(c=>c.cmd==='browser_bounds' && c.visible && c.holes?.length===2));
    await page.screenshot({path:resolve(shots,'editor.png')});
    for (const width of [360,700]) {
      await page.evaluate(w=>setBrowserWidth(w,false),width);
      await page.waitForFunction(()=>['pill','tools'].every(id=>{
        const r=annotateEl(id).getBoundingClientRect(),b=document.querySelector('#browser-view').getBoundingClientRect();
        return r.left>=b.left && r.right<=b.right+1 && r.top>=b.top && r.bottom<=b.bottom+1;
      }));
      if (width===360) await page.screenshot({path:resolve(shots,'narrow.png')});
    }
    await page.locator('#browser-annotate-details nav button').last().click();
    await page.waitForFunction(()=>browserAnnotate?.draft?.info.element.tag==='main');
    await text.press('Alt+ArrowDown');
    await page.waitForFunction(()=>browserAnnotate?.draft?.info.element.tag==='h1');
    await text.press('Escape');await text.waitFor({state:'hidden'});assert.equal(await tools.isVisible(),true);assert.equal((await drafts()).length,0);
    await frame.locator('#first').click();await save('Rendi più chiara la scelta');
    await chip.waitFor();assert.equal(await chip.innerText(),'1 annotazione');assert.equal(await page.locator('#browser-annotate-count').innerText(),'Annotazione in corso · 1');
    const a=(await drafts())[0];assert.equal(a.annotation.comments[0].element.role,'combobox');assert.equal(a.annotation.url,'https://fixture.invalid/page');
    assert.equal(await page.evaluate(()=>window.__sent===undefined),true);
    assert.ok(!(await page.evaluate(()=>JSON.stringify(__calls))).includes('Rendi più chiara'));
    await frame.locator('#first').hover();
    const tip=page.locator('#browser-annotate-tip');await tip.waitFor();assert.equal(await tip.innerText(),'Rendi più chiara la scelta');
    await page.click('#browser-annotate-pins');await tip.waitFor({state:'hidden'});await page.click('#browser-annotate-pins');
    await site.evaluate(()=>document.querySelector('#pass').scrollIntoView({block:'nearest'}));
    await frame.locator('#pass').click();await save('Campo da rivedere');
    assert.equal((await drafts()).length,1,'Equal views share the same attachment');
    assert.equal((await drafts())[0].annotation.comments[1].element.text,'');
    await site.evaluate(()=>document.querySelector('#later').scrollIntoView());
    await frame.locator('#second').click();await save('Modifica anche questo');
    assert.equal((await drafts()).length,2,'A scrolled view does not reuse stale coordinates');
    await chip.hover();await page.screenshot({path:resolve(shots,'composer.png')});
    await page.locator('.browser-note-row').first().getByRole('button',{name:'Modifica annotazione'}).click();
    const edit=page.locator('.browser-note-row textarea');await edit.fill('Nuovo testo');await edit.press('Enter');
    assert.equal((await drafts())[0].annotation.comments[0].text,'Nuovo testo');
    await page.locator('.browser-note-row').last().getByRole('button',{name:'Rimuovi commento'}).click();
    assert.equal((await drafts()).length,1);
    await page.click('#browser-annotate-close');assert.equal(await tools.isHidden(),true);await chip.waitFor();
    await page.waitForFunction(()=>__calls.filter(c=>c.cmd==='browser_bounds' && c.visible).at(-1)?.holes?.length===0);
    await open();await site.evaluate(()=>scrollTo(0,0));await page.click('#browser-annotate-mode');await frame.locator('#first').click();
    assert.equal(await site.evaluate(()=>window.activated),true,'Navigation mode passes clicks through');
    await frame.locator('#first').press('Escape');await tools.waitFor({state:'hidden'});assert.equal((await drafts()).length,1);
    await open();await frame.locator('#first').click();await text.fill('Commento annullato');await page.evaluate(()=>window.__delay=true);await text.press('Enter');
    await page.waitForFunction(()=>window.__release);await text.press('Escape');
    await page.evaluate(()=>{__delay=false;__release();window.__release=null;});
    await page.waitForFunction(()=>!browserAnnotate?.saving);
    assert.equal((await drafts())[0].annotation.comments.length,2);
    await frame.locator('#first').click();await text.waitFor();await text.press('Escape');await page.click('#browser-annotate-close');
    await open();await frame.locator('#first').click();await text.fill('Non nella chat successiva');await page.evaluate(()=>window.__delay=true);await text.press('Enter');
    await page.waitForFunction(()=>window.__release);await page.getByRole('button',{name:'Fixture two',exact:true}).first().click();
    await page.evaluate(()=>{__delay=false;__release();});await tools.waitFor({state:'hidden'});assert.equal((await drafts()).length,0);
    await page.getByRole('button',{name:'Fixture one',exact:true}).first().click();assert.equal((await drafts())[0].annotation.comments.length,2);
    if (!await btn.isVisible()) await page.click('#panel-toggle');
    await open();await frame.locator('#first').click();await save('Da inviare');await page.click('#browser-annotate-send');
    await page.waitForFunction(()=>window.__sent);assert.equal((await page.evaluate(()=>__sent.attachments)).at(-1).annotation.comments[0].text,'Da inviare');
    assert.equal(await chip.count(),0);assert.deepEqual(errors,[]);console.log('PASS: live picker, trusted controls, per-viewport attachments, editing, Escape, chat isolation and send');
  } finally {await browser.close();}
})().catch(err=>{console.error(err);process.exitCode=1;});
