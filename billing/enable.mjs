import {readFileSync,writeFileSync} from 'node:fs';
const [url,key]=process.argv.slice(2);
if (!/^https:\/\/buy\.stripe\.com\/[a-zA-Z0-9]+$/.test(url) || !/^[\w-]{43}$/.test(key) ||
    key==='cf6aetqWYuLfPH5g-Mlu1_QIp8Dw8IH00H6phgHOHIQ') throw Error('Expected live Payment Link and production public key');
const client=readFileSync(new URL('../docs/app/pro.js',import.meta.url),'utf8');
if (!client.includes("const foundingKey = '"+key+"';")) throw Error('Key mismatch. Check the production Windows and web builds before opening checkout.');
console.log('Public key matches. Keep Stripe checkout off the GitHub Pages site.');
