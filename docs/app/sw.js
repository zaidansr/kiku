/* KotoBar's private app cache. Bump VERSION whenever the app shell changes. */
'use strict';
const VERSION = 'v5';
const PREFIX = 'kiku-reader-' + new URL(self.registration.scope).pathname + '-';
const SHELL = PREFIX + 'shell-' + VERSION;
// Dictionary filenames are immutable; keep their download across shell upgrades.
const DICTIONARY = PREFIX + 'dictionary-v1';
const SHELL_FILES = ['index.html', 'style.css', 'app.js', 'pro.js', 'reader.js', 'capture.js', 'manifest.webmanifest', 'icon-192.png', 'icon-512.png', 'credits.txt'];
const DICTIONARY_FILES = new Set(['dictionary/kotobar.wasm.gz', 'dictionary/readings.bin.gz', 'dictionary/matrix.bin.gz']);
const absolute = name => new URL(name, self.registration.scope).href;
const shellURLs = new Set(SHELL_FILES.map(absolute));
self.addEventListener('install', event => {
  event.waitUntil((async () => {
    const cache = await caches.open(SHELL);
    await cache.addAll(SHELL_FILES.map(absolute));
    await self.skipWaiting();
  })());
});
self.addEventListener('activate', event => {
  event.waitUntil((async () => {
    // Reuse the existing offline dictionary after the reader filename change.
    const dictionary = await caches.open(DICTIONARY);
    const oldReader = absolute('dictionary/kiku.wasm.gz');
    const reader = await dictionary.match(oldReader);
    if (reader) {
      await dictionary.put(absolute('dictionary/kotobar.wasm.gz'), reader);
      await dictionary.delete(oldReader);
    }
    const names = await caches.keys();
    await Promise.all(names.filter(name => name.startsWith(PREFIX) && name !== SHELL && name !== DICTIONARY).map(name => caches.delete(name)));
    await self.clients.claim();
  })());
});
self.addEventListener('fetch', event => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url), scope = new URL(self.registration.scope);
  if (url.origin !== scope.origin || !url.pathname.startsWith(scope.pathname)) return;
  const relative = url.pathname.slice(scope.pathname.length);
  if (DICTIONARY_FILES.has(relative)) {
    event.respondWith((async () => {
      const cache = await caches.open(DICTIONARY);
      const key = absolute(relative);
      const stored = await cache.match(key);
      if (stored) return stored;
      const response = await fetch(request);
      if (response.ok) {
        // Finish storing the full download even when the requesting worker closes.
        const saving = cache.put(key, response.clone()).catch(() => {});
        event.waitUntil(saving);
      }
      return response;
    })());
    return;
  }
  if (request.mode === 'navigate') {
    event.respondWith((async () => {
      try {
        const response = await fetch(request);
        if (response.ok) return response;
      } catch (_) {}
      return (await caches.open(SHELL)).match(absolute('index.html'));
    })());
    return;
  }
  if (shellURLs.has(url.href)) {
    event.respondWith((async () => (await (await caches.open(SHELL)).match(url.href)) || fetch(request))());
  }
});
