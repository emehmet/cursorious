oninstall = () => skipWaiting();
onactivate = e => e.waitUntil(clients.claim());
onfetch = e => {
  if (e.request.mode !== 'navigate') return;
  e.respondWith(new Response('<!doctype html><title>From the worker</title>', { headers: { 'content-type': 'text/html' } }));
};
