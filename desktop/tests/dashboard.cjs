// Only synthetic fixture data; no native account, provider, or personal database is read.
const assert = require('node:assert/strict');
const {mkdirSync} = require('node:fs');
const {join} = require('node:path');
const {openAgentsApp, choose} = require('./fixtures/agents-app.cjs');

function seedDashboard() {
  const fixture = window.__agentsFixture, original = fixture.handle.bind(fixture);
  const timeout=window.setTimeout,clear=window.clearTimeout,timers=new Set();
  window.__dashboardTimers=timers;
  window.setTimeout=(fn,ms,...args)=>{
    const id=timeout(()=>{timers.delete(id);fn(...args);},ms);
    if (fn.name==='refresh') timers.add(id);
    return id;
  };
  window.clearTimeout=id=>{timers.delete(id);clear(id);};
  fixture.agents.forEach(a => {a.state='active';a.activity={kind:'idle'};});
  fixture.agents.find(a=>a.id==='rodrigo').activity={kind:'working',conversation_id:'proj-1'};
  fixture.objectives.push({id:'goal',agent_id:'rodrigo',title:'Verificare le notifiche',stage:'active',state:'running',
    review:'pending',revision:1,project_id:'p',conversation_id:'proj-1',children:[],plan:[],activity:{kind:'working'},
    needs_input:false,events:[],created_at:fixture.now,updated_at:fixture.now});
  window.__dashboardFixture = {calls:0,fail:false,hold:null,usage:{today:'2026-12-01',started_on:'2026-10-01',
    running_chats:['proj-1','recent-1'], rows:[
      {day:'2026-11-29',model:'fixture-known',project_id:'p',agent_id:'rodrigo',tokens:8400,requests:2,cost_usd:0.042,unpriced_tokens:0,unpriced_requests:0},
      {day:'2026-11-30',model:'fixture-known',project_id:'p',agent_id:'rodrigo',tokens:12000,requests:3,cost_usd:0.072,unpriced_tokens:0,unpriced_requests:0},
      {day:'2026-12-01',model:'fixture-unknown',project_id:'',agent_id:'',tokens:600,requests:1,cost_usd:null,unpriced_tokens:600,unpriced_requests:1},
    ]}};
  fixture.handle = (cmd,args) => {
    if (cmd === 'get_data') window.__dashboardFixture.treeReads = (window.__dashboardFixture.treeReads || 0) + 1;
    if (['get_config','get_local_config'].includes(cmd)) return {firebase_auth_set:true,firebase_email:'fixture@aurachat.test',api_key_set:true,models:['demo'],active_model:'demo'};
    if (cmd==='dashboard_usage') {
      const d=window.__dashboardFixture;d.calls++;
      return (async()=>{await d.hold;if(d.fail)throw new Error('fixture read failure');return structuredClone(d.usage);})();
    }
    return original(cmd,args);
  };
}

(async () => {
  const {page,browser,errors} = await openAgentsApp({height:900,setup:seedDashboard,reducedMotion:'reduce'});
  const done = () => page.waitForFunction(()=>document.querySelectorAll('.dashboard-chart').length===2 && !document.querySelector('#dashboard-refresh').disabled);
  const shots = process.env.AURACHAT_TEST_ARTIFACTS;
  if (shots) mkdirSync(shots,{recursive:true});
  try {
    await done();
    assert.equal(await page.locator('#view-dashboard').isVisible(),true);
    assert.equal(await page.locator('#view-chat').isVisible(),false);
    assert.equal(await page.locator('#btn-dashboard').getAttribute('aria-current'),'page');
    const nav = await page.locator('#btn-dashboard').evaluate(button => {
      const task = document.querySelector('#at-sidebar .at-nav');
      const box = (el, selector) => el.querySelector(selector).getBoundingClientRect();
      return {home:button.querySelector('svg').innerHTML === icon('home').innerHTML,
        larger:box(button,'svg').width > box(task,'svg').width,
        iconOffset:box(button,'svg').left - box(task,'svg').left,
        labelOffset:box(button,'span').left - box(task,'span').left};
    });
    assert.deepEqual(nav,{home:true,larger:true,iconOffset:0,labelOffset:0});
    assert.deepEqual(await page.locator('.dashboard-count').allTextContents(),['1','1','2']);
    assert.equal(await page.locator('.dashboard-bars').first().locator('button').count(),7);
    assert.match(await page.locator('.dashboard-total').first().textContent(),/21.000/);
    assert.match(await page.locator('.dashboard-chart__note').nth(1).textContent(),/parziale/);
    for (const width of [1440,390]) {
      await page.setViewportSize({width,height:900});
      await page.waitForFunction(()=>!document.querySelector('.main').inert && (!matchMedia('(max-width:850px)').matches || document.querySelector('.content').classList.contains('sidebar-collapsed')));
      const placements = await page.locator('#dashboard-filters').getByRole('combobox').evaluateAll(buttons => buttons.map(button => {
        const glyph = button.parentElement.querySelector(':scope > .ui-icon'), control = button.parentElement.getBoundingClientRect(), box = glyph.getBoundingClientRect();
        return glyph.innerHTML === icon('chevron').innerHTML && control.right - box.right >= 12 &&
          control.right - box.left < parseFloat(getComputedStyle(button).paddingRight) &&
          document.elementFromPoint(box.x + box.width/2, box.y + box.height/2) === button;
      }));
      assert.deepEqual(placements,[true,true,true],`filter chevrons have a clear inset and do not intercept clicks at ${width}px`);
      if (shots) await page.locator('#dashboard-filters').screenshot({path:join(shots,`filters-${width}.png`)});
      const period = page.getByRole('combobox',{name:'Periodo'});
      await period.click();
      const menu = page.getByRole('listbox',{name:'Periodo'});
      assert.equal(await menu.getByRole('option',{selected:true}).innerText(),'7 giorni');
      assert.deepEqual(await period.evaluate(el=>[getComputedStyle(el).outlineStyle,getComputedStyle(el.parentElement).boxShadow]),['none','none']);
      if (shots) await page.screenshot({path:join(shots,`picker-open-${width}.png`)});
      await page.keyboard.press('End');
      await page.keyboard.press('Escape');
      assert.equal(await menu.isVisible(),false);
      assert.equal(await period.innerText(),'7 giorni','Escape leaves the selection unchanged');
      assert.ok(await period.evaluate(el => el === document.activeElement && el.matches(':focus-visible') &&
        getComputedStyle(el.parentElement).borderColor === getComputedStyle(el.closest('.dashboard-filter')).color),'keyboard focus is visible and neutral');
      await page.locator('#dashboard-title').click();
      const separateCards = await page.locator('.dashboard-row').evaluateAll(cards => cards.every(card => {
        const box = card.getBoundingClientRect(), glyph = card.querySelector('.ui-icon').getBoundingClientRect();
        const next = card.nextElementSibling;
        return getComputedStyle(card).borderTopStyle === 'solid' && box.right - glyph.right >= 12 &&
          (!next || next.getBoundingClientRect().top - box.bottom >= 8);
      }));
      assert.ok(separateCards,`each item has its own card and inset chevron at ${width}px`);
    }
    await page.setViewportSize({width:1440,height:900});
    const avatar = page.locator('.dashboard-row [data-agent-avatar="rodrigo"]');
    assert.equal(await avatar.count(),1);
    assert.equal(await avatar.getAttribute('aria-hidden'),'true');
    await page.evaluate(()=>{window.__agentsFixture.agents.find(a=>a.id==='rodrigo').avatar_text='RG';return dashboard.refresh();});
    assert.equal(await avatar.textContent(),'RG','an avatar-only update refreshes the agent card');
    await page.evaluate(()=>{window.__agentsFixture.agents.find(a=>a.id==='rodrigo').avatar_text='R';return dashboard.refresh();});
    await page.locator('#dashboard-days').press('Enter');
    await page.keyboard.press('End');await page.keyboard.press('Enter');
    assert.equal(await page.locator('.dashboard-bars').first().locator('button').count(),90);
    assert.equal(await page.evaluate(()=>dashboard.bins(window.__dashboardFixture.usage,90).filter(b=>!b.observed).length),28);
    await choose(page,'#dashboard-days','30');
    assert.equal(await page.locator('.dashboard-bars').first().locator('button').count(),30);
    assert.ok(await page.locator('#dashboard-days').evaluate(el => el === document.activeElement &&
      getComputedStyle(el).outlineStyle === 'none' && getComputedStyle(el.parentElement).boxShadow === 'none'),'mouse selection returns focus without a ring');
    await page.getByRole('combobox',{name:'Progetto'}).click();
    await page.evaluate(()=>{state.data.projects.push({id:'extra',name:'Progetto di prova',conversations:[]});return dashboard.refresh();});
    const projects = page.getByRole('listbox',{name:'Progetto'});
    assert.equal(await projects.isVisible(),true,'refresh does not close an open picker');
    await page.locator('#dashboard-title').click();
    await projects.waitFor({state:'hidden'});
    await page.getByRole('combobox',{name:'Progetto'}).click();
    await projects.getByRole('option',{name:'Progetto di prova'}).waitFor();
    await projects.getByRole('option',{name:'AuraChat',exact:true}).click();
    assert.deepEqual(await page.locator('.dashboard-count').allTextContents(),['1','1','1']);
    assert.match(await page.locator('.dashboard-total').first().textContent(),/20.400/);
    await choose(page,'#dashboard-agent','rodrigo');
    await choose(page,'#dashboard-project','');
    assert.match(await page.locator('.dashboard-total').first().textContent(),/20.400/);
    await choose(page,'#dashboard-agent','');
    await choose(page,'#dashboard-days','7');
    const lastBar = page.locator('.dashboard-bars').nth(1).locator('button').last();
    await lastBar.focus();await page.keyboard.press('ArrowLeft');
    const focus = await page.evaluate(()=>document.activeElement.dataset.dashboardKey);
    const dailyData = page.getByText('Dati giornalieri',{exact:true}).locator('..');
    const placement = await dailyData.evaluate(el => {
      const glyph = el.querySelector('svg'), label = el.querySelector('span').getBoundingClientRect();
      return glyph.innerHTML === icon('chevron').innerHTML && glyph.getBoundingClientRect().left >= label.right &&
        getComputedStyle(el).listStyleType === 'none';
    });
    assert.ok(placement,'daily disclosure uses the shared chevron after its label without a native marker');
    await dailyData.focus();await page.keyboard.press('Enter');
    await lastBar.focus();
    const focusedNode = await lastBar.elementHandle();
    const treeReads = await page.evaluate(()=>window.__dashboardFixture.treeReads || 0);
    await page.evaluate(()=>{window.__agentsFixture.objectives[0].elapsed_ms=30000;});
    await page.evaluate(()=>dashboard.refresh());await done();
    assert.equal(await page.evaluate(()=>window.__dashboardFixture.treeReads || 0),treeReads,'refresh uses sidebar metadata without refetching loaded histories');
    assert.equal(await focusedNode.evaluate(el=>el===document.activeElement),true,'unchanged snapshot preserves the actual focused node');
    assert.equal(await page.locator('.dashboard-table').evaluate(el=>el.open),true);
    await page.keyboard.press('ArrowLeft');
    await page.evaluate(()=>{window.__dashboardFixture.usage.rows[0].tokens++;return dashboard.refresh();});await done();
    assert.equal(await page.evaluate(()=>document.activeElement.dataset.dashboardKey),'cost-2026-11-30','changed snapshot preserves logical focus');
    assert.deepEqual(await page.locator('.dashboard-bars').nth(1).locator('button[tabindex="0"]').evaluateAll(els=>els.map(el=>el.dataset.dashboardKey)),['cost-2026-11-30']);
    assert.equal(await page.locator('.dashboard-table').evaluate(el=>el.open),true);
    assert.equal(focus,'cost-2026-11-30');
    await page.locator('.dashboard-table summary').click();

    if (shots) {
      for (const width of [1440,980,390]) {
        await page.setViewportSize({width,height:900});
        await page.locator('#view-dashboard').evaluate(el=>{el.scrollTop=0;});
        await page.screenshot({path:join(shots,`dashboard-${width}.png`),fullPage:true});
        assert.equal(await page.locator('#view-dashboard').evaluate(el=>el.scrollWidth<=el.clientWidth),true,`no overflow at ${width}`);
      }
    }
    await page.setViewportSize({width:1440,height:900});
    await page.locator('[data-dashboard-key="chats-recent-1"]').click();
    assert.equal(await page.locator('#view-chat').isVisible(),true);
    assert.equal(await page.locator('#view-dashboard').isVisible(),false);
    await page.click('#nav-back');
    assert.equal(await page.locator('#view-dashboard').isVisible(),true);
    await page.click('#nav-forward');
    assert.equal(await page.locator('#view-chat').isVisible(),true);
    await page.click('#btn-dashboard');await done();
    await page.locator('[data-dashboard-key="tasks-goal"]').click();
    assert.equal(await page.locator('#view-dashboard').isVisible(),false);
    assert.equal(await page.locator('#at-detail').isVisible(),true);
    await page.click('#at-detail-close');
    await page.click('#btn-dashboard');await done();
    await page.locator('[data-dashboard-key="agents-rodrigo"]').click();
    await page.waitForFunction(()=>state.activeConversationId==='chat-rodrigo');
    assert.equal(await page.locator('#view-dashboard').isVisible(),false);
    await page.click('#btn-dashboard');await done();
    await page.evaluate(()=>window.__emit('open-conversation','recent-1'));
    await page.waitForFunction(()=>state.activeConversationId==='recent-1');
    assert.equal(await page.locator('#view-dashboard').isVisible(),false,'notification deep link takes precedence');
    await page.click('#btn-dashboard');await done();

    await page.evaluate(()=>{
      const d=window.__dashboardFixture;
      d.hold=new Promise(resolve=>d.releaseOld=resolve);dashboard.refresh();dashboard.close();
      d.hold=new Promise(resolve=>d.releaseNew=resolve);dashboard.open();
      window.__emit('usage-changed');
      d.releaseNew();
    });await done();
    await page.evaluate(()=>{
      const d=window.__dashboardFixture;
      d.usage.rows[0].tokens=999999;d.releaseOld();d.hold=null;
    });
    await page.waitForTimeout(20);
    assert.match(await page.locator('.dashboard-total').first().textContent(),/21.001/,'stale pre-close response is ignored');
    assert.equal(await page.evaluate(()=>window.__dashboardTimers.size),1,'events during a fetch keep only one refresh timer');
    await page.evaluate(()=>{window.__dashboardFixture.usage.rows[0].tokens=8401;return dashboard.refresh();});
    await done();
    assert.equal(await page.evaluate(()=>window.__dashboardTimers.size),1);
    await page.evaluate(()=>{
      const d=window.__dashboardFixture;
      d.usage.rows=[d.usage.rows[2]];return dashboard.refresh();
    });await done();
    assert.equal(await page.locator('.dashboard-total').nth(1).textContent(),'Non disponibile','unknown-only requests do not become zero cost');
    await page.evaluate(()=>{window.__dashboardFixture.usage.rows[0].cost_usd=0;window.__dashboardFixture.usage.rows[0].unpriced_requests=0;window.__dashboardFixture.usage.rows[0].unpriced_tokens=0;return dashboard.refresh();});await done();
    assert.match(await page.locator('.dashboard-total').nth(1).textContent(),/^0,00\s\$$/,'a known free model remains zero');
    await page.evaluate(()=>{window.__dashboardFixture.fail=true;return dashboard.refresh();});
    assert.match(await page.locator('#dashboard-status').textContent(),/Impossibile/);
    assert.equal(await page.locator('.dashboard-chart').count(),2,'last good data remains visible on refresh failure');
    await page.evaluate(()=>{window.__dashboardFixture.fail=false;window.__dashboardFixture.usage.rows=[];window.__dashboardFixture.usage.running_chats=[];window.__agentsFixture.objectives.splice(0);window.__agentsFixture.agents.forEach(a=>a.activity={kind:'idle'});return dashboard.refresh();});
    await done();
    assert.deepEqual(await page.locator('.dashboard-count').allTextContents(),['0','0','0']);
    assert.equal(await page.locator('.dashboard-bars').first().locator('button span').evaluateAll(nodes=>nodes.every(n=>n.style.height==='0%')),true);
    await page.evaluate(()=>showView('onboarding'));
    assert.equal(await page.locator('#view-dashboard').isVisible(),false);
    assert.equal(await page.locator('#sidebar').isVisible(),false);
    assert.equal(await page.locator('#dashboard-body').textContent(),'','logout discards account data');
    assert.deepEqual(errors.filter(e=>!e.includes('fixture read failure')),[]);
  } finally {await browser.close();}
  for (const mode of ['link','login','provider']) {
    const setup = new Function(`(${seedDashboard})();
      const handle=window.__agentsFixture.handle;
      window.__agentsFixture.handle=(cmd,args)=>{
        if(cmd==='refresh_data' && '${mode}'==='link') window.__emit('open-conversation','recent-1');
        const result=handle(cmd,args);
        if(['get_config','get_local_config'].includes(cmd)){
          if('${mode}'==='login') result.firebase_auth_set=false;
          if('${mode}'==='provider') result.api_key_set=false;
        }
        return result;
      };`);
    const app=await openAgentsApp({setup,ready:'none'});
    try {
      if (mode==='link') {
        await app.page.waitForFunction(()=>state.activeConversationId==='recent-1');
        assert.equal(await app.page.locator('#view-chat').isVisible(),true);
      } else {
        assert.equal(await app.page.locator('#view-onboarding').isVisible(),true);
        assert.equal(await app.page.locator(mode==='login'?'#login-form':'#onboarding-form-slot').isVisible(),true);
      }
      assert.equal(await app.page.locator('#view-dashboard').isVisible(),false,`startup ${mode} takes precedence over Dashboard`);
      assert.deepEqual(app.errors,[]);
    } finally {await app.browser.close();}
  }
  console.log('PASS: dashboard periods, filters, honest costs, live lists, navigation, refresh focus, races, errors, startup links and auth/setup.');
})().catch(error=>{console.error(error);process.exit(1);});
