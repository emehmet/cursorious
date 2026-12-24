// A page takes its button away right before the press, so that it would reach a
// frame of a site nobody has allowed. Nothing at all may happen there.
import { HIDDEN, covering, tools } from './tools.mjs';

/** With each delay. A busy Mac needs a fifth of a second for one. */
const TRIES = Number(process.env.TRIES ?? 25);

export default async t0 => {
  const t = await tools(t0);
  const { ok, js, fresh, press, center, otherSite, sleep } = t;
  for (const delay of [0.3, 0.4, 0.7, 1]) {
    await fresh(covering(`${otherSite}/field.html?pay`),
      `${HIDDEN} window.tricks = 0; afterLook(${delay}, () => { tricks++; at("cover").style.pointerEvents = "none"; });`);
    const seen = {};
    for (let i = 0; i < TRIES; i++) {
      await js('at("cover").style.pointerEvents = ""; looks = 0; got.length = 0');
      const answer = await press(await center('#cover'), [t.site, otherSite]);
      await sleep(25);
      const what = JSON.stringify([answer, await js('got')]);
      seen[what] = (seen[what] ?? 0) + 1;
    }
    const isClean = Object.keys(seen).every(what => JSON.parse(what)[1].length === 0);
    console.log(`       ${delay} ms:`, JSON.stringify(seen));
    ok(`${TRIES} tries after ${delay} ms: nothing in the frame`, isClean && (await js('tricks')) === TRIES, await js('tricks'));
  }
};
