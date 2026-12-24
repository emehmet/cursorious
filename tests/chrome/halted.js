// A call that ends while its button or key is down: the page gets the release, and
// nothing is pressed by it.
export default async t => {
  const { app, load, ok, otherSite, page, place, site, sleep, until } = t;
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  const js = expression => page(tab, expression);
  const orError = work => work.catch(error => ({ error: error.message }));
  const sites = [site, otherSite];
  const open = async query => {
    await load(tab, `${site}/halted.html${query}`);
    if (query) await sleep(500);
  };
  /** Ends the call in the middle, waits until all is quiet and gives what the page has heard. */
  const halt = async (cmd, aimed, fields, end) => {
    const { token } = await app.ask('aim', { tab, sites, ...aimed });
    await js('void (log.length = 0, slow = 700, frames[0]?.postMessage({ slow: 700 }, "*"))');
    await sleep(50);
    const acting = orError(app.ask(cmd, { tab, aim: token, ...fields }));
    await sleep(250);
    if (end === 'stop') app.stop++;
    const over = app.ask(end, end === 'stop' ? {} : { tab });
    const answer = await acting;
    await over;
    await sleep(900);
    const heard = await js('log.splice(0)');
    await js('void (slow = 0, frames[0]?.postMessage({ slow: 0 }, "*"))');
    await app.ask('attach', { tab });
    return { answer, heard: heard.join(' '), isDragging: await js('isDragging'), isActive: await js('!!document.querySelector("button:active")') };
  };
  const PRESS = 'pointerdown mousedown pointerup mouseup';
  const inFrame = { x: 60, y: 130 };

  for (const end of ['stop', 'idle']) {
    await open('');
    const pressed = await halt('press', await place(tab, '#busy'), { count: 1 }, end);
    ok(`${end} while the button is down: it is let go, and no click comes of it`, pressed.heard === PRESS && !pressed.isDragging && !pressed.isActive &&
      (end === 'stop' ? pressed.answer.error === 'stopped' : pressed.answer.sure === false), pressed);
    const { token } = await app.ask('aim', { tab, sites, ...(await place(tab, '#busy')) });
    const next = await app.ask('press', { tab, aim: token, count: 1 });
    ok('and the next press is a whole one', next.sure && (await js('log.splice(0).join(" ")')) === `${PRESS} click`, next);

    await js('at("busy").focus()');
    const typed = await halt('key', { focus: true }, { key: 'space' }, end);
    // Measured: a button still looks pressed then, as after any key up that a page prevents.
    ok(`${end} while a key is down: nothing is pressed`, typed.heard === 'keydown', typed);
    const again = await app.ask('aim', { tab, sites, focus: true });
    const key = await app.ask('key', { tab, aim: again.token, key: 'space' });
    ok('and the next key does all it should', key.sure && (await js('log.splice(0).join(" ")')) === 'keydown keyup click', key);
  }

  await open('?around');
  const framed = await halt('press', inFrame, { count: 1 }, 'stop');
  ok('the same in a frame of another site', framed.heard === PRESS, framed);
  const { token } = await app.ask('aim', { tab, sites, ...inFrame });
  await app.ask('press', { tab, aim: token, count: 1 });
  const heard = await until('the click', async () => /click/.test(await js('log.join(" ")')) && js('log.join(" ")'));
  ok('where the next press works too', heard === `${PRESS} click`, heard);
};
