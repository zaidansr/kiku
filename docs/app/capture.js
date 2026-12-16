/* Japanese live captions. Speech recognition may use the browser vendor's service. */
(() => {
  'use strict';
  const Recognition = window.SpeechRecognition || window.webkitSpeechRecognition;
  const ua = navigator.userAgent || '';
  const chromium = /(?:Chrome|Chromium)\/(\d+)/.exec(ua);
  // There is no side-effect-free overload probe: older engines ignore the track
  // argument and open the microphone. Restrict this path to known desktop builds.
  const tabSupported = !!(Recognition && chromium && +chromium[1] >= 135 &&
    !/Android|iPhone|iPad|iPod|OPR\//.test(ua) && navigator.mediaDevices?.getDisplayMedia);
  let session = null;
  const errors = {
    'not-allowed': 'Microphone or speech recognition permission was denied. Allow access in browser settings and try again.',
    'service-not-allowed': 'Speech recognition is unavailable or blocked by browser settings.',
    'audio-capture': 'No usable audio input was found. Check your microphone or shared tab audio.',
    network: 'The speech recognition service could not connect. Check your connection and try again.',
    'language-not-supported': 'Japanese speech recognition is unavailable in this browser.',
    aborted: 'Speech recognition was interrupted. Start again to continue.'
  };

  function finish(s, message) {
    if (s.done) return;
    s.done = true;
    clearTimeout(s.timer);
    if (session === s) session = null;
    if (s.recognition) {
      s.recognition.onstart = s.recognition.onresult = s.recognition.onerror = s.recognition.onend = null;
      try { s.recognition.abort(); } catch (_) { /* Already ended. */ }
    }
    if (s.stream) s.stream.getTracks().forEach(track => {
      track.onended = null;
      track.stop();
    });
    s.onStop(message);
  }

  function listen(s) {
    if (s.done || session !== s) return;
    if (s.mode === 'tab' && s.track?.readyState !== 'live') {
      finish(s, 'Tab sharing ended. Start again to choose a tab.');
      return;
    }
    const recognition = new Recognition();
    s.recognition = recognition;
    recognition.lang = 'ja-JP';
    recognition.continuous = true;
    recognition.interimResults = true;
    recognition.maxAlternatives = 1;
    recognition.onstart = () => {
      if (s.done) return;
      s.startedAt = Date.now();
      s.onStatus(s.mode === 'tab' ? 'Listening to shared tab audio…' : 'Listening for Japanese…');
    };
    recognition.onresult = event => {
      if (s.done) return;
      s.emptyEnds = 0;
      for (let i = event.resultIndex; i < event.results.length; i++) {
        const result = event.results[i];
        const text = result[0]?.transcript?.trim();
        if (text) s.onResult(text, !!result.isFinal);
      }
    };
    recognition.onerror = event => {
      if (s.done) return;
      if (event.error === 'no-speech') {
        s.onStatus('Waiting for Japanese speech…');
        return;
      }
      finish(s, errors[event.error] || 'Speech recognition stopped. Please try again.');
    };
    recognition.onend = () => {
      if (s.done) return;
      // Browsers end recognition sessions themselves. Bound rapid failures to
      // avoid an endless restart loop or repeated permission prompts.
      if (!s.startedAt || Date.now() - s.startedAt < 1500) s.emptyEnds++;
      else s.emptyEnds = 0;
      s.startedAt = 0;
      if (s.emptyEnds >= 3) {
        finish(s, 'Speech recognition keeps stopping. Check browser permissions and start again.');
        return;
      }
      s.onStatus('Reconnecting speech recognition…');
      s.timer = setTimeout(() => listen(s), 400);
    };
    try {
      // Never retry the tab path without its audio track.
      if (s.mode === 'tab') recognition.start(s.track);
      else recognition.start();
    } catch (error) {
      finish(s, error.name === 'NotAllowedError' ? errors['not-allowed'] :
        'Speech recognition could not start. Check permissions and try again.');
    }
  }

  async function start(mode, onResult, onStatus, onStop) {
    if (session) finish(session);
    const s = { mode, onResult: typeof onResult === 'function' ? onResult : () => {},
      onStatus: typeof onStatus === 'function' ? onStatus : () => {},
      onStop: typeof onStop === 'function' ? onStop : () => {},
      emptyEnds: 0, startedAt: 0, done: false };
    session = s;
    if (!Recognition) return finish(s, 'This browser does not support live speech recognition. Try Safari or Chrome.');
    if (mode !== 'mic' && mode !== 'tab') return finish(s, 'Choose microphone or tab audio.');
    if (mode === 'tab') {
      if (!tabSupported) return finish(s, 'Tab audio requires desktop Chrome or Edge 135 or newer. Use microphone mode on this browser.');
      s.onStatus('Choose a browser tab and enable “Share tab audio”.');
      try {
        const stream = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: true,
          preferCurrentTab: false, systemAudio: 'exclude', selfBrowserSurface: 'exclude' });
        if (s.done || session !== s) {
          stream.getTracks().forEach(track => track.stop());
          return;
        }
        s.stream = stream;
        const video = stream.getVideoTracks()[0];
        const surface = video?.getSettings?.().displaySurface;
        if (surface && surface !== 'browser') return finish(s, 'Choose a browser tab with “Share tab audio” enabled.');
        s.track = stream.getAudioTracks().find(track => track.readyState === 'live');
        if (!s.track) return finish(s, 'No tab audio was shared. Start again, choose a tab, and enable “Share tab audio”.');
        stream.getTracks().forEach(track => { track.onended = () => finish(s, 'Tab sharing ended.'); });
      } catch (error) {
        if (s.done) return;
        return finish(s, error.name === 'NotAllowedError' ? 'Tab sharing was cancelled or denied. Start again when ready.' :
          'Tab audio could not be shared. Try microphone mode.');
      }
    }
    if (!s.done) {
      s.onStatus('Starting Japanese speech recognition…');
      listen(s);
    }
  }

  window.capture = { supported: !!Recognition, tabSupported, start,
    stop() { if (session) finish(session); } };
  window.addEventListener('pagehide', () => window.capture.stop());
})();
