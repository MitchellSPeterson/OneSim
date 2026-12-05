'use strict';

// Identical ordered lists captured from AVSpeechSynthesisVoice on iOS 26.5 and 27.2.
const nativeVoices = [
  ["com.apple.voice.super-compact.en-US.Samantha", "Samantha", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Albert", "Albert", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.BadNews", "Bad News", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Bahh", "Bahh", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Bells", "Bells", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Boing", "Boing", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Bubbles", "Bubbles", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Cellos", "Cellos", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Deranged", "Wobble", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Fred", "Fred", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.GoodNews", "Good News", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Hysterical", "Jester", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Junior", "Junior", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Kathy", "Kathy", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Organ", "Organ", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Princess", "Superstar", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Ralph", "Ralph", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Trinoids", "Trinoids", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Whisper", "Whisper", "Default", "en-US"],
  ["com.apple.speech.synthesis.voice.Zarvox", "Zarvox", "Default", "en-US"],
  ["com.apple.voice.super-compact.en-GB.Daniel", "Daniel", "Default", "en-GB"],
  ["com.apple.voice.super-compact.en-AU.Karen", "Karen", "Default", "en-AU"],
  ["com.apple.voice.super-compact.en-IE.Moira", "Moira", "Default", "en-IE"],
  ["com.apple.voice.super-compact.en-IN.Rishi", "Rishi", "Default", "en-IN"],
  ["com.apple.voice.super-compact.en-ZA.Tessa", "Tessa", "Default", "en-ZA"],
  ["com.apple.voice.super-compact.it-IT.Alice", "Alice", "Default", "it-IT"],
  ["com.apple.voice.super-compact.sv-SE.Alva", "Alva", "Default", "sv-SE"],
  ["com.apple.voice.super-compact.fr-CA.Amelie", "Amélie", "Default", "fr-CA"],
  ["com.apple.voice.super-compact.ms-MY.Amira", "Amira", "Default", "ms-MY"],
  ["com.apple.voice.super-compact.de-DE.Anna", "Anna", "Default", "de-DE"],
  ["com.apple.voice.super-compact.he-IL.Carmit", "Carmit", "Default", "he-IL"],
  ["com.apple.voice.super-compact.id-ID.Damayanti", "Damayanti", "Default", "id-ID"],
  ["com.apple.voice.super-compact.bg-BG.Daria", "Daria", "Default", "bg-BG"],
  ["com.apple.voice.super-compact.nl-BE.Ellen", "Ellen", "Default", "nl-BE"],
  ["com.apple.voice.super-compact.ro-RO.Ioana", "Ioana", "Default", "ro-RO"],
  ["com.apple.voice.super-compact.pt-PT.Joana", "Joana", "Default", "pt-PT"],
  ["com.apple.voice.super-compact.th-TH.Kanya", "Kanya", "Default", "th-TH"],
  ["com.apple.voice.super-compact.ja-JP.Kyoko", "Kyoko", "Default", "ja-JP"],
  ["com.apple.voice.super-compact.hr-HR.Lana", "Lana", "Default", "hr-HR"],
  ["com.apple.voice.super-compact.sk-SK.Laura", "Laura", "Default", "sk-SK"],
  ["com.apple.voice.super-compact.hi-IN.Lekha", "Lekha", "Default", "hi-IN"],
  ["com.apple.voice.super-compact.uk-UA.Lesya", "Lesya", "Default", "uk-UA"],
  ["com.apple.voice.super-compact.vi-VN.Linh", "Linh", "Default", "vi-VN"],
  ["com.apple.voice.super-compact.pt-BR.Luciana", "Luciana", "Default", "pt-BR"],
  ["com.apple.voice.super-compact.ar-001.Maged", "Majed", "Default", "ar-001"],
  ["com.apple.voice.super-compact.hu-HU.Mariska", "Tünde", "Default", "hu-HU"],
  ["com.apple.voice.super-compact.zh-TW.Meijia", "Meijia", "Default", "zh-TW"],
  ["com.apple.voice.super-compact.el-GR.Melina", "Melina", "Default", "el-GR"],
  ["com.apple.voice.super-compact.ru-RU.Milena", "Milena", "Default", "ru-RU"],
  ["com.apple.voice.super-compact.es-ES.Monica", "Mónica", "Default", "es-ES"],
  ["com.apple.voice.super-compact.ca-ES.Montserrat", "Montse", "Default", "ca-ES"],
  ["com.apple.voice.super-compact.nb-NO.Nora", "Nora", "Default", "nb-NO"],
  ["com.apple.voice.super-compact.es-MX.Paulina", "Paulina", "Default", "es-MX"],
  ["com.apple.voice.super-compact.da-DK.Sara", "Sara", "Default", "da-DK"],
  ["com.apple.voice.super-compact.fi-FI.Satu", "Satu", "Default", "fi-FI"],
  ["com.apple.voice.super-compact.zh-HK.Sinji", "Sinji", "Default", "yue-HK"],
  ["com.apple.voice.super-compact.fr-FR.Thomas", "Thomas", "Default", "fr-FR"],
  ["com.apple.voice.super-compact.sl-SI.Tina", "Tina", "Default", "sl-SI"],
  ["com.apple.voice.super-compact.zh-CN.Tingting", "Tingting", "Default", "zh-CN"],
  ["com.apple.voice.super-compact.nl-NL.Xander", "Xander", "Default", "nl-NL"],
  ["com.apple.voice.super-compact.tr-TR.Yelda", "Yelda", "Default", "tr-TR"],
  ["com.apple.voice.super-compact.ko-KR.Yuna", "Yuna", "Default", "ko-KR"],
  ["com.apple.voice.super-compact.pl-PL.Zosia", "Zosia", "Default", "pl-PL"],
  ["com.apple.voice.super-compact.cs-CZ.Zuzana", "Zuzana", "Default", "cs-CZ"],
  ["com.apple.voice.super-compact.ta-IN.Vani", "Vani", "Default", "ta-IN"],
  ["com.apple.voice.compact.kn-IN.Alpana", "Soumya", "Default", "kn-IN"],
  ["com.apple.voice.compact.te-IN.Geeta", "Geeta", "Default", "te-IN"],
  ["com.apple.voice.compact.bn-IN.Paya", "Piya", "Default", "bn-IN"],
].map(([identifier, name, quality, language]) => ({ identifier, name, quality, language }));

// One outstanding timer and a lazy segment iterator keep long utterances interruptible.
module.exports = function speech(rt, h, { emitOn, coded }) {
  let voices = nativeVoices;
  let current, tail, timer, paused = false, instant = false;
  const { setTimeout, clearTimeout } = h.node ?? globalThis;
  const emit = (event, id, extra) => emitOn('ExpoSpeech', 'Exponent.speaking' + event, { id, ...extra });
  function schedule(ms = 0) {
    if (current && !paused && timer === undefined) timer = setTimeout(step, ms);
  }
  function step() {
    timer = undefined;
    const job = current;
    if (!job || paused) return;
    if (!job.started) {
      job.started = true;
      emit('Started', job.id);
    }
    for (let count = 0; current === job && !paused && count < 64; count++) {
      const part = job.words.next();
      if (part.done) {
        current = job.next;
        if (!current) tail = undefined;
        emit('Done', job.id);
        break;
      }
      const { isWordLike, index, segment } = part.value;
      if (isWordLike) {
        emit('WillSayNextString', job.id, { charIndex: index, charLength: segment.length });
        if (current === job && !instant) {
          schedule(Math.ceil(segment.length * 65 / job.rate));
          return;
        }
      }
    }
    schedule();
  }
  const methods = {
    async speak(id, text, options) {
      if (typeof id !== 'string' || typeof text !== 'string') throw new TypeError('Expected string id and text');
      const { language, voice, rate } = options ?? {};
      if (voice != null && !voices.some(v => v.identifier === voice)) throw coded('ERR_INVALID_VOICE', 'Cannot find voice with identifier: ' + voice + '!');
      let segmenter;
      try { segmenter = new Intl.Segmenter(language || 'en', { granularity: 'word' }); }
      catch { segmenter = new Intl.Segmenter('en', { granularity: 'word' }); }
      const job = { id, rate: Math.max(0.01, Math.min(2, rate ?? 1)), words: segmenter.segment(text)[Symbol.iterator]() };
      if (tail) tail.next = job;
      else current = job;
      tail = job;
      schedule();
    },
    async getVoices() { return voices.map(v => ({ ...v })); },
    async isSpeaking() { return !!current; },
    async stop() {
      clearTimeout(timer);
      const job = current;
      timer = current = tail = undefined;
      paused = false;
      for (let cancelled = job; cancelled; cancelled = cancelled.next) emit('Stopped', cancelled.id);
    },
    async pause() {
      if (current) {
        paused = true;
        clearTimeout(timer);
        timer = undefined;
      }
    },
    async resume() { paused = false; schedule(); },
  };
  return {
    entries: [{ name: 'ExpoSpeech', package: 'expo-speech', kind: 'expo', status: 'implemented', events: ['Started', 'WillSayNextString', 'Done', 'Stopped', 'Error'].map(e => 'Exponent.speaking' + e), methods }],
    simulators: { speech(state) {
      if ('instant' in state) instant = !!state.instant;
      if (Array.isArray(state.voices)) voices = state.voices.map(v => ({ ...v }));
    } },
  };
};
