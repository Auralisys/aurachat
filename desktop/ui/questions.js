const questionRequests = new Map();
const QUESTION_CUSTOM_LIMIT = 16000;

function questionRecord(conversationId) {
  const key = JSON.stringify([state.config.firebase_email, conversationId]);
  if (!questionRequests.has(key)) questionRequests.set(key, new Map());
  return questionRequests.get(key);
}

function pendingQuestions(conversationId) {
  return [...questionRecord(conversationId).values()].filter(item => item.status === 'pending');
}

function retainQuestion(item) {
  const record = questionRecord(item.conversation_id), previous = record.get(item.id);
  if (previous && previous.status !== 'pending' && item.status === 'pending') return;
  record.set(item.id, {...item, draft:previous?.draft || questionDraft(item.questions?.length ? item.questions : [item])});
  if (item.status !== 'pending') cancelQuestionDictation(item.id);
}

// ===== Dictation in custom answers =====
// The pipeline is voice.js's field dictation. A target pins one step of one request: a transcript is
// inserted only while that request is still pending, into the draft even when its card is not on screen.
const questionVoiceMatcher = (id, index) => target => target.requestId === id && (index === undefined || target.index === index);
const questionDictationPhase = id => fieldVoicePhase(questionVoiceMatcher(id));
let questionWaveFrame = null;

function cancelQuestionDictation(id) {
  if (questionDictationPhase(id)) cancelFieldVoice(questionVoiceMatcher(id));
}

// A recording belongs to the card on screen; text that is already being transcribed still lands in the draft.
function dropQuestionRecording(id) {
  if (['preparing', 'recording'].includes(questionDictationPhase(id))) cancelFieldVoice(questionVoiceMatcher(id));
}

function questionCardFor(id) {
  return document.querySelector(`#question-requests [data-request-id="${CSS.escape(id)}"]`);
}

function questionVoiceTarget(item, index) {
  const live = () => questionRecord(item.conversation_id).get(item.id)?.status === 'pending';
  const field = () => {
    const form = questionCardFor(item.id);
    return form && Number(form.dataset.index) === index ? form.querySelector('textarea[name="custom"]') : null;
  };
  return fieldDictationTarget({
    requestId:item.id, index, valid:live,
    status(message) {
      const form = live() && questionCardFor(item.id), error = form && Number(form.dataset.index) === index && form.querySelector('.question-error');
      if (error) {error.textContent = message;error.hidden = !message;}
    }
  }, field, () => item.draft.answers[index].custom,
  text => {item.draft.answers[index].action = 'answer';item.draft.answers[index].custom = text;item.draft.preset.delete(index);},
  QUESTION_CUSTOM_LIMIT, 'questions.dictation_limit');
}

function paintQuestionWave() {
  const canvas = $('#question-requests .annotator__voice.is-recording canvas');
  if (!canvas) {questionWaveFrame = null;return;}
  paintWave(canvas);
  questionWaveFrame = requestAnimationFrame(paintQuestionWave);
}

// Mirrors the shared dictation state onto the cards on screen; called by voiceUi() on every change.
function syncQuestionVoice() {
  const tray = $('#question-requests');
  if (!tray) return;
  const active = document.activeElement, blocker = fieldVoiceBlocker();
  const busy = blocker === 'loading' ? t('voice.loading_model') : t('questions.dictate_busy');
  let recording = false;
  for (const form of tray.querySelectorAll('.question-card')) {
    const mic = form.querySelector('.question-custom__mic'), strip = form.querySelector('.annotator__voice');
    const phase = fieldVoicePhase(questionVoiceMatcher(form.dataset.requestId, Number(form.dataset.index)));
    const was = form._voicePhase || null, ownsFocus = !!active && (mic.contains(active) || strip.contains(active));
    mic.hidden = !!phase;mic.disabled = !!blocker;
    mic.setAttribute('aria-label', blocker ? `${t('questions.dictate')}. ${busy}` : t('questions.dictate'));mic.title = blocker ? busy : t('questions.dictate');
    strip.hidden = !phase;
    strip.classList.toggle('is-recording', phase === 'recording');strip.classList.toggle('is-busy', !!phase && phase !== 'recording');
    const status = strip.querySelector('.annotator__voice-status');
    status.textContent = {preparing:voice.field?.message || t('voice.preparing'), recording:t('voice.recording'), transcribing:t('voice.transcribing'), queued:t('voice.queued')}[phase] || '';
    status.classList.toggle('sr-only', phase === 'recording');
    strip.querySelector('canvas').hidden = phase !== 'recording';
    strip.querySelector('.annotator__voice-stop').hidden = phase !== 'recording';
    // The control that had focus may have just been hidden: hand focus to what comes next.
    if (ownsFocus && phase !== was) {
      const next = phase === 'recording' ? strip.querySelector('.annotator__voice-stop')
        : phase === 'preparing' || (phase && was !== 'recording') ? strip.querySelector('.annotator__voice-cancel') : form.querySelector('textarea[name="custom"]');
      next.focus();
    }
    form._voicePhase = phase;form._updateSubmit?.();
    recording ||= phase === 'recording';
  }
  if (recording && !questionWaveFrame) paintQuestionWave();
  if (!recording) {cancelAnimationFrame(questionWaveFrame);questionWaveFrame = null;}
}

async function refreshQuestions(conversationId) {
  if (remoteTarget(conversationId)) return;
  const owner = state.config.firebase_email;
  try {
    const items = await invoke('list_questions', {conversation_id:conversationId});
    if (owner !== state.config.firebase_email || !Array.isArray(items)) return;
    for (const item of items) retainQuestion(item);
    if (state.activeConversationId === conversationId) renderQuestions();
  } catch (error) {
    if (owner === state.config.firebase_email && state.activeConversationId === conversationId) composerStatus(localizeError(error));
  }
}

// v3:grill — the card follows the approved grill design (super-agent-anteprima.html, screens 05/06): one request at
// a time with a «1 di 2» selector, titled steps, recommended answer and its reason. Behaviour and payloads are unchanged.
const questionShown = new Map();

function questionText(key, values = {}) {
  return Object.entries(values).reduce((text, [name, value]) => text.replaceAll(`{${name}}`, String(value)), t(key));
}

function questionCount(key, count) { return questionText(`${key}_${count === 1 ? 'one' : 'many'}`, {count}); }

function questionFilled(answer) { return answer.action !== 'skip' && (answer.selected.length > 0 || !!answer.custom.trim()); }

function questionElement(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

function questionIconButton(glyph, label, className = '') {
  const button = questionElement('button', `icon-btn ${className}`.trim());button.type = 'button';
  button.setAttribute('aria-label', label);button.title = label;button.append(grillIcon(glyph));
  return button;
}

function questionSummary(questions, draft, index, step, batch) {
  if (!step) return '';
  if (!batch) return `${questionCount('grill.questions', step.total)} · ${questionCount('grill.answers', step.current - 1)}`;
  const given = draft.answers.filter((answer, i) => i !== index && !draft.preset.has(i) && questionFilled(answer)).length;
  return `${questionCount('grill.questions', questions.length)} · ${questionCount('grill.answers', given)}`;
}

function questionStepLabel(question, number, round) {
  const title = question?.title?.trim() || '';
  if (round) return title ? `Q${number} · ${title}` : `Q${number}`;
  return title || questionText('grill.step_fallback', {n:number});
}

function questionSteps(questions, answers, index, step, round, batch) {
  const total = step.total, current = step.current - 1;
  const steps = questionElement('div', 'steps');steps.style.setProperty('--n', total);
  steps.setAttribute('role', 'progressbar');steps.setAttribute('aria-label', t('grill.progress'));
  steps.setAttribute('aria-valuemin', '1');steps.setAttribute('aria-valuemax', String(total));steps.setAttribute('aria-valuenow', String(current + 1));
  steps.setAttribute('aria-valuetext', questionText(round ? 'grill.round_of' : 'grill.question_of', {current:current + 1, total}));
  for (let i = 0; i < total; i++) {
    // Dependent steps arrive one at a time, so only the current one has a title to show.
    const question = batch ? questions[i] : i === current ? questions[0] : null;
    const segment = questionElement('span', '', questionStepLabel(question, i + 1, round));
    if (i < current) segment.className = batch && answers[i]?.action === 'skip' ? 'skip' : 'done';
    if (i === current) segment.className = 'now';
    steps.append(segment);
  }
  return steps;
}

function questionHint(question, id) {
  const count = Math.min((question.choices || []).length, 9);
  if (!count) return null;
  const hint = questionElement('p', 'hint question-hint');hint.id = id;
  const key = number => questionElement('kbd', '', String(number));
  hint.append(`${t(question.multi_select ? 'grill.hint_multi' : 'grill.hint_single')} · `, key(1));
  if (count > 1) hint.append('–', key(count));
  hint.append(` ${t(question.multi_select ? 'grill.keys_tick' : 'grill.keys_pick')}`);
  return hint;
}

function questionWhy(text, source, item) {
  const box = questionElement('div', 'why');
  const body = questionElement('span', 'why__body'), clamp = questionElement('span', 'why__text');
  clamp.append(questionElement('b', '', t('grill.why')), ` ${text}`);
  const link = source ? whySourceLink(source, item) : null;
  if (link) clamp.append(' ', link);
  const more = questionElement('button', 'why__more', t('grill.more'));more.type = 'button';more.hidden = true;more.setAttribute('aria-expanded', 'false');
  more.onclick = () => {
    const open = box.classList.toggle('is-open');
    more.textContent = t(open ? 'grill.less' : 'grill.more');more.setAttribute('aria-expanded', String(open));
    if (link) link.tabIndex = 0;
  };
  body.append(clamp, more);box.append(grillIcon('sparkle'), body);
  // Long reasons are clamped to three lines; the toggle appears only when something is actually cut.
  // The source link closes the text, so a cut text also hides it from the tab order until expanded.
  new ResizeObserver(() => {
    if (box.classList.contains('is-open')) return;
    more.hidden = clamp.scrollHeight <= clamp.clientHeight + 1;
    if (link) link.tabIndex = more.hidden ? 0 : -1;
  }).observe(clamp);
  return box;
}

// «Vai al messaggio» / «Apri tokens.css» under the reason (why_ref): a saved message of a chat, or a project file.
function whySourceLink(source, item) {
  const path = typeof source.path === 'string' ? source.path.trim() : '';
  if (!path && !Number.isInteger(source.message_index)) return null;
  const name = path.split(/[\\/]/).filter(Boolean).pop() || path;
  const link = questionElement('a', 'why__link', path ? questionText('grill.why_open', {name}) : t('grill.why_goto'));link.href = '#';
  if (path) link.title = path;
  link.onclick = event => {event.preventDefault();openWhySource(source, item);};
  return link;
}

async function openWhySource(source, item) {
  const path = typeof source.path === 'string' ? source.path.trim() : '';
  if (path) {
    const projectId = findConversation(item.conversation_id)?.project?.id || mentionProjectId();
    const root = state.data.projects.find(project => project.id === projectId)?.source_folders?.[0];
    const absolute = /^(?:file:|[a-z]:[\\/]|[\\/])/i.test(path) || !root ? path : `${root.replace(/[\\/]+$/, '')}${root.includes('\\') ? '\\' : '/'}${path}`;
    return openProjectFile(absolute, projectId);
  }
  const chat = source.conversation_id || item.conversation_id;
  if (!findConversation(chat)) {showError(t('grill.why_missing'));return;}
  if (chat !== state.activeConversationId || state.loadingConversation) await openConversation(chat);
  if (state.activeConversationId !== chat) return;
  const box = $('#messages'), message = box.querySelector(`:scope > [data-message-index="${source.message_index}"]`);
  if (!message || source.message_index >= state.messages.length) {showError(t('grill.why_missing'));return;}
  const top = Math.max(0, Math.min(box.scrollTop + message.getBoundingClientRect().top - box.getBoundingClientRect().top - 24, box.scrollHeight - box.clientHeight));
  // Leaving the live edge must not be undone by the next streamed chunk (as the rail does).
  chatScroll.follower?.pause();
  box.scrollTo({top, behavior:matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth'});
  message.classList.remove('is-cited');void message.offsetWidth;message.classList.add('is-cited');
  setTimeout(() => message.classList.remove('is-cited'), 1600);
}

// The recommended answer among the choices: several « | »-separated values for a multi-select question.
function recommendedChoices(question) {
  const value = question.recommended?.trim(), choices = question.choices || [];
  if (!value) return [];
  return question.multi_select ? value.split(' | ').map(part => part.trim()).filter(part => choices.includes(part)) : choices.includes(value) ? [value] : [];
}

// Plan §8.3: every question starts with its recommended choice already selected. `preset` keeps the steps whose
// selection is still that untouched default, so the header does not count them as answers.
function questionDraft(questions) {
  const answers = questions.map(question => ({action:'answer', selected:recommendedChoices(question), custom:''}));
  return {index:0, answers, preset:new Set(answers.flatMap((answer, i) => answer.selected.length ? [i] : []))};
}

// Fills every draft with the recommended answers; nothing is sent until the user submits.
function acceptRecommended(questions, draft) {
  questions.forEach((question, i) => {
    const value = question.recommended?.trim();
    if (!value) return;
    const picked = recommendedChoices(question);
    Object.assign(draft.answers[i], {action:'answer', selected:picked, custom:picked.length ? draft.answers[i].custom : value});
  });
  draft.preset.clear();
}

function questionRequestNav(item) {
  const items = pendingQuestions(item.conversation_id);
  if (items.length < 2) return null;
  const position = Math.max(0, items.findIndex(other => other.id === item.id));
  const nav = questionElement('span', 'req');
  const show = offset => {
    const next = items[(position + offset + items.length) % items.length];
    questionShown.set(questionRecordKey(item.conversation_id), next.id);renderQuestions();
    $('#question-requests legend')?.focus({preventScroll:true});
  };
  const previous = questionIconButton('left', t('grill.request_prev')), next = questionIconButton('right', t('grill.request_next'));
  previous.onclick = () => show(-1);next.onclick = () => show(1);
  nav.append(previous, questionText('grill.request_of', {current:position + 1, total:items.length}), next);
  return nav;
}

function questionRecordKey(conversationId) { return JSON.stringify([state.config.firebase_email, conversationId]); }

function questionCard(item) {
  const form = document.createElement('form');form.className = 'approval-card question-card grill grill-ui';form.dataset.requestId = item.id;
  const batch = Array.isArray(item.questions) && item.questions.length > 0;
  const questions = batch ? item.questions : [item];
  const index = item.draft.index, question = questions[index], draft = item.draft.answers[index];
  const round = Number.isInteger(item.round) && item.round > 0 ? item.round : null;
  const step = batch ? (questions.length > 1 ? {current:index + 1, total:questions.length} : null) : item.step;
  form.dataset.index = index;form.classList.toggle('is-round', !!round);
  const header = questionElement('div', 'grill__head');
  const title = questionElement('span', 't', round ? questionText('grill.round', {n:round}) : t(step ? 'grill.questions_title' : 'questions.title'));
  const summary = questionElement('span', 's', questionSummary(questions, item.draft, index, step, batch));
  header.append(title, summary);
  if (questions.some(q => q.recommended?.trim())) {
    const accept = questionElement('button', 'btn ghost grill-accept');accept.type = 'button';
    accept.append(grillIcon('checks'), questionElement('span', '', t('grill.accept_all')));accept.title = t('grill.accept_all');
    accept.onclick = () => {acceptRecommended(questions, item.draft);replaceCard();};
    header.append(accept);
  }
  const nav = questionRequestNav(item);
  if (nav) header.append(nav);
  const close = questionIconButton('x', t('questions.close'));
  header.append(close);form.append(header);
  if (step) form.append(questionSteps(questions, item.draft.answers, index, step, round, batch));
  const fieldset = document.createElement('fieldset');
  const legend = questionElement('legend', 'q');legend.tabIndex = -1;
  if (step) legend.append(questionElement('small', 'question-step', questionText(round ? 'grill.round_of' : 'grill.question_of', step)));
  legend.append(question.question);
  fieldset.append(legend);
  const hint = questionHint(question, `${item.id}-hint`);
  if (hint) {fieldset.setAttribute('aria-describedby', hint.id);fieldset.append(hint);}
  const recommended = question.multi_select ? (question.recommended || '').split(' | ').map(part => part.trim()) : [question.recommended?.trim()];
  const options = questionElement('div', 'opts');
  for (const [choiceIndex, choice] of (question.choices || []).entries()) {
    const label = questionElement('label', 'opt question-choice');
    const input = document.createElement('input');input.type = question.multi_select ? 'checkbox' : 'radio';input.name = 'choice';input.value = choice;
    input.setAttribute('aria-label', choice);input.checked = draft.selected.includes(choice);
    const mark = question.multi_select ? questionElement('span', 'check') : questionElement('span', 'radio');
    if (question.multi_select) mark.append(grillIcon('check'));
    mark.setAttribute('aria-hidden', 'true');
    label.append(input, mark, questionElement('span', 'grow', choice));
    if (recommended.includes(choice)) {
      const pill = questionElement('span', 'pill acc', t('grill.recommended'));pill.setAttribute('aria-hidden', 'true');
      input.setAttribute('aria-description', t('grill.recommended'));label.append(pill);
    }
    if (choiceIndex < 9) {const key = questionElement('kbd', '', String(choiceIndex + 1));key.setAttribute('aria-hidden', 'true');label.append(key);}
    label.classList.toggle('is-on', input.checked);
    options.append(label);
  }
  if (options.childElementCount) fieldset.append(options);
  if (question.why?.trim()) fieldset.append(questionWhy(question.why.trim(), question.why_ref, item));
  const customBox = questionElement('div', 'free question-custom');
  const custom = document.createElement('textarea');custom.id = `${item.id}-custom-${index}`;custom.name = 'custom';custom.rows = 1;custom.maxLength = QUESTION_CUSTOM_LIMIT;
  custom.setAttribute('aria-label', t('questions.custom'));custom.placeholder = t('grill.placeholder');custom.value = draft.custom;
  const mic = questionIconButton('mic', t('questions.dictate'), 'question-custom__mic');
  mic.onclick = () => startFieldVoice(questionVoiceTarget(item, index));
  customBox.append(custom, mic);
  const strip = fieldVoiceStrip(() => cancelFieldVoice(questionVoiceMatcher(item.id, index)));strip.classList.add('rec');
  fieldset.append(customBox, strip);
  const error = questionElement('p', 'question-error qerr');error.setAttribute('role', 'alert');error.hidden = true;
  const actions = questionElement('div', 'grill__foot approval-card__actions');
  const skip = questionElement('button', 'btn ghost approval-deny', t('questions.skip'));skip.type = 'button';
  const discuss = questionElement('button', 'btn ghost question-discuss', t('questions.discuss'));discuss.type = 'button';
  const back = questionElement('button', 'btn secondary grill-back');back.type = 'button';back.hidden = index === 0;
  back.setAttribute('aria-label', t('questions.back'));back.title = t('questions.back');
  back.append(grillIcon('left'), questionElement('span', '', t('questions.back')));
  const submit = questionElement('button', 'btn primary approval-allow', t(index < questions.length - 1 ? 'questions.next' : batch && questions.length > 1 ? 'grill.submit_all' : 'questions.submit'));
  submit.type = 'submit';
  // Answering would drop a transcript that is still on its way: it has to finish or be cancelled first.
  const updateSubmit = () => {submit.disabled = (!draft.selected.length && !draft.custom.trim()) || !!questionDictationPhase(item.id);};
  form._updateSubmit = updateSubmit;
  const syncChoices = () => {
    for (const label of options.children) label.classList.toggle('is-on', label.querySelector('input').checked);
  };
  fieldset.oninput = () => {
    item.draft.preset.delete(index);
    draft.action = 'answer';
    draft.selected = [...fieldset.querySelectorAll('input:checked')].map(input => input.value);
    draft.custom = custom.value;
    syncChoices();updateSubmit();
  };
  updateSubmit();
  function replaceCard() {
    form.replaceWith(questionCard(item));syncQuestionVoice();$('#question-requests legend')?.focus({preventScroll:true});
    chatScroll.sync();
  }
  back.onclick = () => {dropQuestionRecording(item.id);item.draft.index--;replaceCard();};
  const respond = async action => {
    const selected = action === 'answer' ? [...fieldset.querySelectorAll('input:checked')].map(input => input.value) : [];
    if (action === 'answer' && questionDictationPhase(item.id)) {
      error.textContent = t('questions.dictation_wait');error.hidden = false;return;
    }
    if (action === 'answer' && !selected.length && !custom.value.trim()) {
      error.textContent = t('questions.required');error.hidden = false;return;
    }
    // Whatever is still being dictated would land in an answer that no longer exists or was just discarded.
    if (action !== 'answer') cancelFieldVoice(questionVoiceMatcher(item.id, action === 'skip' ? index : undefined));
    if (action!=='cancel') {
      Object.assign(draft,{action,selected,custom:action==='skip'?'':custom.value});item.draft.preset.delete(index);
      if (batch && index<questions.length-1 && action!=='discuss') {
        item.draft.index++;replaceCard();return;
      }
    }
    const answer = batch ? {
      action:action==='discuss'?'discuss':action==='cancel'?'cancel':'answer',
      answers:item.draft.answers.slice(0,action==='cancel'?index:index+1).map(answer => ({...answer})),
    } : {action,selected,custom:action==='skip'||action==='cancel'?'':custom.value};
    error.hidden = true;fieldset.disabled = true;form.querySelectorAll('button').forEach(button=>button.disabled=true);
    try {
      await conversationCommand('answer_question', {conversation_id:item.conversation_id,id:item.id,answer});
      retainQuestion({...item,status:'answered'});renderQuestions();renderSidebar();
    } catch (failure) {
      error.textContent = localizeError(failure);error.hidden = false;
      fieldset.disabled = false;form.querySelectorAll('button').forEach(button=>button.disabled=false);
      syncQuestionVoice();
    }
  };
  form.onsubmit = event => {event.preventDefault();respond('answer');};
  form.onkeydown = event => {
    if (event.key === 'Escape' && ['preparing', 'recording'].includes(form._voicePhase)) {
      event.preventDefault();event.stopPropagation();cancelFieldVoice(questionVoiceMatcher(item.id, index));return;
    }
    // 1–9 pick or tick the numbered options, except while typing a note.
    if (event.ctrlKey || event.metaKey || event.altKey || event.isComposing || event.target.closest('textarea')) return;
    const choice = /^[1-9]$/.test(event.key) && fieldset.querySelectorAll('input[name="choice"]')[Number(event.key) - 1];
    if (!choice || fieldset.disabled) return;
    event.preventDefault();
    choice.checked = choice.type === 'checkbox' ? !choice.checked : true;choice.focus();
    fieldset.dispatchEvent(new Event('input', {bubbles:true}));
  };
  discuss.onclick = () => respond('discuss');
  skip.onclick = () => respond('skip');close.onclick = () => respond('cancel');
  const content = questionElement('div', 'question-content');content.append(fieldset);
  actions.append(skip, discuss, questionElement('span', 'grow'), back, submit);form.append(content, error, actions);
  return form;
}

function renderQuestions() {
  let tray = $('#question-requests');
  if (!tray) {
    tray = document.createElement('section');tray.id = 'question-requests';tray.setAttribute('aria-label', t('questions.waiting'));tray.setAttribute('aria-live','polite');$('.composer').prepend(tray);
  }
  const items = pendingQuestions(state.activeConversationId), key = questionRecordKey(state.activeConversationId);
  // One request is on screen at a time; the «1 di 2» selector moves between the pending ones.
  const shown = items.find(item => item.id === questionShown.get(key)) || items[0];
  if (shown) questionShown.set(key, shown.id);else questionShown.delete(key);
  const focused = tray.contains(document.activeElement);
  for (const card of [...tray.children]) {
    if (card.dataset.requestId === shown?.id) continue;
    dropQuestionRecording(card.dataset.requestId);card.remove();
  }
  const current = tray.querySelector('.question-card');
  if (shown && !current) tray.append(questionCard(shown));
  else if (current) {
    // A request arriving or leaving only changes the selector: the card being typed in stays put.
    const nav = questionRequestNav(shown), old = current.querySelector('.grill__head .req');
    if (old && nav) old.replaceWith(nav);
    else if (old) old.remove();
    else if (nav) current.querySelector('.grill__head > .icon-btn:last-child').before(nav);
  }
  tray.hidden = !items.length;
  syncQuestionVoice();
  chatScroll.sync();
  if (focused && !tray.contains(document.activeElement)) $('#composer-input').focus({preventScroll:true});
}

async function setupQuestions() {
  await appWindow.listen('question-activity', ({payload:item}) => {
    if (!item?.conversation_id || typeof item.id !== 'string' || !['pending','answered','cancelled'].includes(item.status)) return;
    retainQuestion(item);renderQuestions();renderSidebar();
  });
  if (state.activeConversationId) await refreshQuestions(state.activeConversationId);
}
