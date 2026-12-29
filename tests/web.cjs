const { chromium, webkit, devices } = require('playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const base = process.env.KOTOBAR_URL || 'http://127.0.0.1:8750/app/';
const out = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'kotobar-qa-'));
fs.mkdirSync(out, { recursive: true });
console.log('Test results', out);
const profiles = [
  ['desktop-webkit', webkit, { viewport: { width: 1280, height: 800 } }],
  ['iphone-webkit', webkit, devices['iPhone 13']],
  ['ipad-webkit', webkit, devices['iPad Pro 11']],
  ['android-chromium', chromium, devices['Pixel 7']],
  ['desktop-chromium', chromium, { viewport: { width: 1440, height: 1000 } }]
];
async function run(name, type, options) {
  const browser = await type.launch({ headless: true });
  const context = await browser.newContext(options);
  await context.addInitScript(() => {
    class MockRecognition {
      start(track) { this.track = track; window.testRecognition = this; setTimeout(() => this.onstart?.(), 0); }
      abort() {}
      stop() { this.onend?.(); }
    }
    window.SpeechRecognition = window.webkitSpeechRecognition = MockRecognition;
    window.emitJapanese = text => {
      const result = Object.assign([{ transcript: text, confidence: 0.99 }], { isFinal: true });
      window.testRecognition.onresult({ resultIndex: 0, results: [result] });
    };
  });
  const page = await context.newPage();
  page.setDefaultTimeout(30000);
  const errors = [], badResponses = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('response', r => { if (r.status() >= 400) badResponses.push(`${r.status()} ${r.url()}`); });
  async function nav(label) {
    await page.getByRole('navigation').getByRole('button', { name: label, exact: true }).click();
    assert(await page.locator('#' + label.toLowerCase()).isVisible(), `${label} visible`);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), `${label} has no horizontal overflow`);
  }
  try {
    await page.goto(base);
    await nav('Listen');
    await page.locator('#help').click();
    assert(await page.locator('dialog').isVisible());
    await page.locator('#close').click();
    await page.locator('#star').click();
    await nav('Read');
    await page.locator('#text').fill('今日はいい天気ですね。\n明日、学校に行きます。');
    await page.locator('#parse').click();
    await page.locator('#book').waitFor({ state: 'visible', timeout: 120000 });
    assert((await page.locator('#page').innerText()).includes('今日'), 'Japanese rendered');
    // Real reader worker, Wasm and dictionary must be used, never mocked.
    const words = await page.evaluate(() => readJapanese('学校に行きます。'));
    assert(words.length > 1 && words.some(w => w[1] && w[2] && w[3]), 'dictionary readings, romanization and meanings');
    await page.waitForSelector('#page .word');
    await page.locator('#mark').click();
    await page.locator('#save').click();
    await nav('Library');
    assert((await page.locator('#saved').innerText()).includes('今日'), 'saved reading phrase');
    assert(await page.locator('#sessions button').count() > 0, 'saved session available');
    await page.locator('#sessions button').first().click();
    await page.locator('#book').waitFor({ state: 'visible' });
    await nav('Practice');
    await page.locator('#flip').click();
    assert(await page.locator('#ratings').isVisible());
    await page.locator('#again').click();
    await page.locator('#flip').click();
    await page.locator('#got').click();
    await nav('Listen');
    await page.locator('#record').click();
    await page.waitForFunction(() => !!window.testRecognition);
    await page.evaluate(() => emitJapanese('日本語を勉強しています。'));
    await page.waitForFunction(() => document.querySelector('#recent').textContent.includes('日本語'));
    await page.locator('#start').click();
    if (await page.locator('#record').getAttribute('aria-pressed') === 'true') await page.locator('#record').click();
    await nav('Library');
    await page.locator('#sessions .item > button').first().click();
    await page.locator('#book').waitFor({ state: 'visible' });
    assert((await page.locator('#page').innerText()).includes('日本語'), 'recording persisted and reopens');
    await page.reload();
    await nav('Library');
    assert((await page.locator('#saved').innerText()).includes('今日'), 'saved phrase survives reload');
    await page.screenshot({ path: path.join(out, `${name}.png`), fullPage: true });
    assert.deepEqual(errors, [], 'no page errors');
    assert.deepEqual(badResponses, [], 'no HTTP errors');
    return { name, pass: true, words: words.length, errors, badResponses };
  } catch (error) {
    await page.screenshot({ path: path.join(out, `${name}-failed.png`), fullPage: true }).catch(() => {});
    return { name, pass: false, error: error.stack, errors, badResponses };
  } finally { await browser.close(); }
}
(async () => {
  const root = path.resolve(__dirname, '../docs');
  const mime = { '.html':'text/html', '.js':'text/javascript', '.css':'text/css', '.webmanifest':'application/manifest+json', '.png':'image/png' };
  const server = require('node:http').createServer((req,res) => {
    const requested = decodeURIComponent(new URL(req.url, base).pathname);
    const filename = path.resolve(root, '.' + requested + (requested.endsWith('/') ? 'index.html' : ''));
    if (!filename.startsWith(root + path.sep)) { res.writeHead(403); return res.end(); }
    fs.readFile(filename, (err,data) => {
      res.writeHead(err ? 404 : 200, { 'Content-Type': mime[path.extname(filename)] || 'application/octet-stream' });
      res.end(err ? 'Not found' : data);
    });
  });
  await new Promise(resolve => server.listen(8750, '127.0.0.1', resolve));
  const results = [];
  for (const profile of profiles) {
    try { results.push(await run(...profile)); }
    catch (error) { results.push({ name: profile[0], pass: false, error: error.stack }); }
    console.log(JSON.stringify(results.at(-1)));
  }
  fs.writeFileSync(path.join(out, 'report.json'), JSON.stringify(results, null, 2));
  server.close();
  if (results.some(r => !r.pass)) process.exitCode = 1;
})();
