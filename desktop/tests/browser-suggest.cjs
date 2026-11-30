// Native webviews and Google are mocked. Never launches or interacts with the installed app.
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
      window.__events = {};window.__calls = [];window.__pages = {};window.__delay = {};window.__suggestions = {};
      const root = 'C:\\Fixture\\Notes';
      const config = {firebase_email:'demo@example.com', firebase_auth_set:true, api_key_set:true, models:['demo'], active_model:'demo'};
      const data = {conversations:[], projects:[{id:'p', name:'Fixture', source_folders:[root], conversations:['one', 'two'].map(id => ({id, title:`Chat ${id}`, created_at:1, updated_at:1, messages:[{role:'user', content:'Ciao.'}]}))}]};
      window.__emit = (name, payload) => window.__events[name]?.({payload});
      window.__TAURI__ = {window:{getCurrentWindow:() => ({minimize(){}, close(){}, async listen(name, fn) {const old = window.__events[name];window.__events[name] = event => {old?.(event);fn(event);};return () => {};}})},
        core:{invoke:async (cmd, args) => {
          window.__calls.push({cmd, args:structuredClone(args)});
          if (cmd === 'get_locale') return JSON.stringify(locales);
          if (['get_config', 'get_local_config'].includes(cmd)) return config;
          if (['get_data', 'refresh_data'].includes(cmd)) return structuredClone(data);
          if (cmd === 'save_data') return args.data;
          if (cmd === 'project_permission_mode') return 'ask';
          if (['list_shells', 'list_approvals', 'list_questions', 'project_folder_access'].includes(cmd)) return [];
          if (cmd === 'speech_model_status') return {ready:false, busy:false};
          if (cmd === 'project_git') return {repositories:[], truncated:false};
          if (cmd === 'mcp_integrations') return {servers:[]};
          if (cmd === 'browser_preferences') return {save_passwords:false, passwords_supported:true};
          if (cmd === 'browser_suggest') {
            await new Promise(done => setTimeout(done, window.__delay[args.query] || 0));
            if (window.__failSuggest) throw 'browser_suggest_failed';
            return window.__suggestions[args.query] || [];
          }
          if (cmd === 'preview_project_path') {
            if (args.project_id !== 'p' || !args.path.startsWith(`${root}\\`)) throw Error('outside_project');
            return {kind:'text', size:15, content:'Piano di lavoro', truncated:false};
          }
          if (cmd === 'browser_open') {
            const text = args.url;
            const url = new URL(/^https?:/.test(text) ? text : /\s/.test(text) ? `https://www.google.com/search?q=${encodeURIComponent(text)}` : `https://${text}`).href;
            __pages[args.tab_id] = {visible:false, ...__pages[args.tab_id], url};
            __emit('browser-state', {tab_id:args.tab_id, url, title:new URL(url).hostname, loading:false, shared:false});
            return {url, capture:true};
          }
          if (cmd === 'browser_bounds' && __pages[args.tab_id]) __pages[args.tab_id].visible = args.visible;
          if (cmd === 'browser_close') delete __pages[args.tab_id];
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();

    const address = page.locator('#browser-address'), list = page.locator('#browser-suggestions');
    const rows = () => list.locator('.browser-suggestion').allTextContents();
    const activeRow = () => list.locator('.browser-suggestion.is-active').getAttribute('data-index');
    const calls = cmd => page.evaluate(cmd => __calls.filter(call => call.cmd === cmd), cmd);
    const settle = () => page.evaluate(async () => {await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await browserQueue;});
    const opened = async count => {
      await page.waitForFunction(count => __calls.filter(call => call.cmd === 'browser_open').length >= count, count);
      await settle();
      return (await calls('browser_open')).at(-1).args.url;
    };
    const waitRow = text => list.locator('.browser-suggestion', {hasText:text}).first().waitFor();
    const search = locales['browser.suggest_search'], open = locales['browser.suggest_open'];
    const shots = resolve(__dirname, '../../.artifact/suggest');mkdirSync(shots, {recursive:true});

    await page.click('#panel-toggle');
    await page.evaluate(() => {
      localStorage.setItem(browserHistoryKey(), JSON.stringify([
        {url:'https://docs.example/guida', title:'Guida di Aurachat', visits:3, last:3000},
        {url:'https://news.example/', title:'Notizie del giorno', visits:1, last:1000}]));
      recordBrowserFile({path:'C:\\Fixture\\Notes\\piano.md', projectId:'p', relative:'piano.md'});
      recordBrowserFile({path:'C:\\Other\\guida-segreta.md', projectId:'other', relative:'guida-segreta.md'});
      __suggestions.guida = ['guida tv', 'guida turistica roma', 'Guida TV stasera'];
      __delay.guida = 500;
    });
    assert.equal(await list.isHidden(), true, 'Nothing is offered before the user types');
    assert.equal(await address.getAttribute('aria-expanded'), 'false');

    // Local matches appear at once; Google's completions follow and keep the highlighted row.
    await address.fill('guida');
    assert.equal(await list.isVisible(), true);
    assert.equal(await address.getAttribute('aria-expanded'), 'true');
    assert.deepEqual(await rows(), [`guida — ${search}`, 'Guida di Aurachat — https://docs.example/guida'],
      'History matches; a file of another project never does');
    assert.equal(await activeRow(), '0');
    assert.equal(await address.getAttribute('aria-activedescendant'), 'browser-suggestion-0');
    await waitRow('guida tv');
    assert.deepEqual(await rows(), [`guida — ${search}`, 'Guida di Aurachat — https://docs.example/guida', 'guida tv', 'guida turistica roma', 'Guida TV stasera']);
    assert.equal(await list.locator('.browser-suggestion').nth(2).locator('b').textContent(), ' tv', 'Only the completion is bold');
    assert.equal(await list.locator('.browser-suggestion').nth(4).locator('b').textContent(), ' TV stasera', 'The typed prefix matches in any case');
    assert.equal(await activeRow(), '0');
    assert.deepEqual((await calls('browser_suggest')).at(-1).args, {query:'guida', lang:await page.evaluate(() => document.documentElement.lang)});

    // Arrow keys cycle through the rows and Enter opens the chosen search as a Google URL.
    await address.press('ArrowUp');
    assert.equal(await activeRow(), '4', 'Up from the first row wraps to the last');
    await address.press('ArrowDown');
    await address.press('ArrowDown');
    await address.press('ArrowDown');
    assert.equal(await activeRow(), '2');
    assert.equal(await address.getAttribute('aria-activedescendant'), 'browser-suggestion-2');
    await address.press('Enter');
    assert.equal(await opened(1), 'https://www.google.com/search?q=guida+tv');
    assert.equal(await list.isHidden(), true, 'Choosing a row closes the list');
    assert.equal(await page.evaluate(() => document.activeElement !== document.getElementById('browser-address')), true, 'The field gives up the focus');

    // Without a choice, Enter submits exactly what was typed and the backend decides search or address.
    await address.fill('rust async');
    assert.equal((await rows())[0], `rust async — ${search}`);
    await address.press('Enter');
    assert.equal(await opened(2), 'rust async');
    assert.equal(await list.isHidden(), true);

    // A row keeps the focus in the field while it is pressed, and a click opens the saved address.
    await address.fill('notiz');
    const news = list.locator('.browser-suggestion', {hasText:'Notizie del giorno'});
    await news.hover();await page.mouse.down();
    assert.equal(await page.evaluate(() => document.activeElement.id), 'browser-address');
    await page.mouse.up();
    assert.equal(await opened(3), 'https://news.example/');
    assert.equal(await list.isHidden(), true);

    // Addresses, paths and long strings are never sent to Google; they only get the open row.
    const sent = (await calls('browser_suggest')).length;
    for (const text of ['example.com', 'https://example.org/a b', 'C:\\Users\\me\\notes', '/etc/hosts', 'localhost:3000', 'x'.repeat(40), 'palavra '.repeat(15), 'file:///C:/a b']) {
      await address.fill(text);
      await page.waitForTimeout(260);
    }
    assert.equal((await calls('browser_suggest')).length, sent, 'Only short plain search text reaches Google');
    await address.fill('example.com');
    assert.equal((await rows())[0], `example.com — ${open}`);
    await address.fill('C:\\Users\\me');
    assert.equal((await rows())[0], `C:\\Users\\me — ${open}`);

    // A slow reply for text that was replaced or cleared is dropped.
    await page.evaluate(() => {
      __delay.stale = 700;__suggestions.stale = ['stale old'];__suggestions.staler = ['staler new'];
      __delay.late = 500;__suggestions.late = ['late one'];
    });
    await address.fill('stale');
    await page.waitForFunction(() => __calls.some(call => call.cmd === 'browser_suggest' && call.args.query === 'stale'));
    await address.fill('staler');
    await waitRow('staler new');
    await page.waitForTimeout(900);
    assert.deepEqual(await rows(), [`staler — ${search}`, 'staler new'], 'The reply for older text never lands');
    await address.fill('late');
    await page.waitForFunction(() => __calls.some(call => call.cmd === 'browser_suggest' && call.args.query === 'late'));
    await address.fill('');
    assert.equal(await list.isHidden(), true, 'An empty field has no list');
    await page.waitForTimeout(700);
    assert.equal(await list.isHidden(), true, 'A late reply does not reopen a closed list');

    // An unavailable suggestion service leaves the local rows alone.
    await page.evaluate(() => {window.__failSuggest = true;});
    await address.fill('notizie boom');
    await page.waitForFunction(() => __calls.some(call => call.cmd === 'browser_suggest' && call.args.query === 'notizie boom'));
    await page.waitForTimeout(100);
    assert.deepEqual(await rows(), [`notizie boom — ${search}`]);
    await page.evaluate(() => {window.__failSuggest = false;});

    // While the list is open it covers the native page, so the page is hidden; Escape closes before it restores.
    const tabId = await page.evaluate(() => activePanelTab().id);
    const visible = () => page.evaluate(id => __pages[id].visible, tabId);
    await address.fill('');
    await settle();
    assert.equal(await visible(), true, 'The page is shown before typing');
    await address.fill('abc def');
    await settle();
    assert.equal(await visible(), false, 'The open list hides the native page');
    await address.press('Escape');
    await settle();
    assert.equal(await list.isHidden(), true);
    assert.equal(await address.inputValue(), 'abc def', 'The first Escape only closes the list');
    assert.equal(await visible(), true, 'The page returns with the list');
    await address.press('Escape');
    assert.equal(await address.inputValue(), await page.evaluate(() => activePanelTab().url), 'The second Escape restores the address');
    assert.equal(await page.locator('#browser-panel').isVisible(), true, 'Escape in the field does not close the panel');

    // The list fits both the narrowest side panel and a phone-sized window.
    const fit = async (name, container) => {
      await address.fill('guida');
      await waitRow('guida tv');
      const box = await list.boundingBox(), field = await address.boundingBox(), frame = await container.boundingBox();
      assert.equal(box.x >= frame.x - 0.5 && box.x + box.width <= frame.x + frame.width + 0.5, true, `${name}: the list stays inside its frame`);
      assert.equal(box.y + box.height <= frame.y + frame.height, true, `${name}: the list does not run off the bottom`);
      assert.equal(box.y >= field.y + field.height, true, `${name}: the list sits below the field`);
      assert.equal(await list.evaluate(node => node.scrollWidth <= node.clientWidth), true, `${name}: rows are truncated, not scrolled sideways`);
      await page.screenshot({path:resolve(shots, `${name}.png`)});
      await address.press('Escape');
    };
    await page.evaluate(() => setBrowserWidth(360, false));
    await settle();
    await fit('panel-360', page.locator('#browser-panel'));
    await page.setViewportSize({width:390, height:800});
    await settle();
    await fit('phone-390', page.locator('#browser-panel'));
    await page.setViewportSize({width:1440, height:900});
    await page.evaluate(() => setBrowserWidth(640, false));
    await settle();

    // The Settings switch turns Google off, keeps local rows and survives a restart.
    await page.click('#btn-settings');
    await page.click('[data-settings-tab=mcp]');
    const toggle = page.locator('#browser-suggest-google');
    await toggle.waitFor();
    assert.equal(await toggle.isChecked(), true, 'Suggestions are on by default');
    assert.equal(await page.locator('#browser-suggest-note').textContent(), locales['browser.suggest_note']);
    await toggle.uncheck();
    assert.equal(await page.evaluate(() => localStorage.getItem('aurachat.browserSuggest')), '0');
    await page.click('#modal-close');
    const before = (await calls('browser_suggest')).length;
    await address.fill('guida');
    await page.waitForTimeout(400);
    const local = await rows();
    assert.equal(local[0], `guida — ${search}`);
    assert.equal(local.includes('Guida di Aurachat — https://docs.example/guida'), true, 'Local rows remain');
    assert.equal(local.includes('guida tv'), false, 'No Google completions while the switch is off');
    assert.equal((await calls('browser_suggest')).length, before, 'Nothing is sent while the switch is off');
    await page.reload();
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.click('#btn-settings');
    await page.click('[data-settings-tab=mcp]');
    assert.equal(await toggle.isChecked(), false, 'The choice survives a restart');
    await toggle.check();
    await page.click('#modal-close');
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();
    await page.click('#panel-toggle');

    // A saved file opens as a file tab, and Clear history removes both lists.
    await page.click('#panel-add-tab');
    await address.fill('piano');
    assert.deepEqual(await rows(), [`piano — ${search}`, 'piano.md — piano.md']);
    await page.waitForFunction(() => __calls.some(call => call.cmd === 'browser_suggest' && call.args.query === 'piano'));
    await list.locator('.browser-suggestion', {hasText:'piano.md'}).click();
    await page.waitForFunction(() => activePanelTab()?.file?.relative === 'piano.md');
    assert.deepEqual((await calls('preview_project_path')).at(-1).args, {project_id:'p', path:'C:\\Fixture\\Notes\\piano.md'});
    assert.equal(await page.evaluate(() => browserFiles().filter(file => file.path.endsWith('piano.md')).length), 1, 'Reopening a file does not duplicate it');
    assert.equal(await list.isHidden(), true);
    assert.equal(await address.getAttribute('readonly'), '', 'A file tab keeps its address read-only');
    await page.click('#panel-add-tab');
    await page.locator('#panel-recent-clear').click();
    assert.deepEqual(await page.evaluate(() => [browserHistory().length, browserFiles().length]), [0, 0]);

    assert.deepEqual(errors, []);
    console.log('PASS: the address bar searches Google and suggests history, opened files and Google completions.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
