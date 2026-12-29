'use strict';
const foundingKey = 'YcYtMchAFwMrWZ63Zgcjqw6XVLZhKf75ly0mZtdkYNc';
async function validLicense(token) {
  if (!/^KB1\.[a-f0-9]{64}\.[\w-]{86}$/.test(token)) return false;
  const decode = value => Uint8Array.from(atob(value.replaceAll('-', '+').replaceAll('_', '/')), c=>c.charCodeAt(0));
  const key = await crypto.subtle.importKey('raw',decode(foundingKey),'Ed25519',false,['verify']);
  return crypto.subtle.verify('Ed25519',key,decode(token.split('.')[2]),new TextEncoder().encode(token.slice(0,68)));
}
function ratePhrase(line, remembered, now=Date.now()) {
  line.days = remembered ? Math.min(180,(line.days || 0)*2 || 1) : 0;
  line.due = now + line.days*86400000;
}
