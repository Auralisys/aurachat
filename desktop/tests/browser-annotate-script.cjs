// Runs the annotation snapshot script on fixture pages in real Chromium. No native app is started.
const {chromium} = require('playwright');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const assert = require('node:assert/strict');

const source = readFileSync(resolve(__dirname, '../src-tauri/src/browser/annotate.js'), 'utf8');
const fixture = `<!doctype html><meta charset="utf-8"><title>Annotate</title>
<style>
body{margin:0;font:16px sans-serif}
header{height:60px;background:#eee}
h1{margin:0}
.row{display:flex;gap:10px;padding:10px}
button{width:120px;height:40px}
#scroller{width:300px;height:100px;overflow:auto;outline:1px solid #000}
.item{height:40px}
#fixed{position:fixed;right:10px;bottom:10px;width:100px;height:50px;background:#fc0}
#cover{position:fixed;left:480px;top:280px;width:200px;height:100px;background:#000}
#behind{position:absolute;left:500px;top:300px;width:100px;height:40px}
#empty{width:0;height:0}
#far{margin-top:2500px;height:50px}
</style>
<header id="top"><h1 class="title big">Titolo</h1></header>
<main id="app">
  <div class="row"><button class="primary save">Salva</button><button><span>Annulla</span></button></div>
  <p>Hello <b>world</b></p>
  <p class="long">  Una   riga
     con	spazi che e' lunga abbastanza da superare il limite di ottanta caratteri del testo mostrato </p>
  <div id="scroller"><div class="item">uno</div><div class="item">due</div><div class="item">tre</div><div class="item">quattro</div></div>
  <input id="pw" type="password" value="segreto" placeholder="La tua password">
  <input type="text" value="privato" aria-label="Nome">
  <input type="submit" value="Invia">
  <textarea>privato 2</textarea>
  <div><textarea>privato 3</textarea></div>
  <p hidden>nascosto</p><p style="display:none">nascosto 2</p><p style="visibility:hidden">invisibile</p><p style="opacity:0">trasparente</p>
  <svg width="40" height="40"><circle cx="20" cy="20" r="18"/><text x="2" y="20">svgtext</text></svg>
  <ul><li>primo</li><li>secondo</li></ul>
  <section><p id="dup">dup a</p><p id="dup">dup b</p></section>
  <div id="a:b">strano</div>
  <a href="#x"><div><div><span>Profondo</span></div></div></a>
  <a href="#y"><div><div><div><div><span>Troppo profondo</span></div></div></div></div></a>
  <div id="empty"></div>
  <button id="behind">Dietro</button>
  <form><input name="id" value="clobber"><button type="button">Nel form</button></form>
  <div id="far">Lontano</div>
</main>
<div id="fixed">Fisso</div><div id="cover"></div>`;

(async () => {
  const browser = await chromium.launch({channel: 'msedge', headless: true});
  try {
    const page = await browser.newPage({viewport: {width: 800, height: 1200}});
    const errors = [];page.on('pageerror', error => errors.push(error.message));
    // The same wrapping the app uses: the script is a function expression that is called.
    const snapshot = () => page.evaluate(`(${source}\n)()`);
    // Wrappers repeat the text of their only child, so the last match is the innermost element.
    const find = (nodes, text) => [...nodes].reverse().find(node => node.text === text);

    await page.setContent(fixture);
    const {width, height, nodes} = await snapshot();
    assert.deepEqual([width, height], [800, 1200], 'The size is the viewport in CSS pixels');
    assert.deepEqual(nodes[0], {parent: -1, tag: 'body', id: '', classes: [], text: '', label: '', rect: [0, 0, 800, 1200], selector: 'body'}, 'The body is the root and is clipped to the viewport');
    nodes.forEach((node, index) => assert.ok(node.parent >= -1 && node.parent < index, `${node.selector} has an earlier parent`));
    assert.equal(nodes.filter(node => node.tag === 'html' || node.tag === 'head').length, 0);

    const title = find(nodes, 'Titolo');
    assert.equal(title.tag, 'h1');
    assert.deepEqual(title.classes, ['title', 'big']);
    assert.equal(title.selector, 'header#top > h1', 'A unique id anchors the selector');
    assert.equal(nodes[title.parent].selector, 'header#top', 'The parent is the nearest collected ancestor');
    assert.equal(nodes[nodes[title.parent].parent].tag, 'body');
    assert.deepEqual(title.rect.slice(0, 2), [0, 0]);

    const save = find(nodes, 'Salva');
    assert.equal(save.selector, 'main#app > div:nth-of-type(1) > button:nth-of-type(1)', 'Siblings of the same tag get nth-of-type');
    assert.deepEqual(save.classes, ['primary', 'save']);
    assert.deepEqual(save.rect, [10, 70, 120, 40]);
    assert.equal(nodes.find(node => node.selector.endsWith('button:nth-of-type(2)')).text, 'Annulla', 'A wrapper with one child shows the text of the child');
    assert.equal(find(nodes, 'Hello').tag, 'p', 'Only the own text of an element is used');
    assert.equal(find(nodes, 'world').tag, 'b');
    const long = nodes.find(node => node.classes[0] === 'long');
    assert.equal(long.text.length, 80, 'Long text is cut');
    assert.ok(long.text.startsWith('Una riga con spazi che') && long.text.endsWith('…'), 'Whitespace runs collapse into single spaces');
    assert.equal(find(nodes, 'Profondo').tag, 'span');
    assert.equal(nodes.find(node => node.selector.endsWith('a:nth-of-type(1)')).text, 'Profondo', 'Three single-child wrappers are looked through');
    assert.equal(nodes.find(node => node.selector.endsWith('a:nth-of-type(2)')).text, '', 'Deeper wrappers are not');

    for (const hidden of ['nascosto', 'nascosto 2', 'invisibile', 'trasparente', 'Lontano']) assert.equal(find(nodes, hidden), undefined, `${hidden} is not on screen`);
    assert.equal(nodes.some(node => node.selector.includes('#empty')), false, 'Zero-size elements are skipped');

    const scroller = nodes.find(node => node.id === 'scroller');
    assert.equal(find(nodes, 'due').rect[3], 40);
    assert.equal(find(nodes, 'tre').rect[3], 20, 'An item half out of a scroll container is clipped to it');
    assert.equal(find(nodes, 'quattro'), undefined, 'An item fully out of it is skipped');
    assert.ok(find(nodes, 'tre').rect[1] + find(nodes, 'tre').rect[3] <= scroller.rect[1] + scroller.rect[3]);

    const password = nodes.find(node => node.id === 'pw');
    assert.equal(password.text + password.label, '', 'Nothing is taken from a password field');
    assert.equal(nodes.find(node => node.label === 'Nome').text, '', 'A text field shows only its label');
    assert.equal(find(nodes, 'Invia').tag, 'input', 'A submit button shows its caption');
    const text = JSON.stringify(nodes);
    for (const secret of ['segreto', 'privato', 'La tua password', 'clobber']) assert.equal(text.includes(secret), false, `${secret} never leaves the page`);
    assert.equal(nodes.filter(node => node.tag === 'textarea').length, 2);

    assert.equal(nodes.filter(node => node.tag === 'svg').length, 1, 'An svg is a single element');
    assert.equal(nodes.some(node => ['circle', 'text'].includes(node.tag)), false);
    assert.equal(nodes.find(node => node.text === 'secondo').selector, 'main#app > ul > li:nth-of-type(2)', 'A tag without same-tag siblings has no index');
    assert.equal(nodes.find(node => node.text === 'dup b').selector, 'main#app > section > p:nth-of-type(2)', 'A repeated id does not anchor');
    assert.equal(nodes.find(node => node.text === 'strano').selector, 'div#a\\:b', 'Ids are escaped for CSS');
    assert.equal(find(nodes, 'Nel form').selector, 'main#app > form > button', 'A form with a control named id still reads');

    const fixed = nodes.find(node => node.id === 'fixed');
    assert.deepEqual(fixed.rect, [690, 1140, 100, 50]);
    assert.equal(nodes[fixed.parent].tag, 'body');
    assert.equal(find(nodes, 'Dietro'), undefined, 'An element covered by a fixed layer is skipped');
    assert.ok(nodes.some(node => node.id === 'cover'), 'The layer itself can be pointed at');

    const unique = await page.evaluate(list => list.filter(node => !node.selector.startsWith('…') && document.querySelectorAll(node.selector).length !== 1).map(node => node.selector), nodes);
    assert.deepEqual(unique, [], 'Every selector finds exactly one element');

    // Scrolling moves what is on screen.
    await page.evaluate(() => scrollTo(0, 2400));
    const scrolled = (await snapshot()).nodes;
    assert.ok(find(scrolled, 'Lontano'), 'The far block shows after scrolling');
    assert.equal(find(scrolled, 'Salva'), undefined);
    await page.evaluate(() => scrollTo(0, 0));

    // A very deep page keeps the end of the path.
    await page.setContent(`<!doctype html><body>${'<div>'.repeat(60)}<p>deep</p>${'</div>'.repeat(60)}`);
    const deep = find((await snapshot()).nodes, 'deep');
    assert.ok(deep.selector.length <= 200 && deep.selector.startsWith('… > ') && deep.selector.endsWith('div > p'), deep.selector);

    // Half a surrogate pair would make the native side refuse the whole snapshot as JSON.
    await page.setContent(`<!doctype html><body><p id="e">${'x'.repeat(78)}😀 tail</p><p></p>`);
    await page.evaluate(() => {
      const p = document.querySelector('p:nth-of-type(2)');
      p.setAttribute('class', 'a\ud800b');
      p.textContent = 'lone\ud83d';
    });
    const emoji = (await snapshot()).nodes;
    assert.ok(emoji.flatMap((node) => [node.id, node.text, node.label, node.selector, ...node.classes]).every((text) => text.isWellFormed()), 'No half surrogate pairs');
    assert.equal(emoji.find((node) => node.id === 'e').text, `${'x'.repeat(78)}…`, 'A cut never splits an emoji');
    assert.equal(emoji.find((node) => node.text === 'lone').classes[0], 'a\ufffdb', 'A malformed page is repaired');

    // Far more visible elements than the cap keeps the first ones.
    await page.setContent('<!doctype html><body style="margin:0;font-size:0"><div>' + '<span style="display:inline-block;width:5px;height:5px">x</span>'.repeat(9000) + '</div>');
    const dense = await snapshot();
    assert.equal(dense.nodes.length, 1500);

    await page.setContent('<!doctype html><body style="margin:0"><div id="a" style="height:50px">a</div>');
    assert.deepEqual((await snapshot()).nodes.map(node => node.tag), ['body', 'div'], 'A small page works');
    assert.deepEqual(errors, [], 'The page reported no script errors');
    console.log(`PASS: annotation snapshot (${nodes.length} elements on the fixture)`);
  } finally {
    await browser.close();
  }
})().catch(error => {
  console.error(error);
  process.exit(1);
});
