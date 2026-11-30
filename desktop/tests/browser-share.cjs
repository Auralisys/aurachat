// Native webviews are mocked. Never launches or interacts with the installed app.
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
      window.__events = {};window.__calls = [];window.__pages = {};
      const config = {firebase_email:'demo@example.com', firebase_auth_set:true, api_key_set:true, models:['demo'], active_model:'demo'};
      const data = {conversations:[], projects:[{id:'p', name:'Fixture', source_folders:[], conversations:['one', 'two'].map(id => ({id, title:`Chat ${id}`, created_at:1, updated_at:1, messages:[{role:'user', content:'Ciao.'}]}))}]};
      window.__emit = (name, payload) => window.__events[name]?.({payload});
      window.__TAURI__ = {window:{getCurrentWindow:() => ({minimize(){}, close(){}, async listen(name, fn) {const old = window.__events[name];window.__events[name] = event => {old?.(event);fn(event);};return () => {};}})},
        core:{invoke:async (cmd, args) => {
          window.__calls.push({cmd, args:structuredClone(args)});
          if (cmd === 'get_locale') return JSON.stringify(locales);
          if (['get_config', 'get_local_config'].includes(cmd)) return config;
          if (['get_data', 'refresh_data'].includes(cmd)) return structuredClone(data);
          if (cmd === 'save_data') return args.data;
          if (cmd === 'project_permission_mode') return 'auto';
          if (['list_shells', 'list_approvals', 'list_questions', 'project_folder_access'].includes(cmd)) return [];
          if (cmd === 'speech_model_status') return {ready:false, busy:false};
          if (cmd === 'project_git') return {repositories:[], truncated:false};
          if (cmd === 'browser_open') {
            const url = new URL(args.url.includes('://') ? args.url : `https://${args.url}`).href;
            __pages[args.tab_id] = {url, visible:false, shared:false};
            __emit('browser-state', {tab_id:args.tab_id, url, title:new URL(url).hostname, loading:false, shared:false});
            return {url, capture:true};
          }
          if (cmd === 'browser_bounds' && __pages[args.tab_id]) __pages[args.tab_id].visible = args.visible;
          if (cmd === 'browser_share') {
            if (window.__failShare) throw 'browser_forbidden';
            __pages[args.tab_id].shared = args.shared;
            __emit('browser-state', {tab_id:args.tab_id, url:__pages[args.tab_id].url, title:'', loading:false, shared:args.shared});
          }
          if (cmd === 'browser_close') delete __pages[args.tab_id];
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();

    const share = page.locator('#browser-share'), label = page.locator('#browser-share-label');
    const calls = cmd => page.evaluate(cmd => __calls.filter(call => call.cmd === cmd), cmd);
    const settle = () => page.evaluate(async () => {await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await browserQueue;});
    const activeId = () => page.evaluate(() => activePanelTab()?.id);

    await page.click('#panel-toggle');
    assert.equal(await share.isHidden(), true, 'A blank tab has nothing to share');
    await page.locator('#browser-address').fill('one.example');
    await page.locator('#browser-address').press('Enter');
    await settle();
    const first = await activeId();

    assert.equal(await share.isVisible(), true, 'A page tab offers the switch');
    assert.equal(await label.textContent(), 'Condividi');
    assert.equal(await share.getAttribute('title'), locales['browser.share_tip'], 'The tooltip explains what the state means');
    assert.equal(await share.evaluate(button => button.classList.contains('is-shared')), false, 'Tabs the user opens start private');

    await share.click();
    await settle();
    assert.deepEqual((await calls('browser_share')).at(-1).args, {tab_id:first, shared:true});
    assert.equal(await label.textContent(), 'Condiviso');
    assert.equal(await share.getAttribute('title'), locales['browser.shared_tip']);
    assert.equal(await share.evaluate(button => getComputedStyle(button).color), 'rgb(62, 232, 128)', 'Shared reads green');
    await share.click();
    await settle();
    assert.deepEqual((await calls('browser_share')).at(-1).args, {tab_id:first, shared:false});
    assert.equal(await label.textContent(), 'Condividi');

    await page.evaluate(() => {window.__failShare = true;});
    await share.click();
    await settle();
    assert.equal(await label.textContent(), 'Condividi', 'A refused change is reverted');
    assert.equal(await page.locator('#snackbar-text').textContent(), locales['errors.browser_forbidden']);
    await page.evaluate(() => {window.__failShare = false;hideSnackbar('browser');});

    await page.evaluate(id => __emit('browser-state', {tab_id:id, url:'https://one.example/', title:'', loading:false, shared:true}), first);
    assert.equal(await label.textContent(), 'Condiviso', 'The native state wins');

    // A tab opened by the model joins the panel already shared.
    await page.evaluate(() => {
      __pages['m-1-1'] = {url:'https://agent.example/', visible:false, shared:true};
      __emit('browser-agent-tab', {tab_id:'m-1-1', url:'https://agent.example/', title:'Agent page', loading:true, shared:true, conversation_id:'one', show:true});
    });
    await settle();
    assert.equal(await activeId(), 'm-1-1', 'The page the model opens is shown');
    assert.equal(await page.locator('#panel-tab-m-1-1').count(), 1);
    assert.equal(await label.textContent(), 'Condiviso');
    assert.equal((await calls('browser_bounds')).some(call => call.args.tab_id === 'm-1-1' && call.args.visible), true, 'The native page is placed in the panel');
    await page.evaluate(() => __emit('browser-agent-tab', {tab_id:'m-2-1', url:'https://other.example/', title:'', loading:false, shared:true, conversation_id:'two', show:true}));
    assert.equal(await activeId(), 'm-1-1', 'A tab opened for another chat does not steal the panel');
    assert.equal(await page.locator('#panel-tab-m-2-1').count(), 1, 'It is still listed');

    // Sign-in tabs and previews can never be shared.
    await page.evaluate(() => {const tab = newPanelTab(null, 'oauth-1', true);tab.page = true;renderBrowser();});
    assert.equal(await share.isHidden(), true);
    await page.locator('#panel-tab-m-1-1').click();
    await settle();
    assert.equal(await share.isVisible(), true);

    // In the narrowest panel the label collapses to the icon so the address keeps its room.
    const fits = () => page.locator('#browser-bar').evaluate(bar => bar.scrollWidth <= bar.clientWidth);
    const labelWidth = () => label.evaluate(node => node.getBoundingClientRect().width);
    const shots = resolve(__dirname, '../../.artifact/share');mkdirSync(shots, {recursive:true});
    await page.evaluate(() => setBrowserWidth(360, false));
    await settle();
    assert.equal(await fits(), true, 'The toolbar does not overflow at 360px');
    assert.equal(await labelWidth() <= 1, true, 'The label collapses to the icon at 360px');
    assert.equal(await page.getByRole('button', {name:'Condiviso'}).count(), 1, 'The collapsed button keeps its name');
    assert.equal(await page.locator('#browser-address').evaluate(input => input.getBoundingClientRect().width >= 120), true, 'The address keeps its room');
    await page.locator('#browser-panel').screenshot({path:resolve(shots, 'shared-360.png')});
    await share.click();
    await settle();
    assert.equal(await fits(), true);
    await page.locator('#browser-panel').screenshot({path:resolve(shots, 'private-360.png')});
    await page.evaluate(() => setBrowserWidth(640, false));
    await settle();
    assert.equal(await labelWidth() > 40, true, 'The label shows when there is room');
    assert.equal(await fits(), true);
    await page.locator('#browser-panel').screenshot({path:resolve(shots, 'private-640.png')});

    assert.deepEqual(errors, []);
    console.log('PASS: the Shared switch reflects and changes what the model can see, and model tabs join the panel.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
