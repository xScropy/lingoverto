// Offline sentence translation: runs Mozilla's models with the Bergamot engine in a worker.
'use strict';

const MT = (() => {
  const IDLE_MS = 2 * 60 * 1000;
  let worker = null, models = new Map(), waiting = new Map(), nextId = 0, idle = 0, running = 0;

  function stop(reason) {
    worker?.terminate();
    worker = null;
    models = new Map();
    for (const { reject } of waiting.values()) reject(new Error(reason));
    waiting = new Map();
  }

  function call(name, ...args) {
    return new Promise((resolve, reject) => {
      const id = ++nextId;
      waiting.set(id, { resolve, reject });
      worker.postMessage({ id, name, args });
    });
  }

  function start() {
    if (worker) return;
    worker = new Worker('/mt/translator-worker.js');
    worker.onmessage = ({ data: { id, result, error } }) => {
      const w = waiting.get(id);
      waiting.delete(id);
      if (error) w?.reject(new Error(error.message || 'The offline translator failed'));
      else w?.resolve(result);
    };
    worker.onerror = () => stop('The offline translator failed');
    models.set('engine', call('initialize', { cacheSize: 0 }));
  }

  async function file(path) {
    const r = await fetch('/models/' + path);
    if (!r.ok) throw new Error('The offline files are incomplete. Remove the language in Settings and download it again.');
    return r.arrayBuffer();
  }

  function load(from, to) {
    const pair = from + to;
    if (!models.has(pair)) {
      models.set(pair, (async () => {
        await models.get('engine');
        const [model, shortlist, ...vocabs] = await Promise.all([
          file(`${pair}/model.${pair}.intgemm.alphas.bin`),
          file(`${pair}/lex.50.50.${pair}.s2t.bin`),
          // Some languages have one vocabulary for each side.
          ...(['zh', 'ja', 'ko'].includes(to) ? ['srcvocab', 'trgvocab'] : ['vocab']).map(v => file(`${pair}/${v}.${pair}.spm`)),
        ]);
        await call('loadTranslationModel', { from, to }, { model, shortlist, vocabs });
      })());
    }
    return models.get(pair);
  }

  // Translates several texts. French and Arabic meet through English.
  async function translate(texts, from, to) {
    clearTimeout(idle);
    running++;
    try {
      const steps = from === 'en' || to === 'en' ? [[from, to]] : [[from, 'en'], ['en', to]];
      // The engine cannot give memory back while it runs, so a restart drops
      // models of other languages. Loading takes only a fraction of a second.
      const wanted = steps.map(s => s.join(''));
      const others = [...models.keys()].some(k => k !== 'engine' && !wanted.includes(k));
      if (others && running === 1) stop('language changed');
      start();
      await Promise.all(steps.map(([a, b]) => load(a, b)));
      // Line breaks are kept by translating line by line; lines without letters pass through.
      const lines = texts.map(t => t.split('\n'));
      const jobs = lines.flat().filter(l => /\p{L}/u.test(l));
      const done = jobs.length
        ? await call('translate', {
            models: steps.map(([a, b]) => ({ from: a, to: b })),
            texts: jobs.map(text => ({ text, html: false })),
          })
        : [];
      let i = 0;
      return lines.map(ls => ls.map(l => (/\p{L}/u.test(l) ? done[i++].target.text : l)).join('\n'));
    } catch (e) {
      stop(e.message); // start clean next time
      throw e;
    } finally {
      if (--running === 0) idle = setTimeout(() => stop('idle'), IDLE_MS);
    }
  }

  // Installed files have changed: load them anew next time.
  const forget = () => { if (!running) stop('files changed'); };

  return { translate, forget };
})();
