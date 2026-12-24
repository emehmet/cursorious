// A picture of a tab behind the user's: it shows that page, changes nothing there,
// and there is none while it would show a secret or a site nobody has allowed.
export const sizeOf = png => {
  const bytes = Buffer.from(png, 'base64');
  return [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
};

export default async t => {
  const { app, load, ok, page, quiet, site, otherSite, sleep, until } = t;
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  const shot = (...sites) => app.ask('shot', { tab, sites }).catch(error => ({ error: error.message }));
  const isPicture = ({ png }) => /^iVBOR/.test(png);

  await load(tab, `${site}/secrets.html`);
  await page(tab, `(() => {
    document.body.innerHTML = '<div style="position:fixed;inset:0;background:rgb(10,200,30)"></div>';
    window.resized = 0;
    addEventListener('resize', () => resized++);
  })()`);
  let png;
  await quiet('a picture is taken behind the tab of the user', async () => ({ png } = await shot(site)), isPicture);
  const wanted = await page(tab, '[innerWidth * devicePixelRatio, innerHeight * devicePixelRatio]');
  ok('it has every pixel of the view', `${sizeOf(png)}` === `${wanted}`, sizeOf(png), wanted);
  // Read by the page itself, so that no library is needed.
  const color = await page(tab, `(async () => {
    const image = new Image();
    image.src = 'data:image/png;base64,${png}';
    await image.decode();
    const context = Object.assign(document.createElement('canvas'), { width: 9, height: 9 }).getContext('2d');
    context.drawImage(image, 0, 0);
    return [...context.getImageData(5, 5, 1, 1).data];
  })()`);
  ok('it shows the page of the agent', Math.abs(color[1] - 200) < 40 && color[0] < 120 && color[2] < 120, color);
  ok('the page does not notice', (await page(tab, 'resized')) === 0);

  await load(tab, `${site}/secrets.html`);
  const secret = await shot(site);
  ok('there is none while a filled secret field is in view', secret.error === 'secret', secret.error);
  await page(tab, `document.querySelectorAll('input, textarea').forEach(field => (field.value = '')); document.querySelector('[contenteditable]').textContent = ''`);
  // One is in a closed shadow, and its value stays.
  ok('nor while one is left', (await shot(site)).error === 'secret');
  await page(tab, `document.getElementById('host').remove(); document.querySelectorAll('p, button').forEach(one => one.remove())`);
  // An attribute still tells what was in the field.
  await page(tab, `document.querySelectorAll('input').forEach(field => field.removeAttribute('value')); document.querySelector('textarea').textContent = ''`);
  const empty = await shot(site);
  await page(tab, `void Object.assign(document.getElementById('password'), { value: 'hunter-two', style: 'opacity:0' })`);
  const filled = await shot(site);
  ok('and with a filled one that nobody can see', isPicture(filled), filled.error);
  ok('but there is with empty ones', isPicture(empty), empty.error);
  // A dialog is drawn without what is around it, also around a slot it shows something in.
  const refuses = async (what, change) => {
    await page(tab, `(() => { ${change} })()`);
    const { error, png } = await shot(site);
    ok(`there is none with a filled one ${what}`, error === 'secret', error, !!png);
  };
  await refuses('in a dialog of something transparent', `
    document.body.insertAdjacentHTML('beforeend', '<div id="clear" style="opacity:0"><dialog><input type="password" value="hunter-two"></dialog></div>');
    document.querySelector('dialog').showModal();`);
  await refuses('in a slot of such a dialog', `
    const clear = document.getElementById('clear');
    clear.innerHTML = '<div><input type="password" value="hunter-two"></div>';
    const root = clear.firstChild.attachShadow({ mode: 'open' });
    root.innerHTML = '<dialog><slot></slot></dialog>';
    root.firstChild.showModal();`);
  await refuses('for a code, which is often drawn beside it', `
    document.getElementById('clear').innerHTML = '<input autocomplete="one-time-code" value="998877">';`);
  await page(tab, `document.getElementById('clear').innerHTML = '<input type="password" value="hunter-two">'`);
  const clear = await shot(site);
  ok('and one with a transparent password', isPicture(clear), clear.error);

  await load(tab, `${site}/read.html?localhost`);
  const above = await shot(site);
  ok('a frame of another site below the view does not matter', isPicture(above), above.error);
  await page(tab, 'document.getElementById("frame").scrollIntoView()');
  await until('the frame is there', async () => (await app.ask('read', { tab, sites: [site, otherSite] })).frames[0]?.read);
  const some = await shot(site);
  ok('there is none with it in view', some.error === 'site', some.error);
  // Nobody can see it like this, although it has a place.
  for (const style of ['visibility:hidden', 'opacity:0', 'width:1px;height:1px;border:0;padding:0;transform:none']) {
    await page(tab, `void (at('frame').style.cssText = '${style}')`);
    await sleep(100);
    const unseen = await shot(site);
    ok(`a frame with ${style.split(';')[0]} does not matter`, isPicture(unseen), unseen.error);
  }
  await page(tab, `void (at('frame').style.cssText = '')`);
  await sleep(100);
  ok('and shown again it does', (await shot(site)).error === 'site');
  const all = await shot(site, otherSite);
  ok('unless it is allowed', isPicture(all), all.error);
  await sleep(100);
  ok('nor of a page that is not allowed', (await shot(otherSite)).error === 'site');
};
