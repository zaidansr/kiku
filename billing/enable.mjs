import {readFileSync,writeFileSync} from 'node:fs';
const [url,key]=process.argv.slice(2);
if (!/^https:\/\/buy\.stripe\.com\/[a-zA-Z0-9]+$/.test(url) || !/^[\w-]{43}$/.test(key) ||
    key==='cf6aetqWYuLfPH5g-Mlu1_QIp8Dw8IH00H6phgHOHIQ') throw Error('Expected live Payment Link and production public key');
function replace(file,pattern,value) {
 const path=new URL('../docs/'+file,import.meta.url);
 const original=readFileSync(path,'utf8');
 if (!pattern.test(original)) throw Error('Check '+file);
 writeFileSync(path,original.replace(pattern,value));
}
const client=readFileSync(new URL('../docs/app/pro.js',import.meta.url),'utf8');
if (!client.includes("const foundingKey = '"+key+"';")) throw Error('Key mismatch. Check the production Windows and web builds before opening checkout.');
replace('app/sw.js',/const VERSION = 'v6';/,"const VERSION = 'v7';");
replace('index.html',/KotoBar Pro &middot; Coming soon/,'KotoBar Pro');
replace('index.html',/regular practice stay free\.<\/p>/,'regular practice stay free.</p><a class="pill primary" href="'+url+'">Join for US$1</a>');
