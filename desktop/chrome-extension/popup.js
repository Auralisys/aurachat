'use strict';
const $ = (id) => document.getElementById(id);
const t = (key) => chrome.i18n.getMessage(key);

async function show() {
  const { connected, paused } = await chrome.runtime.sendMessage('status');
  const state = paused ? 'paused' : connected ? 'on' : 'off';
  $('status').dataset.state = state;
  $('status').textContent = t(state === 'on' ? 'connected' : state === 'paused' ? 'paused' : 'disconnected');
  $('hint').textContent = t(state === 'on' ? 'connected_hint' : state === 'paused' ? 'paused_hint' : 'disconnected_hint');
  $('resume').hidden = !paused;
}

$('resume').textContent = t('resume');
$('resume').onclick = async () => { await chrome.runtime.sendMessage('resume'); setTimeout(show, 500); };
show();
setTimeout(show, 1500);
