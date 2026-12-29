import {createHmac,timingSafeEqual,sign,createPrivateKey} from 'node:crypto';

export default {
 async fetch(request, env) {
  if (request.method !== 'POST' || new URL(request.url).pathname !== '/stripe') return new Response(null,{status:404});
  const body = await request.text();
  const fields = (request.headers.get('stripe-signature') || '').split(',');
  const t = fields.find(x=>x.startsWith('t='))?.slice(2);
  const hash = createHmac('sha256',env.WEBHOOK_SECRET).update(t+'.'+body).digest();
  if (!/^\d+$/.test(t) || Math.abs(Date.now()/1000-Number(t))>300 ||
      !fields.some(x=>/^v1=[a-f0-9]{64}$/.test(x) && timingSafeEqual(hash,Buffer.from(x.slice(3),'hex'))))
    return new Response(null,{status:400});
  const event = JSON.parse(body);
  const s = event.data.object;
  if (!['checkout.session.completed','checkout.session.async_payment_succeeded'].includes(event.type) ||
      event.livemode !== (env.MODE==='live') || !env.LINK_ID || s.payment_link!==env.LINK_ID ||
      s.mode!=='payment' || s.payment_status!=='paid' || s.currency!=='usd' || s.amount_total!==100)
    return new Response('Ignored');
  const email = s.customer_details?.email;
  if (!email) return new Response('Missing recipient',{status:500});
  const key = createPrivateKey({key:Buffer.from(env.SIGNING_KEY,'base64'),type:'pkcs8',format:'der'});
  const payload = 'KB1.'+createHmac('sha256',env.SIGNING_KEY).update(s.id).digest('hex');
  const license = payload+'.'+sign(null,Buffer.from(payload),key).toString('base64url');
  const result = await fetch('https://api.resend.com/emails',{
    method:'POST',headers:{Authorization:'Bearer '+env.RESEND_KEY,'Content-Type':'application/json','Idempotency-Key':'kotobar-'+s.id},
    body:JSON.stringify({from:env.FROM,to:[email],subject:'Your KotoBar Pro lifetime license',
      text:'Thank you for becoming a founding member! On Windows, copy your key and choose Activate Pro on Home. For web reviews, open '+env.APP_URL+' and choose Practice. Paste the entire key below into Activate Pro. Keep this email to reactivate on another device.\n\n'+license})
  });
  return new Response(null,{status:result.ok?200:502});
 }
};
