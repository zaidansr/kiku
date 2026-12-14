/* Build-time only. Usage: node meanings.cjs path/to/jmdict-eng-3.6.2.json */
const fs=require('fs'),path=require('path');
const entries=new Map();
const hira=s=>s.replace(/[ァ-ヶ]/g,c=>String.fromCharCode(c.charCodeAt(0)-96));
function add(key,g,score){
 if(!entries.has(key)||entries.get(key).score<score)entries.set(key,{g,score});
}
for(const w of JSON.parse(fs.readFileSync(process.argv[2],'utf8')).words){
 const candidates=w.sense[0].gloss.map(x=>x.text.replace(/\s*\([^)]*\)/g,'').replace(/^to /,'').trim()).filter(Boolean);
 const g=candidates.find(x=>x.length<=14)||candidates.find(x=>x.length<=22);
 if(!g)continue;
 for(const k of w.kana){
  const y=hira(k.text),score=k.common?10:0;
  add(y,g,score+(w.kanji.length?0:3));
  for(const j of w.kanji){
   if(!k.appliesToKanji.includes('*')&&!k.appliesToKanji.includes(j.text))continue;
   add(j.text+'|'+y,g,score+Number(j.common));add(j.text,g,score+Number(j.common));
  }
 }
}
const src=fs.readFileSync(path.join(__dirname,'../app/sys.dic'));
const start=72+src.readUInt32LE(24),base=start+src.readUInt32LE(28);
const offsets=Buffer.alloc((base-start)/4),pool=[],seen=new Map();
let bytes=offsets.length,hits=0;
const particles={は:'topic',が:'subject',を:'object',へ:'toward',と:'with',から:'from',まで:'until',に:'to / at',で:'at / by',の:'of',も:'also',か:'question',よ:'emphasis',ね:'right?',な:'emphasis',て:'and',し:'and',けど:'but',からこそ:'because',ば:'if',だけ:'only',って:'quote',や:'and',ので:'because',なら:'if',より:'than',なんて:'such as',ぞ:'emphasis',わ:'emphasis',でも:'even',ながら:'while',しか:'only',とか:'such as'};
const aux={ます:'polite',です:'is',だ:'is',た:'past',ない:'not',たい:'want to',れる:'passive',られる:'can / passive',う:'will',ぬ:'not',ん:'not',せる:'make',させる:'let / make',てる:'ongoing',よう:'seems'};
const special={する:'do',いる:'be',ある:'exist',なる:'become',てる:'ongoing',あげる:'give',もらう:'receive',くれる:'give',何:'what',あんた:'you',あなた:'you',私:'I',俺:'I',僕:'I',これ:'this',それ:'that',こんにちは:'hello',こんばんは:'good evening',どう:'how',いい:'good',今日:'today',明日:'tomorrow',ちゃん:'dear',さん:'Mr / Ms',ありがとう:'thanks',なに:'what',どうして:'why',ここ:'here',そこ:'there'};
for(let p=start;p<base;p+=16){
 let i=base+src.readUInt32LE(p+8);
 const [pos,sub,,,form,,reading,lemma,s,,baseForm]=src.toString('utf8',i,src.indexOf(0,i)).split(',');
 const y=hira(reading),l=lemma.split('-')[0];
 let g=pos==='助詞'?(sub==='終助詞'&&s==='の'?'question':sub==='接続助詞'&&s==='が'?'but':particles[s]):
 pos==='助動詞'?aux[baseForm]:pos==='接尾辞'&&l==='達'?'plural':sub==='固有名詞'?'name':
 special[baseForm]||special[l]||entries.get(l+'|'+y)?.g||entries.get(baseForm+'|'+y)?.g||entries.get(l)?.g||entries.get(baseForm)?.g||entries.get(y)?.g;
 if(!g)continue;
 hits++;
 if(!seen.has(g)){const b=Buffer.from(g+'\0');seen.set(g,bytes);pool.push(b);bytes+=b.length}
 offsets.writeUInt32LE(seen.get(g),(p-start)/4);
}
fs.writeFileSync(path.join(__dirname,'../src/meanings.bin'),Buffer.concat([offsets,...pool]));
console.log({hits,bytes,unique:seen.size});
