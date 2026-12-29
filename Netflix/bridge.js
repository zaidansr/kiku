// Only our Netflix content script can request local inference.
let port,serial=0,busy,next,idle;
// Memory only. Reuse translations across a player reload while the
// native connection lives. Include token boundaries in the cache key.
const recent=new Map();
function connect(){
  if(!port){
   const p=port=chrome.runtime.connectNative('local.kotobar.translate');
   p.onMessage.addListener(m=>{
    if(p!==port||m.id!==busy?.id)return;
    if(m.parts?.length){
     if(recent.size>=128)recent.delete(recent.keys().next().value);
     recent.set(busy.key,m.parts);
    }
    busy.reply(m);busy=null;pump();
   });
   p.onDisconnect.addListener(()=>{
    const reason=chrome.runtime.lastError?.message;
    if(p!==port)return;
    port=null;busy?.reply({error:reason||'Translator disconnected'});busy=null;
    next?.reply({error:reason});next=null;
   });
  }
}
function pump(){
 if(busy||!next)return;
 busy=next;next=null;
 try{
  connect();
  port.postMessage({id:busy.id,words:busy.words});
 }catch(e){busy.reply({error:e.message});busy=null;port=null}
}
chrome.runtime.onMessage.addListener((m,sender,reply)=>{
 if(sender.id!==chrome.runtime.id||!sender.url?.startsWith('https://www.netflix.com/'))return;
 clearTimeout(idle);
 idle=setTimeout(()=>{port?.disconnect();port=null;busy=null;next=null;recent.clear()},120000);
 if(m.warm){connect();reply({});return}
 if(m.ahead&&(busy||next)){reply({skipped:true});return}
 if(!Array.isArray(m.words)||!m.words.length||m.words.length>280||!m.words.every(s=>typeof s==='string')||m.words.join('').length>280)return;
 const key=JSON.stringify(m.words);
 if(recent.has(key)){reply({parts:recent.get(key),cached:true});return}
 next?.reply({skipped:true});next={words:m.words,key,id:++serial,reply};pump();return true;
});
