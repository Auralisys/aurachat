// Runs the find-in-page script on a fixture page in real Chromium. No native app is started.
const {chromium} = require('playwright');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const assert = require('node:assert/strict');

const source = readFileSync(resolve(__dirname, '../src-tauri/src/browser/find.js'), 'utf8');
const fixture = `<!doctype html><meta charset="utf-8"><title>Find</title>
<style>body{margin:0;font:16px sans-serif}.far{margin-top:3000px}.apple{color:red}</style>
<p id="a">Apple pie and apple tart. APPLE!</p>
<p id="b">Pine<b>apple</b> split across <i>an inline</i> element.</p>
<p id="c">Spaced   out
   words here</p>
<p id="d">Regex (chars) [x] a.b a*b $5 \\ end aXb</p>
<p hidden>apple in a hidden block</p>
<p style="display:none">apple in a hidden style</p>
<script>var apple = 'apple in a script';</script>
<style>.apple{color:red}</style>
<textarea>apple in a textarea</textarea>
<p class="far" id="far">The far apple</p>`;

(async () => {
  const browser = await chromium.launch({channel: 'msedge', headless: true});
  try {
    const page = await browser.newPage({viewport: {width: 1280, height: 800}});
    const errors = [];page.on('pageerror', error => errors.push(error.message));
    // The same wrapping the app uses: the script is a function expression applied to the term and index.
    const find = (term, index = 0) => page.evaluate(`(${source}\n)(${JSON.stringify(term)}, ${JSON.stringify(index)})`);
    const shown = name => page.evaluate(name => [...(CSS.highlights.get(name) || [])].map(String), name);
    const sheets = () => page.evaluate(() => document.adoptedStyleSheets.filter(sheet => sheet.aurachatFind).length);

    await page.setContent(fixture);
    assert.deepEqual(await find('apple'), {total: 5, index: 1}, 'Counts visible matches only: hidden blocks, scripts, styles and textareas are skipped');
    assert.deepEqual(await shown('aurachat-find'), ['Apple', 'apple', 'APPLE', 'apple', 'apple'], 'All matches are highlighted, case-insensitively');
    assert.deepEqual(await shown('aurachat-find-active'), ['Apple'], 'The first match is the current one');

    assert.deepEqual(await find('apple', 1), {total: 5, index: 2});
    assert.deepEqual(await shown('aurachat-find-active'), ['apple']);
    assert.equal(await page.evaluate(() => scrollY), 0, 'A match already on screen does not scroll');
    assert.deepEqual(await find('apple', 4), {total: 5, index: 5});
    assert.ok(await page.evaluate(() => scrollY) > 0, 'A match below the fold is scrolled into view');
    assert.equal(await page.evaluate(() => document.getElementById('far').getBoundingClientRect().bottom <= innerHeight), true);
    assert.deepEqual(await find('apple', 5), {total: 5, index: 1}, 'Past the last match wraps to the first');
    assert.deepEqual(await find('apple', -1), {total: 5, index: 5}, '-1 is the last match');
    assert.deepEqual(await find('apple', -6), {total: 5, index: 5});
    assert.deepEqual(await find('apple', 7), {total: 5, index: 3});
    assert.deepEqual(await find('apple', 'x'), {total: 5, index: 1}, 'A bad index falls back to the first match');
    assert.equal(await sheets(), 1, 'Repeated searches keep a single style sheet');

    assert.deepEqual(await find('pineapple'), {total: 1, index: 1}, 'A match can span inline elements');
    assert.deepEqual(await shown('aurachat-find'), ['Pineapple']);
    assert.deepEqual(await find('PINEAPPLE'), {total: 1, index: 1});
    assert.deepEqual(await find('spaced out words'), {total: 1, index: 1}, 'A space in the term matches any run of whitespace');
    assert.deepEqual(await find('  apple   pie  '), {total: 1, index: 1}, 'Surrounding and repeated spaces in the term are ignored');
    for (const term of ['a.b', 'a*b', '(chars)', '[x]', '$5', '\\']) assert.deepEqual(await find(term), {total: 1, index: 1}, `${term} is matched literally`);
    assert.deepEqual(await find('a.b'), {total: 1, index: 1}, 'The dot does not act as a wildcard');
    assert.deepEqual(await shown('aurachat-find'), ['a.b']);

    for (const term of ['hidden', 'textarea', 'script', 'zzz']) assert.deepEqual(await find(term), {total: 0, index: 0}, `${term} has no visible match`);
    assert.deepEqual(await page.evaluate(() => CSS.highlights.size), 0, 'No match clears the previous highlights');
    assert.equal(await sheets(), 0);

    await find('apple');
    assert.equal(await page.evaluate(() => CSS.highlights.size), 2);
    for (const empty of ['', '   ']) {
      assert.deepEqual(await find(empty), {total: 0, index: 0});
      assert.equal(await page.evaluate(() => CSS.highlights.size), 0, 'An empty term clears the highlights');
      await find('apple');
    }
    assert.equal(await sheets(), 1);

    await page.setContent(`<p>${'x '.repeat(10050)}</p>`);
    assert.equal((await find('x')).total, 9999, 'Counting stops at 9999 matches');
    assert.deepEqual(await find('x', -1), {total: 9999, index: 9999});

    assert.deepEqual(errors, []);
    console.log('PASS: the find script counts, highlights, wraps, scrolls and clears matches on a fixture page.');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
