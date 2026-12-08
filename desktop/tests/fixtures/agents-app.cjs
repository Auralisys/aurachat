// Opens the real UI with the Super agents fixture (agents-fixture.js) and a minimal __TAURI__ mock.
// Agent chats are regular conversations with `agent_id` (contracts §4.6); `messages` seeds their history.
const { chromium } = require('playwright');
const { readFileSync } = require('node:fs');
const { resolve } = require('node:path');
const { pathToFileURL } = require('node:url');

const ui = resolve(__dirname, '..', '..', 'ui');
const locales = JSON.parse(readFileSync(resolve(ui, 'locales', 'it.json'), 'utf8'));

async function openAgentsApp({width = 1440, height = 1100, sidebarWidth = null, browserWidth = null, reducedMotion = 'no-preference', messages = {}, projectChats = [], setup = null, align = false, ready = true, now = Date.UTC(2026, 11, 1, 11, 52)} = {}) {
  const browser = await chromium.launch({channel:'msedge', headless:true});
  const context = await browser.newContext({viewport:{width, height}, deviceScaleFactor:1, timezoneId:'UTC', locale:'it-IT', reducedMotion});
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => {if (message.type() === 'error' && !/favicon|ERR_FILE_NOT_FOUND/.test(message.text())) errors.push(message.text());});
  await page.clock.setFixedTime(new Date(now));
  await page.addInitScript({path:resolve(__dirname, 'agents-fixture.js')});
  await page.addInitScript(({locales, messages, projectChats, sidebarWidth, browserWidth, setup, align}) => {
    if (sidebarWidth) localStorage.setItem('aurachat.sidebarWidth', String(sidebarWidth));
    if (browserWidth) localStorage.setItem('aurachat.browserWidth', String(browserWidth));
    const fixture = window.__agentsFixture;
    const listeners = new Map();
    window.__emit = (name, payload) => (listeners.get(name) || []).forEach(callback => callback({event:name, payload}));
    if (align) fixture.alignPrototype();
    if (setup) new Function(setup)();
    const chats = [];
    for (const agent of fixture.agents) {
      chats.push({id:agent.direct_chat_id, title:agent.name, type:'chat', agent_id:agent.id, updated_at:agent.last_used_at, messages:messages[agent.direct_chat_id] || []});
      chats.push({id:agent.training_chat_id, title:`Addestramento · ${agent.name}`, type:'training', agent_id:agent.id, updated_at:agent.last_used_at, messages:messages[agent.training_chat_id] || []});
    }
    chats.push({id:'team-chat', title:'Gestione squadra', type:'team_management', agent_id:null, updated_at:fixture.now, messages:messages['team-chat'] || []});
    chats.push({id:'recent-1', title:'Prezzi annuali', updated_at:fixture.now - 3_600_000, messages:messages['recent-1'] || []});
    const data = {projects:[{id:'p', name:'AuraChat', source_folders:['C:\\fixture'], conversations:[{id:'proj-1', title:'Correggi la struttura Firestore', updated_at:fixture.now - 7_200_000, messages:[]}, ...projectChats]}], conversations:chats};
    window.__agentsData = data;
    const config = {firebase_auth_set:true, api_key_set:true, models:['demo', 'claude-sonnet'], active_model:'demo'};
    window.__TAURI__ = {
      window:{getCurrentWindow:() => ({async listen(name, callback) {
        if (!listeners.has(name)) listeners.set(name, []);
        listeners.get(name).push(callback);
        return () => listeners.set(name, listeners.get(name).filter(item => item !== callback));
      }})},
      core:{invoke:async (cmd, args) => {
        const owned = fixture.handle(cmd, args);
        if (owned !== undefined) return owned;
        if (cmd === 'get_locale') return JSON.stringify(locales);
        if (['get_config', 'get_local_config'].includes(cmd)) return config;
        if (['get_data', 'refresh_data'].includes(cmd)) return data;
        if (cmd === 'project_folder_access') return ['C:\\fixture'];
        if (cmd === 'agent_checks') return window.__agentChecks?.[args.conversation_id] || [];
        return null;
      }},
    };
  }, {locales, messages, projectChats, sidebarWidth, browserWidth, align, setup:setup ? `(${setup})()` : null});
  await page.goto(pathToFileURL(resolve(ui, 'index.html')).href);
  await page.locator('#boot-splash').waitFor({state:'hidden'});
  if (ready === true) await page.locator('#sa-agent-list .sa-agent').first().waitFor();
  else if (ready !== 'none') await page.locator('#sa-agent-list[aria-busy="false"]').waitFor({state:'attached'});
  return {browser, context, page, errors, locales};
}

// Picks a value through the custom dropdown (the native select behind it is hidden).
async function choose(page, selector, value) {
  await page.click(selector);
  const menu = page.locator(`#${await page.getAttribute(selector, 'aria-controls')}`);
  await menu.locator(`[role="option"][data-value="${value}"]`).click();
  await page.waitForFunction(id => document.getElementById(id).getAttribute('aria-expanded') === 'false', selector.slice(1));
}

module.exports = {openAgentsApp, choose, locales};
