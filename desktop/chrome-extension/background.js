// Connects this browser to the AuraChat desktop app on this computer. AuraChat lists the tabs and drives
// only the tabs its agent names, in the background, through chrome.debugger.
'use strict';

const ADDRESS = 'ws://127.0.0.1:47621/chrome';
const IDLE_DETACH = 30000;
const WEB = /^(https?|file):/;
const attached = new Map();
let socket = null;
let retry = 1000;
let reconnect = null;

const send = (message) => { if (socket && socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message)); };
const connected = () => !!socket && socket.readyState === WebSocket.OPEN;
const paused = async () => (await chrome.storage.session.get('paused')).paused === true;
const brand = () => (navigator.userAgentData?.brands || []).map((item) => item.brand).find((name) => !/Not|Chromium/i.test(name)) || 'Chrome';
const info = (tab) => ({ id: tab.id, window: tab.windowId, title: tab.title || '', url: tab.url || tab.pendingUrl || '', active: !!tab.active, status: tab.status || '' });

async function badge() {
  const stopped = await paused();
  await chrome.action.setBadgeText({ text: stopped ? '||' : connected() ? '' : '!' });
  await chrome.action.setBadgeBackgroundColor({ color: stopped ? '#b45309' : '#b91c1c' });
}

function connect() {
  if (socket && socket.readyState <= WebSocket.OPEN) return;
  clearTimeout(reconnect);
  socket = new WebSocket(ADDRESS);
  socket.onopen = () => {
    retry = 1000;
    send({ type: 'hello', browser: brand(), version: chrome.runtime.getManifest().version });
    badge();
  };
  socket.onmessage = (event) => handle(event.data);
  socket.onclose = () => {
    socket = null;
    badge();
    reconnect = setTimeout(connect, retry);
    retry = Math.min(retry * 2, 30000);
  };
}

async function handle(data) {
  let message;
  try { message = JSON.parse(data); } catch { return; }
  if (message.type === 'update') return update(message.version);
  if (message.id == null) return;
  try { send({ id: message.id, result: await run(message) }); }
  catch (error) { send({ id: message.id, error: String((error && error.message) || error) }); }
}

// AuraChat rewrote this unpacked folder with a newer version: reload from disk, once per version.
async function update(version) {
  if ((await chrome.storage.local.get('updated')).updated === version) return;
  await chrome.storage.local.set({ updated: version });
  chrome.runtime.reload();
}

async function run(message) {
  if (message.op === 'tabs') return (await chrome.tabs.query({})).filter((tab) => WEB.test(tab.url || tab.pendingUrl || '')).map(info);
  if (message.op === 'open') return info(await chrome.tabs.create({ url: message.url, active: false }));
  const tab = await chrome.tabs.get(message.tab);
  switch (message.op) {
    case 'tab': return info(tab);
    case 'navigate': return info(await chrome.tabs.update(tab.id, { url: message.url }));
    case 'back': await chrome.tabs.goBack(tab.id); return info(await chrome.tabs.get(tab.id));
    case 'forward': await chrome.tabs.goForward(tab.id); return info(await chrome.tabs.get(tab.id));
    case 'reload': await chrome.tabs.reload(tab.id); return info(await chrome.tabs.get(tab.id));
    case 'close': await chrome.tabs.remove(tab.id); return { closed: true };
    case 'activate':
      await chrome.tabs.update(tab.id, { active: true });
      await chrome.windows.update(tab.windowId, { focused: true });
      return info(await chrome.tabs.get(tab.id));
    case 'cdp': return debug(tab.id, message.method, message.params || {});
    default: throw new Error('Unknown operation.');
  }
}

// Attached on demand and detached after a pause, so Chrome's debugging bar shows only while AuraChat works.
async function debug(tabId, method, params) {
  if (await paused()) throw new Error('chrome_paused');
  const target = { tabId };
  if (!attached.has(tabId)) {
    try { await chrome.debugger.attach(target, '1.3'); }
    catch (error) { if (!/already attached/i.test(String(error && error.message))) throw error; }
  }
  clearTimeout(attached.get(tabId));
  attached.set(tabId, setTimeout(() => {
    attached.delete(tabId);
    chrome.debugger.detach(target).catch(() => {});
  }, IDLE_DETACH));
  return chrome.debugger.sendCommand(target, method, params);
}

chrome.debugger.onDetach.addListener((source, reason) => {
  clearTimeout(attached.get(source.tabId));
  attached.delete(source.tabId);
  // Cancel on Chrome's debugging bar: the user stopped AuraChat until they resume it from the popup.
  if (reason === 'canceled_by_user') chrome.storage.session.set({ paused: true }).then(badge);
});

chrome.runtime.onMessage.addListener((message, _sender, reply) => {
  if (message === 'status') { paused().then((stopped) => reply({ connected: connected(), paused: stopped })); return true; }
  if (message === 'resume') { chrome.storage.session.set({ paused: false }).then(() => { badge(); connect(); reply({}); }); return true; }
  return false;
});

// Messages every 20 seconds keep the service worker alive while connected; the alarm wakes it to reconnect.
setInterval(() => send({ type: 'ping' }), 20000);
chrome.alarms.create('aurachat', { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(connect);
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
connect();
badge();
