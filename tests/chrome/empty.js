// New tabs that stay empty, as their first address was no page or did not answer, with the real application.
import http from 'node:http';

export const isReal = true;

export default async ({ agent, inWorker, ok, site, until, isUserShown }) => {
  const server = http.createServer((request, response) => {
    // It never answers.
    if (request.url === '/slow') return;
    if (request.url === '/none') return response.writeHead(204).end();
    response.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment; filename="a.bin"' }).end('x');
  });
  await new Promise(done => server.listen(0, '127.0.0.1', done));
  const at = `http://127.0.0.1:${server.address().port}`;
  const ids = () => inWorker('chrome.tabs.query({}).then(all => all.map(one => one.id))');
  const before = await ids();
  /** Gives the number of a new tab that has stayed empty. */
  const empty = async path => {
    agent.say([at, true]);
    const { error } = await agent.call('do', { tab: 'new', url: at + path, steps: [{ wait_ms: 1 }] });
    agent.say();
    return /new tab is (\d+)/.exec(error ?? '')?.[1];
  };
  try {
    for (const path of ['/none', '/file']) {
      let tab = await empty(path);
      const look = await agent.call('look', { tab });
      ok(`${path}: a look says what can be done`, /still empty/.test(look.error), look);
      agent.say([site, true]);
      const page = await agent.call('do', { tab, steps: [{ go: `${site}/field.html` }, { wait_ms: 1 }] });
      agent.say();
      ok('another address is opened in it', String(page.tab) === tab && page.url?.endsWith('/field.html'), page);
      const closed = await agent.call('do', { tab, steps: [{ close_tab: true }] });
      ok('and it is closed as always', String(closed.closed_tab) === tab, closed);
      tab = await empty(path);
      const gone = await agent.call('do', { tab, steps: [{ close_tab: true }] });
      ok('an empty one is closed at once', String(gone.closed_tab) === tab, gone);
    }
    // The user takes an empty one over, and their page has not come yet.
    const taken = await empty('/none');
    const id = (await ids()).at(-1);
    await inWorker(`chrome.tabs.update(${id}, { url: '${at}/slow' }).then(() => true)`);
    for (const step of [{ close_tab: true }, { go: `${site}/field.html` }]) {
      const theirs = await agent.call('do', { tab: taken, steps: [step] });
      ok(`one that the user has sent elsewhere is left alone: ${Object.keys(step)}`, /Another page is loading/.test(theirs.error) && (await ids()).includes(id), theirs);
    }
    await inWorker(`chrome.tabs.remove(${id}).then(() => true)`);
    // Chrome opens nothing there, and shows a page of its own with that address.
    agent.say(['http://127.0.0.1:9', true]);
    const { error } = await agent.call('do', { tab: 'new', url: 'http://127.0.0.1:9/', steps: [{ wait_ms: 1 }] });
    const tab = /new tab is (\d+)/.exec(error ?? '')?.[1];
    const gone = await agent.call('do', { tab, steps: [{ close_tab: true }] });
    ok('one that shows an error is closed too', String(gone.closed_tab) === tab, error, gone);
    await until('all of them are gone', async () => (await ids()).length === before.length);
    ok('the user has kept their tab', await isUserShown());
  } finally {
    server.closeAllConnections();
    server.close();
  }
};
