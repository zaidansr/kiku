import {createHmac,timingSafeEqual,sign,createPrivateKey} from 'node:crypto';

function issue(s,env) {
  const key = createPrivateKey({key:Buffer.from(env.SIGNING_KEY,'base64'),type:'pkcs8',format:'der'});
  const payload = 'KB1.'+createHmac('sha256',env.SIGNING_KEY).update(s.id).digest('hex');
  const license = payload+'.'+sign(null,Buffer.from(payload),key).toString('base64url');
  return license;
}

// Stripe redirects here with the Checkout Session ID in the fragment.
// Send it only in a POST body so it stays out of server access logs.
const page = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>KotoBar Pro</title><style>body{margin:10vh auto;max-width:38rem;padding:1rem;font:18px/1.6 system-ui;color:#142d37;background:#faf9f4}textarea{width:100%;font:16px monospace}h1{color:#136354}</style>
<h1>KotoBar Pro</h1><p id="status">Checking your purchase?</p>
<div hidden id="result"><textarea aria-label="Lifetime key" readonly rows="6"></textarea>
<p>Save this key privately. Copy it and select Activate Pro on Windows Home or under Practice in the web app. Keep a backup for other devices.</p></div>
<script>
const statusText=document.querySelector('#status');
async function claim(){
 try {
 const response=await fetch('/claim',{method:'POST',body:location.hash.slice(1)});
 if(!response.ok) throw Error();
 document.querySelector('textarea').value=await response.text();
 document.querySelector('#result').hidden=false;
 statusText.textContent='Thank you for joining. Your lifetime key is ready.';
 } catch {statusText.textContent='Payment could not be verified yet. Refresh this page in a moment. If charged, keep your receipt and do not pay again.'}
}
claim();
</script>`;

async function fulfill(request,env) {
 const headers={'Cache-Control':'no-store','Referrer-Policy':'no-referrer','X-Content-Type-Options':'nosniff'};
 if(request.method==='GET') return new Response(page,{headers:{...headers,'Content-Type':'text/html; charset=utf-8','Content-Security-Policy':"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'"}});
 if(request.method!=='POST'||!env.STRIPE_READ_KEY||!env.LINK_ID||!['test','live'].includes(env.MODE)) return new Response(null,{status:403});
 const id=await request.text();
 if(!/^cs_(test|live)_[a-zA-Z0-9]{20,200}$/.test(id)) return new Response(null,{status:400});
 const response=await fetch('https://api.stripe.com/v1/checkout/sessions/'+id,{headers:{Authorization:'Bearer '+env.STRIPE_READ_KEY}});
 if(!response.ok) return new Response(null,{status:403});
 const s=await response.json();
 if(s.id!==id||s.livemode!==(env.MODE==='live')||s.payment_link!==env.LINK_ID||s.mode!=='payment'||s.status!=='complete'||s.payment_status!=='paid'||s.currency!=='usd'||s.amount_total!==100) return new Response(null,{status:403});
 return new Response(issue(s,env),{headers});
}

export default {
 async fetch(request, env) {
  if (new URL(request.url).pathname==='/claim') return fulfill(request,env);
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
  const license = issue(s,env);
  const result = await fetch('https://api.resend.com/emails',{
    method:'POST',headers:{Authorization:'Bearer '+env.RESEND_KEY,'Content-Type':'application/json','Idempotency-Key':'kotobar-'+s.id},
    body:JSON.stringify({from:env.FROM,to:[email],subject:'Your KotoBar Pro lifetime license',
      text:'Thank you for becoming a founding member! On Windows, copy your key and choose Activate Pro on Home. For web reviews, open '+env.APP_URL+' and choose Practice. Paste the entire key below into Activate Pro. Keep this email to reactivate on another device.\n\n'+license})
  });
  return new Response(null,{status:result.ok?200:502});
 }
};
