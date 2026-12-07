// Runs the page script behind the model's browser tools on a fixture page. No native app is started.
const {chromium} = require('playwright');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const assert = require('node:assert/strict');

const source = readFileSync(resolve(__dirname, '../src-tauri/src/browser/agent.js'), 'utf8');
const fixture = `<!doctype html><meta charset="utf-8"><title>Fixture</title>
<style>body{margin:0;font:16px sans-serif}.far{margin-top:5000px}</style>
<h1>Fixture page</h1>
<a id="docs" href="#docs">Docs</a>
<a id="ext" href="#ext-target" target="_blank">Open elsewhere</a>
<form id="form" action="#sent">
  <label for="email">Email</label><input id="email" type="text" name="email">
  <input id="pw" type="password" placeholder="Password" value="hunter2">
  <label for="plan">Plan</label><select id="plan"><option>Free</option><option>Pro plan</option><option>Team</option></select>
  <label><input id="agree" type="checkbox"> I agree</label>
  <textarea id="msg" placeholder="Message"></textarea>
  <button id="send" type="submit">Send</button>
</form>
<div id="wrap" onclick="void 0"><button id="inner" type="button">Inner</button></div>
<div id="custom" role="button" tabindex="0">Custom</div>
<button id="off" disabled>Disabled</button>
<button id="gone" style="display:none">Gone</button>
<button id="hidden" style="visibility:hidden">Hidden</button>
<div id="note" contenteditable="true">old</div>
<p>${'Lorem ipsum '.repeat(300)}</p>
<button id="far" class="far">Far away</button>
<script>
  window.log = [];
  const $ = id => document.getElementById(id);
  $('form').addEventListener('submit', event => {event.preventDefault();log.push('submit:' + $('email').value);});
  $('send').addEventListener('click', () => log.push('send'));
  $('inner').addEventListener('click', () => log.push('inner'));
  $('custom').addEventListener('click', () => log.push('custom'));
  $('email').addEventListener('input', event => log.push('input:' + event.target.value));
  $('plan').addEventListener('change', event => log.push('plan:' + event.target.value));
  document.addEventListener('keydown', event => log.push('key:' + event.key));
</script>`;
const pane = `<!doctype html><meta charset="utf-8"><style>html,body{height:100%;margin:0;overflow:hidden}#pane{height:100%;overflow:auto}</style>
<div id="pane"><p>Top</p><div style="height:4000px"></div><button>Bottom</button></div>`;

(async () => {
  const browser = await chromium.launch({channel: 'msedge', headless: true});
  try {
    const page = await browser.newPage({viewport: {width: 1280, height: 800}});
    const errors = [];page.on('pageerror', error => errors.push(error.message));
    // The same wrapping the app uses: the script is a function expression applied to the JSON command.
    const run = command => page.evaluate(`(${source}\n)(${JSON.stringify(command)})`);
    const number = (elements, pattern) => Number(elements.match(new RegExp(`\\[(\\d+)\\] ${pattern}`))[1]);
    const log = () => page.evaluate(() => window.log);

    await page.setContent(fixture);
    const first = await run({action: 'read'});
    assert.equal(first.title, 'Fixture');
    assert.match(first.text, /Fixture page/);
    assert.equal(first.truncated, false);
    assert.ok(first.scroll.height > first.scroll.viewport, 'Scroll position is reported');
    for (const line of ['link "Docs" → ', 'input type=text "Email"', 'select "Plan" value="Free"', 'input type=checkbox "I agree"', 'button "Send"', 'button "Inner"', 'button "Custom"', 'editable "old"', 'button "Disabled" (disabled)']) {
      assert.ok(first.elements.includes(line), `Lists ${line}\n${first.elements}`);
    }
    assert.ok(first.elements.includes('input type=password "Password" value="••••"'), 'Password values are masked');
    assert.ok(!first.elements.includes('hunter2'), 'Secrets never reach the model');
    for (const absent of ['Gone', 'Hidden', 'Far away', 'clickable']) assert.ok(!first.elements.includes(absent), `Skips ${absent}`);
    assert.equal(first.omitted, 0);
    assert.ok(!await page.evaluate(() => Object.keys(window).includes('__aurachatRefs')), 'The element table stays out of enumeration');
    const long = await run({action: 'read', max_chars: 1});
    assert.equal(long.truncated, true, 'Long text is clipped');
    assert.ok(long.text.length >= 500 && long.text.length <= 500, 'The limit is clamped to 500 characters');

    const at = async pattern => number((await run({action: 'read'})).elements, pattern);
    assert.deepEqual(await run({action: 'click', element: await at('button "Inner"')}), {ok: true});
    await run({action: 'click', element: await at('button "Custom"')});
    await run({action: 'click', element: await at('button "Send"')});
    assert.deepEqual((await log()).filter(entry => !entry.startsWith('key:')), ['inner', 'custom', 'send', 'submit:']);
    await run({action: 'click', element: await at('link "Open elsewhere"')});
    assert.deepEqual(await page.evaluate(() => [document.getElementById('ext').target, location.hash]), ['_self', '#ext-target'], 'New-tab links stay in this tab');
    const disabled = await run({action: 'click', element: await at('button "Disabled"')});
    assert.match(disabled.error, /disabled/);

    const email = await at('input type=text "Email"');
    await run({action: 'type', element: email, text: 'a@b.c'});
    await run({action: 'type', element: email, text: 'x', clear: false});
    assert.equal(await page.inputValue('#email'), 'a@b.cx');
    await run({action: 'type', element: email, text: 'z', submit: true});
    const entries = await log();
    assert.ok(entries.includes('input:a@b.c') && entries.includes('submit:z'), 'Typing fires input events and Enter submits the form');
    await run({action: 'type', element: await at('textarea "Message"'), text: 'one\ntwo'});
    assert.equal(await page.inputValue('#msg'), 'one\ntwo');
    await run({action: 'type', element: await at('editable "old"'), text: 'new text'});
    await run({action: 'type', element: await at('editable "new text"'), text: '!', clear: false});
    assert.equal(await page.innerText('#note'), 'new text!');

    const secret = await run({action: 'type', element: await at('input type=password'), text: 'x'});
    assert.match(secret.error, /Never type passwords/);
    assert.equal(await page.inputValue('#pw'), 'hunter2');
    assert.match((await run({action: 'type', element: await at('input type=checkbox'), text: 'x'})).error, /click it instead/);
    assert.match((await run({action: 'type', element: await at('button "Send"'), text: 'x'})).error, /does not accept text/);
    const plan = await at('select "Plan"');
    await run({action: 'type', element: plan, text: 'pro'});
    assert.equal(await page.inputValue('#plan'), 'Pro plan');
    assert.ok((await log()).includes('plan:Pro plan'));
    const missing = await run({action: 'type', element: plan, text: 'nothing'});
    assert.match(missing.error, /Options: Free \| Pro plan \| Team/);
    await run({action: 'click', element: await at('input type=checkbox')});
    assert.equal(await page.isChecked('#agree'), true);
    assert.ok((await run({action: 'read'})).elements.includes('input type=checkbox "I agree" (checked)'));

    const down = await run({action: 'scroll'});
    assert.ok(down.scroll.y > 0, 'Scrolls a page at a time');
    assert.equal((await run({action: 'scroll', direction: 'top'})).scroll.y, 0);
    await run({action: 'scroll', direction: 'bottom'});
    assert.ok((await run({action: 'read'})).elements.includes('button "Far away"'), 'Elements below the fold appear after scrolling');
    await run({action: 'scroll', direction: 'top'});
    assert.match((await run({action: 'scroll', direction: 'sideways'})).error, /direction/);
    await run({action: 'read'});
    await run({action: 'scroll', element: 1});

    await page.evaluate(() => {window.log.length = 0;});
    assert.deepEqual(await run({action: 'press', key: 'Escape'}), {ok: true});
    assert.ok((await log()).includes('key:Escape'));
    assert.match((await run({action: 'press', key: 'F5'})).error, /Unsupported key/);

    assert.deepEqual(first.viewport, {width: 1280, height: 800}, 'The viewport gives the size of screenshot coordinates');
    await page.evaluate(() => scrollTo(0, 0));
    const box = await page.locator('#inner').boundingBox();
    const [x, y] = [Math.round(box.x + box.width / 2), Math.round(box.y + box.height / 2)];
    assert.deepEqual(await run({action: 'point', x, y, press: true}), {x, y});
    assert.ok(await page.evaluate(([x, y]) => document.elementFromPoint(x, y).id === 'inner' && window.__aurachatCursor.host.style.opacity === '1'
      && !Object.keys(window).includes('__aurachatCursor'), [x, y]), 'The drawn pointer is shown but never takes the input');
    assert.deepEqual(await run({action: 'point', x: 5000, y: -3}), {x: 1279, y: 0}, 'Points are clamped to the viewport');
    assert.match((await run({action: 'point', x: 'a', y: 1})).error, /x and y are required/);
    await run({action: 'read', screenshot: true});
    assert.equal(await page.evaluate(() => window.__aurachatCursor.host.style.opacity), '0', 'Screenshots show the page without the drawn pointer');

    const stale = await at('button "Custom"');
    await page.evaluate(() => document.getElementById('custom').remove());
    assert.match((await run({action: 'click', element: stale})).error, /gone: read the page again/);
    assert.match((await run({action: 'click', element: 999})).error, /gone/);
    assert.match((await run({action: 'click', element: 'abc'})).error, /must be a number/);
    assert.match((await run({action: 'dance'})).error, /Unknown action/);

    await page.setContent(pane);
    const inner = await run({action: 'read'});
    assert.ok(inner.scroll.height > 4000, 'An inner scroll pane is used when the page itself does not scroll');
    assert.ok((await run({action: 'scroll'})).scroll.y > 0);
    assert.ok((await page.evaluate(() => document.getElementById('pane').scrollTop)) > 0);

    assert.deepEqual(errors, []);
    console.log('PASS: the browser tool script reads, clicks, types, scrolls, draws the pointer and refuses secrets on a fixture page.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
