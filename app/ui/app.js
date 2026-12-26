'use strict';

const $ = id => document.getElementById(id);
const NAMES = { ar: 'Arabic', en: 'English', fr: 'French', zh: 'Chinese', es: 'Spanish', de: 'German', pt: 'Portuguese', ru: 'Russian',
  ja: 'Japanese', ko: 'Korean', it: 'Italian', tr: 'Turkish', hi: 'Hindi', ur: 'Urdu', fa: 'Persian', id: 'Indonesian', nl: 'Dutch', pl: 'Polish' };
const BASE = ['ar', 'en', 'fr']; // these three share one offline pack
const RTL = ['ar', 'ur', 'fa'];
const dirOf = l => (RTL.includes(l) ? 'rtl' : 'ltr');
const PROJECT = 'https://github.com/xScropy/lingoverto';
let settings = {};
let voices = [];

async function api(cmd, body = {}) {
  const r = await fetch('/api/' + cmd, { method: 'POST', body: JSON.stringify(body) });
  if (!r.ok) throw new Error(await r.text());
  return r.headers.get('Content-Type').startsWith('application/json') ? r.json() : r.blob();
}
const win = (what, extra = {}) => api('window', { do: what, ...extra });

function el(tag, props = {}, ...kids) {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids.filter(k => k != null && k !== ''));
  return e;
}
function icon(name) {
  const t = document.createElement('template');
  t.innerHTML = `<svg><use href="#i-${name}"/></svg>`;
  return t.content.firstChild;
}

// ---- Translating a word or sentence ----------------------------------------

let run = 0;              // number of the current request; older replies are ignored
let current = null;       // { text, from, to, result, audio }
const chosenTo = {};      // target language picked by hand, per source language

function target(from) {
  const to = chosenTo[from] || (from === settings.first ? settings.second : settings.first);
  return to !== from ? to : from === 'en' ? 'ar' : 'en';
}
const steps = (from, to) => (from === 'en' || to === 'en' ? [from + to] : [from + 'en', 'en' + to]);
const offlineSentences = (from, to) => steps(from, to).every(p => settings.models.includes(p));
const packOf = l => (BASE.includes(l) ? 'base' : l);
const hasWords = l => settings.dictionaries.includes(packOf(l));
const offlineWords = (from, to) => hasWords(from) && hasWords(to);
const offlinePair = (from, to) => offlineSentences(from, to) || offlineWords(from, to);

// Explains why nothing can be translated right now, or returns null.
function obstacle(from, to) {
  if (settings.online || offlinePair(from, to)) return null;
  const missing = [...new Set([from, to].filter(l => !hasWords(l) || !steps(l, 'en').every(p => l === 'en' || settings.models.includes(p))).map(packOf))];
  const names = missing.map(c => (c === 'base' ? 'Arabic, English and French' : NAMES[c])).join(' and ');
  const packs = settings.packs.filter(p => missing.includes(p.code));
  return [`To translate this without internet, download ${names} (${megabytes(packs.reduce((n, p) => n + p.size, 0))}). Or use online translation, which sends the text you look up to MyMemory.`,
    el('button', { className: 'solid', textContent: 'Offline languages', onclick: () => panel('settings', 'offline') }),
    el('button', { textContent: 'Use online', onclick: async () => { await change({ online: true }); doc ? translateDoc() : translate(); } })];
}
const megabytes = n => `${Math.max(1, Math.round(n / 1e6))} MB`;

// Ignores case, accents, vowel marks, punctuation and spelling variants.
function plain(s) {
  return s.normalize('NFD').replace(/[\u0300-\u036f\u064b-\u065f\u0670\u0640]/g, '').toLowerCase()
    .replace(/ٱ/g, 'ا').replace(/ى/g, 'ي').replace(/ة/g, 'ه').replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
}

function setResult(text, origin, { waiting = false, lang } = {}) {
  $('answer').hidden = false;
  const r = $('result');
  r.textContent = text;
  r.lang = waiting ? 'en' : lang;
  r.className = waiting ? 'waiting' : text.length > 90 ? 'long' : '';
  $('origin').textContent = origin;
  for (const id of ['copy', 'say-result']) $(id).hidden = waiting;
  if (!waiting) current.result = text;
}

function note(text, ...buttons) {
  $('note').hidden = !text;
  $('note').replaceChildren(text || '', ...(buttons.length ? [el('br'), ...buttons] : []));
}

function clear() {
  for (const id of ['answer', 'check', 'links', 'say-source', 'accents']) $(id).hidden = true;
  $('dictionary').replaceChildren();
  $('check').replaceChildren();
  note('');
}

async function translate() {
  const id = ++run;
  const text = $('text').value.trim();
  stopSound();
  if (!text) {
    current = null;
    clear();
    $('from').options[0].textContent = 'Detect language';
    return;
  }
  const manual = $('from').value;
  const from = manual === 'auto' ? await api('detect', { text }) : manual;
  if (id !== run) return;
  const to = target(from);
  clear();
  current = { text, from, to, result: '' };
  $('from').options[0].textContent = `${NAMES[from]} (detected)`;
  $('to').value = to;
  $('text').lang = from;
  $('say-source').hidden = false;
  showLinks(text, from, to);

  if (from === 'en') showAccents(id, text, from);
  const problem = obstacle(from, to);
  if (problem) return note(...problem);
  if (!offlinePair(from, to)) return translateOnline(id);

  const words = text.split(/\s+/).length;
  let known = [];
  if (words <= 4 && text.length <= 60) {
    const found = await api('lookup', { text, from, to });
    if (id !== run) return;
    known = found.sections.flatMap(s => s.groups.flatMap(g => g.items.map(i => i.text)));
    showDictionary(found, from, to);
    const best = found.sections.find(s => s.groups.length);
    if (best) {
      const items = best.groups.flatMap(g => g.items).sort((a, b) => b.score - a.score);
      setResult([...new Set(items.slice(0, 3).map(i => i.text))].join(to === 'ar' ? '، ' : ', '), 'Offline dictionary', { lang: to });
    } else if (found.suggestions.length) {
      const hint = manual === 'auto' ? `Not an ${NAMES[from]} word I know. For another language, choose it at the top left. Did you mean:` : 'Did you mean:';
      note(hint.replace('an French', 'a French'), ...found.suggestions.map(w => el('button', { textContent: w, onclick: () => setText(w) })));
    }
  }
  if (!current.result && !offlineSentences(from, to)) {
    // Only the dictionary is installed, and it does not know this text.
    if (settings.online) return translateOnline(id);
    return note('Not in the offline dictionary. Install the complete pack in Settings, or turn on online translation.');
  }
  const online = settings.online ? checkOnline(id, known) : null;
  if (!current.result) {
    setResult('Translating…', '', { waiting: true });
    try {
      const [t] = await MT.translate([text], from, to);
      if (id !== run) return;
      setResult(t, 'Offline translation', { lang: to });
    } catch (e) {
      if (id !== run) return;
      $('answer').hidden = true;
      note(e.message);
    }
    current.offlineDone?.();
  }
  await online;
}

// Languages without offline support: the online answer is the only one.
async function translateOnline(id) {
  const { text, from, to } = current;
  setResult('Translating…', '', { waiting: true });
  if (text.split(/\s+/).length <= 3 && text.length <= 40) {
    onlineWord(id, text, from);
    try {
      const { items } = await api('word-translation', { text, from, to });
      if (id !== run) return;
      const main = items.filter(i => i[1] === items[0][1]).slice(0, 3).map(i => i[0]);
      setResult(main.join(['ar', 'ur', 'fa'].includes(to) ? '، ' : to === 'zh' || to === 'ja' ? '、' : ', '), 'Wiktionary, online', { lang: to });
      if (items.length > main.length || items[0][1]) {
        const word = { word: text, head: text, groups: [{ pos: '', items: items.map(i => ({ text: i[0], sense: i[1], roman: '', sources: ['Wiktionary'] })) }], defs: [] };
        $('dictionary').prepend(...sections([word], from, to));
      }
      return;
    } catch { /* not in Wiktionary: ask the translation service */ }
    if (id !== run) return;
  }
  try {
    const reply = await api('online', { text, from, to });
    if (id !== run) return;
    setResult(reply.text, `${reply.provider}, online`, { lang: to });
    const others = reply.alternatives.filter(a => plain(a) && plain(a) !== plain(reply.text) && a.length < 80);
    const distinct = others.filter((a, i) => others.findIndex(b => plain(b) === plain(a)) === i).slice(0, 5);
    if (distinct.length) {
      $('check').className = '';
      $('check').replaceChildren(el('span', { className: 'label', textContent: 'Other translations' }),
        el('div', { className: 'terms' }, ...distinct.map(a => el('span', { className: 'term' }, el('bdi', { lang: to, textContent: a })))));
      $('check').hidden = false;
    }
  } catch (e) {
    if (id !== run) return;
    $('answer').hidden = true;
    note(`${e.message}.`, el('button', { textContent: 'Try again', onclick: translate }));
  }
}

async function checkOnline(id, known) {
  const { text, from, to } = current;
  const box = $('check');
  const label = (kind, name, message) => {
    box.className = kind;
    box.replaceChildren(el('span', { className: 'label' }, name ? icon(name) : null, message));
    box.hidden = false;
  };
  label('', null, 'Checking online…');
  if (from === 'en' && !/\s/.test(text)) onlineWord(id, text, from);
  let reply;
  try {
    reply = await api('online', { text, from, to });
  } catch (e) {
    if (id === run) label('', null, `Online check unavailable: ${e.message}. Showing the offline answer.`);
    return;
  }
  if (id !== run) return;
  // The offline sentence may still be on its way; compare once it is there.
  if (!current.result) await new Promise(r => { current.offlineDone = r; });
  if (id !== run) return;
  if (!current.result) {
    box.hidden = true;
    note('');
    setResult(reply.text, reply.provider, { lang: to });
    return;
  }
  // One entry may list several words: "بيت، دار، مقر".
  // Small words around it do not matter: "and the book" confirms "book".
  const parts = t => [t, ...t.split(/[,،;؛/]/)].map(plain).flatMap(p => [p, p.replace(/^(and )?(the |a |an |to )?/, ''), p.replace(/^ال/, '')]).filter(Boolean);
  const offline = known.length ? known.map(plain) : [plain(current.result)];
  const agreed = [reply.text, ...reply.alternatives].find(t => parts(t).some(p => offline.includes(p)));
  if (agreed) {
    label('agrees', 'check', `${reply.provider} agrees`);
    if (known.length) box.append(el('p', { textContent: agreed, dir: 'auto', lang: to }));
    return;
  }
  label('differs', null, `${reply.provider} says`);
  const use = el('button', { className: 'more', textContent: 'Use this one' });
  use.onclick = () => { setResult(reply.text, reply.provider, { lang: to }); box.hidden = true; };
  box.append(el('p', { textContent: reply.text, dir: 'auto', lang: to }), use);
}

// Recorded pronunciation, and definitions for words the offline dictionary lacks.
async function onlineWord(id, text, lang) {
  try {
    const w = await api('word', { text, lang });
    if (id !== run) return;
    const shown = $('dictionary').querySelector('details');
    if (!shown) {
      const online = $('dictionary').children.length > 0; // translations are already there
      $('dictionary').append(el('div', { className: 'word' }, online ? null : el('h2', { textContent: text }),
        w.ipa ? el('span', { className: 'say', textContent: w.ipa }) : null,
        definitions(w.defs.map(([pos, gloss]) => ({ pos, gloss })), `Definitions from ${w.provider}`, !online)));
    }
  } catch { /* only an extra: the translation itself reports problems */ }
}

const POS = { adj: 'adjective', adv: 'adverb', intj: 'interjection', prep: 'preposition', conj: 'conjunction', pron: 'pronoun',
  det: 'determiner', name: 'proper noun', num: 'number', phrase: 'phrase', prep_phrase: 'phrase', proverb: 'proverb' };

function definitions(defs, title, open = false) {
  const list = el('ul', {}, ...defs.map(d => el('li', {},
    d.pos ? el('span', { className: 'pos', textContent: `${POS[d.pos] || d.pos} ` }) : null, d.gloss,
    d.example ? el('span', { className: 'example', dir: 'auto', textContent: d.example }) : null,
    d.example_tr ? el('span', { className: 'example', textContent: d.example_tr }) : null)));
  return el('details', { open }, el('summary', { textContent: title }), list);
}

function showDictionary(found, from, to) {
  $('dictionary').replaceChildren(...sections(found.sections, from, to));
}

function sections(list, from, to) {
  return list.map(s => {
    const box = el('div', { className: 'word' });
    box.append(el('h2', { textContent: s.head || s.word, dir: 'auto', lang: from }));
    const say = [s.ipa, s.roman].filter(Boolean).join('  ');
    if (say) box.append(el('span', { className: 'say', textContent: say }));
    for (const g of s.groups) {
      // Words that share a meaning stand together under it.
      const senses = new Map();
      for (const i of g.items) senses.set(i.sense, [...(senses.get(i.sense) || []), i]);
      const rows = [...senses].map(([sense, items]) => el('li', {},
        sense ? el('span', { className: 'sense', textContent: sense }) : null,
        el('span', { className: 'terms' }, ...items.map(i => el('span', { className: i.sources.length > 1 ? 'term sure' : 'term', title: `Found in ${i.sources.join(', ')}` },
          el('bdi', { lang: to, textContent: i.text }), i.roman ? el('span', { className: 'roman', textContent: i.roman }) : null)))));
      const list = el('ol', {}, ...rows.slice(0, 4));
      const group = el('div', { className: 'group' }, g.pos ? el('span', { className: 'pos', textContent: POS[g.pos] || g.pos }) : null, list);
      if (rows.length > 4) {
        const more = el('button', { className: 'more', textContent: `Show ${rows.length - 4} more meaning${rows.length > 5 ? 's' : ''}` });
        more.onclick = () => { list.append(...rows.slice(4)); more.remove(); };
        group.append(more);
      }
      box.append(group);
    }
    const sources = [...new Set(s.groups.flatMap(g => g.items.flatMap(i => i.sources.map(x => x.replace(/ \(.*/, '')))))];
    if (sources.length) box.append(el('small', { className: 'sources', textContent: `From ${sources.join(', ')}` }));
    if (s.defs.length) box.append(definitions(s.defs, 'Definitions and examples', !s.groups.length));
    return box;
  });
}

function showLinks(text, from, to) {
  const q = encodeURIComponent(text.slice(0, 1500));
  const reverso = ['ar', 'en', 'fr', 'zh', 'es', 'de', 'pt', 'ru', 'ja', 'ko', 'it', 'tr', 'nl', 'pl'];
  const google = l => (l === 'zh' ? 'zh-CN' : l);
  const pair = `${from}-${to}`;
  const word = text.split(/\s+/).length <= 4 && text.length <= 60;
  const all = [];
  if (word) {
    const almaany = { 'ar-en': 'en/dict/ar-en', 'en-ar': 'en/dict/ar-en', 'ar-fr': 'fr/dict/ar-fr', 'fr-ar': 'fr/dict/ar-fr' }[pair];
    if (almaany) all.push(['Almaany', `https://www.almaany.com/${almaany}/${q}/`]);
    if (reverso.includes(from) && reverso.includes(to)) {
      all.push(['Reverso', `https://context.reverso.net/translation/${NAMES[from]}-${NAMES[to]}/${q}`.toLowerCase()]);
    }
    all.push(['Wiktionary', `https://en.wiktionary.org/wiki/${q}`]);
    if (from === 'en') {
      all.push(['Cambridge', `https://dictionary.cambridge.org/search/direct/?datasetsearch=english&q=${q}`]);
      all.push(['Oxford', `https://www.oxfordlearnersdictionaries.com/search/english/?q=${q}`]);
      all.push(['Collins', `https://www.collinsdictionary.com/search/?dictCode=english&q=${q}`]);
      all.push(['Merriam-Webster', `https://www.merriam-webster.com/dictionary/${q}`]);
      all.push(['American Heritage', `https://www.ahdictionary.com/word/search.html?q=${q}`]);
    }
    if (from === 'fr') all.push(['Larousse', `https://www.larousse.fr/dictionnaires/francais/${q}`]);
    const wr = { 'en-ar': 'enar', 'ar-en': 'aren', 'en-fr': 'enfr', 'fr-en': 'fren', 'en-es': 'enes', 'es-en': 'esen', 'en-de': 'ende', 'de-en': 'deen',
      'en-it': 'enit', 'it-en': 'iten', 'en-pt': 'enpt', 'pt-en': 'pten', 'en-ru': 'enru', 'ru-en': 'ruen', 'en-zh': 'enzh', 'zh-en': 'zhen',
      'en-ja': 'enja', 'ja-en': 'jaen', 'en-ko': 'enko', 'ko-en': 'koen', 'en-tr': 'entr', 'tr-en': 'tren', 'en-pl': 'enpl', 'pl-en': 'plen',
      'en-nl': 'ennl', 'nl-en': 'nlen' }[pair];
    if (wr) all.push(['WordReference', `https://www.wordreference.com/${wr}/${q}`]);
  }
  const youglish = ['ar', 'en', 'fr', 'zh', 'es', 'de', 'pt', 'ru', 'ja', 'ko', 'it', 'tr', 'nl', 'pl'];
  if (word && youglish.includes(from)) all.push(['YouGlish', `https://youglish.com/pronounce/${q}/${NAMES[from].toLowerCase()}`]);
  all.push(['Google Translate', `https://translate.google.com/?sl=${google(from)}&tl=${google(to)}&text=${q}&op=translate`]);
  all.push(['DeepL', `https://www.deepl.com/translator#${from}/${to}/${q}`]);
  $('links').replaceChildren(...all.map(([n, url]) => el('button', { textContent: n, title: `Open in ${n}`, onclick: () => api('open', { url }) })));
  $('links').hidden = false;
}

function setText(t) {
  $('text').value = t;
  grow();
  translate();
}
function grow() {
  const t = $('text');
  t.style.height = 'auto';
  t.style.height = Math.min(t.scrollHeight, 132) + 'px';
}

// ---- Sound -----------------------------------------------------------------

let player = null;
function stopSound() {
  player?.pause();
  player = null;
  document.querySelectorAll('.playing').forEach(b => b.classList.remove('playing'));
}
async function playBlob(blob) {
  const src = URL.createObjectURL(blob);
  const a = (player = new Audio(src));
  a.onended = () => {
    URL.revokeObjectURL(src);
    if (player === a) stopSound();
  };
  await a.play();
}

const recordingsOf = new Map(); // "en:house" -> [{ accent, file }]
async function recordings(text, lang) {
  if (!settings.online || text.length > 40 || text.split(/\s+/).length > 2) return [];
  const id = `${lang}:${text}`;
  if (!recordingsOf.has(id)) recordingsOf.set(id, api('recordings', { text, lang }).catch(() => []));
  return recordingsOf.get(id);
}

// Best voice first: a person's recording, Google's voice, then the Windows voice.
async function speak(button, text, lang, file, accent = settings.english) {
  const again = button.classList.contains('playing');
  stopSound();
  if (again) return;
  button.classList.add('playing');
  const stillWanted = () => button.classList.contains('playing');
  if (!file) {
    const found = await recordings(text, lang);
    file = (found.find(r => r.accent.toLowerCase() === accent) || found[0])?.file;
  }
  const ways = [];
  if (settings.online && file) ways.push(() => api('recording', { file }));
  if (settings.online && text.length <= 1500) ways.push(() => api('google-voice', { text, lang, accent }));
  if (voices.includes(lang)) ways.push(() => api('speak', { text: text.slice(0, 3000), lang }));
  for (const way of ways) {
    try {
      const sound = await way();
      if (stillWanted()) await playBlob(sound);
      return;
    } catch (e) {
      if (e.name === 'AbortError') return; // stopped by the user
    }
  }
  stopSound();
  if (voices.includes(lang)) return note('The sound could not be played.');
  note(`Windows has no ${NAMES[lang]} voice. Turn on online translation to hear it, or add a voice under Speech and start the app again.`,
    el('button', { textContent: 'Open speech settings', onclick: () => api('open', { url: 'ms-settings:speech' }) }));
}

// British and American buttons under an English word.
async function showAccents(id, text, lang) {
  const found = (await recordings(text, lang)).filter(r => r.accent);
  if (id !== run || !found.length) return;
  $('accents').replaceChildren(...found.map(r => {
    const b = el('button', { title: `Recorded ${r.accent === 'UK' ? 'British' : 'American'} pronunciation` }, icon('sound'), r.accent);
    b.onclick = () => speak(b, text, lang, r.file, r.accent.toLowerCase());
    return b;
  }));
  $('accents').hidden = false;
}

// ---- Documents -------------------------------------------------------------

let doc = null; // { id, name, from, to, paragraphs, texts, job }
let docJob = 0;

function docStatus(text, error = false) {
  $('doc-status').textContent = text;
  $('doc-status').className = error ? 'error' : '';
}
function docView(on) {
  $('document').hidden = !on;
  $('card').hidden = on;
  $('from').value = 'auto';
  win(on ? 'document' : 'card');
}
function docButtons(state) {
  $('doc-open').hidden = $('doc-show').hidden = state !== 'saved';
  $('doc-cancel').textContent = state === 'working' ? 'Cancel' : 'Close file';
  win('busy', { on: state === 'working' });
}
function closeDoc() {
  docJob++;
  doc = null;
  win('busy', { on: false });
  $('doc-rows').replaceChildren();
  docView(false);
  $('from').options[0].textContent = 'Detect language';
  translate();
}

async function translateDoc() {
  const job = ++docJob;
  const d = doc;
  const { from, to, paragraphs } = d;
  const problem = obstacle(from, to);
  const online = !offlineSentences(from, to) || (settings.online && $('doc-online').checked);
  $('doc-online-label').hidden = !settings.online || !offlineSentences(from, to);
  d.texts = new Array(paragraphs.length);
  $('from').options[0].textContent = `${NAMES[from]} (detected)`;
  $('to').value = to;
  docButtons('working');
  $('doc-progress').value = 0;
  const cells = paragraphs.map(p => {
    const out = el('p', { lang: to, dir: dirOf(to) });
    return [el('div', { className: 'pair' }, el('p', { textContent: p, lang: from, dir: dirOf(from) }), out), out];
  });
  $('doc-rows').replaceChildren(...cells.map(c => c[0]));
  if (problem) {
    docButtons('stopped');
    $('doc-status').className = 'error';
    return $('doc-status').replaceChildren(problem[0], ' ', ...problem.slice(1));
  }

  const memory = new Map(); // repeated headers and labels are translated once
  try {
    for (let i = 0; i < paragraphs.length;) {
      const batch = [];
      let size = 0, end = i;
      while (end < paragraphs.length && (end === i || size + paragraphs[end].length < 1500)) size += paragraphs[end++].length;
      for (const p of paragraphs.slice(i, end)) if (!memory.has(p) && !batch.includes(p)) batch.push(p);
      docStatus(`Translating ${i + 1} of ${paragraphs.length}`);
      const done = online
        ? await Promise.all(batch.map(async text => (/\p{L}/u.test(text) ? (await api('online', { text, from, to })).text : text)))
        : batch.length ? await MT.translate(batch, from, to) : [];
      if (job !== docJob) return;
      batch.forEach((p, k) => memory.set(p, done[k]));
      for (; i < end; i++) cells[i][1].textContent = d.texts[i] = memory.get(paragraphs[i]);
      $('doc-progress').value = i / paragraphs.length;
    }
  } catch (e) {
    if (job !== docJob) return;
    docButtons('stopped');
    return docStatus(`${e.message}. Nothing was saved.`, true);
  }
  docStatus('Saving…');
  try {
    const name = await api('doc-save', { id: d.id, to, texts: d.texts });
    if (job !== docJob) return;
    docStatus(`Saved as ${name}, next to the original`);
    docButtons('saved');
  } catch (e) {
    if (job !== docJob) return;
    docButtons('stopped');
    docStatus(e.message, true);
  }
}

function openDoc(m) {
  doc = { ...m, to: target(m.from) };
  $('doc-name').textContent = m.name;
  $('doc-online').checked = false;
  docView(true);
  translateDoc();
}

// ---- Settings --------------------------------------------------------------

function applySettings(s) {
  settings = s;
  voices = s.voices;
  const root = document.documentElement;
  const theme = s.theme === 'auto' ? (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light') : s.theme;
  root.dataset.theme = theme;
  root.toggleAttribute('data-dark', theme === 'dark' || theme === 'black');
  root.dataset.accent = s.accent;
  root.dataset.font = s.arabic_font;
  $('s-accent').replaceChildren(...Object.entries(ACCENTS).map(([name, color]) => {
    const b = el('button', { type: 'button', title: name, onclick: () => change({ accent: name }) });
    b.style.setProperty('--dot', color);
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-label', name);
    b.setAttribute('aria-checked', name === s.accent);
    return b;
  }));
  $('s-size').value = s.text_size;
  $('s-width').value = s.width;
  $('s-font').value = s.arabic_font;
  $('s-english').value = s.english;
  $('s-about').textContent = `Lingoverto ${s.version}. `;
  $('w-offline-row').hidden = s.dictionaries.includes('base');
  showPacks();
  $('s-online').checked = s.online;
  $('s-auto').checked = s.autostart;
  for (const p of ['s', 'w']) {
    $(p + '-first').value = s.first;
    $(p + '-second').value = s.second;
  }
  $('s-theme').value = s.theme;
  $('s-key-state').textContent = s.deepl ? 'Saved. Save an empty box to remove it.' : '';
}
const ACCENTS = { teal: '#1a8a7d', blue: '#2f6fd6', violet: '#8257cf', rose: '#cc3d70', orange: '#d0621f', gray: '#6b7683' };

// ---- Offline languages -----------------------------------------------------

let packNow = null; // the pack being installed: { code, state, done, total }

function showPacks() {
  const rows = settings.packs.map(p => {
    const name = p.code === 'base' ? 'Arabic, English, French' : NAMES[p.code];
    const installed = settings.dictionaries.includes(p.code);
    const row = el('li', {}, el('span', { className: 'pack-name', textContent: name }));
    if (packNow?.code === p.code) {
      const done = packNow.done / packNow.total;
      row.append(el('span', { className: 'pack-info', textContent: packNow.state === 'installing' ? 'Installing…' : `${megabytes(packNow.done)} of ${megabytes(packNow.total)}` }),
        packNow.state === 'installing' ? null : el('button', { type: 'button', textContent: 'Stop', onclick: () => api('pack-cancel') }),
        el('progress', packNow.state === 'installing' ? {} : { value: done, max: 1 }));
    } else if (installed) {
      row.append(el('span', { className: 'pack-info installed' }, icon('check'), 'Works offline'),
        el('button', { type: 'button', textContent: 'Remove', disabled: !!packNow, onclick: () => removePack(p.code) }));
    } else {
      row.append(el('span', { className: 'pack-info', textContent: megabytes(p.size) }),
        el('button', { type: 'button', textContent: 'Download', disabled: !!packNow, onclick: () => downloadPack(p.code) }));
    }
    return row;
  });
  $('packs').replaceChildren(...rows);
}

function packNote(text) {
  $('pack-note').textContent = text;
  $('pack-note').hidden = !text;
}
async function downloadPack(code) {
  packNote('');
  try {
    await api('pack-download', { code });
  } catch (e) {
    packNote(e.message);
  }
}
async function removePack(code) {
  packNote('');
  try {
    applySettings(await api('pack-remove', { code }));
  } catch (e) {
    packNote(e.message);
    applySettings(await api('state'));
  }
  MT.forget();
}

async function packMessage(m) {
  if (m.state === 'checking') {
    panel('settings', 'offline');
    return packNote('Checking the file…');
  }
  const running = m.state === 'downloading' || m.state === 'installing';
  packNow = running ? m : null;
  if (running && m.state === 'installing') packNote('');
  if (!running) {
    MT.forget(); // the engine may hold files of the old pack
    applySettings(await api('state'));
    const name = m.code === 'base' ? 'Arabic, English and French' : NAMES[m.code];
    packNote(m.state === 'done' ? `${name}: ready to use without internet.` : m.state === 'cancelled' ? 'Stopped. Download continues where it stopped.' : m.error);
    if (m.state === 'done' && current && !doc) translate();
  } else showPacks();
}

async function change(values) {
  try {
    applySettings(await api('settings', values));
  } catch (e) {
    applySettings(await api('state'));
    $('s-key-state').textContent = e.message;
  }
}
function panel(which, section) {
  $('panel').hidden = !which;
  $('welcome').hidden = which !== 'welcome';
  $('settings').hidden = which !== 'settings';
  if (which !== 'settings') $('text').focus();
  fit();
  if (section) $(section).scrollIntoView();
  else $('panel').scrollTop = 0;
}

// ---- Wiring ----------------------------------------------------------------

function fit() {
  if (!$('document').hidden) return;
  const sheet = [$('welcome'), $('settings')].find(s => !$('panel').hidden && !s.hidden);
  win('height', { height: $('bar').offsetHeight + (sheet || $('card-inner')).offsetHeight + 2 });
}

// Messages from the program.
window.receive = m => {
  switch (m.type) {
    case 'text':
      if (!settings.welcomed) return;
      if (doc) closeDoc();
      panel(null);
      $('from').value = 'auto';
      setText((m.text || '').trim().slice(0, 5000));
      if (!m.text) note('No text was copied. Select some text first, or type here.');
      $('text').focus();
      break;
    case 'settings': panel('settings'); break;
    case 'drag': $('drop').hidden = !m.on; break;
    case 'pack': packMessage(m); break;
    case 'doc-loading':
      docJob++;
      doc = null;
      $('from').options[0].textContent = 'Detect language';
      $('doc-progress').value = 0;
      $('doc-online-label').hidden = true;
      panel(null);
      docView(true);
      $('doc-name').textContent = m.name;
      $('doc-rows').replaceChildren();
      docButtons('working');
      docStatus('Reading the file…');
      break;
    case 'doc': openDoc(m); break;
    case 'doc-error': docButtons('stopped'); docStatus(m.error, true); break;
    case 'hidden': stopSound(); break;
  }
};

$('from').append(new Option('Detect language', 'auto'));
for (const select of [$('from'), $('to'), ...document.querySelectorAll('.languages')]) {
  select.append(...Object.keys(NAMES).map(l => new Option(NAMES[l], l)));
}
// The two languages must differ; choosing one that is taken swaps them.
for (const p of ['s', 'w']) {
  const [first, second] = [$(p + '-first'), $(p + '-second')];
  const pick = changed => {
    if (first.value === second.value) (changed === first ? second : first).value = changed === first ? settings.first : settings.second;
    if (first.value === second.value) second.value = first.value === 'en' ? 'ar' : 'en';
    if (p === 's') change({ first: first.value, second: second.value });
  };
  first.onchange = () => pick(first);
  second.onchange = () => pick(second);
}
let typing = 0;
$('text').oninput = () => { grow(); clearTimeout(typing); typing = setTimeout(translate, current && !offlinePair(current.from, current.to) ? 800 : 350); };
$('from').onchange = () => {
  if (doc) {
    if ($('from').value !== 'auto') doc.from = $('from').value;
    if (doc.from === doc.to) doc.to = target(doc.from);
    translateDoc();
  } else translate();
};
$('to').onchange = () => {
  const to = $('to').value;
  const from = doc ? doc.from : current?.from || (to === settings.first ? settings.second : settings.first);
  if (to === from) { $('to').value = target(from); return; }
  chosenTo[from] = to;
  if (doc) { doc.to = to; translateDoc(); } else translate();
};
$('swap').onclick = () => {
  if (doc || !current?.result) return;
  const { from, to, result } = current;
  chosenTo[to] = from;
  $('from').value = to;
  // A dictionary answer lists several words; carry over only the first.
  setText(['Offline dictionary', 'Wiktionary, online'].includes($('origin').textContent) ? result.split(/[,،、]/)[0] : result);
};
$('copy').onclick = async () => {
  if (!(await api('copy', { text: current.result }))) return note('The clipboard is busy. Try again.');
  $('copy').replaceChildren(icon('check'));
  setTimeout(() => $('copy').replaceChildren(icon('copy')), 1200);
};
$('say-source').onclick = e => speak(e.currentTarget, current.text, current.from);
$('say-result').onclick = e => speak(e.currentTarget, current.result, current.to);
$('file').onclick = () => api('pick').catch(e => note(e.message));
$('close').onclick = () => win('hide');
$('gear').onclick = () => panel($('settings').hidden || $('panel').hidden ? 'settings' : null);
$('pin').onclick = () => {
  const on = $('pin').getAttribute('aria-pressed') !== 'true';
  $('pin').setAttribute('aria-pressed', on);
  win('pin', { on });
};
$('bar').onmousedown = e => { if (e.button === 0 && !e.target.closest('button, select')) win('drag'); };
$('doc-cancel').onclick = closeDoc;
$('doc-open').onclick = () => api('doc-open');
$('doc-show').onclick = () => api('doc-show');
$('doc-online').onchange = () => doc && translateDoc();
$('w-done').onclick = async () => {
  const wantsOffline = $('w-offline').checked && !$('w-offline-row').hidden;
  await change({ welcomed: true, first: $('w-first').value, second: $('w-second').value, online: $('w-online').checked, autostart: $('w-auto').checked });
  panel(null);
  if (wantsOffline) {
    panel('settings', 'offline');
    downloadPack('base');
  }
};
$('s-online').onchange = e => change({ online: e.target.checked });
$('s-auto').onchange = e => change({ autostart: e.target.checked });
$('s-size').onchange = e => change({ text_size: Number(e.target.value) });
$('s-width').onchange = e => change({ width: e.target.value });
$('s-english').onchange = e => change({ english: e.target.value });
$('s-font').onchange = e => change({ arabic_font: e.target.value });
$('s-theme').onchange = e => change({ theme: e.target.value });
$('s-deepl').onsubmit = e => {
  e.preventDefault();
  change({ deepl_key: $('s-key').value });
  $('s-key').value = '';
};
$('pack-file').onclick = () => api('pick').catch(e => packNote(e.message));
$('s-project').onclick = () => api('open', { url: PROJECT });
$('s-done').onclick = () => { panel(null); if (doc) return; translate(); };
document.onkeydown = e => {
  if (e.key !== 'Escape') return;
  if (!$('settings').hidden && !$('panel').hidden) panel(null);
  else win('hide');
};
matchMedia('(prefers-color-scheme: dark)').onchange = () => applySettings(settings);
new ResizeObserver(fit).observe($('card-inner'));

(async () => {
  applySettings(await api('state'));
  $('to').value = settings.first;
  if (!settings.welcomed) {
    // Suggest the language of Windows, unless it is English, the usual second language.
    const own = navigator.language.slice(0, 2);
    if (NAMES[own] && own !== 'en') $('w-first').value = own;
    panel('welcome');
  }
  $('text').focus();
  window.ipc.postMessage('ready');
})();
