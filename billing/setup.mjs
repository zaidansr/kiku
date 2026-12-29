const key=process.env.STRIPE_SECRET_KEY;
const live=process.argv.includes('--live');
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
const price=await post('prices',{currency:'usd',unit_amount:100,'product_data[name]':'KotoBar Pro - Founding lifetime membership'});
const link=await post('payment_links',{
  'line_items[0][price]':price.id,'line_items[0][quantity]':1,
  'payment_method_types[0]':'card','restrictions[completed_sessions][limit]':100,
  'after_completion[type]':'hosted_confirmation',
  'after_completion[hosted_confirmation][custom_message]':'Check your email for your lifetime key. Open Practice in KotoBar and choose Activate Pro.'
});
console.log(link.id,link.url);
