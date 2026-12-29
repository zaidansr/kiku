(() => {
'use strict';
const api=chrome;
let phase='';
function status(message){
  if(message===phase || !api.runtime?.id)return;
  phase=message;
  api.storage.local.set({player:{message,at:Date.now()}});
}
const prefs={enabled:true,english:true,gloss:false,scale:100,bottom:8};
const timings=[];
let reporting=0,total=0;
function measure(start){
  timings.push(performance.now()-start);
  if(timings.length>100)timings.shift();
  total++;
  if(reporting)return;
  reporting=setTimeout(()=>{
    reporting=0;
    const times=timings.slice().sort((a,b)=>a-b);
    if(api.runtime?.id)api.storage.local.set({timing:{
      total,at:Date.now(),median:times[Math.floor(times.length*.5)],
      p95:times[Math.ceil(times.length*.95)-1]
    }});
  },750);
}
const sel='.player-timedtext-text-container';
let root,loading,read,prior='',sources=[],stopped=false;
const pane=document.createElement('div');
const columns=[];
pane.id='kotobar-readings';pane.setAttribute('aria-hidden','true');
function clear(){
  for(const n of sources)n.removeAttribute('data-kotobar-matched');
  sources=[];prior='';showSentence('');
  if(pane.isConnected)pane.remove();
}
function clean(el){
  if(!el.querySelector('rt,br'))return el.textContent;
  const copy=el.cloneNode(true);
  copy.querySelectorAll('rt,rp').forEach(n=>n.remove());
  copy.querySelectorAll('br').forEach(n=>n.replaceWith(' '));
  return copy.textContent;
}
function prepare(){
  if(!stopped && prefs.enabled && !loading){
    // Resolve Windows font fallback while the dictionary streams. No pixels
    // are drawn, and this canvas is never inserted into the page.
    const ctx=document.createElement('canvas').getContext('2d');
    if(ctx){
      for(const font of ['800 30px "Yu Gothic UI","Meiryo",sans-serif',
                        '600 25px "Yu Gothic UI","Meiryo",sans-serif',
                        '600 23px "Segoe UI",sans-serif']){
        ctx.font=font;
        ctx.measureText('こんにちは 日本語 カタカナ？ kyou');
      }
    }
    status('Loading Japanese dictionary');
    if(prefs.english)api.runtime.sendMessage({warm:true}).catch(()=>{});
    loading=kotobarReader(f=>api.runtime.getURL(f)).then(fn=>{
      fn('日本語を勉強しています。');read=fn;update();
    }).catch(e=>{clear();stopped=true;status('Reader failed · '+e.name+' '+e.message.slice(0,100));console.warn('KotoBar',e)});
  }
}
let warming=false;
function prewarm(){
  if(warming || loading || stopped || !prefs.enabled || document.hidden ||
     !/(^|\/)(browse|title|search)(\/|$)/.test(location.pathname))return;
  warming=true;
  requestIdleCallback(()=>{warming=false;prepare()},{timeout:800});
}
function update(){
  const start=performance.now();
  if(stopped || !prefs.enabled || !location.pathname.includes('/watch/')){
    if(!prefs.enabled)status('Readings off · press Alt + K to resume');
    clear();prewarm();return
  }
  if(!read){prepare();return}
  if(!root?.isConnected){
    clear();watch.disconnect();
    root=document.querySelector('.player-timedtext') || document.querySelector(sel)?.parentElement ||
      document.querySelector('[data-uia="player-timedtext"],[class*="player-timedtext"]');
    if(!root){status('Reader ready · waiting for the subtitle layer');return}
    watch.observe(root,{childList:true,subtree:true,characterData:true,attributes:true,
      attributeFilter:['style','hidden','class']});
  }
  let nodes=Array.from(root.querySelectorAll(sel));
  if(!nodes.length)nodes=[root];
  const lines=[],match=[],staged=[];
  for(const el of nodes){
    // The player can hide a cue without removing its text. Ignore opacity
    // because KotoBar itself makes the original text transparent.
    if(el.closest('[hidden]') || (el.checkVisibility && !el.checkVisibility({visibilityProperty:true,checkVisibilityCSS:true}))){
      if(prefs.english&&!document.hidden&&el.matches(sel)&&staged.length<3){
        const text=cueKey(clean(el));
        if(text.length<=280&&/[ぁ-龯]/u.test(text))staged.push(text);
      }
      continue;
    }
    const text=clean(el).replace(/\s+/g,' ').trim();
    if(/[\u3040-\u30ff\u3400-\u9fff]/.test(text) && text.length<=280){
      match.push(el);lines.push(text);
    }
  }
  // Visible cues go first. Translate staged text only after the current
  // update, and never insert it into the overlay before a visible match.
  if(staged.length)queueMicrotask(()=>{
    if(api.runtime?.id&&prefs.enabled&&prefs.english&&!stopped)prepareLine(staged.join(' '),read);
  });
  const key=lines.join(' '),target=document.fullscreenElement || document.body;
  if(!key || target instanceof HTMLVideoElement){clear();status('Connected · waiting for visible Japanese text');return}
  if(key===prior && match.length===sources.length && match.every((el,i)=>el===sources[i]) &&
     pane.parentNode===target)return;
  try{
    // A leading CC label identifies a speaker or sound. Preserve it verbatim
    // instead of treating a character's name as spoken vocabulary.
    const label=key.match(/^(?:（[^（）]{1,24}）|【[^【】]{1,24}】)\s*(?=.)/u);
    const words=compounds(read(label ? key.slice(label[0].length) : key));
    if(!words.length){clear();return}
    if(label)pane.dataset.label=label[0].trim();
    else pane.removeAttribute('data-label');
    let length=0;
    words.forEach((w,i)=>{
      length+=Math.max(w[0].length,w[1].length,w[2].length*.48,prefs.gloss?w[3].length*.33:0)+.54;
      if(!columns[i]){
        const col=document.createElement('span');
        col.style.color=wordColor(i);
        const cells=['b','i','small','em'].map(tag=>{
          const cell=document.createElement(tag),text=document.createTextNode('');
          cell.append(text);col.append(cell);return text;
        });
        columns.push({col,cells});
      }
      const {col,cells}=columns[i];
      for(let j=0;j<4;j++)if(cells[j].data!==w[j])cells[j].data=w[j];
      if(col.parentNode!==pane)pane.append(col);
    });
    sentence.remove();while(pane.childElementCount>words.length)pane.lastElementChild.remove();
    pane.toggleAttribute('data-english',prefs.gloss); const factor=Math.min(1,65/length)*prefs.scale/100;
    pane.style.setProperty('--size','clamp(14px,'+(2.2*factor)+'vw,'+(44*factor)+'px)');
    pane.style.setProperty('--bottom',prefs.bottom+'vh');
    if(pane.parentNode!==target)target.append(pane);
    for(const el of sources)if(!match.includes(el))el.removeAttribute('data-kotobar-matched');
    for(const el of match)if(!el.hasAttribute('data-kotobar-matched'))el.setAttribute('data-kotobar-matched','');
    if(!pane.hasAttribute('data-ready'))pane.setAttribute('data-ready','');
    sources=match;prior=key;showSentence(prefs.english?key:'',words,pane);
    measure(start);status('Showing Japanese readings');
  }catch(e){clear();console.warn('KotoBar',e)}
}
const watch=new MutationObserver(update);
const attach=new MutationObserver(changes=>{
  if(root?.isConnected && (!prior || pane.isConnected))return;
  if(root || changes.some(c=>Array.from(c.addedNodes).some(n=>n.nodeType===1 &&
    (n.matches('.player-timedtext,'+sel)||n.querySelector('.player-timedtext,'+sel)))))update();
});
attach.observe(document.documentElement,{childList:true,subtree:true});
document.addEventListener('fullscreenchange',update);
document.addEventListener('keydown',e=>{
  if(!e.altKey || e.ctrlKey || e.metaKey || !location.pathname.includes('/watch/'))return;
  if(e.code==='KeyK')api.storage.local.set({enabled:!prefs.enabled});
  else if(['Equal','Minus'].includes(e.code))api.storage.local.set({scale:Math.min(165,Math.max(60,prefs.scale+(e.code==='Equal'?5:-5)))});
  else return;
  e.preventDefault();
},true);
api.storage.onChanged.addListener(changes=>{
  if(!Object.keys(prefs).some(k=>changes[k]))return;
  for(const k of Object.keys(prefs))if(changes[k])prefs[k]=changes[k].newValue;
  prior='';update();
});
api.storage.local.get(Object.keys(prefs)).then(data=>{Object.assign(prefs,data);update()});
let nextWarm=0;
const timer=setInterval(()=>{
  if(!api.runtime?.id || stopped){clearInterval(timer);clear();watch.disconnect();attach.disconnect();stopped=true;return}
  if(!location.pathname.includes('/watch/')){if(prior)clear();prewarm();return}
  if(read && prefs.enabled && prefs.english && !document.hidden){
    prepareNext(read);
    // Avoid reinitializing the model after a long scene without dialogue.
    if(performance.now()>=nextWarm){
      nextWarm=performance.now()+45000;
      if(document.querySelector('video')?.paused===false)api.runtime.sendMessage({warm:true}).catch(()=>{});
    }
  }
  if(!root?.isConnected || !read || !prior || !pane.isConnected)update();
},400);
})();


