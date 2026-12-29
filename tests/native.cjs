const {spawn}=require('child_process'),path=require('path');
const sentences=['あんたたち何してるの？','今日はとてもいい天気ですね。','私は日本語を勉強しています。','明日学校に行きます。','ありがとう！','この電車はどこに行くの？','おはようございます。','ここで待っていてください。','彼は駅まで走った。','昨日の夜は何を食べたの？','一緒に帰ろう。','君のことが好きです。','それ絶対に通さないでください','分かりません。','先週の土曜日に本を買いました。','これを見て！','誰にも言わないでね。','ちょっと待ってください。','彼女は友達と映画を見た。','どうしてそんなことを言うの？','僕もそう思うよ。','すみません、道を教えてください。','猫は窓のそばで眠っています。','今日はもう帰っていいよ。','本当ですか？','その話を聞いたことがあります。','心配しないで。','もうすぐ雨が降りそうです。','それは私の傘です。','まだ早いよ。','仕事が終わったら電話します。','どこにいるの？'];
async function run(exe){
const p=spawn(path.resolve(__dirname,'../translator',exe+'.exe'),[],{windowsHide:true,stdio:['pipe','pipe','inherit']});
let result=[],buf=Buffer.alloc(0);const start=Date.now();
for(let id=0;id<sentences.length;id++){
const data=Buffer.from(JSON.stringify({id,words:Array.from(sentences[id])}));const size=Buffer.alloc(4);size.writeUInt32LE(data.length);p.stdin.write(Buffer.concat([size,data]));
}p.stdin.end();
for await(const b of p.stdout){buf=Buffer.concat([buf,b]);while(buf.length>=4&&buf.length>=buf.readUInt32LE()+4){const end=buf.readUInt32LE()+4;result.push(JSON.parse(buf.subarray(4,end)));buf=buf.subarray(end)}}
if(result.some((m,i)=>m.id!==i||!m.parts?.length)||result.length!==sentences.length)throw Error('missing translations');
const times=result.map(m=>m.ms).sort((a,b)=>a-b);console.log(exe,{n:times.length,p50:times[16],p95:times[30],max:times.at(-1),total:Date.now()-start});
return result.map(r=>JSON.stringify(r.parts));
}
(async()=>{
 const [baseline='kotobar_vnni',candidate='kotobar_pool']=process.argv.slice(2);
 for(const [first,second] of [[baseline,candidate],[candidate,baseline]]){
  const a=await run(first),b=await run(second);
  const mismatches=a.flatMap((v,i)=>v===b[i]?[]:[i]);
  if(mismatches.length)throw Error('Different text or color indices at '+mismatches.join(','));
  console.log('Matched words and indices on '+a.length+' lines');
 }
})().catch(err=>{console.error(err);process.exitCode=1});
