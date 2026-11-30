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
      // An 800x500 page: a header with links, then a main block with a heading, a button and a paragraph (its span is hidden).
      const node = (parent, tag, rect, extra = {}) => ({parent, tag, id:'', classes:[], text:'', label:'', selector:tag, rect, ...extra});
      window.__snapshot = {width:800, height:500, nodes:[
        node(-1, 'header', [0, 0, 800, 60], {id:'top', classes:['bar'], selector:'#top'}),
        node(0, 'a', [20, 15, 100, 30], {classes:['brand'], text:'Home', label:'Home', selector:'#top > a'}),
        node(0, 'nav', [300, 15, 400, 30], {classes:['menu'], selector:'#top > nav'}),
        node(2, 'a', [300, 15, 80, 30], {text:'Prezzi', selector:'#top > nav > a:nth-of-type(1)'}),
        node(2, 'a', [400, 15, 80, 30], {text:'Blog', selector:'#top > nav > a:nth-of-type(2)'}),
        node(-1, 'main', [0, 60, 800, 300], {selector:'main'}),
        node(5, 'h1', [40, 100, 500, 60], {classes:['title'], text:'Titolo grande', selector:'main > h1'}),
        node(5, 'button', [40, 200, 160, 48], {id:'cta', classes:['btn', 'primary'], text:'Prova ora', label:'Prova ora', selector:'#cta'}),
        node(5, 'p', [40, 280, 500, 60], {selector:'main > p'}),
        node(8, 'span', [0, 0, 0, 0], {selector:'main > p > span'}),
      ]};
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
          if (cmd === 'browser_close') delete __pages[args.tab_id];
          if (cmd === 'browser_capture') {
            if (window.__delayCapture) await new Promise(resolve => {window.__releaseCapture = resolve;});
            const canvas = document.createElement('canvas');canvas.width = 800;canvas.height = 500;
            const context = canvas.getContext('2d');
            for (const [color, x, y, w, h] of [['#f4f4f6', 0, 0, 800, 500], ['#2b2d42', 0, 0, 800, 60], ['#ffffff', 0, 60, 800, 300], ['#222222', 40, 100, 500, 60], ['#8b3fe0', 40, 200, 160, 48], ['#bbbbbb', 40, 280, 500, 60]]) {
              context.fillStyle = color;context.fillRect(x, y, w, h);
            }
            return {data:canvas.toDataURL('image/png').slice(22), mime_type:'image/png', url:'https://user:pw@one.example/pagina?token=segreto#x', title:'Pagina uno', snapshot:structuredClone(window.__snapshot)};
          }
        }}};
    }, {locales});
    await page.goto(pathToFileURL(resolve(__dirname, '../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();

    const capture = page.locator('#browser-capture'), overlay = page.locator('#browser-annotate'), stage = page.locator('#browser-annotate-stage');
    const text = page.locator('#browser-annotate-text'), pill = page.locator('#browser-annotate-pill'), box = page.locator('#browser-annotate-box');
    const details = page.locator('#browser-annotate-details'), info = page.locator('#browser-annotate-info');
    const markers = page.locator('#browser-annotate-markers .annotation-marker');
    const calls = cmd => page.evaluate(cmd => __calls.filter(call => call.cmd === cmd), cmd);
    const settle = () => page.evaluate(async () => {await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await browserQueue;});
    const activeId = () => page.evaluate(() => activePanelTab()?.id);
    const focused = () => page.evaluate(() => document.activeElement?.id);
    const tag = () => page.locator('#browser-annotate-tag').textContent();
    const count = () => page.locator('#browser-annotate-count').textContent();
    const snack = () => page.locator('#snackbar-text').textContent();
    const attachments = () => page.evaluate(() => state.attachments.map(file => ({name:file.name, annotation:file.annotation ?? null})));
    const nativeVisible = id => page.evaluate(id => __pages[id].visible, id);
    const fits = () => page.locator('#browser-bar').evaluate(bar => bar.scrollWidth <= bar.clientWidth);
    // Page coordinates (px of the 800x500 snapshot) to the screen.
    const frame = () => page.locator('#browser-annotate-frame').boundingBox();
    const at = async (x, y) => {const area = await frame();return {x:area.x + x / 800 * area.width, y:area.y + y / 500 * area.height};};
    const hover = async (x, y) => {const spot = await at(x, y);await page.mouse.move(spot.x, spot.y);};
    const click = async (x, y) => {const spot = await at(x, y);await page.mouse.click(spot.x, spot.y);};
    const center = async locator => {const area = await locator.boundingBox();return {x:area.x + area.width / 2, y:area.y + area.height / 2};};
    const near = (actual, expected, message, tolerance = 3) => assert.ok(Math.abs(actual - expected) <= tolerance, `${message}: ${actual} is not near ${expected}`);
    const shots = resolve(__dirname, '../../.artifact/annotate');mkdirSync(shots, {recursive:true});
    const shoot = name => page.locator('#browser-panel').screenshot({path:resolve(shots, name)});
    const openPage = async () => {
      if (!(await page.locator('#browser-panel').isVisible())) await page.click('#panel-toggle');
      await page.locator('#browser-address').fill('one.example');
      await page.locator('#browser-address').press('Enter');
      await settle();
      return activeId();
    };
    const open = async () => {
      await capture.click();
      await overlay.waitFor();
      await page.waitForFunction(() => {const image = document.querySelector('#browser-annotate-image');return image.complete && image.naturalWidth === 800;});
      await settle();
    };
    const comment = async (x, y, words) => {
      await click(x, y);
      await text.fill(words);
      await page.keyboard.press('Enter');
      await pill.waitFor({state:'hidden'});
    };
    const discard = async () => {
      const dialog = page.locator('#browser-annotate-discard');
      for (let tries = 0; tries < 3 && !(await dialog.evaluate(node => node.open)); tries++) await page.keyboard.press('Escape');
      await dialog.locator('button[value="discard"]').click();
      await overlay.waitFor({state:'hidden'});
      await settle();
    };

    await page.click('#panel-toggle');
    const tabId = await openPage();

    // The toolbar button says what it does.
    assert.equal((await capture.textContent()).trim(), 'Annota');
    assert.equal(await capture.getAttribute('title'), locales['browser.annotate_tip']);

    // The page freezes inside the panel: the native view steps aside and the toolbar is out of reach.
    await open();
    assert.equal(await page.locator('#browser-annotate-title').textContent(), 'Annota la pagina');
    assert.equal(await nativeVisible(tabId), false, 'The native page makes room for the overlay');
    assert.equal(await page.locator('#browser-bar').evaluate(bar => bar.inert), true);
    assert.equal(await focused(), 'browser-annotate-stage');
    const stageArea = await stage.boundingBox(), shot = await frame();
    near(shot.width / shot.height, 1.6, 'The screenshot keeps its 8:5 shape', 0.02);
    assert.ok(shot.x >= stageArea.x - 0.5 && shot.y >= stageArea.y - 0.5 && shot.x + shot.width <= stageArea.x + stageArea.width + 0.5 && shot.y + shot.height <= stageArea.y + stageArea.height + 0.5, 'The screenshot fits the stage');
    assert.equal(await count(), locales['browser.annotate_empty']);
    assert.equal(await pill.isHidden(), true);
    assert.equal(await box.isHidden(), true);
    await shoot('overlay-open.png');

    // Hovering shows the element the way a browser inspector does.
    await hover(100, 220);
    await box.waitFor();
    assert.equal(await tag(), 'button#cta.btn.primary · 160×48');
    const hovered = await box.boundingBox();
    near(hovered.x, shot.x + 40 / 800 * shot.width, 'The box starts at the element', 1.5);
    near(hovered.y, shot.y + 200 / 500 * shot.height, 'The box starts at the element', 1.5);
    near(hovered.width, 160 / 800 * shot.width, 'The box has the element width', 1.5);
    near(hovered.height, 48 / 500 * shot.height, 'The box has the element height', 1.5);
    await shoot('overlay-hover.png');
    await page.mouse.move(0, 0);
    await box.waitFor({state:'hidden'});

    // Clicking opens the comment box next to the element.
    await click(100, 220);
    await pill.waitFor();
    assert.equal(await focused(), 'browser-annotate-text');
    assert.equal(await page.locator('#browser-annotate-submit').isDisabled(), true, 'An empty comment cannot be saved');
    assert.equal(await info.getAttribute('aria-expanded'), 'false');
    assert.equal(await details.isHidden(), true);
    assert.equal(await page.locator('#browser-annotate-delete').isHidden(), true, 'A new comment has nothing to delete');
    assert.equal(await page.locator('#browser-annotate-ghost').isVisible(), true, 'A ghost marks where the comment will sit');
    const draft = await pill.boundingBox(), target = await box.boundingBox();
    assert.ok(draft.y >= target.y + target.height, 'The comment box sits under the element');
    assert.ok(draft.x >= stageArea.x && draft.x + draft.width <= stageArea.x + stageArea.width && draft.y + draft.height <= stageArea.y + stageArea.height, 'The comment box stays in the stage');
    await text.fill('Rendi il pulsante più grande');
    assert.equal(await page.locator('#browser-annotate-submit').isDisabled(), false);
    await page.keyboard.press('Enter');
    await pill.waitFor({state:'hidden'});
    assert.equal(await markers.count(), 1);
    assert.equal(await markers.first().getAttribute('aria-label'), 'Commento 1: Rendi il pulsante più grande');
    const pinned = await center(markers.first());
    near(pinned.x, shot.x + 0.25 * shot.width - 13, 'The marker sits inside the top-right corner');
    near(pinned.y, shot.y + 0.4 * shot.height + 13, 'The marker sits inside the top-right corner');
    assert.equal(await page.locator('#browser-annotate-ghost').isHidden(), true);
    assert.equal(await count(), '1 commento');
    assert.equal(await focused(), 'browser-annotate-stage', 'Focus returns to the page for the next pick');
    await shoot('overlay-comment.png');

    // The keyboard walks the HTML tree: arrows from the page, Alt+arrows from the comment box.
    await page.keyboard.press('ArrowUp');
    assert.equal(await tag(), 'main · 800×300', 'Up goes to the parent');
    await page.keyboard.press('ArrowDown');
    assert.equal(await tag(), 'h1.title · 500×60', 'Down goes to the first child');
    assert.match(await page.locator('#browser-annotate-live').textContent(), /h1\.title/, 'The new target is announced');
    await page.keyboard.press('ArrowRight');
    assert.equal(await tag(), 'button#cta.btn.primary · 160×48', 'Right goes to the next sibling');
    await page.keyboard.press('ArrowLeft');
    assert.equal(await tag(), 'h1.title · 500×60', 'Left goes to the previous sibling');
    await page.keyboard.press('Enter');
    await pill.waitFor();
    assert.equal(await focused(), 'browser-annotate-text');
    await page.keyboard.press('Alt+ArrowRight');
    assert.equal(await snack(), locales['browser.annotate_has_comment'], 'An element holds one comment');
    assert.equal(await tag(), 'h1.title · 500×60', 'The draft stays where it was');
    await page.keyboard.press('Alt+ArrowUp');
    assert.equal(await tag(), 'main · 800×300');
    await page.keyboard.press('Alt+ArrowDown');
    assert.equal(await tag(), 'h1.title · 500×60');

    // The details explain what the element is and let the path be walked with the mouse too.
    await info.click();
    assert.equal(await info.getAttribute('aria-expanded'), 'true');
    assert.equal(await details.locator('code').textContent(), 'h1.title');
    assert.deepEqual(await details.locator('dt, dd').allTextContents(), ['Dimensioni', '500 × 60 px', 'Testo', 'Titolo grande', 'Selettore', 'main > h1']);
    assert.equal(await details.locator('nav').getAttribute('aria-label'), 'Percorso HTML');
    assert.deepEqual(await details.locator('nav button').allTextContents(), ['main']);
    assert.equal(await details.locator('nav [aria-current="true"]').textContent(), 'h1.title');
    await shoot('overlay-details.png');
    await details.locator('nav button').click();
    assert.equal(await tag(), 'main · 800×300', 'The path retargets the comment');
    assert.equal(await focused(), 'browser-annotate-text', 'Typing carries on');
    await page.keyboard.press('Alt+ArrowDown');
    assert.equal(await tag(), 'h1.title · 500×60');
    await info.click();
    assert.equal(await info.getAttribute('aria-expanded'), 'false');
    assert.equal(await details.isHidden(), true);

    // Shift+Enter writes a new line, Enter saves.
    await text.fill('riga uno');
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('riga due');
    assert.equal(await text.inputValue(), 'riga uno\nriga due');
    await page.keyboard.press('Enter');
    await pill.waitFor({state:'hidden'});
    assert.equal(await markers.count(), 2);
    assert.equal(await count(), '2 commenti');
    assert.match(await markers.nth(1).getAttribute('aria-label'), /^Commento 2: riga uno/);

    // A saved comment reopens from its marker; its element is fixed, and it can be deleted.
    await markers.nth(1).click();
    await pill.waitFor();
    assert.equal(await text.inputValue(), 'riga uno\nriga due');
    assert.equal(await page.locator('#browser-annotate-delete').isVisible(), true);
    await info.click();
    assert.equal(await details.locator('nav button').count(), 0, 'A saved comment keeps its element');
    await info.click();
    await page.locator('#browser-annotate-delete').click();
    await pill.waitFor({state:'hidden'});
    assert.equal(await markers.count(), 1);
    assert.equal(await count(), '1 commento');

    // Where there is no element, a click still comments on that spot of the page.
    await click(400, 450);
    await pill.waitFor();
    await info.click();
    assert.equal(await details.locator('p').first().textContent(), locales['browser.annotate_free']);
    assert.equal(await details.locator('nav').count(), 0);
    await info.click();
    await text.fill('Qui manca una sezione');
    await page.keyboard.press('Enter');
    await pill.waitFor({state:'hidden'});
    assert.equal(await markers.count(), 2);
    const spot = await at(400, 450), freeMarker = await center(markers.nth(1));
    near(freeMarker.x, spot.x, 'A free comment sits where it was made');
    near(freeMarker.y, spot.y, 'A free comment sits where it was made');

    // Escape steps back: first the comment box, then the whole annotation (after asking, because comments would be lost).
    await click(100, 120);
    await pill.waitFor();
    await text.fill('da non salvare');
    await page.keyboard.press('Escape');
    await pill.waitFor({state:'hidden'});
    assert.equal(await overlay.isVisible(), true, 'Escape only closed the comment box');
    assert.equal(await count(), '2 commenti');
    await page.keyboard.press('Escape');
    const dialog = page.locator('#browser-annotate-discard');
    await dialog.waitFor();
    await page.keyboard.press('Escape');
    await dialog.waitFor({state:'hidden'});
    assert.equal(await overlay.isVisible(), true, 'Closing the question keeps the comments');
    assert.equal(await markers.count(), 2);
    await page.keyboard.press('Escape');
    await dialog.locator('button[value="discard"]').click();
    await overlay.waitFor({state:'hidden'});
    await settle();
    assert.deepEqual(await attachments(), [], 'Discarding attaches nothing');
    assert.equal(await nativeVisible(tabId), true, 'The page comes back');
    assert.equal(await page.locator('#browser-bar').evaluate(bar => bar.inert), false);

    // Attaching keeps the elements: the model gets the screenshot, the comments and what each one points at.
    await open();
    await comment(100, 220, 'Rendi il pulsante più grande');
    await comment(400, 450, 'Qui manca una sezione');
    await shoot('overlay-two-comments.png');
    await page.locator('#browser-annotate-attach').click();
    await overlay.waitFor({state:'hidden'});
    await page.waitForFunction(() => state.attachments.some(file => file.annotation?.source === 'browser'));
    const [{name, annotation}] = await attachments();
    assert.match(name, /^one\.example-\d{4}-\d{2}-\d{2}-\d{2}-\d{2}-\d{2}\.png$/);
    assert.equal(annotation.source, 'browser');
    assert.equal(annotation.url, 'https://one.example/pagina', 'Credentials, query and fragment never leave the page');
    assert.equal(annotation.title, 'Pagina uno');
    assert.equal(typeof annotation.captured_at, 'number');
    assert.deepEqual([annotation.width, annotation.height], [800, 500]);
    assert.equal(annotation.comments.length, 2);
    const [onButton, onSpot] = annotation.comments;
    assert.equal(onButton.text, 'Rendi il pulsante più grande');
    assert.deepEqual(onButton.element, {tag:'button', selector:'#cta', rect:[0.05, 0.4, 0.2, 0.096], id:'cta', classes:['btn', 'primary'], text:'Prova ora', label:'Prova ora'});
    assert.ok(onButton.x > 0.2 && onButton.x < 0.25 && onButton.y > 0.4 && onButton.y < 0.5, 'The marker is inside the element');
    near(onSpot.x, 0.5, 'A free comment keeps its place', 0.01);
    near(onSpot.y, 0.9, 'A free comment keeps its place', 0.01);
    assert.equal(onSpot.element, undefined, 'A free comment names no element');
    assert.equal(await snack(), locales['browser.attached']);
    await settle();
    assert.equal(await nativeVisible(tabId), true);
    assert.equal(await page.locator('#browser-bar').evaluate(bar => bar.inert), false);

    // Nothing to lose: Escape closes at once. Attaching without comments sends the plain screenshot.
    await open();
    assert.equal(await page.locator('#browser-annotate-attach').isEnabled(), true);
    await page.keyboard.press('Escape');
    await overlay.waitFor({state:'hidden'});
    assert.equal(await dialog.evaluate(node => node.open), false, 'Nothing to lose, nothing to ask');
    assert.equal((await attachments()).length, 1);
    await open();
    await page.locator('#browser-annotate-attach').click();
    await overlay.waitFor({state:'hidden'});
    await page.waitForFunction(() => state.attachments.length === 2);
    assert.equal((await attachments())[1].annotation, null, 'A plain screenshot carries no annotation');

    // The shortcut opens it from anywhere in the app, but never twice.
    await page.locator('body').click({position:{x:2, y:2}});
    const before = (await calls('browser_capture')).length;
    await page.keyboard.press('Control+Shift+.');
    await overlay.waitFor();
    await page.keyboard.press('Control+Shift+.');
    await settle();
    assert.equal((await calls('browser_capture')).length, before + 1, 'The shortcut ignores an open annotation');
    await page.keyboard.press('Escape');
    await overlay.waitFor({state:'hidden'});

    // Twenty comments at most.
    await open();
    for (let index = 0; index < 20; index++) await comment(40 + (index % 10) * 70, index < 10 ? 400 : 460, `c${index}`);
    assert.equal(await markers.count(), 20);
    assert.equal(await count(), '20 commenti');
    await click(750, 430);
    assert.equal(await snack(), locales['annotations.limit']);
    assert.equal(await pill.isHidden(), true, 'No twenty-first comment');
    assert.equal(await markers.count(), 20);
    await shoot('overlay-twenty.png');
    await discard();

    // Another tab, or closing the panel, drops the annotation quietly.
    await open();
    await comment(100, 220, 'x');
    await page.click('#panel-add-tab');
    await overlay.waitFor({state:'hidden'});
    assert.equal(await page.locator('#browser-bar').evaluate(bar => bar.inert), false);
    assert.equal((await attachments()).length, 2, 'A dropped annotation attaches nothing');
    await page.locator(`#panel-tab-${tabId}`).click();
    await settle();
    await open();
    await page.click('#panel-toggle');
    await overlay.waitFor({state:'hidden'});
    assert.equal((await attachments()).length, 2);
    await page.click('#panel-toggle');
    await settle();

    // Narrow panels: the toolbar keeps fitting and the comment box stays inside the stage.
    for (const width of [360, 390, 420, 441, 460, 480, 520, 560, 640, 700]) {
      await page.evaluate(width => setBrowserWidth(width, false), width);
      await settle();
      assert.equal(await fits(), true, `The toolbar fits at ${width}px`);
      assert.equal(await page.locator('#browser-address').evaluate(input => input.getBoundingClientRect().width >= 120), true, `The address keeps its room at ${width}px`);
      await page.locator('#browser-bar').screenshot({path:resolve(shots, `bar-${width}.png`)});
    }
    for (const width of [360, 440, 700]) {
      await page.evaluate(width => setBrowserWidth(width, false), width);
      await settle();
      await open();
      await click(100, 220);
      await pill.waitFor();
      await info.click();
      const area = await stage.boundingBox(), card = await pill.boundingBox();
      assert.ok(card.x >= area.x && card.x + card.width <= area.x + area.width + 0.5 && card.y >= area.y - 0.5 && card.y + card.height <= area.y + area.height + 0.5, `The comment box stays in the stage at ${width}px`);
      assert.equal(await page.locator('#browser-view').evaluate(view => view.scrollWidth <= view.clientWidth), true, `No sideways scrolling at ${width}px`);
      const foot = await page.locator('.browser-annotate__foot').boundingBox();
      assert.ok(foot.x >= area.x - 0.5 && foot.x + foot.width <= area.x + area.width + 0.5, `The footer fits at ${width}px`);
      await shoot(`overlay-details-${width}.png`);
      await page.keyboard.press('Escape');
      await page.keyboard.press('Escape');
      await overlay.waitFor({state:'hidden'});
      await settle();
    }

    // A different chat while the overlay is open: it closes and says why.
    await page.evaluate(() => setBrowserWidth(520, false));
    await open();
    await page.getByRole('button', {name:'Chat two', exact:true}).first().click();
    await overlay.waitFor({state:'hidden'});
    assert.equal(await snack(), locales['browser.capture_context_changed']);
    assert.equal((await attachments()).length, 0, 'Nothing is attached to the other chat');
    await page.getByRole('button', {name:'Chat one', exact:true}).first().click();
    assert.equal((await attachments()).length, 2, 'The first chat keeps its two images');
    await openPage();

    // An account change while the overlay is open, or while the screenshot is still being taken, attaches nothing.
    await open();
    await page.evaluate(() => {state.config.firebase_auth_set = false;renderActivity();});
    await overlay.waitFor({state:'hidden'});
    await page.evaluate(() => {state.config.firebase_auth_set = true;renderActivity();});
    await openPage();
    await page.evaluate(() => {window.__delayCapture = true;});
    await capture.click();
    await page.waitForFunction(() => window.__releaseCapture);
    await page.evaluate(() => {state.config.firebase_auth_set = false;renderActivity();window.__releaseCapture();});
    await page.evaluate(async () => {await browserQueue;await new Promise(requestAnimationFrame);});
    assert.equal(await overlay.isHidden(), true);
    assert.equal((await attachments()).length, 2);

    assert.deepEqual(errors, []);
    console.log('PASS: browser annotations pick elements on the frozen page, keep their HTML details and attach them to the message.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
