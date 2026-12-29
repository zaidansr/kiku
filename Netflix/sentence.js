// Content-side adapter. The Japanese rows never wait for the model.
const sentence=document.createElement('div');
sentence.className='kotobar-sentence';
const translations=new Map(),prepared=new Set();
let preparedCount=0,preparedHits=0;
let sentenceKey='',pendingKey='';
const cueKey=text=>text.replace(/\s+/gu,' ').trim();
function remember(key,parts,ahead=false){
 if(translations.size>=100&&!translations.has(key)){
  const oldest=translations.keys().next().value;
  translations.delete(oldest);prepared.delete(oldest);
 }
 translations.set(key,parts);
 if(ahead&&key!==sentenceKey){prepared.add(key);preparedCount++}
}
let preparing='',lastReport='',inFlight;
function prepareLine(text,read){
 if(preparing||pendingKey||!text||text.length>280||!/[ぁ-龯]/u.test(text))return false;
 const key=cueKey(text);
 if(key===sentenceKey||translations.has(key))return false;
 const words=compounds(read(key.replace(/^(?:（[^（）]{1,24}）|【[^【】]{1,24}】)\s*(?=.)/u,'')));
 if(!words.length||phraseEnglish(words))return false;
 preparing=key;
 inFlight=chrome.runtime.sendMessage({ahead:true,words:words.map(w=>w[0])}).then(m=>{
  if(m?.parts?.length)remember(key,alignEnglish(m.parts,words),true);
  return m;
 }).catch(()=>null).finally(()=>{preparing='';inFlight=null});
 return true;
}
// Only consider Japanese cues already exposed by a playing HTML video.
// Never change the selected subtitle track or show a cue on a timer.
function prepareNext(read){
 const video=Array.from(document.querySelectorAll('video')).find(v=>!v.ended&&v.readyState>0);
 if(!video)return;
 const track=Array.from(video.textTracks).find(t=>/^ja(?:-|$)/i.test(t.language)&&
  ['subtitles','captions'].includes(t.kind)&&t.mode!=='disabled'&&t.cues?.length);
 const now=video.currentTime,cues=track?.cues;
 const source=track?'Japanese text track':'Using visible captions';
 const report=cues||preparedCount?source+' · '+preparedCount+' prepared · '+preparedHits+' used':source;
 if(report!==lastReport){lastReport=report;chrome.storage.local.set({cueSource:report})}
 if(!cues||preparing||pendingKey||video.seeking)return;
 let lo=0,hi=cues.length;
 while(lo<hi){
  const mid=(lo+hi)>>1;
  if(cues[mid].startTime<=now+.18)lo=mid+1;
  else hi=mid;
 }
 for(let i=lo;i<Math.min(lo+5,cues.length);i++){
  const cue=cues[i];
  if(cue.startTime>now+12)return;
  if(!cue.text||cue.text.length>600)continue;
  const fragment=cue.getCueAsHTML?.();
  fragment?.querySelectorAll('rt,rp').forEach(n=>n.remove());
  const text=(fragment?.textContent||cue.text).replace(/\s+/gu,' ').trim();
  if(prepareLine(text,read))return;
 }
}
function showSentence(key,words,pane){
 key=cueKey(key);
 if(key!==sentenceKey){sentence.remove();sentence.replaceChildren();sentenceKey=key}
 if(!key)return;
 pane.append(sentence);
 function paint(parts){
  if(key!==sentenceKey||!pane.isConnected)return;
  sentence.replaceChildren();
  for(const [word,i,joined] of parts){
   const span=document.createElement('span');span.textContent=word;
   span.style.color=wordColor(i);
   if(sentence.childNodes.length&&!joined)sentence.append(' ');
   sentence.append(span);
  }
 }
 const phrase=phraseEnglish(words);
 if(phrase){paint(phrase);return}
 if(translations.has(key)){
  if(prepared.delete(key))preparedHits++;
  paint(translations.get(key));return
 }
 if(key===pendingKey)return;
 pendingKey=key;
 const start=performance.now();
 const request=()=>chrome.runtime.sendMessage({words:words.map(w=>w[0])});
 // A cue can become visible while its translation is still being computed.
 // Reuse that response. Retry at foreground priority if it was skipped.
 const result=key===preparing?inFlight.then(m=>m?.parts?.length||key!==sentenceKey?m:request()):request();
 result.then(m=>{
  if(m?.skipped)return;
  if(!m?.parts?.length)throw Error(m?.error||'No translation');
  const parts=alignEnglish(m.parts,words);
  remember(key,parts);paint(parts);
  chrome.storage.local.set({translation:'English · '+Math.round(performance.now()-start)+' ms'});
 }).catch(e=>{if(chrome.runtime?.id)chrome.storage.local.set({translation:'English unavailable · '+e.message})}).finally(()=>{if(pendingKey===key)pendingKey=''});
}


