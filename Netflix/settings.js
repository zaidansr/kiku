const api=chrome;
const info=document.createElement('p');
document.body.append(info);
function report(player){
 info.textContent=player && Date.now()-player.at<3600000 ? player.message : 'Open or refresh Netflix to connect';
}
api.storage.local.get('player').then(d=>report(d.player));
api.storage.onChanged.addListener(c=>{if(c.player)report(c.player.newValue)});
function show(t){
 const line=document.getElementById('timing');
 line.style.color='#83efd0';
 line.textContent=t && Date.now()-t.at<3600000 ?
   t.total+(t.total===1?' update · ':' updates · ')+t.median.toFixed(1)+' ms median · '+t.p95.toFixed(1)+' ms p95 (processing only)' :
   'Waiting for Japanese subtitles';
}
api.storage.local.get('timing').then(d=>show(d.timing));
api.storage.onChanged.addListener(changes=>{if(changes.timing)show(changes.timing.newValue)});
const defaults={enabled:true,english:true,gloss:false,scale:100,bottom:8};
api.storage.local.get(Object.keys(defaults)).then(prefs=>{
 for(const [key,val] of Object.entries({...defaults,...prefs})){
   const input=document.getElementById(key);
   const prop=input.type==='checkbox'?'checked':'valueAsNumber';
   input[prop]=val;
   api.storage.onChanged.addListener(c=>{if(c[key])input[prop]=c[key].newValue??defaults[key]});
   input.oninput=()=>api.storage.local.set({[key]:input[prop]});
 }
});


const translation=document.createElement('p');document.body.append(translation);
api.storage.local.get('translation').then(d=>translation.textContent=d.translation||'');
api.storage.onChanged.addListener(c=>{if(c.translation)translation.textContent=c.translation.newValue});
const cueSource=document.createElement('p');document.body.append(cueSource);
api.storage.local.get('cueSource').then(d=>cueSource.textContent=d.cueSource||'');
api.storage.onChanged.addListener(c=>{if(c.cueSource)cueSource.textContent=c.cueSource.newValue});
