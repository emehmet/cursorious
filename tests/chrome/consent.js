// The yes on the page of the extension is taken back and given again, and a new
// service worker goes by it.
export default async t => {
  const { WELCOME, app, connectTo, devtools, evaluate, inWorker, ok, sleep, until } = t;
  const targets = async () => (await devtools('Target.getTargets')).targetInfos;
  const isAttached = tab => `chrome.debugger.sendCommand({ tabId: ${tab} }, 'Page.enable').then(() => true, () => false)`;

  await inWorker(`chrome.tabs.create({ url: 'welcome.html', active: false }).then(() => true)`);
  const page = await connectTo((await until('the page', async () => (await targets()).find(one => one.url === WELCOME))).targetId);
  const state = is => until(is, () => evaluate(`document.body?.dataset.state === '${is}'`, page));
  const press = id => evaluate(`document.getElementById('${id}').click()`, page);
  await state('connected');
  ok('the page says that the application answers', true);

  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  let isClosed = false;
  app.socket.on('close', () => (isClosed = true));
  const began = Date.now();
  await press('withdraw');
  await until('the connection ends', () => isClosed, 2000);
  ok('without the yes the connection ends at once', Date.now() - began < 1000, Date.now() - began);
  await until('the tab is let go', async () => !(await inWorker(isAttached(tab))), 2000);
  await state('refused');
  ok('and the tab is let go', true);

  const isWorker = one => one.type === 'service_worker' && one.url.startsWith(new URL('.', WELCOME).href);
  /** Ends it as Chrome does. The page wakes a new one. */
  const restart = async () => {
    const { targetId } = (await targets()).find(isWorker);
    await devtools('Target.closeTarget', { targetId });
    await until('the service worker ends', async () => !(await targets()).some(one => one.targetId === targetId));
    await evaluate(`chrome.runtime.sendMessage('state')`, page);
  };
  const { connections } = app;
  await restart();
  await sleep(1500);
  ok('a new service worker connects to nothing', app.connections === connections, app.connections);

  await press('again');
  await until('it connects again', () => app.connections === connections + 1);
  await state('connected');
  await restart();
  await until('hello', () => app.connections === connections + 2 && app.events('hello').length);
  await state('connected');
  ok('with the yes a new service worker connects by itself', true);
};
