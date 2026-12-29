const fs=require('fs'),dir=require('path').join(__dirname,'../Netflix/');
const code=fs.readFileSync(dir+'reader.js','utf8');
(async()=>{
const read=await Function('fetch',code+';return kotobarReader(x=>x)')(async f=>new Response(fs.readFileSync(dir+f)));
const {wordColor,alignEnglish,phraseEnglish,compounds}=Function(fs.readFileSync(dir+'alignment.js','utf8')+';return {wordColor,alignEnglish,phraseEnglish,compounds}')();
const assert=require('node:assert/strict');
for(const [input,expected,links] of [
 ['ちょっと待って！','Wait a moment!',[1,0]],
 ['あの人は誰だ？','Who is that person?',[3,4,0,1]],
 ['大丈夫ですか？','Are you okay?',[-1,0]],
 ['どこにいるの？','Where are you?',[0,2,-1]],
 ['彼女はどこにいるの？','Where is she?',[2,4,0]],
 ['お父さんはどこ？','Where is Dad?',[4,-1,1]],
 ['これ は 何ですか？','What is this?',[2,3,0]],
 ['何があったんだ？','What happened?',[0,2]],
 ['やめてください！','Please stop!',[2,0]],
 ['どうもありがとう','Thank you very much.',[2,0]],
 ['友達の協力が加わることで','When a friend’s help comes into play…',[6,0,2,4]],
 ['他人の悪意が加わることで','When someone else’s ill will comes into play…',[6,0,2,4]],
 ['田中様のように','Like Tanaka-sama.',[3,0,1]],
 ['山田さんのように','Like Yamada-san.',[3,0,1]],
 ['浩然様のように','Like Sir Kounen.',[3,1,0]],
 ['不本意な死を遂げることがあります','It can lead to an unwanted death.',[-1,7,4,4,-1,0,2]]
]){
 const parts=phraseEnglish(compounds(read(input)));
 assert.equal(parts.map(([s,,join],i)=>(i&&!join?' ':'')+s).join(''),expected);
 assert.deepEqual(parts.map(x=>x[1]),links);
}
for(const input of ['ありがとう。でも無理だ','大丈夫じゃない','彼女はどこに行ったの？','おはようございます先生','待っている','誰が来た？','そうかもしれない','彼は誰にも言わなかった']){
 assert.equal(phraseEnglish(compounds(read(input))),undefined,input);
}
const samples=[
 ['ですが人はいつ帰るか分かりません',"But we don't know when we're gonna return.",[1,-1,9,7,4,-1,-1,5]],
 ['あんたたち何してるの？','What are you doing?',[2,4,0,3]],
 ['私は日本語を勉強しています。',"I'm studying Japanese.",[0,4,2]],
 ['それ絶対に通さないでください','You must never pass it through.',[-1,1,4,3,0,-1]],
 ['普通の青年のようだ','Looks like a normal young man.',[4,4,-1,0,2,2]],
 ['明日は学校へ行きます。',"I'm going to school tomorrow.",[-1,4,3,2,0]],
 ['君のことが好きです。','I like you.',[-1,4,0]],
 ['私は昨日、本を買いました。','I bought a book yesterday.',[0,5,-1,3,2]],
 ['誰にも言わないでね。',"Don't tell anyone.",[4,3,0]],
 ['彼女は友達と映画を見た。','She watched a movie with friends.',[0,6,-1,4,3,2]],
 ['それは私の傘です。','That is my umbrella.',[0,5,2,4]],
 ['今日はとてもいい天気ですね。',"It's very nice weather today.",[5,2,3,4,0]],
 ['あの猫は白いです。','That cat is white.',[0,1,4,3]],
 ['彼は駅まで走った。','He ran to the station.',[0,4,-1,-1,2]],
 ['どうしてそんなことを言うの？','Why say such things?',[0,6,3,4]]
];
let count=0;
for(const [jp,en,expected] of samples){
 const words=read(jp);
 const out=alignEnglish(en.split(' ').map(w=>[w,0]),words).map(x=>x[1]);
 if(out.join()!==expected.join())console.log(jp,en,expected,out);
 assert.deepEqual(out,expected);count+=out.length;
}
assert.equal(new Set(Array.from({length:64},(_,i)=>wordColor(i))).size,64);
console.log(samples.length,'lines',count,'verified English links including neutral words');
})();



