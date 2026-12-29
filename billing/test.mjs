import worker from './worker.mjs';
import {createHmac,generateKeyPairSync} from 'node:crypto';
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
const {publicKey,privateKey}=generateKeyPairSync('ed25519');
const env={LINK_ID:'plink_test',WEBHOOK_SECRET:'fixture',MODE:'test',SIGNING_KEY:privateKey.export({format:'der',type:'pkcs8'}).toString('base64')};
const source=readFileSync(new URL('../docs/app/pro.js',import.meta.url),'utf8');
const {validLicense,ratePhrase}=Function(source.replace(/const foundingKey = .*?;/,'const foundingKey = "'+publicKey.export({format:'jwk'}).x+'";')+';return {validLicense,ratePhrase}')();
const mail=[];
globalThis.fetch=async (_,options)=>{mail.push(options);return new Response()};
async function send(change={},secret='fixture',time=Math.floor(Date.now()/1000)) {
 const body=JSON.stringify({type:'checkout.session.completed',livemode:false,data:{object:{
  id:'cs_test',payment_link:'plink_test',payment_status:'paid',mode:'payment',currency:'usd',amount_total:100,
  customer_details:{email:'buyer@example.com'},...change}}});
 const sig=createHmac('sha256',secret).update(time+'.'+body).digest('hex');
 return (await worker.fetch(new Request('https://example.com/stripe',{method:'POST',body,headers:{'stripe-signature':'t='+time+',v1='+sig}}),env)).status;
}
assert.equal(await send({},'wrong'),400);
assert.equal(await send({},'fixture',1),400);
for(const change of [{amount_total:99},{payment_status:'unpaid'},{payment_link:'other'},{currency:'sgd'}]) await send(change);
assert.equal(mail.length,0);
assert.equal(await send(),200);
assert.equal(await send(),200);
assert.deepEqual(mail[0],mail[1]);
assert.equal(mail[0].headers['Idempotency-Key'],'kotobar-cs_test');
const token=JSON.parse(mail[0].body).text.split('\n').at(-1);
assert(await validLicense(token));
assert(!await validLicense(token.slice(0,4)+(token[4]==='a'?'b':'a')+token.slice(5)));
const line={};
ratePhrase(line,true,0); assert.equal(line.due,86400000);
ratePhrase(line,true,0); assert.equal(line.days,2);
ratePhrase(line,false,0); assert.equal(line.days,0);
console.log('Payment filters, retry identity, offline verification and scheduling passed');

const id='cs_test_'+'a'.repeat(32);
const claim=()=>worker.fetch(new Request('https://example.com/claim',{method:'POST',body:id}),{...env,STRIPE_READ_KEY:'fixture'});
const session={id,livemode:false,payment_link:'plink_test',mode:'payment',status:'complete',payment_status:'paid',currency:'usd',amount_total:100};
globalThis.fetch=async()=>Response.json(session);
const paid=await claim();
assert.equal(paid.headers.get('Cache-Control'),'no-store');
assert(await validLicense(await paid.text()));
for(const change of [{livemode:true},{payment_status:'unpaid'},{amount_total:10},{payment_link:'other'},{status:'open'}]){
 globalThis.fetch=async()=>Response.json({...session,...change});
 assert.equal((await claim()).status,403);
}
console.log('Domain-free fulfillment checks passed');
