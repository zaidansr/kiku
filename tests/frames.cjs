const {chromium}=require('playwright-core');
const path=require('path');
const {PNG}=require('./node_modules/playwright-core/lib/utilsBundle.js');
const {createHash}=require('crypto');
const ext=path.resolve(__dirname,'../Netflix');
const cues=['明日学校へ行きます。','本当に？','あんたたち何してるの？','今日もいい天気ですね','私は日本語を勉強しています。','おはようございます','おやすみなさい','今日は家に帰ろう','ありがとうございました',''];
function pixels(data){
 const {width,height,data:rgba}=PNG.sync.read(data);
 const label=rgba[0];
 const hash=createHash('sha256').update(rgba.subarray(width*4*Math.floor(height*.4))).digest('hex');
 return {label,hash};
}
(async()=>{
 const ctx=await chromium.launchPersistentContext(path.resolve(__dirname,'test-profile'),{channel:'msedge',headless:true,args:['--disable-extensions-except='+ext,'--load-extension='+ext,'--no-first-run'],ignoreDefaultArgs:['--disable-extensions'],viewport:{width:800,height:450}});
 try{
 await ctx.route(/^https?:/,route=>route.fulfill({contentType:'text/html',body:'<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#111;color:white}#cue{height:24px;background:#010000}</style><div id="cue"></div><div class="player-timedtext"><div class="player-timedtext-text-container">こんにちは</div></div>'}));
 const page=await ctx.newPage();
 if(process.argv.includes('--spa')){
   await page.goto("https://www.netflix.com/browse");
   await page.evaluate(()=>{window.player=document.querySelector('.player-timedtext');player.remove()});
   await page.waitForTimeout(3500);
   const first=await page.evaluate(async()=>{
     history.pushState(null,'','/watch/fixture');
     const t=performance.now();
     document.body.append(player);
     await Promise.resolve();
     const text=Array.from(document.querySelectorAll('#kotobar-readings b'),n=>n.textContent).join('');
     document.body.getBoundingClientRect();
     return {text,first:performance.now()-t};
   });
   console.log(first);
 }else await page.goto("https://www.netflix.com/watch/fixture");
 await page.waitForSelector('#kotobar-readings span',{timeout:16000});
 await page.evaluate(cues=>{
  window.setCue=(i,replace=false)=>{
   const node=document.querySelector('.player-timedtext-text-container');
   document.querySelector('#cue').style.backgroundColor='rgb('+(i+10)+',0,0)';
   if(replace){
    const copy=node.parentNode.cloneNode(true);copy.firstChild.textContent=cues[i];node.parentNode.replaceWith(copy);
   }else node.textContent=cues[i];
  };
 },cues);
 // Capture the first appearance of each dialogue line before collecting
 // settled references. No page translations for these cues exist yet.
 const dialogues=[
  ['あの人は誰だ？','Who is that person?'],['やめてください！','Please stop!'],
  ['彼女はどこにいるの？','Where is she?'],['ごめんね','Sorry.'],
  ['大丈夫ですか？','Are you okay?'],['まさか！','No way!'],
  ['お父さんはどこ？','Where is Dad?'],['ちょっと待って！','Wait a moment!'],
  ['これ は 何ですか？','What is this?'],['どうもありがとう','Thank you very much.'],
  ['おかえりなさい','Welcome home.'],['何があったんだ？','What happened?'],
  ['助けて！','Help!'],['気をつけて！','Be careful!'],['あなたは誰ですか','Who are you?'],
  ['逃げろ！','Run!'],['そうだね','That\'s right.'],['行きましょう','Let\'s go.'],
  ['もちろん','Of course.'],['どうしましたか','What\'s wrong?']
 ];
 const session=await ctx.newCDPSession(page),fresh=[];
 session.on('Page.screencastFrame',e=>{
   session.send('Page.screencastFrameAck',{sessionId:e.sessionId}).catch(()=>{});fresh.push(e.data);
 });
 await session.send('Page.startScreencast',{format:'png',everyNthFrame:1});
 const delays=await page.evaluate(async rows=>{
   const el=document.querySelector('.player-timedtext-text-container'),delays=[];
   window.dialogueCue=i=>{
     document.querySelector('#cue').style.backgroundColor='rgb('+(i+50)+',0,0)';
     el.textContent=rows[i][0];
   };
   for(let i=0;i<rows.length;i++){
     await new Promise(requestAnimationFrame);
     const t=performance.now();dialogueCue(i);await Promise.resolve();
     const pane=document.querySelector('#kotobar-readings');
     if(pane.querySelector('.kotobar-sentence')?.textContent!==rows[i][1])throw Error('Late or incorrect English '+rows[i][0]);
     if(Array.from(pane.querySelectorAll('b'),n=>n.textContent).join('')!==rows[i][0].replaceAll(' ',''))throw Error('Wrong Japanese '+i);
     pane.getBoundingClientRect();delays.push(performance.now()-t);
     await new Promise(r=>setTimeout(r,100));
   }
   return delays.sort((a,b)=>a-b);
 },dialogues);
 await session.send('Page.stopScreencast');
 const expected=new Map();
 for(let i=0;i<dialogues.length;i++){
   await page.evaluate(i=>dialogueCue(i),i);
   const frame=pixels(await page.screenshot());
   if(frame.label!==50+i)throw Error('Incorrect reference label');
   expected.set(frame.label,frame.hash);
 }
 const seen=new Set();
 for(const data of fresh){
   const {label,hash}=pixels(Buffer.from(data,'base64'));
   if(label===1)continue;
   if(hash!==expected.get(label))throw Error('Incomplete first appearance '+label);
   seen.add(label);
 }
 if(seen.size!==dialogues.length)throw Error('Missing first appearances '+seen.size);
 console.log({newDialogue:seen.size,median:delays[10],p95:delays[18],max:delays[19]});
 await session.detach();
 const reference={};
 for(let i=0;i<cues.length;i++){
   await page.evaluate(i=>setCue(i),i);
   const text=await page.evaluate(()=>Array.from(document.querySelectorAll('#kotobar-readings b'),n=>n.textContent).join(''));
   if(text!==cues[i])throw Error('wrong caption '+i);
   // Establish references with completed translations. The subsequent
   // compositor test covers repeat playback with in-memory translations.
   if(cues[i])await page.waitForSelector('.kotobar-sentence span',{timeout:15000});
   const frame=pixels(await page.screenshot());reference[frame.label]=frame.hash;
 }
 if(new Set(Object.values(reference)).size!==10)throw Error('indistinct references');
 const cdp=await ctx.newCDPSession(page),frames=[];
 cdp.on('Page.screencastFrame',e=>{cdp.send('Page.screencastFrameAck',{sessionId:e.sessionId}).catch(()=>{});frames.push(e.data)});
 await cdp.send('Page.startScreencast',{format:'png',everyNthFrame:1});
 await page.evaluate(async()=>{
   for(let i=0;i<90;i++){
     await new Promise(requestAnimationFrame);
     setCue(i%10,i%3===0);
     await new Promise(r=>setTimeout(r,90));
   }
 });
 await cdp.send('Page.stopScreencast');
 const results=frames.map(s=>pixels(Buffer.from(s,'base64')));
 let wrong=0,changes=0,last=19;
 for(const {label,hash} of results){
   if(reference[label]!==hash)wrong++;
   if(label!==last){changes++;last=label;}
 }
 console.log({captured:results.length,changes,wrong});
 const scenarios=await page.evaluate(async()=>{
   const tests={};
   const tick=()=>new Promise(requestAnimationFrame);
   setCue(0);await tick();
   const root=document.querySelector('.player-timedtext');
   const visible=()=>!!document.querySelector('#kotobar-readings');
   root.style.display='none';await tick();tests.hidden=!visible();
   root.style.display='';await tick();tests.restored=visible();
   root.firstChild.style.visibility='hidden';await tick();tests.invisible=!visible();
   root.firstChild.style.visibility='';await tick();tests.unhidden=visible();
   root.firstChild.innerHTML='<ruby>日本<rt>にほん</rt></ruby>語';await tick();
   tests.ruby=Array.from(document.querySelectorAll('#kotobar-readings b'),x=>x.textContent).join('')==='日本語';
   root.firstChild.textContent='（先生）日本語';await tick();
   const pane=document.querySelector('#kotobar-readings');
   tests.speaker=pane.dataset.label==='（先生）' && pane.querySelector('b').textContent==='日本語';
   const control=document.createElement('div');control.dataset.uia='controls-standard';
   const y=pane.getBoundingClientRect().bottom;document.body.append(control);await tick();
   tests.clearance=pane.getBoundingClientRect().bottom<y;
   return tests;
 });
 console.log(scenarios);
 if(wrong || changes!==90 || !Object.values(scenarios).every(Boolean))throw Error('Caption regression');
 } finally{await ctx.close()}
})().catch(e=>{console.error(e);process.exitCode=1});

