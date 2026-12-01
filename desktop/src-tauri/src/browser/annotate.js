(key, accent) => {
  'use strict';
  // Only selection geometry and numbered pins live in the site. No comment text or app IPC.
  const host = document.createElement('div'), root = host.attachShadow({mode:'closed'});
  host.style.cssText = 'all:initial!important;position:fixed!important;inset:0!important;pointer-events:none!important;z-index:2147483647!important';
  const style = document.createElement('style');
  style.textContent = `*{box-sizing:border-box} .box{position:fixed;border:1.5px solid ${accent};background:${accent}12;pointer-events:none}
    .tag,.pin{position:fixed;background:${accent};color:white;font:600 12px/1.3 system-ui}.tag{padding:2px 6px;border-radius:4px;max-width:70vw;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
    .pin{display:grid;place-items:center;min-width:21px;height:21px;padding:0 4px;transform:translate(-50%,-50%);border-radius:11px;box-shadow:0 1px 4px #0005}.pin[hidden],[hidden]{display:none}`;
  const part = cls => {const e=document.createElement('span');e.className=cls;root.append(e);return e;};
  root.append(style);
  const box=part('box'), tag=part('tag'), pins=new Map(), listeners=new AbortController();
  document.documentElement.append(host);
  let selected=null, hover=null, last=null, anchor=[.5,.5], event=null, serial=0, frame=0, expiry, hidden=false, picking=true, showPins=true;
  const clean=(v,n)=>Array.from(String(v || '').replace(/[\s\u0000-\u001f\u007f-\u009f]+/g,' ').trim().toWellFormed()).slice(0,n).join('');
  const attr=(el,k)=>Element.prototype.getAttribute.call(el,k);
  const isField=el=>el.closest('input,textarea,select,[contenteditable]:not([contenteditable=false])');
  const name=el=>clean(attr(el,'role') || el.localName,32);
  function selector(el) {
    const parts=[];
    for (let e=el;e && parts.length<40;e=e.parentElement) {
      const id=attr(e,'id');
      if (id && id.length<=100 && document.querySelectorAll(`#${CSS.escape(id)}`).length===1) {parts.unshift(`${e.localName}#${CSS.escape(id)}`);break;}
      let n=1;
      for (let sib=e.previousElementSibling;sib;sib=sib.previousElementSibling) if (sib.localName===e.localName) n++;
      parts.unshift(`${e.localName}:nth-of-type(${n})`);
      if (e===document.body) break;
    }
    return clean(parts.join(' > '),240);
  }
  const rect=el=>{
    if (!el?.isConnected) return null;
    const b=el.getBoundingClientRect(), l=Math.max(0,b.left), t=Math.max(0,b.top), r=Math.min(innerWidth,b.right), d=Math.min(innerHeight,b.bottom);
    return r>l && d>t ? [l/innerWidth,t/innerHeight,(r-l)/innerWidth,(d-t)/innerHeight] : null;
  };
  const point=(el,at)=>{
    const b=el.getBoundingClientRect();return [b.left+at[0]*b.width,b.top+at[1]*b.height];
  };
  function describe(el) {
    const r=rect(el);if (!r) return null;
    const css=getComputedStyle(el), field=isField(el);
    let text='';
    if (!field) for (let n=el.firstChild,k=0;n && k<32 && text.length<120;n=n.nextSibling,k++) if (n.nodeType===3) text+=' '+n.data.slice(0,120);
    const path=[];
    for (let p=el;p && path.length<8;p=p.parentElement) path.unshift(clean(name(p),32));
    return {tag:clean(el.localName,32),id:clean(attr(el,'id'),64),classes:clean(attr(el,'class'),400).split(' ').filter(Boolean).slice(0,6).map(c=>clean(c,40)),
      selector:selector(el),rect:r,text:clean(text,80),label:el.matches('input[type=password]')?'':clean(attr(el,'aria-label')||attr(el,'alt')||attr(el,'title'),80),
      role:name(el),path,color:clean(css.color,60),background:clean(css.backgroundColor,60),font:clean(css.fontFamily,80),fontSize:clean(css.fontSize,24)};
  }
  const move=(e,x,y)=>{e.style.left=`${x}px`;e.style.top=`${y}px`;};
  function paint() {
    frame=0;
    if (hidden) return;
    const el=selected||hover, r=rect(el);
    box.hidden=tag.hidden=!r || (!picking && !selected);
    if (!box.hidden) {
      const [x,y,w,h]=r; move(box,x*innerWidth,y*innerHeight);box.style.width=`${w*innerWidth}px`;box.style.height=`${h*innerHeight}px`;
      tag.textContent=`${name(el)} · ${Math.round(w*innerWidth)}×${Math.round(h*innerHeight)}`;
      move(tag,Math.max(0,Math.min(x*innerWidth,innerWidth-tag.offsetWidth)),Math.max(0,y*innerHeight-21));
    }
    for (const pin of pins.values()) {
      if (!pin.el.isConnected && pin.id) {
        const next=document.getElementById(pin.id);
        if (next?.localName===pin.el.localName) pin.el=next;
      }
      const [x,y]=point(pin.el,pin.at);
      pin.dot.hidden=!showPins || !rect(pin.el) || x<0 || y<0 || x>innerWidth || y>innerHeight;
      move(pin.dot,x,y);
    }
  }
  const redraw=()=>{if (!frame) frame=requestAnimationFrame(paint);};
  const on=(type,fn)=>window.addEventListener(type,fn,{capture:true,signal:listeners.signal});
  const hit=(x,y)=>{const el=document.elementFromPoint(x,y);return el && el!==host ? (el.closest('svg')||el) : null;};
  const pinAt=(x,y)=>showPins && [...pins.entries()].find(([,p])=>!p.dot.hidden && Math.hypot(...point(p.el,p.at).map((v,i)=>v-[x,y][i]))<=13);
  function pick(el,x,y) {
    if (!el || !rect(el)) return;
    const b=el.getBoundingClientRect();selected=el;serial++;
    anchor=[Math.max(0,Math.min(1,(x-b.left)/b.width)),Math.max(0,Math.min(1,(y-b.top)/b.height))];
    event={kind:'pick',serial};redraw();
  }
  const block=e=>{e.preventDefault();e.stopImmediatePropagation();};
  on('pointermove',e=>{last=[e.clientX,e.clientY];if (!selected && picking) {hover=hit(...last);redraw();}});
  on('scroll',()=>{if (!selected && picking && last) hover=hit(...last);redraw();});
  on('resize',redraw);
  on('pointerout',e=>{if (!e.relatedTarget) {hover=null;last=null;redraw();}});
  for (const type of ['pointerdown','mousedown','mouseup','pointerup','auxclick','click']) on(type,e=>{
    const pin=pinAt(e.clientX,e.clientY);
    if (!picking && !pin) return;
    block(e);
    if (type!=='click' || e.button!==0 || !e.isTrusted || selected) return;
    if (pin) {selected=pin[1].el;anchor=pin[1].at;event={kind:'edit',id:pin[0],serial:++serial};redraw();}
    else pick(hit(e.clientX,e.clientY),e.clientX,e.clientY);
  });
  function kin(dir) {
    const el=selected||hover||document.body, next=({up:el.parentElement,down:el.firstElementChild,prev:el.previousElementSibling,next:el.nextElementSibling})[dir];
    if (!next || next===host || !rect(next)) return;
    if (selected) {
      const [x,y,w,h]=rect(next), b=next.getBoundingClientRect();
      selected=next;anchor=[((x+w/2)*innerWidth-b.left)/b.width,((y+h/2)*innerHeight-b.top)/b.height];
    } else hover=next;
    redraw();
  }
  on('keydown',e=>{
    if (!e.isTrusted || e.isComposing) return;
    if (e.key==='Escape') {block(e);event={kind:'escape'};return;}
    if (!picking) return;
    const dir={ArrowUp:'up',ArrowDown:'down',ArrowLeft:'prev',ArrowRight:'next'}[e.key];
    if (dir && (e.altKey || !selected)) {block(e);kin(dir);}
    else if (!selected && (e.key==='Enter'||e.key===' ')) {block(e);const el=hover||document.body,b=el.getBoundingClientRect();pick(el,b.left+b.width/2,b.top+b.height/2);}
  });
  function close(){clearTimeout(expiry);listeners.abort();cancelAnimationFrame(frame);host.remove();delete window[key];}
  on('pagehide',close);
  const selection=()=>({target:selected?describe(selected):null,point:selected?point(selected,anchor).map((v,i)=>v/[innerWidth,innerHeight][i]):null,serial});
  window[key]=(action,arg)=>{
    clearTimeout(expiry);expiry=setTimeout(close,60000);
    if (action==='stop') {close();return true;}
    if (action==='poll') {
      const state={...selection(),event};event=null;redraw();
      const pin=!selected && last && pinAt(...last);
      if (pin) state.over={id:pin[0],point:point(pin[1].el,pin[1].at).map((v,i)=>v/[innerWidth,innerHeight][i])};
      return state;
    }
    if (action==='clear') {selected=hover=null;event=null;hidden=false;host.style.setProperty('visibility','visible','important');}
    if (action==='kin') kin(arg);
    if (action==='mode') {picking=arg;hover=null;}
    if (action==='pins') showPins=arg;
    if (action==='mark') {
      if (!rect(selected)) return false;
      pins.set(arg,{el:selected,id:attr(selected,'id'),at:anchor,dot:part('pin')});
    }
    if (action==='labels') for (const [id,pin] of pins) {
      const index=arg.indexOf(id);
      if (index<0) {pin.dot.remove();pins.delete(id);} else pin.dot.textContent=String(index+1);
    }
    if (action==='hide' || action==='show') {hidden=action==='hide';host.style.setProperty('visibility',hidden?'hidden':'visible','important');}
    redraw();
    return action==='hide' || action==='show' ? selection() : true;
  };
  redraw();return window[key]('poll');
}
