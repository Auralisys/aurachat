// The site owns hit testing; the main webview owns the editor, voice, toolbar and composer.
const annotateEl = name => $(`#browser-annotate-${name}`);
const annotateMoves = {ArrowUp:'up',ArrowDown:'down',ArrowLeft:'prev',ArrowRight:'next'};
let browserAnnotate=null, annotateStrip=null;

function annotateCurrent(s) {
  return s && s===browserAnnotate && browserPage.open && activePanelTab()===s.tab && !s.tab.closing && !s.tab.oauth
    && !s.tab.loading && s.tab.url===s.url && s.chat===state.activeConversationId && s.project===state.pendingProjectId
    && s.owner===browserPage.owner && !$('#view-chat').hidden;
}

function picker(s, action, arg=null) {
  return queueBrowser(()=>action==='stop' || annotateCurrent(s)
    ? invoke('browser_picker',{tab_id:s.tab.id,session:s.session,action,arg}) : null);
}

function pickerFail(s,error) {
  if (!annotateCurrent(s)) return;
  closeBrowserAnnotate();browserError(error,s.tab);
}

function annotateHoles(bounds) {
  return ['tools','pill','tip'].map(annotateEl).filter(el=>el.offsetWidth && !el.hidden).map(el=>{
    const r=el.getBoundingClientRect();
    return [r.left-bounds.x,r.top-bounds.y,r.width,r.height,parseFloat(getComputedStyle(el).borderTopLeftRadius)||0].map(Math.round);
  });
}

const isBrowserNote = file => file.annotation?.source==='browser' && annotationComments(file).length>0;
const browserNotes = () => state.attachments.filter(isBrowserNote).flatMap(file=>annotationComments(file).map(comment=>({file,comment})));
const noteCount = n => `${n} ${t(n===1?'browser.note_one':'browser.note_many')}`;
const cleanPick = (v,max) => typeof v==='string' ? Array.from(v.replace(/[\s\u0000-\u001f\u007f-\u009f]+/g,' ').trim()).slice(0,max).join('') : '';

function pickInfo(raw) {
  const e=raw?.target,p=raw?.point,unit=n=>Number.isFinite(n)&&n>=0&&n<=1;
  if (typeof e?.tag!=='string' || !/^[a-z][a-z0-9:-]{0,31}$/i.test(e.tag) || !Array.isArray(e.rect) || e.rect.length!==4 || !e.rect.every(unit)
      || !Array.isArray(p) || p.length!==2 || !p.every(unit) || !Number.isSafeInteger(raw.serial)) return null;
  const element={tag:e.tag,role:cleanPick(e.role,32),selector:cleanPick(e.selector,240)||e.tag,rect:e.rect.map(roundUnit),id:cleanPick(e.id,64),
    classes:(Array.isArray(e.classes)?e.classes:[]).slice(0,6).map(c=>cleanPick(c,40)).filter(Boolean),text:cleanPick(e.text,80),label:cleanPick(e.label,80)};
  return {element,role:cleanPick(e.role,32)||e.tag,path:(Array.isArray(e.path)?e.path:[]).slice(-8).map(v=>cleanPick(v,32)),point:p.map(roundUnit),serial:raw.serial,
    styles:[e.color,e.background,e.font,e.fontSize].map(v=>cleanPick(v,80))};
}

function placeAnnotatePill(s) {
  const d=s.draft, pill=annotateEl('pill');
  if (!d || pill.hidden) return;
  const area=browserBounds(), {bounds}=browserFrame(s.tab,area);
  const x=bounds.x-area.x+d.info.point[0]*bounds.width, y=bounds.y-area.y+d.info.point[1]*bounds.height;
  const text=annotateEl('text');text.style.height='auto';text.style.height=`${Math.min(100,text.scrollHeight)}px`;
  const top=Math.max(4,Math.min(area.height-pill.offsetHeight-4,y+12+pill.offsetHeight<area.height-52 ? y+12 : y-pill.offsetHeight-10));
  pill.style.left=`${Math.max(4,Math.min(x+10,area.width-pill.offsetWidth-4))}px`;pill.style.top=`${top}px`;
  syncBrowser();
}

function paintAnnotateDetails(s) {
  const card=annotateEl('details'), d=s.draft;
  card.hidden=!d || !s.details;annotateEl('info').setAttribute('aria-expanded',String(!!d && s.details));
  if (!card.hidden) {
    const {element:e,role,styles}=d.info, list=document.createElement('dl');
    const row=(key,value)=>{if (value) list.append(activityText('dt',t(key)),activityText('dd',value));};
    row('browser.annotate_element',role);row('browser.annotate_selector',e.selector);row('browser.annotate_text',e.text);row('browser.annotate_label',e.label);
    row('browser.text_color',styles[0]);row('browser.background',styles[1]);row('browser.font',[styles[2],styles[3]].filter(Boolean).join(' · '));
    const path=document.createElement('nav');path.setAttribute('aria-label',t('browser.annotate_path'));
    d.info.path.forEach((name,i,all)=>{
      if (i) path.append(' › ');
      if (i===all.length-1 || d.existing) path.append(activityText('span',name));
      else {
        const b=activityText('button',name);b.type='button';
        b.onclick=async()=>{try {for (let j=i+1;j<all.length && s.draft===d;j++) await picker(s,'kin','up');} catch(err) {pickerFail(s,err);}};
        path.append(b);
      }
    });
    card.replaceChildren(activityText('code',annotationElementLabel(e)),list,path,activityText('p',t('browser.annotate_keys')));
  }
  placeAnnotatePill(s);
}

function updateAnnotateTools(s) {
  if (!s || s!==browserAnnotate) return;
  const ids=browserNotes().map(n=>n.comment.id).filter(id=>s.ids.has(id));
  annotateEl('count').textContent=t('browser.annotating')+(ids.length?` · ${ids.length}`:'');
  annotateEl('send').disabled=!ids.length || !!s.draft || $('#composer-send').disabled || !!voice.recording;
  annotateEl('trash').disabled=!ids.length || !!s.saving;
  annotateEl('mode').setAttribute('aria-pressed',String(s.picking));
  annotateEl('pins').setAttribute('aria-pressed',String(s.pins));
  const labels=JSON.stringify(ids);
  if (s.ready && s.labels!==labels) {
    s.labels=labels;picker(s,'labels',ids).catch(e=>pickerFail(s,e));
  }
  syncBrowser();
}

function closeAnnotateDraft(s, focusPage=false) {
  if (!s?.draft) return;
  const d=s.draft;s.draft=null;
  cancelFieldVoice(target=>target.draft===d);
  annotateEl('pill').hidden=true;annotateEl('text').value='';
  picker(s,'clear').then(()=>{if (focusPage && annotateCurrent(s)) return picker(s,'focus-page');}).catch(e=>pickerFail(s,e));
  updateAnnotateTools(s);
}

function escapeAnnotate(s) {
  if (s.draft && fieldVoicePhase(target=>target.draft===s.draft)) {cancelFieldVoice(target=>target.draft===s.draft);return;}
  if (s.draft) closeAnnotateDraft(s,true);else closeBrowserAnnotate();
}

async function pollAnnotate(s) {
  if (!annotateCurrent(s)) return;
  try {
    if (!s.saving && !browserCovered($('#browser-panel'))) {
      const raw=await picker(s,'poll');
      if (!annotateCurrent(s)) return;
      if (!raw) throw Error('browser_script_failed');
      const info=pickInfo(raw), event=raw.event,tip=annotateEl('tip');
      const over=!s.draft && s.ids.has(raw.over?.id) && browserNotes().find(n=>n.comment.id===raw.over.id);
      if (over && Array.isArray(raw.over.point) && raw.over.point.length===2 && raw.over.point.every(Number.isFinite)) {
        tip.textContent=over.comment.text;tip.hidden=false;
        const area=browserBounds(),{bounds}=browserFrame(s.tab,area);
        tip.style.left=`${Math.max(0,Math.min(area.width-tip.offsetWidth,bounds.x-area.x+clampUnit(raw.over.point[0])*bounds.width+14))}px`;
        tip.style.top=`${Math.max(0,Math.min(area.height-tip.offsetHeight,bounds.y-area.y+clampUnit(raw.over.point[1])*bounds.height+6))}px`;
        syncBrowser();
      } else if (!tip.hidden) {tip.hidden=true;syncBrowser();}
      if (event?.kind==='escape') escapeAnnotate(s);
      else if (!s.draft && info && ['pick','edit'].includes(event?.kind)) {
        const existing=event.kind==='edit' && s.ids.has(event.id) ? browserNotes().find(n=>n.comment.id===event.id) : null;
        if (event.kind==='edit' && !existing) {await picker(s,'clear');}
        else {
          s.draft={info,existing,text:existing?.comment.text||''};s.details=false;
          annotateEl('text').value=s.draft.text;annotateEl('pill').hidden=false;annotateEl('delete').hidden=!existing;
          annotateEl('live').textContent=annotationElementLabel(info.element);
          paintAnnotateDetails(s);syncBrowserAnnotateVoice();updateAnnotateTools(s);
          await picker(s,'focus-editor');
          if (annotateCurrent(s) && s.draft) annotateEl('text').focus({preventScroll:true});
        }
      } else if (s.draft && info && info.serial===s.draft.info.serial) {
        if (JSON.stringify(info)!==JSON.stringify(s.draft.info)) {s.draft.info=info;paintAnnotateDetails(s);}
      }
    }
  } catch(error) {pickerFail(s,error);return;}
  if (annotateCurrent(s)) s.timer=setTimeout(()=>pollAnnotate(s),120);
}

async function toggleBrowserAnnotate() {
  if (browserAnnotate) {closeBrowserAnnotate();return;}
  const tab=activePanelTab();
  if (!tab?.page || !tab.capture || tab.oauth || tab.busy || tab.loading) return;
  const s=browserAnnotate={tab,url:tab.url,chat:state.activeConversationId,project:state.pendingProjectId,owner:browserPage.owner,session:randomId('picker'),
    ids:new Set(),picking:true,pins:true,draft:null,labels:'[]',ready:false,saving:false};
  hideSnackbar('browser');
  const tools=annotateEl('tools');tools.style.removeProperty('left');tools.style.removeProperty('top');tools.classList.remove('is-moved');
  $('#browser-annotate').hidden=false;$('#browser-capture').setAttribute('aria-pressed','true');updateAnnotateTools(s);
  try {
    const accent=getComputedStyle(document.documentElement).getPropertyValue('--c-accent').trim();
    if (!await picker(s,'start',accent) && annotateCurrent(s)) throw Error('browser_script_failed');
    if (!annotateCurrent(s)) return;
    s.ready=true;await picker(s,'focus-page');pollAnnotate(s);
  } catch(error) {pickerFail(s,error);}
}

function closeBrowserAnnotate() {
  const s=browserAnnotate;if (!s) return;
  browserAnnotate=null;clearTimeout(s.timer);cancelAnimationFrame(s.wave);
  cancelFieldVoice(target=>target.annotate===s);
  $('#browser-annotate').hidden=true;annotateEl('pill').hidden=true;annotateEl('tip').hidden=true;annotateEl('text').value='';
  $('#browser-capture').setAttribute('aria-pressed','false');
  if (panelHasTab(s.tab) && !s.tab.closing) picker(s,'stop').catch(error=>{if (panelHasTab(s.tab) && !s.tab.closing) browserError(error,s.tab);});
  syncBrowser();
}

function syncBrowserAnnotate() {
  const s=browserAnnotate;if (!s) return;
  if (!annotateCurrent(s)) {closeBrowserAnnotate();return;}
  updateAnnotateTools(s);
}

function removeBrowserNotes(ids) {
  for (const file of state.attachments.filter(isBrowserNote)) {
    file.annotation.comments=file.annotation.comments.filter(c=>!ids.has(c.id));
    if (!file.annotation.comments.length) state.attachments=state.attachments.filter(other=>other!==file);
  }

  const s=browserAnnotate;
  if (s?.draft?.existing && ids.has(s.draft.existing.comment.id)) closeAnnotateDraft(s);
  if (s) for (const id of ids) s.ids.delete(id);
  renderDraft();updateAnnotateTools(s);
}

function browserNoteChip(notes) {
    const chip=activityText('div','','browser-note-chip'), list=activityText('div','','browser-note-list');
    list.id='browser-note-list';list.hidden=true;
    const trigger=activityText('button','','browser-note-chip__open');trigger.type='button';
    trigger.append(annotationIcon('MessageSquareText'),document.createTextNode(noteCount(notes.length)));
    trigger.setAttribute('aria-controls',list.id);trigger.setAttribute('aria-expanded','false');
    const open=show=>{list.hidden=!show;trigger.setAttribute('aria-expanded',String(show));};
    const removeAll=messageAction('close','browser.remove_notes',()=>removeBrowserNotes(new Set(notes.map(n=>n.comment.id))));
    for (const {file,comment} of notes) {
      const row=activityText('div','','browser-note-row'), head=activityText('div','','browser-note-row__head'), preview=new Image();
      preview.src=imageURL(file);preview.alt='';const label=activityText('span',comment.element?.role || comment.element?.tag || t('browser.annotate_element'));
      label.title=comment.element?.selector || file.annotation.url || '';
      const body=activityText('p',comment.text);
      const edit=messageAction('rename','browser.edit_note',()=>{
        if (row.querySelector('textarea')) return;
        const field=document.createElement('textarea');field.rows=2;field.maxLength=ANNOTATION_LIMIT.text;field.value=comment.text;
        field.setAttribute('aria-label',t('browser.edit_note'));body.replaceWith(field);field.focus();field.select();
        const finish=save=>{
          if (!field.isConnected) return;
          field.onblur=null;
          if (save && field.value.trim()) {
            comment.text=field.value.trim();body.textContent=comment.text;
            if (browserAnnotate?.draft?.existing?.comment===comment) closeAnnotateDraft(browserAnnotate);
          }
          field.replaceWith(body);
        };
        field.onblur=()=>finish(true);
        field.onkeydown=e=>{
          if (!(e.key==='Escape'||(e.key==='Enter'&&!e.shiftKey&&!e.isComposing))) return;
          e.preventDefault();e.stopPropagation();finish(e.key!=='Escape');edit.focus();
        };
      });
      const remove=messageAction('trash','annotations.remove',()=>removeBrowserNotes(new Set([comment.id])));
      head.append(preview,label,edit,remove);row.append(head,body);list.append(row);
    }
    chip.append(trigger,removeAll,list);
    let pinned=false,timer;
    chip.onpointerenter=()=>{clearTimeout(timer);open(true);};
    chip.onpointerleave=()=>{timer=setTimeout(()=>{if (!pinned && !list.contains(document.activeElement)) open(false);},140);};
    trigger.onclick=()=>{pinned=!pinned;open(pinned);};
    chip.onfocusout=e=>{if (!chip.contains(e.relatedTarget)) {pinned=false;open(false);}};
    chip.onkeydown=e=>{if (e.key==='Escape' && !list.hidden) {e.preventDefault();e.stopPropagation();pinned=false;open(false);trigger.focus();}};
    return chip;
}

// Take evidence only for a saved note. Equal views share one attachment; after scrolling a
// different view gets its own image, so old pins never acquire new screenshot coordinates.
async function submitAnnotate() {
  const s=browserAnnotate,d=s?.draft, text=d?.text.trim();
  if (!text || s.saving || fieldVoicePhase(target=>target.draft===d)) return;
  if (d.existing) {d.existing.comment.text=text;closeAnnotateDraft(s,true);renderDraft();return;}
  if (browserNotes().filter(n=>s.ids.has(n.comment.id)).length>=ANNOTATION_LIMIT.comments) {
    showSnackbar(t('annotations.limit'),'annotate');return;
  }
  const live=()=>annotateCurrent(s) && s.draft===d;
  s.saving=true;syncBrowserAnnotateVoice();updateAnnotateTools(s);
  try {
    const before=pickInfo(await picker(s,'hide'));
    if (!live()) return;
    if (!before) throw Error('browser_target_moved');
    const shot=await queueBrowser(()=>live()?invoke('browser_capture',{tab_id:s.tab.id}):null);
    if (!live()) return;
    const after=pickInfo(await picker(s,'show'));
    if (!after || after.serial!==before.serial || JSON.stringify(after.element)!==JSON.stringify(before.element) || String(after.point)!==String(before.point) || shot.url!==s.url) throw Error('browser_target_moved');
    const file=await prepareImage({data:shot.data,mime_type:shot.mime_type,name:browserCaptureName(shot)});
    if (!live()) return;
    const id=randomId('c'), comment={id,x:before.point[0],y:before.point[1],text,element:before.element};
    const prior=state.attachments.find(f=>isBrowserNote(f) && f.data===file.data && f.annotation.url===cleanPageURL(shot.url)
      && f.annotation.comments.length<ANNOTATION_LIMIT.comments && f.annotation.comments.some(c=>s.ids.has(c.id)));
    if (!prior && state.attachments.filter(isImageAttachment).length+(imageJobs.get(s.chat)||0)>=IMAGE_LIMIT.count) throw Error('invalid_attachments');
    if (!prior && attachmentImageBytes(state.attachments)+file.data.length>IMAGE_LIMIT.total) throw Error('image_too_large');
    if (!await picker(s,'mark',id)) throw Error('browser_target_moved');
    if (!live()) return;
    if (prior) prior.annotation.comments.push(comment);
    else {
      file.annotation=buildAnnotation([comment],imageEntry(file),{source:'browser',url:shot.url,title:cleanPick(shot.title,300),captured_at:Date.now()});
      file.name=uniqueImageName(file.name,new Set(state.attachments.map(f=>f.name)));ensureAttachmentId(file);state.attachments.push(file);
    }
    s.ids.add(id);
    closeAnnotateDraft(s,true);renderDraft();
  } catch(error) {if (live()) browserError(error,s.tab);}
  finally {
    s.saving=false;
    if (live()) await picker(s,'show').catch(e=>pickerFail(s,e));
    if (annotateCurrent(s)) {syncBrowserAnnotateVoice();updateAnnotateTools(s);}
  }
}

function syncBrowserAnnotateVoice() {
  const s=browserAnnotate,d=s?.draft;if (!d) return;
  const phase=fieldVoicePhase(target=>target.draft===d), mic=annotateEl('mic'), block=fieldVoiceBlocker();
  mic.hidden=!!phase;mic.disabled=!!block || s.saving;mic.title=t(block?'annotations.dictate_busy':'annotations.dictate');
  const strip=annotateStrip;strip.hidden=!phase;strip.classList.toggle('is-recording',phase==='recording');strip.classList.toggle('is-busy',!!phase && phase!=='recording');
  const status=strip.querySelector('.annotator__voice-status');
  status.textContent=phase ? (phase==='preparing' && voice.field?.message || t(`voice.${phase}`)) : '';
  status.classList.toggle('sr-only',phase==='recording');strip.querySelector('canvas').hidden=phase!=='recording';strip.querySelector('.annotator__voice-stop').hidden=phase!=='recording';
  cancelAnimationFrame(s.wave);
  if (phase==='recording') {
    const draw=()=>{if (annotateCurrent(s) && s.draft===d && fieldVoicePhase(target=>target.draft===d)==='recording') {paintWave(strip.querySelector('canvas'));s.wave=requestAnimationFrame(draw);}};draw();
  }
  annotateEl('submit').disabled=!d.text.trim() || !!phase || s.saving;
  annotateEl('text').readOnly=s.saving;placeAnnotatePill(s);
}

function setupBrowserAnnotate() {
  const section=$('#browser-annotate'), text=annotateEl('text'), tools=annotateEl('tools');
  for (const mark of section.querySelectorAll('[data-lucide]')) mark.replaceWith(annotationIcon(mark.dataset.lucide));
  annotateStrip=fieldVoiceStrip(()=>cancelFieldVoice(target=>target.annotate===browserAnnotate));
  annotateEl('pill').querySelector('.browser-annotate__row').after(annotateStrip);
  annotateEl('pill').onsubmit=e=>{e.preventDefault();submitAnnotate();};
  text.oninput=()=>{if (browserAnnotate?.draft) {browserAnnotate.draft.text=text.value;syncBrowserAnnotateVoice();}};
  text.onkeydown=e=>{if (e.key==='Enter' && !e.shiftKey && !e.isComposing) {e.preventDefault();submitAnnotate();}};
  annotateEl('info').onclick=()=>{const s=browserAnnotate;if (s?.draft) {s.details=!s.details;paintAnnotateDetails(s);}};
  annotateEl('mic').onclick=()=>{
    const s=browserAnnotate,d=s?.draft;if (!d) return;
    const valid=()=>annotateCurrent(s) && s.draft===d;
    startFieldVoice(fieldDictationTarget({annotate:s,draft:d,valid,status:msg=>{if (valid()) showSnackbar(msg,'annotate');}},
      ()=>text,()=>d.text,v=>{d.text=v;},ANNOTATION_LIMIT.text,'annotations.text_limit'));
  };
  annotateEl('delete').onclick=()=>{const c=browserAnnotate?.draft?.existing?.comment;if (c) removeBrowserNotes(new Set([c.id]));};
  for (const [button,field,action] of [['mode','picking','mode'],['pins','pins','pins']]) annotateEl(button).onclick=()=>{
    const s=browserAnnotate;if (!s) return;
    s[field]=!s[field];picker(s,action,s[field]).catch(e=>pickerFail(s,e));updateAnnotateTools(s);
  };
  annotateEl('trash').onclick=()=>{if (browserAnnotate) removeBrowserNotes(browserAnnotate.ids);};
  annotateEl('close').onclick=closeBrowserAnnotate;
  annotateEl('send').onclick=()=>{if (!annotateEl('send').disabled && annotateCurrent(browserAnnotate)) {closeBrowserAnnotate();send();}};
  document.addEventListener('keydown',e=>{
    if (e.isComposing || e.defaultPrevented) return;
    if (e.code==='Period' && (e.ctrlKey||e.metaKey) && e.shiftKey && !e.altKey && !e.repeat && $('#browser-capture').offsetParent && !$('#browser-capture').disabled && !browserCovered($('#browser-panel'))) {
      e.preventDefault();toggleBrowserAnnotate();return;
    }
    const s=browserAnnotate;if (!annotateCurrent(s) || document.querySelector('dialog[open]')) return;
    if (e.key==='Escape' && (section.contains(e.target) || $('#browser-panel').contains(e.target) || e.target===document.body)) {
      e.preventDefault();e.stopPropagation();escapeAnnotate(s);
    } else if (e.altKey && annotateMoves[e.key] && s.draft && !s.draft.existing && section.contains(e.target)) {
      e.preventDefault();picker(s,'kin',annotateMoves[e.key]).catch(err=>pickerFail(s,err));
    }
  },true);
  const clampTools=(left,top)=>{
    tools.classList.add('is-moved');
    tools.style.left=`${Math.max(2,Math.min(left,section.clientWidth-tools.offsetWidth-2))}px`;
    tools.style.top=`${Math.max(2,Math.min(top,section.clientHeight-tools.offsetHeight-2))}px`;syncBrowser();
  };
  const grip=annotateEl('grip');
  grip.onpointerdown=e=>{
    if (e.button!==0) return;e.preventDefault();grip.setPointerCapture(e.pointerId);
    const a=tools.getBoundingClientRect(), b=section.getBoundingClientRect(),dx=e.clientX-a.left,dy=e.clientY-a.top;
    grip.onpointermove=p=>clampTools(p.clientX-b.left-dx,p.clientY-b.top-dy);
    grip.onlostpointercapture=()=>{grip.onpointermove=null;};
  };
  const observer=new ResizeObserver(()=>{
    const s=browserAnnotate;if (!s) return;
    if (tools.classList.contains('is-moved')) clampTools(tools.offsetLeft,tools.offsetTop);
    placeAnnotatePill(s);syncBrowser();
  });
  [section,tools,annotateEl('pill')].forEach(el=>observer.observe(el));
}
