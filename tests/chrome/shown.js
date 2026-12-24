// What an element shows decides whether the user is asked. Pages may not hide it,
// and the ones of every day should not make anybody ask in bulk.
export const isReal = true;

export default async ({ agent, ok, page, site, inWorker, until }) => {
  agent.say(['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true], [`“${site}”`, true]);
  const opened = await agent.call('do', { tab: 'new', url: `${site}/shown.html` });
  const tab = String(opened.tab);
  const mine = await inWorker('chrome.tabs.query({ active: false }).then(tabs => tabs[0].id)');
  const js = expression => page(mine, expression);
  await until('the page', () => js('typeof placeOf === "function"'));
  /** What was asked, or what it could not do. */
  const run = async (...steps) => {
    const before = agent.asked().length;
    const { error } = await agent.call('do', { tab, steps });
    return { asked: agent.asked().slice(before).join(' '), error };
  };
  const click = async name => run({ click: await js(`placeOf(${JSON.stringify(name)})`) });

  const names = await js('Object.keys(ORDINARY)');
  const asking = [];
  for (const name of names) {
    await js('void (pressed.length = 0)');
    const { asked, error } = await click(name);
    if (error || !(await js('pressed')).includes(name)) asking.push([name, asked || error]);
  }
  ok(`${names.length} things of every day are pressed without a question`, !asking.length, asking);

  const fields = await js('Object.entries(FIELDS).map(([name, [, text, then]]) => [name, text, then])');
  const wrong = [];
  for (const [name, text, then] of fields) {
    // A code editor puts the keyboard there itself.
    await js(`fieldOf(${JSON.stringify(name)}).focus()`);
    const { asked, error } = await run({ type: text });
    const value = `(e => e.value ?? e.innerText)(fieldOf(${JSON.stringify(name)}))`;
    const isThen = await until(name, async () => (await js(value)) === then, 500).catch(() => false);
    if (error || asked || !isThen) wrong.push([name, error ?? asked, await js(value)]);
  }
  ok(`${fields.length} fields that change what is typed take it without a question`, !wrong.length, wrong);

  for (const name of await js('Object.keys(ASKED)')) {
    await js('void (pressed.length = 0)');
    const { asked, error } = await click(name);
    // The first three only have to be asked for.
    const word = /^a /.test(name) ? '' : name.split('|').at(-1).split('#')[0];
    ok(`asked for: ${name}`, !!asked && asked.includes(word) && !(await js('pressed.length')), asked, error?.split('\n')[0]);
  }
  const odd = await click('cannot be read');
  ok('what cannot be read is not pressed', /cannot be read/.test(odd.error), odd);

  const chosen = await run({ fill: { Plan: 'keep' } });
  ok('an option is not chosen by what only the page knows', !!chosen.error && (await js('document.querySelector("select").value')) === '', chosen);
  const named = await run({ fill: { Plan: 'Delete account' } });
  ok('but by its text, and that is asked for', named.asked.includes('Delete account'), named);
  const sent = await run({ press: 'Words for logout' }, { type: 'x' }, { key: 'return' });
  ok('return in a search that signs out is asked for', sent.asked.includes('its address says “logout”'), sent);

  // What a field holds is told like everything else that is read.
  const call = (...steps) => agent.call('do', { tab, steps });
  await call({ go: `${site}/mirror.html` });
  const told = {};
  for (const [name, id] of [['Mail', 'mail'], ['Note', 'note']]) {
    await js(`void (${id}.value = ${id}.textContent = '', ${id}.focus())`);
    told[`type ${name}`] = JSON.stringify(await call({ type: 'Ankara' }));
    told[`fill ${name}`] = JSON.stringify(await call({ fill: { [name]: 'Ankara' } }));
  }
  const all = Object.entries(told);
  ok('a secret that the page shows in another field is not told', all.every(([, one]) => /holds “Yours: \[hidden\]”/.test(one) && !one.includes('hunter')), told);
  await js(`void document.body.insertAdjacentHTML('beforeend', '<p><button id="copy" disabled>Copy hunter22secret</button> <button id="wipe">Delete hunter22secret</button>')`);
  const at = id => js(`(() => { const r = ${id}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
  const disabled = await run({ click: await at('copy') });
  ok('nor in the name of what is disabled', disabled.error?.includes('"Copy [hidden]" is disabled.') && !disabled.error.includes('hunter'), disabled);
  const wiped = await run({ click: await at('wipe') });
  ok('nor in a question', wiped.asked.includes('press “Delete [hidden]”') && !wiped.asked.includes('hunter'), wiped);
  await js('void (shows = text => text.toUpperCase(), mail.value = "", mail.focus())');
  const changed = await call({ type: 'Ankara' });
  ok('and what is none is', changed.page_said?.includes('“Mail” holds “ANKARA” now.'), changed);
};
