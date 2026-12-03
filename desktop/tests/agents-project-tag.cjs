// `#` project tags in a Super agent's own chat: the picker lists projects, the chip names one in `mentions`
// while the text keeps «#Name», the bubble highlights it. Project chats and the team chat offer no `#`.
const assert = require('node:assert/strict');
const {openAgentsApp} = require('./fixtures/agents-app.cjs');

(async () => {
  const {browser, page, errors, locales} = await openAgentsApp({setup:() => {
    const fx = window.__agentsFixture, base = fx.handle.bind(fx);
    window.__chatCalls = [];
    fx.handle = (cmd, args) => cmd === 'chat' ? (window.__chatCalls.push(structuredClone(args)), new Promise(() => {})) : base(cmd, args);
  }});
  try {
    await page.evaluate(() => state.data.projects.push({id:'q', name:'Centro cinofilo', conversations:[{id:'q-1', title:'Fix', messages:[]}]}));
    const input = page.locator('#composer-input'), chooser = page.locator('#mention-chooser');
    const options = page.locator('#mention-options [role=option]');

    // A project chat already has its project: `#` stays plain text.
    await page.evaluate(() => openConversation('proj-1', false));
    await input.focus();await input.pressSequentially('#cen');
    assert.equal(await chooser.isHidden(), true);
    // So does the team chat.
    await page.evaluate(() => openConversation('team-chat', false));
    await input.focus();await input.fill('');await input.pressSequentially('#cen');
    assert.equal(await chooser.isHidden(), true);

    // In the agent's own chat `#` lists the projects by any word of their name.
    await page.evaluate(() => window.saAgents.ui.openAgentChat('rodrigo', 'direct'));
    await input.focus();await input.fill('');await input.pressSequentially('apri #');
    await options.nth(1).waitFor();
    assert.equal(await page.locator('#mention-title').textContent(), locales['mentions.title_projects']);
    assert.deepEqual(await options.locator('.skill-option__name').allTextContents(), ['AuraChat', 'Centro cinofilo']);
    await input.pressSequentially('cin');
    await page.waitForFunction(() => document.querySelectorAll('#mention-options [role=option]').length === 1);
    await input.press('Enter');
    const chip = page.locator('#composer-input .project-mention');
    await chip.waitFor();assert.equal(await chooser.isHidden(), true);
    assert.deepEqual(await chip.evaluate(node => [node.dataset.projectId, node.getAttribute('aria-label')]), ['q', 'Progetto: Centro cinofilo']);
    assert.equal(await page.evaluate(() => composerText()), 'apri #Centro cinofilo ');
    // An unknown name closes the list; `@` still mentions agents next to a tag.
    await input.pressSequentially('#zzz');
    assert.equal(await chooser.isHidden(), true);
    await input.press('Backspace');await input.press('Backspace');await input.press('Backspace');await input.press('Backspace');
    await input.pressSequentially('con @gre');
    await page.waitForFunction(() => document.querySelectorAll('#mention-options .agent-option').length === 1);
    await input.press('Enter');
    await input.pressSequentially('sul fix');
    assert.deepEqual(await page.evaluate(() => composerMessage()), {content:'apri #Centro cinofilo con @Greta sul fix',
      mentions:[{kind:'agent', agent_id:'greta'}, {kind:'project', project_id:'q'}]});

    // Sending carries both to the backend; the bubble highlights the tag.
    await input.press('Enter');
    await page.waitForFunction(() => window.__chatCalls.length === 1);
    assert.deepEqual((await page.evaluate(() => window.__chatCalls[0])).mentions, [{kind:'agent', agent_id:'greta'}, {kind:'project', project_id:'q'}]);
    const bubble = page.locator('#messages .msg--user').last();
    await bubble.locator('.mnp--project').waitFor();
    assert.deepEqual(await bubble.locator('.mnp').allTextContents(), ['#Centro cinofilo', '@Greta']);
    assert.equal(await bubble.locator('.msg__text').textContent(), 'apri #Centro cinofilo con @Greta sul fix');
    // Editing the message brings the chip back.
    await page.evaluate(() => restoreMessageDraft(state.messages.findLast(m => m.role === 'user')));
    assert.equal(await page.locator('#composer-input .project-mention').getAttribute('data-project-id'), 'q');

    assert.deepEqual(errors, []);
    console.log('agents project tag OK');
  } finally {
    await browser.close();
  }
})().catch(error => {console.error(error);process.exit(1);});
