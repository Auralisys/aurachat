// Native calls are mocked. Never launches or interacts with the installed app.
const {chromium} = require('playwright');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const assert = require('node:assert/strict');

(async () => {
  const browser = await chromium.launch({channel:'msedge', headless:true});
  try {
    const page = await browser.newPage({viewport:{width:1280,height:800}});
    const errors = [];page.on('pageerror', error => errors.push(error.message));
    const locales = JSON.parse(readFileSync(resolve(__dirname,'../ui/locales/it.json'),'utf8'));
    await page.addInitScript(({locales}) => {
      const data = {projects:[{id:'p',name:'Fixture',source_folders:['C:\\Fixture'],conversations:[{id:'c',title:'Chat',updated_at:1,messages:[]}]}]};
      const config = {firebase_email:'demo@example.com',firebase_auth_set:true,api_key_set:true,models:['demo'],active_model:'demo'};
      window.__TAURI__ = {window:{getCurrentWindow:() => ({minimize(){},close(){},async listen(){return () => {};}})},core:{invoke:async (cmd, args) => {
        if (cmd === 'get_locale') return JSON.stringify(locales);
        if (['get_config','get_local_config'].includes(cmd)) return config;
        if (['get_data','refresh_data'].includes(cmd)) return data;
        if (cmd === 'save_data') return args.data;
        if (cmd === 'project_folder_access') return ['C:\\Fixture'];
        if (cmd === 'project_git' && args.action === 'discover') return {repositories:[],truncated:false};
      }}};
    }, {locales});
    await page.clock.install();
    await page.goto(pathToFileURL(resolve(__dirname,'../ui/index.html')).href);
    await page.locator('#boot-splash').waitFor({state:'hidden'});
    await page.keyboard.press('Control+n');

    const snack = page.locator('#snackbar'), text = page.locator('#snackbar-text');
    const show = (message, source) => page.evaluate(([message, source]) => showSnackbar(message, source), [message, source]);
    assert.equal(await snack.isHidden(), true, 'Nothing is shown before a notice');
    assert.equal(await text.getAttribute('role'), 'status', 'Screen readers announce notices');

    await show('Schermata allegata.', 'composer');
    assert.equal(await snack.isVisible(), true);
    assert.equal(await text.textContent(), 'Schermata allegata.');
    await page.evaluate(() => Promise.all(document.getAnimations().map(animation => animation.finished)));
    const [box, composer] = await Promise.all([snack.boundingBox(), page.locator('.composer').boundingBox()]);
    assert.ok(Math.abs(box.x + box.width / 2 - composer.x - composer.width / 2) <= 1, 'Centered on the composer column');
    assert.ok(Math.abs(box.y + box.height - 800 + 24) <= 1, 'Sits 24px above the window bottom');

    await page.evaluate(() => hideSnackbar('browser'));
    assert.equal(await snack.isVisible(), true, 'A source clears only its own notice');
    await page.evaluate(() => hideSnackbar('composer'));
    assert.equal(await snack.isHidden(), true);

    await show('Schermata allegata.', 'composer');
    await page.clock.fastForward(3900);
    assert.equal(await snack.isVisible(), true);
    await page.clock.fastForward(200);
    assert.equal(await snack.isHidden(), true, 'Notices dismiss themselves');
    assert.equal(await text.textContent(), '');

    await show('Primo', 'composer');
    await show('Secondo', 'browser');
    assert.equal(await text.textContent(), 'Secondo', 'The latest notice replaces the previous one');
    await page.evaluate(() => showSnackbar('', 'composer'));
    assert.equal(await snack.isVisible(), true, 'An empty notice from another source cannot hide it');
    await page.evaluate(() => showSnackbar('', 'browser'));
    assert.equal(await snack.isHidden(), true);

    await show('Resta mentre lo leggi', 'composer');
    await snack.hover();
    await page.clock.fastForward(20000);
    assert.equal(await snack.isVisible(), true, 'Hovering pauses the timer');
    await page.mouse.move(2, 2);
    await page.clock.fastForward(2600);
    assert.equal(await snack.isHidden(), true, 'Leaving resumes the timer');

    await show('Chiudimi', 'composer');
    await page.locator('#snackbar-close').click();
    assert.equal(await snack.isHidden(), true);

    assert.deepEqual(errors, []);
    console.log('PASS: snackbar anchors on the composer, clears per source, pauses on hover and dismisses.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
