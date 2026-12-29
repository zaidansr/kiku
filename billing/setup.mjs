const key=process.env.STRIPE_SECRET_KEY;
if(process.argv.includes('--live')) throw Error('Live founding link already provisioned. Never create a second capped link.');
const live=false;
if (!key?.startsWith(live?'sk_live_':'sk_test_')) throw Error('Set a matching Stripe secret key');
async function post(path,params) {
  const r=await fetch('https://api.stripe.com/v1/'+path,{
    method:'POST',headers:{Authorization:'Bearer '+key,'Idempotency-Key':'kotobar-founders-v1-'+path},
    body:new URLSearchParams(params)
  });
  const data=await r.json();
  if (!r.ok) throw Error(data.error.message);
  return data;
}
const origin=process.env.CLAIM_ORIGIN;
if(!origin || !/^https:\/\/[a-z0-9.-]+\.workers\.dev$/.test(origin)) throw Error('Set CLAIM_ORIGIN to the sandbox Worker origin');
const price=await post('prices',{currency:'usd',unit_amount:100,'product_data[name]':'KotoBar Pro - Founding lifetime membership'});
const link=await post('payment_links',{
  'line_items[0][price]':price.id,'line_items[0][quantity]':1,
  'payment_method_types[0]':'card','restrictions[completed_sessions][limit]':100,
  'after_completion[type]':'redirect',
  'after_completion[redirect][url]':origin+'/claim#{CHECKOUT_SESSION_ID}'
});
console.log(link.id,link.url);
