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
replace('app/pro.js',/const foundingKey = .*?;/,"const foundingKey = '"+key+"';");
replace('app/sw.js',/const VERSION = 'v5';/,"const VERSION = 'v6';");
replace('index.html',/KotoBar Pro &middot; Coming soon/,'KotoBar Pro');
replace('index.html',/regular practice stay free\.<\/p>/,'regular practice stay free.</p><a class="pill primary" href="'+url+'">Join for US$1</a>');
