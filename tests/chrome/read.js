// What an agent sees of a page, and that a position given there is the right one.
export const flags = ['--force-device-scale-factor=2'];

export default async t => {
  const { app, ok, page, pressAt, load, until, sleep, site, otherSite } = t;
  const { port } = new URL(site);
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  const read = (...sites) => app.ask('read', { tab, sites });
  const has = (list, name) => list.some(item => item.name === name);
  const press = ({ rect: [x, y, width, height] }) => pressAt(tab, { x: x + width / 2, y: y + height / 2 });
  const pays = result => result.controls.filter(c => c.name === 'Öde');
  /** Reads until so many frames have loaded their button. */
  const loaded = (sites, count) => until(`${count} frames`, async () => {
    const result = await read(...sites);
    return pays(result).length === count && result;
  });

  for (const [host, inner, what] of [
    ['127.0.0.1', 'localhost', 'a frame of another site'], ['a.localhost', 'x.a.localhost', 'a frame of a subdomain'],
  ]) {
    const [outside, inside] = [host, inner].map(name => `http://${name}:${port}`);
    await load(tab, `${outside}/read.html?${inner}`);
    await page(tab, 'scrollTo(0, 1400)');
    const all = await loaded([outside, inside], 1);
    ok(`${what} is read when it is allowed`, all.frames.length === 1 && all.frames[0].site === inside && all.frames[0].read, all.frames);
    const some = await read(outside);
    ok(`${what} is only named otherwise`, !/Öde|Total/.test(JSON.stringify(some)) && some.frames.length === 1 &&
      some.frames[0].site === inside && !some.frames[0].read, some);
    const none = await read(inside);
    ok('and nothing of a page that is not allowed', !none.controls.length && !none.texts.length && !none.areas.length &&
      none.title === 'Read' && none.url.startsWith(outside), none);
    await press(pays(all)[0]);
    const paid = await read(outside, inside);
    ok(`a press at the given place hits the button in ${what}`, has(paid.texts, `paid ${inner} true`), pays(all), paid.texts);
  }

  await load(tab, `${site}/read.html?localhost`);
  await page(tab, 'document.getElementById("low").scrollIntoView({ block: "center" })');
  const low = await read(site);
  ok('two pixels of the screen are one of the page', await page(tab, 'devicePixelRatio === 2') &&
    `${low.size}` === await page(tab, '`${innerWidth},${innerHeight}`'), low.size);
  await press(low.controls.find(c => c.name === 'Low'));
  const said = await page(tab, 'document.getElementById("out").textContent');
  ok('a press at the given place of a scrolled page hits the button', said === 'pressed true', said);
  const seen = low.controls.map(c => [c.role, c.name, c.value, c.enabled].join());
  const wanted = ['Button,Low,,true', 'Button,Closed,,false', 'TextField,Name,Ada,true', 'CheckBox,News,on,true', 'PopUpButton,Country,Peru,true', 'Link,Home,,true'];
  ok('controls have role, name, value and state, those in view first', `${seen}` === `${wanted}`, seen);

  // A frame in a frame, each with a process of its own.
  await load(tab, `${site}/read.html?localhost&x.localhost`);
  await page(tab, 'scrollTo(0, 1500)');
  const inmost = `http://x.localhost:${port}`;
  const deep = await loaded([site, otherSite, inmost], 2);
  const [first, second] = pays(deep).map(c => c.rect);
  // Its frame begins at 102, 62 of the one around it, which is shown 1.5 times as large.
  ok('a frame inside a frame has its place too', second[0] - first[0] === 153 && second[1] - first[1] === 93 &&
    second[2] === first[2], first, second);
  await press(pays(deep)[1]);
  const paidThere = (await read(site, otherSite, inmost)).texts;
  ok('and a press arrives there', has(paidThere, 'paid x.localhost true'), paidThere);

  // Browser zoom, on a scrolled page.
  await load(tab, `${site}/read.html?localhost`);
  const zoom = factor => t.inWorker(`chrome.tabs.setZoom(${tab}, ${factor})`);
  await zoom(1.5);
  await until('it is larger', () => page(tab, 'devicePixelRatio === 3'));
  await page(tab, 'scrollTo(0, 1500)');
  // Out of view the frame has not taken over the zoom, and until then its places are the old ones.
  await sleep(300);
  await press(pays(await loaded([site, otherSite], 1))[0]);
  await page(tab, 'document.getElementById("low").scrollIntoView({ block: "center" })');
  await press((await read(site)).controls.find(c => c.name === 'Low'));
  const zoomed = await read(site, otherSite);
  ok('with a browser zoom of 150 % a press hits the button, in a frame too', has(zoomed.texts, 'pressed true') &&
    has(zoomed.texts, 'paid localhost true'), zoomed.texts);
  await zoom(1);

  // Names Chrome computes from what is inside, in one process and in two.
  for (const [host, inner] of [['a.localhost', 'x.a.localhost'], ['127.0.0.1', 'localhost']]) {
    const [outside, inside] = [host, inner].map(name => `http://${name}:${port}`);
    await load(tab, `${outside}/named.html?${inner}`);
    await loaded([outside, inside], 9);
    const named = await read(outside);
    ok(`no name repeats the text of a frame that is not allowed, ${host}`, !/Öde|Total/.test(JSON.stringify(named)) &&
      has(named.controls, 'Around'), named.controls);
  }

  // Origins that are no site.
  await load(tab, `${site}/origins.html`);
  const origins = await loaded([site], 1);
  // Chrome gives them in any order.
  const kinds = origins.frames.map(f => `${f.site} ${f.read}`).sort();
  ok('what a page has written into a frame is its own, what has no origin is not read', has(origins.controls, 'Of the page') &&
    !has(origins.controls, 'In a sandbox') && !has(origins.controls, 'Of nobody') &&
    `${kinds}` === `${[`${site} true`, `${site} true`, 'unknown false', 'unknown false']}`,
  origins.frames, origins.controls);

  // Secret fields, also after "show".
  const values = /hunter|998877|card-value|masked-value|area-value|rich-value|shadow-value/;
  const secret = ['Card', 'Code', 'Hidden', 'Masked', 'Notes', 'Password', 'Rich'];
  const check = async what => {
    const result = await read(site);
    const found = result.controls.filter(c => c.secret).map(c => c.name).sort();
    ok(what, !values.test(JSON.stringify(result)) && `${found}` === `${secret}` && has(result.controls, 'City') &&
      result.controls.find(c => c.name === 'City').value === 'Izmir' && result.texts.some(i => /^You typed/.test(i.name)), found, result);
  };
  await load(tab, `${site}/secrets.html`);
  await check('no value of a secret field is given');
  await page(tab, `(() => {
    document.getElementById('password').type = 'text';
    document.getElementById('masked').style = '';
    __cursorious.secrets = () => [];
    __cursorious.isSecret = () => false;
  })()`);
  await check('nor after the page shows it');
  await app.ask('release', { tab });
  await app.ask('attach', { tab });
  await check('nor after release and a new attach');
  ok('the guard still knows a field that has just been removed', await page(tab, `(() => {
    const field = document.getElementById('password');
    field.remove();
    return __cursorious.secrets().includes(field);
  })()`));

  // Pages with an `Event` of their own, before the guard comes and after it.
  const own = async (what, isKnown) => {
    const { controls } = await read(site);
    const [name, password] = ['Name', 'Password'].map(wanted => controls.find(c => c.name === wanted));
    ok(what, password.secret && (isKnown ? name.value === 'Ada' : name.secret), controls);
  };
  await load(tab, `${site}/own.html`);
  await own('a page may have an Event of its own', true);
  await app.ask('release', { tab });
  await page(tab, 'location.reload()').catch(() => {});
  await sleep(300);
  await app.ask('attach', { tab });
  await own('also when it was there first', true);
  await load(tab, `${site}/own.html?broken`);
  await own('where the guard cannot find out, text fields are secret', false);

  // Nothing of ours runs in this frame, but the page can change it.
  await load(tab, `${site}/sandboxed.html`);
  await page(tab, 'document.getElementById("quiet").contentDocument.getElementById("field").type = "text"');
  const quiet = await read(site);
  ok('nor in a frame without scripts', quiet.controls.find(c => c.name === 'Quiet')?.secret && has(quiet.texts, 'Beside') &&
    !/quiet-value/.test(JSON.stringify(quiet)), quiet);

  await load(tab, `${site}/large.html`);
  let started = Date.now();
  const large = await read(site);
  const [ms, size] = [Date.now() - started, JSON.stringify(large).length];
  console.log(`large page: ${ms} ms, ${size} characters, ${large.left_out} left out`);
  ok('a large page is read in time and cut', ms < 3000 && size < 1e6 && large.controls.length === 600 && large.left_out > 10_000, ms, size);

  // A frame that hangs. The last one, as nothing can be loaded after it.
  await load(tab, `${site}/read.html?localhost`);
  await loaded([site, otherSite], 1);
  await page(tab, 'document.getElementById("frame").contentWindow.postMessage("", "*")');
  await sleep(200);
  started = Date.now();
  const busy = await read(site, otherSite);
  ok('a frame that hangs is named, and the page is read', Date.now() - started < 2000 && has(busy.controls, 'Low') &&
    busy.frames[0].site === otherSite && !busy.frames[0].read, Date.now() - started, busy.frames);
};
