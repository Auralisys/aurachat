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
      window.__events = {};window.__calls = [];window.__pages = {};window.__find = {total:3};window.__savePasswords = false;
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
          if (cmd === 'mcp_integrations') return {servers:[]};
          if (cmd === 'browser_preferences') {
            const change = typeof args?.save_passwords === 'boolean';
            if (change && window.__failPreferences) throw 'browser_passwords_failed';
            if (change) window.__savePasswords = args.save_passwords;
            return {save_passwords:window.__savePasswords, passwords_supported:window.__passwordsSupported !== false};
          }
          if (cmd === 'browser_open') {
            const url = new URL(args.url.includes('://') ? args.url : `https://${args.url}`).href;
            __pages[args.tab_id] = {url, visible:false, bounds:args.bounds, zoom:1};
            __emit('browser-state', {tab_id:args.tab_id, url, title:new URL(url).hostname, loading:false, shared:false});
            return {url, capture:true};
          }
          if (cmd === 'browser_bounds' && __pages[args.tab_id]) Object.assign(__pages[args.tab_id], {visible:args.visible, bounds:args.bounds});
          if (cmd === 'browser_zoom' && __pages[args.tab_id]) __pages[args.tab_id].zoom = args.factor;
          if (cmd === 'browser_find') {
            const n = window.__find.total, step = Math.trunc(Number(args.index)) || 0;
            return !args.text.trim() || !n ? {total:0, index:0} : {total:n, index:((step % n) + n) % n + 1};
          }
          if (cmd === 'browser_clear_data') return window.__clearResult !== false;
          if (cmd === 'browser_close') delete __pages[args.tab_id];
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();

    const calls = cmd => page.evaluate(cmd => __calls.filter(call => call.cmd === cmd), cmd);
    const last = async cmd => (await calls(cmd)).at(-1);
    const waitCall = (cmd, count = 1) => page.waitForFunction(([cmd, count]) => __calls.filter(call => call.cmd === cmd).length >= count, [cmd, count]);
    const settle = () => page.evaluate(async () => {await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await browserQueue;});
    const activeId = () => page.evaluate(() => activePanelTab()?.id);
    const nativeVisible = id => page.evaluate(id => __pages[id]?.visible, id);
    const menu = page.locator('#browser-menu'), menuButton = page.locator('#browser-menu-button');
    const item = name => menu.locator(`[data-menu="${name}"]`);
    const zoomText = () => page.locator('#browser-zoom-value').textContent();
    const focusedId = () => page.evaluate(() => document.activeElement?.id || document.activeElement?.dataset.menu || document.activeElement?.dataset.device || document.activeElement?.tagName);
    const panelOpen = () => page.evaluate(() => browserPage.open);
    const snackbar = () => page.locator('#snackbar-text').textContent();
    const openMenu = async () => {await menuButton.click();await settle();};
    const shots = resolve(__dirname, '../../.artifact/menu');mkdirSync(shots, {recursive:true});

    // A blank tab offers only the options that do not need a page.
    await page.click('#panel-toggle');
    assert.equal(await menuButton.getAttribute('aria-label'), locales['browser.menu']);
    assert.equal(await menu.isHidden(), true);
    await menuButton.click();
    assert.equal(await menu.isVisible(), true);
    assert.equal(await menuButton.getAttribute('aria-expanded'), 'true');
    for (const name of ['find', 'print', 'downloads', 'device', 'capture', 'zoom-out', 'zoom-in', 'zoom-reset']) assert.equal(await item(name).isDisabled(), true, `${name} needs a page`);
    for (const name of ['history', 'clear', 'settings']) assert.equal(await item(name).isDisabled(), false, `${name} does not need a page`);
    assert.equal(await focusedId(), 'history', 'The first usable option is focused');
    await page.keyboard.press('Escape');
    assert.equal(await menu.isHidden(), true);
    assert.equal(await focusedId(), 'browser-menu-button', 'Escape returns focus to the button');
    assert.equal(await panelOpen(), true, 'Escape closes the menu, not the panel');
    assert.equal(await menuButton.getAttribute('aria-expanded'), 'false');

    await page.locator('#browser-address').fill('one.example');
    await page.locator('#browser-address').press('Enter');
    await settle();
    const first = await activeId();
    assert.equal(await nativeVisible(first), true);

    // Native pages paint over HTML, so the page steps aside while a menu is open.
    await openMenu();
    assert.equal(await nativeVisible(first), false, 'The page hides while the menu is open');
    for (const name of ['find', 'print', 'downloads', 'device', 'capture', 'zoom-in']) assert.equal(await item(name).isDisabled(), false, `${name} works on a page`);
    assert.equal(await item('zoom-reset').isDisabled(), true, 'There is nothing to reset at 100%');
    await page.keyboard.press('Escape');
    await settle();
    assert.equal(await nativeVisible(first), true, 'The page comes back');

    // Zoom: steps of the browser scale, applied to the page once the menu closes.
    await openMenu();
    assert.equal(await zoomText(), '100%');
    await item('zoom-in').click();
    assert.equal(await zoomText(), '110%');
    assert.equal(await item('zoom-reset').isDisabled(), false);
    await item('zoom-in').click();
    assert.equal(await zoomText(), '125%');
    await item('zoom-out').click();
    assert.equal(await zoomText(), '110%');
    assert.equal(await menu.isVisible(), true, 'Zoom keeps the menu open');
    assert.equal((await calls('browser_zoom')).length, 0, 'A hidden page is not zoomed');
    await page.keyboard.press('Escape');
    await settle();
    assert.deepEqual((await last('browser_zoom')).args, {tab_id:first, factor:1.1});
    assert.equal((await calls('browser_zoom')).length, 1, 'Only the final level is applied');
    await openMenu();
    for (let step = 0; step < 8; step++) await item('zoom-out').click();
    assert.equal(await zoomText(), '25%', '110, 100, 90, 80, 75, 67, 50, 33, 25');
    assert.equal(await item('zoom-out').isDisabled(), true, '25% is the smallest zoom');
    await page.keyboard.press('Escape');
    assert.equal(await menu.isHidden(), true, 'The menu still answers after its focused button was disabled');
    await settle();
    assert.deepEqual((await last('browser_zoom')).args, {tab_id:first, factor:0.25});
    await openMenu();
    for (let step = 0; step < 16; step++) await item('zoom-in').click();
    assert.equal(await zoomText(), '500%');
    assert.equal(await item('zoom-in').isDisabled(), true, '500% is the largest zoom');
    await item('zoom-reset').click();
    assert.equal(await zoomText(), '100%');
    assert.equal(await item('zoom-reset').isDisabled(), true);
    await page.keyboard.press('Escape');
    await settle();
    assert.deepEqual((await last('browser_zoom')).args, {tab_id:first, factor:1});

    // Find in page: the script wraps the index, the strip follows the page.
    await openMenu();
    await item('find').click();
    const strip = page.locator('#browser-find'), input = page.locator('#browser-find-input'), count = page.locator('#browser-find-count');
    assert.equal(await menu.isHidden(), true);
    assert.equal(await strip.isVisible(), true);
    assert.equal(await focusedId(), 'browser-find-input');
    assert.equal(await page.locator('#browser-find-prev').isDisabled(), true, 'There is nothing to step through yet');
    await input.fill('apple');
    await waitCall('browser_find');
    await settle();
    assert.deepEqual((await last('browser_find')).args, {tab_id:first, text:'apple', index:0});
    assert.equal(await count.textContent(), '1 di 3');
    await input.press('Enter');
    await settle();
    assert.deepEqual((await last('browser_find')).args, {tab_id:first, text:'apple', index:1});
    assert.equal(await count.textContent(), '2 di 3');
    await input.press('Shift+Enter');
    await settle();
    assert.equal(await count.textContent(), '1 di 3');
    await input.press('Shift+Enter');
    await settle();
    assert.deepEqual((await last('browser_find')).args, {tab_id:first, text:'apple', index:-1});
    assert.equal(await count.textContent(), '3 di 3', 'Going back from the first result wraps to the last');
    await page.locator('#browser-find-next').click();
    await settle();
    assert.equal(await count.textContent(), '1 di 3', 'Going on from the last result wraps to the first');
    await page.locator('#browser-find-prev').click();
    await settle();
    assert.equal(await count.textContent(), '3 di 3');
    await page.evaluate(() => {__find.total = 0;});
    await input.fill('zzz');
    await page.waitForFunction(() => __calls.some(call => call.cmd === 'browser_find' && call.args.text === 'zzz'));
    await settle();
    assert.equal(await count.textContent(), locales['browser.find_none']);
    assert.equal(await page.locator('#browser-find-next').isDisabled(), true);
    await page.evaluate(() => {__find.total = 3;});
    await input.fill('apple');
    await page.waitForFunction(() => __calls.filter(call => call.cmd === 'browser_find' && call.args.text === 'apple').length > 5);
    await input.press('Escape');
    await settle();
    assert.equal(await strip.isHidden(), true, 'Escape closes the strip');
    assert.deepEqual((await last('browser_find')).args, {tab_id:first, text:'', index:0}, 'Closing clears the highlights');
    assert.equal(await input.inputValue(), '');
    assert.equal(await focusedId(), 'browser-menu-button');
    assert.equal(await panelOpen(), true);

    // Navigating or switching tabs ends the search on that page.
    await openMenu();
    await item('find').click();
    await input.fill('apple');
    await page.waitForFunction(() => __calls.filter(call => call.cmd === 'browser_find' && call.args.text === 'apple').length > 6);
    await page.evaluate(id => __emit('browser-state', {tab_id:id, url:'https://other.example/', title:'Other', loading:false, shared:false}), first);
    await settle();
    assert.equal(await strip.isHidden(), true, 'A new address closes the strip');
    assert.deepEqual((await last('browser_find')).args, {tab_id:first, text:'', index:0});
    await openMenu();
    await item('find').click();
    await input.fill('apple');
    await waitCall('browser_find', 10);
    await page.click('#panel-add-tab');
    await settle();
    assert.equal(await strip.isHidden(), true, 'Another tab closes the strip');
    assert.equal(await menuButton.isVisible(), true);
    await page.locator(`#panel-tab-${first}`).click();
    await settle();
    assert.equal(await strip.isHidden(), true, 'Coming back finds the strip closed');
    await page.evaluate(() => closeBrowser?.());
    await page.click('#panel-toggle');
    await settle();

    // Print and downloads wait for the page to return, then act on the tab.
    await openMenu();
    await item('print').click();
    await waitCall('browser_print');
    assert.deepEqual((await last('browser_print')).args, {tab_id:first});
    assert.equal(await menu.isHidden(), true);
    await settle();
    assert.equal(await nativeVisible(first), true);
    await openMenu();
    await item('downloads').click();
    await waitCall('browser_downloads');
    assert.deepEqual((await last('browser_downloads')).args, {tab_id:first});

    // Screenshot remains separate from the live annotation picker.
    await page.evaluate(() => {window.captureBrowser = () => {window.__captured = (window.__captured || 0) + 1;};});
    await openMenu();
    await item('capture').click();
    await page.waitForFunction(() => window.__captured === 1);
    assert.equal(await menu.isHidden(), true);

    // Device sizes: the page takes the device's size, scaled down to fit, with a caption.
    const caption = page.locator('#browser-device-caption');
    assert.equal(await caption.isHidden(), true);
    await openMenu();
    const sub = page.locator('#browser-menu-devices'), device = item('device');
    assert.equal(await sub.isHidden(), true);
    await device.click();
    assert.equal(await sub.isVisible(), true);
    assert.equal(await device.getAttribute('aria-expanded'), 'true');
    assert.equal(await sub.locator('[aria-checked="true"]').getAttribute('data-device'), '', 'Responsive is the default');
    await sub.locator('[data-device="phone"]').click();
    await settle();
    assert.equal(await menu.isHidden(), true, 'Choosing a size closes the menu');
    assert.equal(await caption.textContent(), 'Telefono · 390 × 844');
    const area = await page.evaluate(() => browserBounds());
    const phone = await page.evaluate(id => ({bounds:__pages[id].bounds, zoom:__pages[id].zoom}), first);
    assert.ok(phone.bounds.width < area.width && phone.bounds.width >= 300, `The page is narrower than the panel: ${JSON.stringify(phone.bounds)}`);
    assert.ok(Math.abs(phone.bounds.width / phone.bounds.height - 390 / 844) < 0.01, 'The page keeps the phone proportions');
    assert.ok(Math.abs(phone.bounds.x + phone.bounds.width / 2 - (area.x + area.width / 2)) <= 1, 'The page is centered');
    assert.equal(phone.bounds.y, area.y + 28, 'The caption sits above the page');
    assert.ok(Math.abs(phone.zoom - phone.bounds.width / 390) < 0.01, 'The zoom shrinks the page to the frame, keeping 390 CSS pixels');
    await page.locator('#browser-panel').screenshot({path:resolve(shots, 'device-phone.png')});
    await openMenu();
    assert.equal(await sub.isHidden(), true, 'The menu always opens compact');
    await device.click();
    assert.equal(await sub.locator('[aria-checked="true"]').getAttribute('data-device'), 'phone', 'The current size is marked');
    await sub.locator('[data-device="tablet"]').click();
    await settle();
    assert.equal(await caption.textContent(), 'Tablet · 820 × 1180');
    await openMenu();
    await device.click();
    await sub.locator('[data-device=""]').click();
    await settle();
    assert.equal(await caption.isHidden(), true);
    const full = await page.evaluate(id => ({bounds:__pages[id].bounds, zoom:__pages[id].zoom}), first);
    assert.deepEqual(full.bounds, await page.evaluate(() => browserBounds()), 'Responsive fills the panel again');
    assert.equal(full.zoom, 1);

    // The frame math, away from the layout.
    const frame = (tab, area) => page.evaluate(([tab, area]) => browserFrame(tab, area), [tab, area]);
    assert.deepEqual(await frame({device:'phone'}, {x:10, y:50, width:1000, height:1000}), {bounds:{x:315, y:78, width:390, height:844}, zoom:1}, 'A roomy panel never upscales the device');
    assert.deepEqual(await frame({device:'phone', zoom:2}, {x:0, y:0, width:1000, height:1000}), {bounds:{x:305, y:28, width:390, height:844}, zoom:2}, 'The user zoom multiplies the fit');
    const narrow = await frame({device:'phone'}, {x:0, y:0, width:300, height:500});
    assert.equal(narrow.bounds.width, 218);
    assert.equal(narrow.bounds.height, 472);
    assert.ok(Math.abs(narrow.zoom - 0.559) < 0.001);
    assert.equal((await frame({device:'phone'}, {x:0, y:0, width:40, height:40})).zoom, 0.25, 'The zoom is never below 25%');
    assert.deepEqual(await frame({device:'watch', zoom:1.5}, {x:1, y:2, width:30, height:40}), {bounds:{x:1, y:2, width:30, height:40}, zoom:1.5}, 'An unknown device is plain responsive');

    // Passwords: the same preference as Settings, written through the same command.
    await openMenu();
    const passwords = item('autofill');
    await page.waitForFunction(() => !document.querySelector('[data-menu="autofill"]').disabled);
    assert.equal(await passwords.getAttribute('aria-checked'), 'false');
    await passwords.click();
    await waitCall('browser_preferences', 3);
    await settle();
    assert.deepEqual((await calls('browser_preferences')).find(call => call.args?.save_passwords !== undefined).args, {save_passwords:true});
    assert.equal(await passwords.getAttribute('aria-checked'), 'true');
    assert.equal(await page.locator('#browser-save-passwords').isChecked(), true, 'Settings shows the same choice');
    assert.equal(await menu.isVisible(), true, 'The menu stays open');
    await page.evaluate(() => {__failPreferences = true;});
    await passwords.click();
    await settle();
    assert.equal(await passwords.getAttribute('aria-checked'), 'true', 'A refused change keeps the old state');
    assert.equal(await snackbar(), locales['errors.browser_passwords_failed']);
    await page.evaluate(() => {__failPreferences = false;__savePasswords = false;hideSnackbar('browser');});
    await page.keyboard.press('Escape');
    await openMenu();
    await page.waitForFunction(() => document.querySelector('[data-menu="autofill"]').getAttribute('aria-checked') === 'false');
    await page.keyboard.press('Escape');
    await page.evaluate(() => {__passwordsSupported = false;});
    await openMenu();
    await page.waitForFunction(() => document.querySelector('[data-menu="autofill"]').disabled);
    await page.keyboard.press('Escape');
    await page.evaluate(() => {__passwordsSupported = true;});

    // History: the latest pages, one click away.
    await page.evaluate(() => {
      clearBrowserHistory();
      for (const url of ['https://two.example/a', 'https://www.three.example/b']) {const tab = activePanelTab();tab.url = url;tab.title = url.includes('three') ? 'Three' : '';recordBrowserVisit(tab);}
    });
    await openMenu();
    await item('history').click();
    const history = page.locator('#browser-menu-history');
    assert.equal(await history.isVisible(), true);
    assert.equal(await sub.isHidden(), true, 'One list is open at a time');
    assert.deepEqual(await history.locator('button').allTextContents(), ['Threethree.example', 'two.exampletwo.example', locales['browser.history_all']], 'Newest first: the title (or the host when there is none), the host, then the full history');
    assert.equal(await history.locator('button').last().getAttribute('data-menu'), 'history-all');
    await history.locator('[data-url="https://two.example/a"]').click();
    await waitCall('browser_open', 2);
    assert.deepEqual((await last('browser_open')).args.url, 'https://two.example/a');
    assert.equal(await menu.isHidden(), true);
    const tabsBefore = await page.evaluate(() => browserPage.tabs.length);
    await openMenu();
    await item('history').click();
    await history.locator('[data-menu="history-all"]').click();
    await settle();
    assert.equal(await page.evaluate(() => browserPage.tabs.length), tabsBefore + 1, 'The full history opens on a new tab');
    assert.equal(await page.locator('#browser-empty').isVisible(), true);
    assert.equal(await menu.isHidden(), true);
    await page.locator(`#panel-tab-${first}`).click();
    await settle();

    // Clearing data asks first, and says what it could not clear.
    await openMenu();
    await item('clear').click();
    const dialog = page.locator('#browser-clear-confirm');
    assert.equal(await dialog.isVisible(), true);
    assert.equal(await menu.isHidden(), true);
    assert.equal(await page.locator('#browser-clear-title').textContent(), locales['browser.clear_title']);
    await dialog.locator('button[value="cancel"]').click();
    await settle();
    assert.equal((await calls('browser_clear_data')).length, 0, 'Cancel changes nothing');
    assert.ok(await page.evaluate(() => browserHistory().length) > 0);
    await openMenu();
    await item('clear').click();
    await dialog.locator('button[value="clear"]').click();
    await waitCall('browser_clear_data');
    await settle();
    assert.equal(await snackbar(), locales['browser.cleared']);
    assert.equal(await page.evaluate(() => browserHistory().length), 0, 'The visited-pages list is cleared too');
    await openMenu();
    await item('history').click();
    assert.equal(await history.textContent(), locales['browser.history_empty']);
    await page.keyboard.press('Escape');
    await page.evaluate(() => {__clearResult = false;hideSnackbar('browser');});
    await openMenu();
    await item('clear').click();
    await dialog.locator('button[value="clear"]').click();
    await waitCall('browser_clear_data', 2);
    await settle();
    assert.equal(await snackbar(), locales['browser.cleared_history_only'], 'Without an open page only the history could be cleared');
    await page.evaluate(() => hideSnackbar('browser'));

    // Settings and extensions.
    await openMenu();
    await item('settings').click();
    assert.equal(await page.locator('#settings-overlay').isVisible(), true);
    assert.equal(await page.locator('#settings-mcp').isVisible(), true, 'Browser settings open on their own tab');
    assert.equal(await page.locator('.settings-nav [data-settings-tab="mcp"]').getAttribute('aria-current'), 'page');
    await page.click('#modal-close');
    const extensions = page.locator('#browser-extensions'), popover = page.locator('#browser-extensions-popover');
    await extensions.click();
    assert.equal(await popover.isVisible(), true);
    assert.equal(await extensions.getAttribute('aria-expanded'), 'true');
    assert.equal(await popover.locator('p').textContent(), locales['browser.extensions_note']);
    await menuButton.click();
    assert.equal(await popover.isHidden(), true, 'Only one popup is open at a time');
    assert.equal(await menu.isVisible(), true);
    await extensions.click();
    assert.equal(await menu.isHidden(), true);
    assert.equal(await popover.isVisible(), true);
    await page.keyboard.press('Escape');
    assert.equal(await popover.isHidden(), true);
    assert.equal(await panelOpen(), true);
    await extensions.click();
    await page.locator('#panel-tabs').click({position:{x:4, y:4}});
    assert.equal(await popover.isHidden(), true, 'Clicking elsewhere closes it');
    await menuButton.click();
    await page.locator('#browser-view').click({position:{x:20, y:20}, force:true});
    assert.equal(await menu.isHidden(), true, 'Clicking the page area closes the menu');

    // Keyboard: arrows, Home/End, Tab leaves.
    await menuButton.focus();
    await page.keyboard.press('ArrowDown');
    assert.equal(await menu.isVisible(), true, 'Arrow down opens the menu');
    assert.equal(await focusedId(), 'find');
    await page.keyboard.press('ArrowDown');
    assert.equal(await focusedId(), 'print');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    assert.equal(await focusedId(), 'settings', 'Arrow up from the first option wraps to the last');
    await page.keyboard.press('Home');
    assert.equal(await focusedId(), 'find');
    await page.keyboard.press('End');
    assert.equal(await focusedId(), 'settings');
    await page.keyboard.press('Tab');
    await settle();
    assert.equal(await menu.isHidden(), true, 'Tabbing out closes the menu');
    assert.equal(await panelOpen(), true);

    // Layout: the bar wraps instead of overflowing, and the menu stays inside the panel.
    for (const width of [390, 360]) {
      await page.evaluate(width => setBrowserWidth(width, false), width);
      await settle();
      const bar = page.locator('#browser-bar'), panel = page.locator('#browser-panel');
      assert.equal(await bar.evaluate(node => node.scrollWidth <= node.clientWidth), true, `The toolbar does not overflow at ${width}px`);
      assert.equal(await page.locator('#browser-address').evaluate(input => input.getBoundingClientRect().width >= 120), true, `The address keeps its room at ${width}px`);
      for (const id of ['#browser-back', '#browser-reload', '#browser-external', '#browser-capture', '#browser-extensions', '#browser-menu-button']) {
        assert.equal(await page.locator(id).isVisible(), true, `${id} stays visible at ${width}px`);
      }
      const before = (await calls('open_external_url')).length;
      await page.locator('#browser-external').click();
      assert.equal((await calls('open_external_url')).length, before + 1, 'The system-browser button works inside the address field');
      await menuButton.click();
      const within = await page.evaluate(() => {
        const box = document.querySelector('#browser-menu').getBoundingClientRect(), panel = document.querySelector('#browser-panel').getBoundingClientRect();
        return box.left >= panel.left - 0.5 && box.right <= panel.right + 0.5 && box.bottom <= innerHeight;
      });
      assert.equal(within, true, `The menu fits in the panel at ${width}px`);
      await item('device').click();
      await panel.screenshot({path:resolve(shots, `menu-${width}.png`)});
      await page.keyboard.press('Escape');
      await menuButton.click();
      await item('find').click();
      await input.fill('apple');
      await page.waitForFunction(() => document.querySelector('#browser-find-count').textContent.includes('di'));
      assert.equal(await strip.evaluate(node => node.scrollWidth <= node.clientWidth), true, `The find strip does not overflow at ${width}px`);
      await panel.screenshot({path:resolve(shots, `find-${width}.png`)});
      await input.press('Escape');
      await settle();
    }

    assert.deepEqual(errors, []);
    console.log('PASS: the browser options menu finds, zooms, sizes, prints and clears, and keeps the page and layout in order.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
