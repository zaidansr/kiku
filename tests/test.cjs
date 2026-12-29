const {chromium}=require('playwright-core');
const path=require('path');
const ext=path.resolve(__dirname,'../Netflix');
(async()=>{
 let profile=path.resolve(__dirname,'test-profile');
 const ctx=await chromium.launchPersistentContext(profile,{channel:'msedge',headless:true,
 args:['--disable-extensions-except='+ext,'--load-extension='+ext,'--no-first-run'],ignoreDefaultArgs:['--disable-extensions'],viewport:{width:1366,height:768}});
 try{
 await ctx.route(/^https?:/,route=>route.fulfill({contentType:'text/html',body:'<!doctype html><meta charset="utf-8"><style>body{background:#1a1c21;color:white}</style><div class="player-timedtext"><div class="player-timedtext-text-container"><span>あんたたち何してるの？</span></div></div>'}));
 const page=await ctx.newPage();
 page.on('pageerror',e=>console.log('pageerror',e.message));
 page.on('console',m=>console.log(m.type(),m.text().slice(0,200)));
 const start=Date.now();
 await page.goto("https://www.netflix.com/watch/fixture");
 await page.waitForSelector('#kotobar-readings span',{timeout:14000});
 console.log("init",Date.now()-start);
 console.log(await page.evaluate(()=>Array.from(document.querySelectorAll('#kotobar-readings span'),n=>Array.from(n.children,t=>t.textContent))));
 await page.screenshot({path:path.resolve(__dirname,'fixture.png')});
 console.log(await page.evaluate(async()=>{
 const out=[];
 const src=document.querySelector('.player-timedtext-text-container');
 const node=src.firstChild;
 let same=0;
 const lines=['あんたたち何してるの？','明日は学校に行きます。','今日は、とてもいい天気ですね。','駅で友達と会いました。','これは日本語のテストです。'];
 for(let i=0;i<150;i++){
   await new Promise(requestAnimationFrame);
   const s=lines[i%5]+(i+1);
   const t=performance.now();
   node.textContent=s;
   await Promise.resolve();
   const text=Array.from(document.querySelectorAll('#kotobar-readings b'),n=>n.textContent).join('');
   if(text===s)same++;
   document.querySelector('#kotobar-readings').getBoundingClientRect();
   out.push(performance.now()-t);
 }
 node.textContent='English subtitles';
 await Promise.resolve();
 const restored=!document.querySelector('#kotobar-readings') && getComputedStyle(src).opacity==='1';
 node.textContent='明日は学校へ行きます。';
 await Promise.resolve();
 const hidden=getComputedStyle(src).opacity==='0';
 const clone=src.parentNode.cloneNode(true);
 src.parentNode.replaceWith(clone);
 await Promise.resolve();
 const swapped=!!document.querySelector('#kotobar-readings');
 clone.remove();
 await Promise.resolve();
 const cleared=!document.querySelector('#kotobar-readings');
 out.sort((a,b)=>a-b);
 return {same,restored,hidden,swapped,cleared,p50:out[75],p95:out[142],max:out[149]};
 }));
 } finally {await ctx.close()}
})().catch(e=>{console.error(e);process.exitCode=1});

