// Dictation anywhere (global shortcut handled natively) and the prompt shown when closing the window
// while work is still running. The native side owns recording and pasting; this page only edits
// preferences, shows the history and answers the close prompt.
const DICTATION_SHORTCUT_LABELS = {'ctrl+space':'Ctrl + Spazio','ctrl+shift+space':'Ctrl + Maiusc + Spazio','ctrl+alt+space':'Ctrl + Alt + Spazio','f9':'F9'};
const dictation = {view:null, saving:false};

function dictationShortcutLabel(code) {
  const label = DICTATION_SHORTCUT_LABELS[code] || code;
  return lang === 'it' ? label : label.replace('Maiusc', 'Shift').replace('Spazio', 'Space');
}

function dictationLanguageName(code) {
  try {return new Intl.DisplayNames([lang], {type:'language'}).of(code) || code;} catch {return code;}
}

function dictationErrorText(error) {
  const code = String(error || '');
  const known = ['dictation_shortcut_taken','dictation_shortcut','speech_language','speech_busy','speech_model_unknown','dictation_unsupported'];
  const found = known.find(key => code.includes(key));
  return found ? t(`dictation.error_${found}`) : t('dictation.error_generic');
}

function fillSelect(select, values, label) {
  if (select.options.length === values.length && [...select.options].every((option, i) => option.value === values[i])) return;
  select.replaceChildren(...values.map(value => {const option = document.createElement('option');option.value = value;option.textContent = label(value);return option;}));
}

function renderDictationPrefs(view) {
  if (!view?.prefs) {$('#dictation-card').hidden = true;return;}
  dictation.view = view;
  const prefs = view.prefs;
  $('#dictation-card').hidden = !view.supported;
  fillSelect($('#dictation-shortcut'), view.shortcuts, dictationShortcutLabel);
  fillSelect($('#dictation-language'), view.languages, dictationLanguageName);
  $('#dictation-enabled').checked = prefs.enabled;
  $('#dictation-shortcut').value = prefs.shortcut;
  $('#dictation-language').value = prefs.language;
  $('#dictation-auto-paste').checked = prefs.auto_paste;
  $('#dictation-keep-clipboard').checked = prefs.keep_clipboard;
  $('#dictation-save-history').checked = prefs.save_history;
  fillSelect($('#dictation-history-limit'), (view.history_limits || [10, 25, 50, 100]).map(String), limit => t('dictation.history_limit_option').replace('{count}', limit));
  $('#dictation-history-limit').value = String(prefs.history_limit ?? 10);
  $('#dictation-history-limit').disabled = !prefs.save_history;
  $('#dictation-sounds').checked = prefs.sounds !== false;
  $('#dictation-sound-volume').value = prefs.sound_volume ?? 35;
  $('#dictation-sound-volume').disabled = prefs.sounds === false;
  $('#dictation-pause-media').checked = prefs.pause_media !== false;
  for (const id of ['#dictation-shortcut','#dictation-language','#dictation-auto-paste','#dictation-keep-clipboard']) $(id).disabled = !prefs.enabled;
  $('#dictation-keep-clipboard').disabled = !prefs.enabled || !prefs.auto_paste;
  $('#dictation-detail').textContent = t('dictation.detail').replace('{shortcut}', dictationShortcutLabel(prefs.shortcut));
  $('#dictation-error').textContent = prefs.enabled && view.hotkey_error ? dictationErrorText(view.hotkey_error) : '';
  $('#minimize-confirm').checked = prefs.confirm_minimize;
  $('#minimize-confirm').disabled = !prefs.close_to_tray;
  $('#close-to-tray').checked = prefs.close_to_tray;
  fillSelect($('#autostart-mode'), view.autostart_modes || ['off','minimized','open'], mode => t(`autostart.mode_${mode}`));
  $('#autostart-mode').value = prefs.autostart;
  $('#autostart-note').textContent = t(`autostart.note_${prefs.autostart}`);
  $('#minimize-confirm-note').textContent = !prefs.close_to_tray ? t('minimize.quit_on_close') : prefs.confirm_minimize ? t('minimize.confirm_note')
    : t(prefs.minimize_action === 'interrupt' ? 'minimize.remembered_interrupt' : 'minimize.remembered_wait');
}

async function saveDictationPrefs(changes) {
  if (!dictation.view || dictation.saving) return;
  dictation.saving = true;
  $('#dictation-error').textContent = '';
  try {renderDictationPrefs(await invoke('set_dictation_prefs', {prefs:{...dictation.view.prefs, ...changes}}));}
  catch (error) {$('#dictation-error').textContent = dictationErrorText(error);renderDictationPrefs(dictation.view);}
  finally {dictation.saving = false;}
}

function dictationTime(ms) {
  const date = new Date(ms), today = new Date();
  const time = date.toLocaleTimeString(lang, {hour:'2-digit', minute:'2-digit'});
  return date.toDateString() === today.toDateString() ? time : `${date.toLocaleDateString(lang, {day:'numeric', month:'short'})} ${time}`;
}

function renderDictationHistory(entries) {
  if (!Array.isArray(entries)) entries = [];
  const list = $('#dictation-history');
  $('#dictation-history-empty').hidden = entries.length > 0;
  $('#dictation-clear').hidden = !entries.length;
  list.replaceChildren(...entries.map(entry => {
    const item = document.createElement('li');
    const text = document.createElement('p');text.textContent = entry.text;
    const meta = document.createElement('span');meta.className = 'dictation-history-meta';
    const outcome = entry.outcome ? t(`dictation.outcome_${entry.outcome}`) : '';
    meta.textContent = [dictationTime(entry.created_at), entry.app.replace(/\.exe$/i, ''), entry.duration_ms ? `${Math.max(1, Math.round(entry.duration_ms / 1000))} s` : '', outcome].filter(Boolean).join(' · ');
    const actions = document.createElement('div');actions.className = 'dictation-history-actions';
    const copy = document.createElement('button');copy.type = 'button';copy.textContent = t('dictation.copy');
    copy.onclick = async () => {
      try {await invoke('copy_dictation_text', {text:entry.text});copy.textContent = t('dictation.copied');setTimeout(() => {copy.textContent = t('dictation.copy');}, 1500);}
      catch (error) {$('#dictation-error').textContent = dictationErrorText(error);}
    };
    const remove = document.createElement('button');remove.type = 'button';remove.textContent = t('dictation.delete');
    remove.onclick = async () => {
      try {renderDictationHistory(await invoke('delete_dictation_entry', {id:entry.id}));}
      catch (error) {$('#dictation-error').textContent = dictationErrorText(error);}
    };
    actions.append(copy, remove);
    item.append(text, meta, actions);
    return item;
  }));
}

async function refreshDictation() {
  try {renderDictationPrefs(await invoke('dictation_prefs'));renderDictationHistory(await invoke('dictation_history'));}
  catch (error) {console.warn('Dictation settings unavailable:', error);$('#dictation-card').hidden = true;}
}

function speechModelLabel(model) {
  const size = model.size >= 1e9 ? `${(model.size / 1e9).toFixed(1)} GB` : `${Math.round(model.size / 1e6)} MB`;
  return `${t(`dictation.model_${model.id.replace(/[-.]/g, '_')}`)} · ${size}${model.ready ? ` · ${t('dictation.model_installed')}` : ''}`;
}

async function refreshSpeechModels() {
  let models;
  try {models = await invoke('speech_models');} catch (error) {console.warn('Speech models unavailable:', error);return;}
  if (!Array.isArray(models)) return;
  const select = $('#speech-model-select');
  select.replaceChildren(...models.map(model => {const option = document.createElement('option');option.value = model.id;option.textContent = speechModelLabel(model);return option;}));
  const selected = models.find(model => model.selected);
  if (selected) {select.value = selected.id;$('#voice-model-detail').textContent = t(`dictation.detail_${selected.id.replace(/[-.]/g, '_')}`);}
}

async function selectSpeechModel(id) {
  const select = $('#speech-model-select');
  if (voice.downloading || voice.transcribing || voice.recording) {$('#voice-error').textContent = t('dictation.model_locked');await refreshSpeechModels();return;}
  select.disabled = true;$('#voice-error').textContent = '';
  try {
    voice.loaded = false;
    renderSpeechModel(await invoke('select_speech_model', {id}));
    await refreshSpeechModels();
    warmSpeechModel().catch(() => {});
  } catch (error) {$('#voice-error').textContent = dictationErrorText(error);await refreshSpeechModels();}
  finally {select.disabled = false;}
}

function activityLabel(activity) {
  switch (activity.kind) {
    case 'chat': return t('minimize.activity_chat').replace('{name}', activity.label);
    case 'shell': return t('minimize.activity_shell').replace('{name}', activity.label);
    case 'download': return t(activity.label === 'tts' ? 'minimize.activity_tts' : 'minimize.activity_speech');
    case 'sync': return t('minimize.activity_sync').replace('{count}', activity.label);
    case 'agents': return t('minimize.activity_agents').replace('{count}', activity.label);
    default: return activity.label;
  }
}

function showMinimizePrompt({prompt, activities} = {}) {
  if (!Array.isArray(activities)) return;
  invoke('minimize_prompt_seen', {prompt}).catch(() => {});
  const dialog = $('#minimize-confirm-dialog');
  if (dialog.open) dialog.close('cancel');
  $('#minimize-activities').replaceChildren(...activities.map(activity => {
    const item = document.createElement('li');
    item.className = activity.blocking ? '' : 'minimize-activity--paused';
    item.textContent = activityLabel(activity);
    if (!activity.blocking) {const note = document.createElement('span');note.textContent = t('minimize.paused');item.append(note);}
    return item;
  }));
  const blocking = activities.some(activity => activity.blocking);
  dialog.querySelector('button[value="interrupt"]').hidden = !blocking;
  dialog.querySelector('button[value="wait"]').textContent = t(blocking ? 'minimize.wait' : 'minimize.continue');
  $('#minimize-remember').checked = false;
  dialog.returnValue = 'cancel';
  dialog.addEventListener('close', () => {
    const choice = ['interrupt','wait'].includes(dialog.returnValue) ? dialog.returnValue : 'cancel';
    const remember = choice !== 'cancel' && $('#minimize-remember').checked;
    invoke('minimize_choice', {choice, remember}).then(() => {if (remember) refreshDictation();})
      .catch(error => console.error('Minimize choice failed:', error));
  }, {once:true});
  appWindow.unminimize().catch(() => {});
  dialog.showModal();
}

function setupDictation() {
  $('#dictation-enabled').onchange = event => saveDictationPrefs({enabled:event.target.checked});
  $('#dictation-shortcut').onchange = event => saveDictationPrefs({shortcut:event.target.value});
  $('#dictation-language').onchange = event => saveDictationPrefs({language:event.target.value});
  $('#dictation-auto-paste').onchange = event => saveDictationPrefs({auto_paste:event.target.checked});
  $('#dictation-keep-clipboard').onchange = event => saveDictationPrefs({keep_clipboard:event.target.checked});
  $('#dictation-save-history').onchange = event => saveDictationPrefs({save_history:event.target.checked});
  $('#dictation-sounds').onchange = event => saveDictationPrefs({sounds:event.target.checked});
  $('#dictation-sound-volume').onchange = async event => {
    const volume = Number(event.target.value);
    await saveDictationPrefs({sound_volume:volume});
    invoke('preview_dictation_sound', {volume}).catch(() => {});
  };
  $('#dictation-pause-media').onchange = event => saveDictationPrefs({pause_media:event.target.checked});
  $('#dictation-history-limit').onchange = event => saveDictationPrefs({history_limit:Number(event.target.value)});
  $('#minimize-confirm').onchange = event => saveDictationPrefs({confirm_minimize:event.target.checked});
  $('#close-to-tray').onchange = event => saveDictationPrefs({close_to_tray:event.target.checked});
  $('#autostart-mode').onchange = async event => {
    $('#autostart-error').textContent = '';
    await saveDictationPrefs({autostart:event.target.value});
    if (dictation.view?.prefs.autostart !== event.target.value) $('#autostart-error').textContent = t('autostart.error');
  };
  $('#dictation-clear').onclick = async () => {
    try {await invoke('clear_dictation_history');renderDictationHistory([]);}
    catch (error) {$('#dictation-error').textContent = dictationErrorText(error);}
  };
  $('#speech-model-select').onchange = event => selectSpeechModel(event.target.value);
  appWindow.listen('dictation-history', () => refreshDictation()).catch(error => console.warn('Dictation history listener failed:', error));
  appWindow.listen('minimize-request', ({payload}) => showMinimizePrompt(payload)).catch(error => console.error('Minimize prompt listener failed:', error));
  refreshDictation();
  refreshSpeechModels();
}
