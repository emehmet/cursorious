// Frames that do not answer: busy ones, and one that has crashed.
import { tools } from './tools.mjs';

export default async t0 => {
  const t = await tools(t0);
  const { app, tab, ok, js, fresh, press, fill, center, orError, site, otherSite, sleep, devtools } = t;
  const own = '<button id="own">Tamam</button><label>City <input id="city"></label>';
  const timed = async work => {
    const from = Date.now();
    const answer = await orError(work());
    return { ...answer, ms: Date.now() - from };
  };

  await fresh(`${own}<iframe id="frame" src="${otherSite}/busy.html?700-50"></iframe>`, 'window.count = 0; at("own").onclick = () => count++');
  let answer = await timed(async () => press(await center('#own')));
  ok('a frame that is busy for a while is waited for', answer.sure && (await js('count')) === 1, answer);

  await js('at("frame").remove()');
  await sleep(1000);
  await fresh(`${own}<iframe id="frame" src="${otherSite}/busy.html?6000-1500"></iframe>`, 'window.count = 0; at("own").onclick = () => count++');
  // It begins 1.5 s after it has loaded, which may take a moment on a busy Mac.
  await sleep(2500);
  answer = await timed(async () => press(await center('#own')));
  // All the waits for it come to 7 s, and to 9 s at most when the page is slow as well.
  // The look for secrets waits for it too, and is not made beside the rest: on a large
  // page Chrome does one after the other, and an element would seem not to stand still.
  ok('one that is busy for long is named, and nothing is sent', answer.error?.includes(otherSite) && answer.ms < 9000 && !(await js('count')), answer);

  // While it stands still the page itself cannot be left either.
  await js('at("frame").remove()');
  await sleep(6000);
  await fresh(`${own}<iframe id="frame" src="${otherSite}/field.html"></iframe>`, 'window.count = 0; at("own").onclick = () => count++');
  const { targetInfos } = await devtools('Target.getTargets');
  const { targetId } = targetInfos.findLast(one => one.type === 'iframe' && one.url.includes('/field.html'));
  const { sessionId } = await devtools('Target.attachToTarget', { targetId, flatten: true });
  devtools('Page.crash', {}, sessionId).catch(() => {});
  await sleep(400);
  answer = await timed(async () => press(await center('#own')));
  ok('one that has crashed does not count', answer.sure && answer.ms < 1500 && (await js('count')) === 1, answer);
  answer = await timed(() => fill('City', 'Ankara'));
  ok('nor for a text', answer.value === 'Ankara' && answer.ms < 2500, answer);
  answer = await timed(async () => {
    await app.ask('idle', { tab });
    return app.ask('attach', { tab });
  });
  ok('and an attach after idle is answered', !answer.error && answer.ms < 1500, answer);
  answer = await timed(async () => press(await center('#own')));
  ok('after which everything goes on', answer.sure && (await js('count')) === 2, answer);
  await js(`void (at("frame").src = ${JSON.stringify(`${otherSite}/field.html?again`)})`);
  for (let i = 0; i < 10; i++) {
    for (const { hold } of app.events('held')) app.send('held', { hold, allow: true });
    app.lines.splice(0, Infinity, ...app.lines.filter(line => line.event !== 'held'));
    await sleep(100);
  }
  const point = await center('#frame');
  answer = await timed(() => press({ x: point.x - 100, y: point.y - 50 }, [site, otherSite]));
  ok('loaded again it is pressed as always', answer.sure && (await js('got')).includes('pointerdown'), answer, await js('got'));
};
