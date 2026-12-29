'use strict';
const $ = id => document.getElementById(id);
const element = (tag, text) => {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  return node;
};
const examples = [
  {jp:'電車に乗ろう', en:"Let’s take the train.", words:[['電車','でんしゃ','densha','train'],['に','に','ni','onto'],['乗ろう','のろう','norō','let’s ride']]},
  {jp:'今日はいい天気ですね',en:'It’s a lovely day today, isn’t it?',words:[['今日','きょう','kyō','today'],['は','は','wa','topic'],['いい','いい','ii','good'],['天気','てんき','tenki','weather'],['ですね','ですね','desu ne','isn’t it?']]},
  {jp:'また明日',en:'See you tomorrow.',words:[['また','また','mata','again'],['明日','あした','ashita','tomorrow']]},
  {jp:'少し待ってください',en:'Please wait a moment.',words:[['少し','すこし','sukoshi','a little'],['待って','まって','matte','wait'],['ください','ください','kudasai','please']]}
];
const icons = {
  Listen:'M3 10v4m4-9v14m5-17v20m5-15v10m4-7v4',
  Read:'M12 6Q7 3 2 5v15q5-2 10 1 5-3 10-1V5Q17 3 12 6v15',
  Library:'M4 4v16M9 4v16m5-15 6 15',
  Practice:'M3 7h15v13H3zM6 3h15v13M8 13l2 2 4-4'
};
for (const [name,path] of Object.entries(icons)) {
  const btn = element('button');
  btn.innerHTML = '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="'+path+'"/></svg>';
  btn.append(name);
  btn.onclick = () => navigate(name.toLowerCase());
  $(name.toLowerCase()).tab = btn;
  document.querySelector('nav').append(btn);
}
let timer;
function notify(text) {
  clearTimeout(timer);
  $('notice').textContent = text;
  $('notice').hidden = false;
  timer = setTimeout(() => $('notice').hidden = true, 3500);
}
let db = {saved:[], sessions:[]};
try { db = JSON.parse(localStorage.getItem('kiku-library-v1')) || db; }
catch { notify('Local storage unavailable. Export your phrases before leaving.'); }
function persist() {
  try { localStorage.setItem('kiku-library-v1',JSON.stringify(db)); return true; }
  catch { notify('Storage full or blocked. Changes are only available in this tab.'); return false; }
}
let current = examples[0], example = 0, recent = [], active = false, recording = null;
let lines = [], index = 0, session = null, deck = [], total = 0;
const colors = ['#79efcf','#ffbd7a','#b9c7ff','#ffa2c0','#86deff','#edee85'];
const bookmarked = line => db.saved.some(row => row.jp === line.jp);
function starLabels() {
  for (const [id,line] of [['star',current],['mark',lines[index]]]) {
    if (!line) continue;
    const saved = bookmarked(line);
    $(id).textContent = saved ? '★ Saved' : '☆ Save phrase';
    $(id).setAttribute('aria-pressed',saved);
  }
}
function toggle(line) {
  if (bookmarked(line)) db.saved = db.saved.filter(row => row.jp !== line.jp);
  else db.saved.unshift({...line});
  persist(); starLabels();
}
$('star').onclick = () => toggle(current);
$('mark').onclick = () => toggle(lines[index]);
async function render(target,line) {
  const container = element('div');
  target.replaceChildren(container);
  const surface = element('div',line.jp);
  surface.lang = 'ja'; surface.className = 'large';
  container.append(surface);
  if (line.en) container.append(element('p',line.en));
  let words = line.words;
  if (!words) {
    const msg = element('p','Loading readings… First download is 38 MB.');
    container.append(msg);
    try { words = await readJapanese(line.jp); }
    catch (error) { msg.textContent = error.message + ' Try reopening the phrase online.'; return; }
    msg.remove();
  }
  if (!words.length || !container.isConnected) return;
  const grid = element('div');
  grid.className = 'words';
  words.forEach((row,i) => {
    const word = element('div');
    word.className = 'word'; word.style.color = colors[i % colors.length];
    row.forEach((item,j) => {
      const span = element(j ? 'span':'b',item);
      if (j<2) span.lang = 'ja';
      word.append(span);
    });
    grid.append(word);
  });
  surface.replaceWith(grid);
}
function show(line,label) {
  current = line;
  $('badge').textContent = label;
  render($('phrase'),line);
  starLabels();
}
function speak(line) {
  const utterance = new SpeechSynthesisUtterance(line.jp);
  utterance.lang = 'ja-JP'; utterance.rate = .88;
  utterance.onerror = e => { if (!['canceled','interrupted'].includes(e.error)) notify('A Japanese voice is unavailable on this device.'); };
  speechSynthesis.cancel(); speechSynthesis.speak(utterance);
}
if (!window.speechSynthesis || !window.SpeechSynthesisUtterance) $('speak').hidden = $('voice').hidden = true;
$('speak').onclick = () => speak(current);
$('voice').onclick = () => { player.pause(); speak(lines[index]); };
$('next').onclick = () => show(examples[example = (example+1)%examples.length],'Example');
function item(parent,title,subtitle,open,remove) {
  const row = element('div'), button = element('button',title);
  row.className = 'item';
  button.onclick = open;
  if (subtitle) button.append(element('small',subtitle));
  row.append(button);
  if (remove) {
    const del = element('button','Remove');
    del.onclick = () => { if (confirm('Remove “'+title.slice(0,60)+'” from KotoBar?')) { remove(); persist(); library(); starLabels(); } };
    row.append(del);
  }
  parent.append(row);
}
function historyList() {
  $('recent').replaceChildren(); $('clear').hidden = !recent.length;
  for (const line of recent) item($('recent'),line.jp,'',()=>show(line,'Recent'));
  if (!recent.length) $('recent').append(element('p','Confirmed captions appear here. Use Record text to keep a transcript.'));
}
$('clear').onclick = () => { recent=[]; historyList(); };
function controls() {
  $('start').textContent = active ? 'Stop' : 'Start listening';
  $('start').setAttribute('aria-pressed', active);
  $('source').disabled = $('speak').disabled = $('next').disabled = active;
  $('record').setAttribute('aria-pressed',!!recording);
  $('record').textContent = recording ? 'Save · '+recording.lines.length : 'Record text';
}
function saveRecording() {
  const count = recording.lines.length;
  recording = null;
  if (!count) notify('No confirmed speech to save.');
  else if (persist()) notify('Saved '+count+' lines to Library.');
  controls();
}
function start() {
  window.speechSynthesis?.cancel();
  active = true; controls();
  capture.start($('source').value,(jp,final) => {
    if (!final) { $('status').textContent = jp; return; }
    const line = {jp};
    show(line,'Live');
    $('status').textContent = 'Listening for Japanese…';
    recent = [line,...recent.slice(0,29)]; historyList();
    if (recording) {
      if (!recording.lines.length) db.sessions.unshift(recording);
      recording.lines.push(line); persist(); controls();
    }
  }, message => $('status').textContent = message, error => {
    active = false;
    if (recording) saveRecording();
    $('status').textContent = error || 'Listening stopped.';
    controls();
  });
}
$('start').onclick = () => active ? capture.stop() : start();
$('record').onclick = () => {
  if (recording) return saveRecording();
  recording = {name:new Date().toLocaleString(),lines:[]};
  if (!active) start(); else controls();
};
if (!capture.supported) {
  $('recentsHeading').hidden = $('recent').hidden = true;
  $('start').hidden = $('source').hidden = $('record').hidden = true;
  $('privacy').textContent = 'Speech recognition is unavailable here. Open Read to study Japanese text or import captions.';
} else if (capture.tabSupported) {
  $('source').add(new Option('Browser tab','tab'));
  $('source').onchange = () => $('privacy').textContent = ($('source').value==='tab' ?
    'Select a tab and share its audio. Protected video may block playback.' : 'Play Japanese on a nearby speaker.')+
    ' Your browser may send audio to its speech service. Keep KotoBar open.';
}
function parse(text) {
  const rows = text.replace(/^\uFEFF/,'').replace(/\r/g,'').split('\n');
  if (['Kiku transcript','KotoBar transcript'].includes(rows[0].trim())) {
    const result = [];
    for (const row of rows) {
      if (row.startsWith('Japanese\t') && row.slice(9).trim()) result.push({jp:row.slice(9).trim()});
      if (row.startsWith('English\t') && result.length) result.at(-1).en = row.slice(8).trim();
    }
    return result;
  }
  const cues = rows.some(r=>r.includes('-->'));
  const result = [];
  for (const block of (cues ? rows.join('\n').split(/\n\s*\n/) : rows)) {
    const parts = block.split('\n');
    const time = parts.findIndex(r=>r.includes('-->'));
    if (cues && time<0) continue;
    const plain = parts.slice(time+1).map(r=>r.replace(/<[^>]*>/g,'').trim()).filter(Boolean);
    const jp = plain.filter(r=>/[ぁ-ヿ一-鿿々]/u.test(r)).join('');
    if (!jp) continue;
    const en = plain.filter(r=>!/[ぁ-ヿ一-鿿々]/u.test(r)).join(' ');
    const line = {jp,en};
    if (cues) {
      const stamp = parts[time].split('-->')[0].trim().replace(',','.');
      if (/^(?:\d+:)?\d{2}:\d{2}(?:\.\d+)?$/.test(stamp))
        line.at = stamp.split(':').reduce((seconds,n)=>seconds*60+Number(n),0);
    }
    result.push(line);
  }
  return result;
}
const player = $('player');
let videoURL = '';
function detach() {
  if (!videoURL) return;
  $('page').style.visibility = '';
  player.pause(); player.removeAttribute('src'); player.load();
  URL.revokeObjectURL(videoURL); videoURL = '';
  player.hidden = $('detach').hidden = true;
  $('videoFile').textContent = 'Add local video';
}
$('detach').onclick = detach;
$('videoFile').onclick = () => $('videoInput').click();
$('videoInput').onchange = event => {
  const file = event.target.files[0];
  if (!file) return;
  event.target.value = '';
  detach();
  videoURL = URL.createObjectURL(file);
  player.src = videoURL;
  player.hidden = $('detach').hidden = false;
  $('videoFile').textContent = 'Change video';
  player.scrollIntoView({block:'nearest'});
};
player.onerror = () => {
  if (videoURL) { detach(); notify('Cannot play this video. Try a format your browser supports.'); }
};
player.onloadedmetadata = () => {
  if (videoURL && index) player.currentTime = lines[index].at;
};
function syncVideo() {
  if (!videoURL || !player.readyState) return;
  let low = 0, high = lines.length;
  while (low < high) {
    const mid = (low+high) >> 1;
    if (lines[mid].at <= player.currentTime) low = mid+1;
    else high = mid;
  }
  const next = Math.max(0,low-1);
  if (index !== next) { index = next; page(); }
  $('page').style.visibility = low ? '' : 'hidden';
}
player.ontimeupdate = player.onseeked = syncVideo;
function step(delta) {
  index += delta;
  if (videoURL) player.currentTime = lines[index].at;
  page();
}
function page() {
  $('page').style.visibility = '';
  if (session && session.position !== index) { session.position = index; persist(); }
  $('position').textContent = (index+1)+' / '+lines.length;
  $('prev').disabled = !index;
  $('forward').disabled = index === lines.length-1;
  $('save').hidden = !!session;
  $('book').hidden = false;
  render($('page'),lines[index]); starLabels();
}
function openLines(input,stored=null,startAt=0) {
  if (!input.length) return notify('No Japanese found. Try Japanese text, SRT, VTT or a KotoBar transcript.');
  detach();
  $('watch').hidden = !input.every((row,i)=>Number.isFinite(row.at) && (!i || row.at>=input[i-1].at));
  lines = input; session = stored; index = startAt;
  navigate('read'); page();
  $('book').scrollIntoView({block:'nearest'});
}
$('prev').onclick = () => step(-1);
$('forward').onclick = () => step(1);
$('parse').onclick = () => openLines(parse($('text').value));
$('file').onclick = () => $('upload').click();
$('upload').onchange = async event => {
  const file = event.target.files[0]; if (!file) return;
  event.target.value = '';
  if (file.size>2000000) return notify('Please select a file under 2 MB.');
  $('parse').disabled = true;
  try {
    const content = await file.text();
    $('text').value = content;
    openLines(parse(content));
  }
  catch { notify('Could not read this file. Try a UTF-8 text file.'); }
  finally { $('parse').disabled = false; }
};
$('save').onclick = () => {
  session = {name:lines[0].jp.slice(0,38),lines,position:index};
  db.sessions.unshift(session);
  if (persist()) notify('Session saved in Library.');
  $('save').hidden = true;
};
function library() {
  const query = $('search').value.trim().toLowerCase();
  const matches = line => [line.jp,line.en,...(line.words||[]).flat()].join(' ').toLowerCase().includes(query);
  $('saved').replaceChildren(); $('sessions').replaceChildren();
  $('export').hidden = !db.saved.length;
  for (const line of db.saved.filter(matches)) item($('saved'),line.jp,line.en,()=>openLines([line]),()=>toggle(line));
  for (const s of db.sessions) {
    const match = query ? s.lines.findIndex(matches) : -1;
    if (match<0 && !s.name.toLowerCase().includes(query)) continue;
    item($('sessions'),s.name,match>=0 ? s.lines[match].jp : s.lines.length+' lines · Resume at '+((s.position||0)+1),
      ()=>openLines(s.lines,match>=0 ? null : s,match>=0 ? match : s.position||0),
      ()=>{ db.sessions.splice(db.sessions.indexOf(s),1); if (s===session) {session=null; $('save').hidden=false;} });
  }
  if (!$('saved').childElementCount) $('saved').append(element('p',query?'No matching phrases.':'Use the star in Listen or Read to start a deck.'));
  if (!$('sessions').childElementCount) $('sessions').append(element('p',query?'No matching sessions.':'Record live captions or save a session in Read.'));
}
$('search').oninput = library;
$('export').onclick = async () => {
  const button = $('export'); button.disabled = true; button.textContent='Preparing…';
  try {
    const rows = [];
    const cell = s=>s.replace(/[\t\r\n]/g,' ').replace(/^[=+@-]/,"'$&");
    for (const line of db.saved.slice()) {
      const words = line.words || await readJapanese(line.jp);
      rows.push([line.jp,[words.map(w=>w[1]).join(' '),words.map(w=>w[2]).join(' '),line.en || words.map(w=>w[3]).filter(Boolean).join(' · ')].join(' / ')].map(cell).join('\t'));
    }
    const link = element('a'); link.download = 'KotoBar.tsv';
    link.href = URL.createObjectURL(new Blob([rows.join('\n')],{type:'text/tab-separated-values;charset=utf-8'}));
    document.body.append(link); link.click(); link.remove(); setTimeout(()=>URL.revokeObjectURL(link.href),60000);
  } catch { notify('Connect to download the dictionary and try again.'); }
  finally { button.disabled = false; button.textContent='Export cards'; }
};
let pro = false, scheduled = false;
async function activatePro(token) {
  try {
    if (!await validLicense(token)) return notify('Check your license key and try again.');
    pro = true;
    $('activation').hidden = true;
    $('license').value = '';
    $('reviewMode').hidden = false;
    db.license = token;
    persist();
  } catch { notify('License verification requires a modern browser and a secure connection.'); }
}
$('activate').onclick = () => activatePro($('license').value.trim());
if (db.license) activatePro(db.license);
$('scheduled').onchange = () => practice();
function practice() {
  scheduled = pro && $('scheduled').checked;
  deck = (db.saved.length ? db.saved : examples).slice();
  if (scheduled) deck = db.saved.filter(line => !line.due || line.due <= Date.now());
  total = deck.length;
  $('deck').textContent = db.saved.length ? 'Your saved phrases' : 'Example deck · Save phrases to build your own.';
  if (scheduled) $('deck').textContent = !db.saved.length ? 'Star a phrase to start reviewing.' :
    deck.length ? 'Due now. Choose Got it to increase the review interval.' :
    'Next review: '+new Date(Math.min(...db.saved.map(line=>line.due))).toLocaleString();
  question();
}
function question() {
  $('count').textContent = (total-deck.length)+' / '+total+' learned';
  $('ratings').hidden = true; $('flip').hidden = false;
  $('flip').textContent = deck.length ? 'Reveal answer' : 'Practice again';
  const prompt = element('div',deck.length ? deck[0].jp : 'Round complete!');
  prompt.className = 'large'; if (deck.length) prompt.lang = 'ja';
  $('card').replaceChildren(prompt);
}
$('flip').onclick = () => {
  if (!deck.length) return practice();
  render($('card'),deck[0]); $('flip').hidden = true; $('ratings').hidden = false;
};
$('again').onclick = () => { if (scheduled) { ratePhrase(deck[0],false); persist(); } deck.push(deck.shift()); question(); };
$('got').onclick = () => { if (scheduled) { ratePhrase(deck[0],true); persist(); } deck.shift(); question(); };
function navigate(id) {
  if (id !== 'read' && videoURL) player.pause();
  if (id!== 'listen' && active) capture.stop();
  window.speechSynthesis?.cancel();
  for (const section of document.querySelectorAll('main section')) {
    section.hidden = section.id !== id;
    if (section.hidden) section.tab.removeAttribute('aria-current');
    else section.tab.setAttribute('aria-current','page');
  }
  if (id==='library') library();
  if (id==='practice') practice();
  window.scrollTo(0,0);
}
$('help').onclick = () => document.querySelector('dialog').showModal();
$('close').onclick = () => document.querySelector('dialog').close();
show(current,'Example'); historyList(); navigate('listen');
if ('serviceWorker' in navigator) navigator.serviceWorker.register('./sw.js').then(() => {
  $('offline').textContent = 'After the first online lookup, KotoBar caches the reader for offline use when storage allows. Live captions may still need internet.';
}).catch(()=> $('offline').textContent='Offline storage is unavailable in this browser.');
