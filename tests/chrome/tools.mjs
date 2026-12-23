// What the tests with hostile pages share.
export async function tools(t) {
  const { app, page, site, load } = t;
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  const js = expression => page(tab, expression);
  let pages = 0;
  /** An empty page with this in it. */
  const fresh = async (html, script = '', { from = site, query = '' } = {}) => {
    await load(tab, `${from}/hostile.html?${query}${++pages}`);
    await js(`(() => { document.body.insertAdjacentHTML('beforeend', ${JSON.stringify(html)}); ${script} })()`);
    // A frame has to load, and its own process may have to start.
    if (/<(iframe|object)/.test(html)) await t.sleep(400);
  };
  const orError = work => work.catch(error => ({ error: error.message }));
  const aim = (query, sites = [site]) => app.ask('aim', { tab, sites, ...query });
  const center = selector => js(`(() => {
    const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  /** As a step finds it: by its name in what was read. */
  const named = async (name, sites = [site]) => {
    const { controls, texts } = await app.ask('read', { tab, sites });
    const found = [...controls, ...texts].find(one => one.name === name);
    if (!found) throw new Error(`there is no ${name}`);
    return { ref: found.ref, role: found.role, name };
  };
  /** Aims and acts. What `aim` says when it gives no token. */
  const act = async (cmd, query, args, sites) => {
    const found = await orError(aim(query, sites));
    return found.token ? orError(app.ask(cmd, { tab, aim: found.token, ...args })) : found;
  };
  return {
    ...t, tab, js, fresh, aim, center, named, orError,
    press: (query, sites) => act('press', query, { count: 1 }, sites),
    key: (key, sites) => act('key', { focus: true }, { key }, sites),
    insert: (text, sites) => act('insert', { focus: true }, { text }, sites),
    fill: async (name, text) => act('set', { ...(await named(name)), fill: true }, { text }),
  };
}

/** A harmless button that lies on a frame. */
export const covering = (address, tag = 'iframe', style = '') => `
  <div id="host" style="position:absolute;left:0;top:0"><${tag} id="frame" ${tag === 'object' ? 'data' : 'src'}="${address}"
    width="320" height="200" style="position:absolute;left:0;top:0;border:0;${style}"></${tag}></div>
  <button id="cover" style="position:absolute;left:20px;top:20px;width:100px;height:40px">Tamam</button>`;
/** Nothing in the page can find the frame any more. */
export const HIDDEN = '{ const host = at("host"), frame = host.firstElementChild; host.attachShadow({ mode: "closed" }).append(frame); }';
