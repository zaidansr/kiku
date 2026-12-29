/* KotoBar offline reader. Loads the existing Rust/UniDic engine in a worker on first use.
 * Dictionary licensing and provenance: dictionary/README.md.
 */
(() => {
  'use strict';
  const inWorker = typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope;
  if (!inWorker) {
    const source = document.currentScript?.src || new URL('reader.js', document.baseURI).href;
    let worker, next = 0;
    const pending = new Map();
    function stop(error) {
      worker?.terminate(); worker = undefined;
      for (const request of pending.values()) request.reject(error);
      pending.clear();
    }
    globalThis.readJapanese = async function readJapanese(text) {
      if (typeof text !== 'string') throw new TypeError('Japanese text must be a string.');
      if (!text.trim()) return [];
      // Bound processing cost for pasted documents; the UI can submit paragraphs separately.
      if (text.length > 12000) throw new RangeError('Please read up to 12,000 characters at a time.');
      if (!worker) {
        worker = new Worker(source);
        worker.onmessage = ({data}) => {
          const request = pending.get(data.id);
          if (!request) return;
          pending.delete(data.id);
          data.error ? request.reject(new Error(data.error)) : request.resolve(data.words);
        };
        worker.onerror = () => stop(new Error('The offline reader could not start. Please reload and try again.'));
      }
      return new Promise((resolve, reject) => {
        const id = ++next; pending.set(id, {resolve, reject});
        worker.postMessage({id, text});
      });
    };
    return;
  }
  const base = new URL('dictionary/', self.location.href);
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  let engine;
  const cache = new Map();
  async function resource(name) {
    const response = await fetch(new URL(name + '.gz', base));
    if (!response.ok) throw new Error('Reader dictionary unavailable (' + name + '). Connect once to download it.');
    if (typeof DecompressionStream === 'undefined') throw new Error('Please update your browser to use the offline reader.');
    // Some hosts serve .gz with Content-Encoding: gzip, decoded by fetch.
    // Inspect the bytes because a CDN can also wrap the compressed file again.
    const body = await response.blob();
    const magic = new Uint8Array(await body.slice(0, 2).arrayBuffer());
    return magic[0] === 31 && magic[1] === 139
      ? body.stream().pipeThrough(new DecompressionStream('gzip')) : body.stream();
  }
  async function initialize() {
    const wasm = await new Response(await resource('kotobar.wasm')).arrayBuffer();
    const {instance} = await WebAssembly.instantiate(wasm);
    const rust = instance.exports;
    for (const [slot, name, size] of [[0, 'readings.bin', 34338242], [1, 'matrix.bin', 71544726]]) {
      const stream = (await resource(name)).getReader();
      const ptr = rust.buffer(slot, size);
      let offset = 0;
      for (;;) {
        const {done, value} = await stream.read();
        if (done) break;
        if (offset + value.length > size) throw new Error('Invalid reader dictionary size.');
        new Uint8Array(rust.memory.buffer, ptr + offset, value.length).set(value);
        offset += value.length;
      }
      if (offset !== size) throw new Error('Reader dictionary download was incomplete. Please retry.');
    }
    if (!rust.init()) throw new Error('Reader dictionary could not be initialized.');
    return rust;
  }
  self.onmessage = async ({data: {id, text}}) => {
    try {
      if (!engine) engine = initialize().catch(error => { engine = undefined; throw error; });
      const rust = await engine;
      if (cache.has(text)) { self.postMessage({id, words: cache.get(text)}); return; }
      const bytes = encoder.encode(text), ptr = rust.buffer(2, bytes.length);
      new Uint8Array(rust.memory.buffer, ptr, bytes.length).set(bytes);
      const length = rust.convert();
      const output = decoder.decode(new Uint8Array(rust.memory.buffer, rust.output(), length));
      const words = output.split('\n').map(line => line.split('\t')).filter(row => row.length === 4);
      if (cache.size >= 100) cache.delete(cache.keys().next().value);
      cache.set(text, words);
      self.postMessage({id, words});
    } catch (error) { self.postMessage({id, error: error.message || String(error)}); }
  };
})();
