// Match only supported lexical links. Decoder attention alone is unreliable
// for implicit subjects, extra English articles and omitted Japanese particles.
const palette=['#53f2d2','#ffc379','#a7b9ff','#ff91b4','#67d8ff','#e1f66b','#d6a0ff','#ff826c','#83f78b','#ffe1aa','#7ca1ff','#f7a2ed','#44d9ad','#ffdc43','#9aedea','#f68993'];
function wordColor(i){
 return i<0?'#f4f5f8':palette[i]||'hsl('+((i*137.508)%360)+' 89% '+(65+i%4*4)+'%)';
}
const alternatives={
 i:'me my mine myself im ive ill id we us our',you:'your yours yourself youre youve youll youd',he:'his him hes',she:'her hers shes',they:'them theirs their theyre',we:'our us we_re',
 this:'it these',that:'it those',who:'whom whose whos',what:'whats',how:'hows',why:'whys',
 is:'am are were was its thats',ongoing:'am is are was were',not:'no never dont doesnt didnt cant cannot wont couldnt wouldnt isnt wasnt arent werent havent hasnt hadnt',
 do:'doing did done does',go:'going went gone',come:'came coming',eat:'ate eaten',say:'said tell told',buy:'bought',bring:'brought',take:'took taken',give:'gave given',get:'got gotten',think:'thought',know:'knew known',run:'ran',drink:'drank drunk',make:'made',read:'reading',sleep:'slept',leave:'left',find:'found',speak:'spoke spoken talk',talk:'speak spoke',tell:'told say said',see:'saw seen watch watched look',write:'wrote written',hear:'heard',feel:'felt',meet:'met',understand:'understood know knew',return:'back',wait:'waiting',teach:'taught',forget:'forgot forgotten',begin:'began begun',end:'finish finished over',fall:'fell fallen',die:'died dead',become:'became',
 good:'nice better great fine',normal:'ordinary regular',youth:'young man',person:'someone',thing:'things',movie:'film',toward:'to towards',thanks:'thank',liking:'like love',absolutely:'absolutely definitely certainly',right:'right',also:'too',immediately:'soon',telephone:'phone call',very:'really',little:'bit',child:'kid children',house:'home',beautiful:'pretty',appearing:'seems looks',only:'just'
};
const direct={
 '誰':'who anybody anyone','誰か':'someone somebody','どうして':'why','なぜ':'why','何故':'why','何':'what','どこ':'where','ここ':'here','いつ':'when','この':'this','あの':'that','その':'that','あなた':'you','君':'you','彼女':'she','彼':'he','それ':'that it','これ':'this it','あれ':'that it','よう':'seems looks like','絶対':'absolutely definitely must','ない':'not','ません':'not','下さい':'please','ください':'please','大丈夫':'ok okay fine alright','分かっ':'understand','勉強':'study','本当':'really true','仕事':'work job','友達':'friend','ありがとう':'thanks thank','今':'now','はい':'yes','いいえ':'no','うん':'yeah yes','そう':'so','家':'home house','帰る':'return back','一緒':'together','名前':'name','もう':'already','すぐ':'soon','様':'lord lady','人':'person','おはよう':'morning','おやすみ':'goodnight night','こんにちは':'hello hi','好き':'like love','嫌い':'hate dislike'
};
const grammar=new Set('topic subject object plural polite past emphasis question name'.split(' '));
// Keep an adjective's negative prefix and stem together in all three rows.
function compounds(words){
 if(words.dialogue)return words;
 const out=[];
 for(const w of words){
  if(w[0]==='本意' && out.at(-1)?.[0]==='不'){
   out.pop();out.push(['不本意','ふほんい',"fuhon'i",'unwanted']);
  }else out.push(w);
 }
 return out;
}
// Isolated names and short comparisons do not provide a neural decoder
// enough context. Preserve the name reading and mark the honorific separately.
function phraseEnglish(words){
 if(words.dialogue)return words.dialogue;
 const jp=words.map(w=>w[0].replace(/[。！？、!?,.]+$/u,''));
 // A dependent clause ending in ことで carries its effect into the next cue.
 if(jp.length===7&&jp[1]==='の'&&jp.slice(3).join('')==='が加わることで'){
  const owner={他人:"someone else’s",友達:"a friend’s",彼:"his",彼女:"her",私:"my",あなた:"your"}[jp[0]];
  const factor={悪意:'ill will',協力:'help',力:'strength',影響:'influence',意見:'opinion',支持:'support'}[jp[2]];
  if(owner&&factor)return [['When',6],[owner,0],[factor,2],['comes into play…',4]];
 }
 const like=jp.slice(-3).join('')==='のように';
 const title=jp.length-(like?4:1);
 if(title===1 && words[0][3]==='name' && ['様','さん','さま','君','ちゃん'].includes(jp[title])){
  const reading=words[0][2];
  if(!/^[a-z']+$/i.test(reading))return;
  const name=reading[0].toUpperCase()+reading.slice(1);
  const suffix=['様','さま'].includes(jp[title])?'sama':words[title][2].replace(/[^a-z]/gi,'');
  const end=/[？?]$/.test(words.at(-1)[0])?'?':'.';
  const result=like?[['Like',title+2]]:[];
  if(name==='Kounen'&&suffix==='sama')result.push(['Sir',title],[name+end,0]);
  else result.push([name,0],['-'+suffix+end,title,true]);
  return result;
 }
 // N を遂げることがある expresses a possible outcome.
 if(jp[1]==='な' && jp.slice(3).join('').match(/^を遂げることが(あります|ある)$/)){
  const adj=words[0][3],noun=words[2][3];
  if(!/^[a-z]+$/.test(adj)||!['death','victory','success','recovery'].includes(noun))return;
  return [['It',-1],['can',7],['lead',4],['to',4],[/^[aeiou]/.test(adj)?'an':'a',-1],[adj,0],[noun+'.',2]];
 }
}
function roots(s){
 const r=[s];
 if(s.endsWith('ing')||s.endsWith('ed')){
  const base=s.slice(0,s.endsWith('ing')?-3:-2);
  r.push(base,base+'e');
  if(/(.)\1$/.test(base))r.push(base.slice(0,-1));
 }
 if(s.length>3&&s.endsWith('s'))r.push(s.slice(0,-1));
 if(s.length>4&&s.endsWith('es'))r.push(s.slice(0,-2));
 if(/i(es|ed)$/.test(s))r.push(s.slice(0,-3)+'y');
 return r.filter(Boolean);
}
function alignEnglish(parts,words){
 const jp=words.map(w=>w[0].replace(/[。！？、!?,.]+$/u,''));
 const lex=words.map((w,i)=>{
  const m=new Map();
  function add(str,score){
   for(const k of (str||'').split(' '))if(k)m.set(k,Math.max(score,m.get(k)||0));
  }
  const gloss=w[3].toLowerCase().replace(/ *\([^)]*\)/g,'').trim();
  if(!grammar.has(gloss)){
   const tokens=gloss.split(/[^a-z]+/).filter(Boolean);
   for(const token of tokens){
    if(tokens.length>1 && ['a','an','the','of','to','be','that','in','one'].includes(token)&&!gloss.includes('/'))continue;
    add(token,tokens.length===1?8:6);
    add(alternatives[token],5);
   }
  }
  if(jp[i]==='あの'||jp[i]==='この'||jp[i]==='その')m.clear();
  add(direct[jp[i]],9);
  if(jp[i]==='どう'&&jp.slice(i,i+3).join('')==='どうして')add('why',10);
  if(jp[i]==='ん'&&jp[i-1]==='ませ')add(alternatives.not,9);
  if(jp[i]==='てる'||(jp[i]==='い'&&jp[i-1]==='て'))add(alternatives.ongoing,10);
  if(jp[i]==='で'&&jp[i-1]==='ない')m.clear();
  if(jp[i]==='ね')m.clear();if(jp[i]==='です'&&jp[i+1]==='が')m.clear();
  return m;
 });
 const used=new Set();
 return parts.map(([word,hint])=>{
  const stem=word.toLowerCase().replace(/we['’]re/g,'we_re').replace(/[^a-z_]/g,'');
  const forms=roots(stem);
  let index=-1,best=0;
  for(let i=0;i<lex.length;i++){
   let score=Math.max(0,...forms.map((s,j)=>(lex[i].get(s)||0)-(j?1:0)));
   if(!score)continue;
   if(used.has(i))score-=2;
   if(i===hint)score+=.5;
   if(score>best){best=score;index=i}
  }
  if(index>=0)used.add(index);
  return [word,index];
 });
}

