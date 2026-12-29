// Resource and UTF-8 adapter for the Rust WebAssembly reader.
async function kotobarReader(url){
 const module=await fetch(url('kotobar.wasm'));
 const {instance}=await WebAssembly.instantiate(await module.arrayBuffer());
 const rust=instance.exports;
 async function stream(slot,file,len){
   const response=await fetch(url(file));
   if(!response.ok)throw Error('Missing '+file);
   const ptr=rust.buffer(slot,len);
   let offset=0;
   const reader=response.body.getReader();
   for(;;){
     const {done,value}=await reader.read();
     if(done)break;
     if(offset+value.length>len)throw Error('Incorrect size of '+file);
     new Uint8Array(rust.memory.buffer,ptr+offset,value.length).set(value);
     offset+=value.length;
   }
   if(offset!==len)throw Error('Incomplete '+file);
 }
 await Promise.all([stream(0,'readings.bin',34338242),stream(1,'matrix.bin',71544726)]);
 if(!rust.init())throw Error('Dictionary unavailable');
 const cache=new Map(),enc=new TextEncoder(),dec=new TextDecoder();
 return text=>{
   if(cache.has(text))return cache.get(text);
   const data=enc.encode(text),ptr=rust.buffer(2,data.length);
   new Uint8Array(rust.memory.buffer,ptr,data.length).set(data);
   const n=rust.convert();
   const words=[],parts=[];
   for(const line of dec.decode(new Uint8Array(rust.memory.buffer,rust.output(),n)).split('\n')){
     const row=line.split('\t');
     if(row.length===4)words.push(row);
     else if(row.length===3&&row[0]==='@')parts.push([row[2],Number(row[1])]);
   }
   if(parts.length)words.dialogue=parts;
   if(cache.size>=150)cache.delete(cache.keys().next().value);
   cache.set(text,words);
   return words;
 };
}

