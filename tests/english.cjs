const {chromium}=require('playwright-core'),path=require('path');
(async()=>{
const ext=path.resolve(__dirname,'../Netflix');
const ctx=await chromium.launchPersistentContext(path.resolve(__dirname,'test-english'),{channel:'msedge',headless:true,args:['--disable-extensions-except='+ext,'--load-extension='+ext,'--no-first-run'],ignoreDefaultArgs:['--disable-extensions']});
try{
await ctx.route(/^https?:/,r=>r.fulfill({contentType:'text/html',body:'<!doctype html><meta charset="utf-8"><style>body{background:#222}</style><div class="player-timedtext"><div class="player-timedtext-text-container">あんたたち何してるの？</div></div>'}));
let p=await ctx.newPage();
await p.addInitScript(()=>{
 const observer=new MutationObserver(()=>{
   if(!window.firstJP&&document.querySelector('#kotobar-readings b'))window.firstJP=performance.now();
   if(document.querySelector('.kotobar-sentence span')){
    document.querySelector('#kotobar-readings').getBoundingClientRect();
    window.firstEN=performance.now();observer.disconnect();
   }
 });
 observer.observe(document,{childList:true,subtree:true});
});
await p.goto('https://www.netflix.com/watch/test');
await p.waitForSelector('#kotobar-readings b');console.log(ctx.serviceWorkers().map(w=>w.url()));
const lines=['あんたたち何してるの？','今日はとてもいい天気ですね。','私は日本語を勉強しています。','明日学校に行きます。','ありがとう！','この電車はどこに行くの？','おはようございます。','ここで待っていてください。','彼は駅まで走った。','昨日の夜は何を食べたの？','一緒に帰ろう。','君のことが好きです。','分かりません。','先週の土曜日に本を買いました。','これを見て！','誰にも言わないでね。','ちょっと待ってください。','彼女は友達と映画を見た。','どうしてそんなことを言うの？','僕もそう思うよ。','今は何時ですか？'];
const measures=await p.evaluate(async ({lines,gap})=>{
 const el=document.querySelector('.player-timedtext-text-container');
 const times=[];
 const frames=[];
 for(const s of lines){
 if(times.length && gap)await new Promise(resolve=>setTimeout(resolve,gap));
 let pending=true,count=0;
 const tick=()=>{if(pending){count++;requestAnimationFrame(tick)}};
 requestAnimationFrame(tick);
 const now=performance.now();el.textContent=s;await Promise.resolve();
 if(!document.querySelector('#kotobar-readings b'))throw Error('missing Japanese');
 if(!document.querySelector('.kotobar-sentence span'))await new Promise((res,rej)=>{
 let obs=new MutationObserver(()=>{if(document.querySelector('.kotobar-sentence span')){obs.disconnect();clearTimeout(timer);res()}});
 const timer=setTimeout(()=>rej(Error('no English')),18000);obs.observe(document.body,{subtree:true,childList:true});
 });
 document.querySelector('#kotobar-readings').getBoundingClientRect();
 times.push(performance.now()-now);
 pending=false;frames.push(count);
 const en=[...document.querySelectorAll('.kotobar-sentence span')];
 if(s===lines[0]){
 const colors=[...document.querySelectorAll('#kotobar-readings>span')].map(x=>x.style.color);
 if(en.map(x=>x.textContent).join(' ')!=='What are you doing?'||en.map(x=>colors.indexOf(x.style.color)).join()!=='2,4,0,3')throw Error('alignment');
 }
 }
 for(const [jp,expected] of [['田中様のように','Like Tanaka-sama.'],['浩然様のように','Like Sir Kounen.'],['不本意な死を遂げることがあります','It can lead to an unwanted death.']]){
  el.textContent=jp;await Promise.resolve();
  const text=document.querySelector('.kotobar-sentence').textContent;
  if(text!==expected)throw Error('phrase mismatch '+text);
 }
 const video=document.createElement('video');
 const canvas=document.createElement('canvas');
 document.body.append(video);
 video.muted=true;video.srcObject=canvas.captureStream(2);canvas.getContext('2d').fillRect(0,0,50,50);
 await video.play();
 const track=video.addTextTrack('subtitles','Japanese','ja');
 track.mode='hidden';
 const next=['お水をください。','これは本です。','私の名前は太郎です。'];
 next.forEach((line,i)=>track.addCue(new VTTCue(video.currentTime+6+i,video.currentTime+7+i,line)));
 await new Promise(r=>setTimeout(r,2400));
 if(document.querySelector('.kotobar-sentence').textContent!=='It can lead to an unwanted death.')throw Error('early translation visible');
 for(const cue of next){
   const t=performance.now();el.textContent=cue;await Promise.resolve();
   if(!document.querySelector('.kotobar-sentence span'))throw Error('cue not ready');
   document.querySelector('#kotobar-readings').getBoundingClientRect();
   times.push(performance.now()-t);
 }
 track.mode='disabled';
 const staged=document.createElement('div');
 staged.className=el.className;
 staged.hidden=true;
 staged.textContent='部屋の窓を開けてください。';
 const before=document.querySelector('.kotobar-sentence').textContent;
 el.after(staged);
 await new Promise(r=>setTimeout(r,350));
 if(before!==document.querySelector('.kotobar-sentence').textContent||staged.hasAttribute('data-kotobar-matched'))throw Error('Hidden caption replaced live line');
 const start=performance.now();
 el.hidden=true;staged.hidden=false;await Promise.resolve();
 const panel=document.querySelector('#kotobar-readings');
 if(!panel.querySelector('.kotobar-sentence span')||panel.querySelector('.kotobar-sentence').textContent===before||
   Array.from(panel.querySelectorAll('b'),b=>b.textContent).join('')!==staged.textContent)throw Error('Staged cue not ready');
 panel.getBoundingClientRect();
 const stagedMs=performance.now()-start;
 staged.remove();el.hidden=false;
 el.textContent='';await Promise.resolve();
 if(document.querySelector('.kotobar-sentence'))throw Error('stale translation');
 video.srcObject.getTracks().forEach(t=>t.stop());video.remove();
 return {times,frames,firstJP:window.firstJP,firstEN:window.firstEN,stagedMs};
},{lines,gap:Number(process.env.KOTOBAR_TEST_GAP_MS)||0});
const {times,frames,firstJP,firstEN}=measures;
if(!firstJP||!firstEN)throw Error('missing first caption timings');
console.log({firstJP,firstEN,stagedMs:measures.stagedMs,warmAnimationCallbacks:frames.slice(1)});
console.log("prepared cues",times.splice(-3));const cold=times.shift();times.sort((a,b)=>a-b);console.log({cold,median:times[10],p95:times[18],max:times[19]});
}catch(e){console.log(e.message);let w=ctx.serviceWorkers()[0];if(w)console.log(await w.evaluate(()=>chrome.storage.local.get('translation')));process.exitCode=1}finally{await ctx.close()}
})();




