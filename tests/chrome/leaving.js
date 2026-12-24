// A page that goes on right after it has said something.
import { acting } from './past-page.js';

export const isReal = true;

export default async t => {
  const { agent, ok, site, sleep, until } = t;
  const { act, asks, at, call, js, open, press, says, shop } = acting(t);
  await open();
  // What was said right before the page goes on.
  says(...asks(true, 300), shop);
  for (const [what, code, ...parts] of [
    ['two messages in a row', "alert('One'); alert('It is hunter22secret')", '“One”', '“It is [hidden]”'],
    ['a message before the page leaves', "alert('Saved'); location.href = '/past.html?a'", '“Saved”'],
    ['a question before it leaves', "if (confirm('Sure?')) location.href = '/past.html?b'", 'said yes: “Sure?”'],
  ]) {
    await act(code);
    const r = await call(press);
    ok(`${what}: the text is told`, parts.every(part => r.said.includes(part)) && !r.said.includes('hunter') && r.ms < 2500, r);
  }
  // The user has typed a code since the last look.
  await js("void (document.querySelector('[type=password]').value = 'code482913')");
  await js("addEventListener('keydown', () => { alert('No code482913'); alert('Again'); }, { once: true })");
  const typed = await call([{ key: 'escape' }]);
  ok('a secret typed after the last look is not told', /“No \[hidden\]”/.test(typed.said) && typed.said.includes('“Again”') && !typed.said.includes('482913'), typed);

  await act("for (let i = 0; i < 200; i++) alert(`${i}`); say('over')");
  const endless = await call(press);
  ok('messages without end end the call', /does not come to rest/.test(endless.result.error) && endless.ms < 10_000, endless.ms, endless.result.error);
  await until('the page goes on', async () => (await Promise.race([js('document.getElementById("out").textContent'), sleep(500)])) === 'over', 10_000);

  // The page goes on while its new tab is put to rest.
  const lost = [];
  for (const delay of [0, 10, 20, 40]) {
    await agent.call('do', { tab: at.tab, steps: [{ go: `${site}/past.html` }] });
    await js(`void (onstorage = () => setTimeout(() => { location.href = '/other.html?next${delay}' }, ${delay}))`);
    await act("window.open('/past.html?ready')");
    const r = await call(press);
    if (!r.hits.includes(`127.0.0.1/other.html?next${delay}`)) lost.push([delay, r]);
  }
  ok('the page goes on beside its new tab', !lost.length, lost);
};
