// The parts `inspect` is made of, each by itself in a real page.
import { dom } from '../../extension/dom.js';
import { forms } from '../../extension/forms.js';
import { shown } from '../../extension/shown.js';

export default async ({ ok, page, user }) => {
  /** Puts this in the page and gives what comes of it. `e` has the id "e", or is in a shadow root. */
  const on = (html, work) => page(user, `(() => {
    const dom = ${dom}, shown = ${shown}, forms = ${forms};
    document.body.innerHTML = ${JSON.stringify(html)};
    const roots = [];
    for (const t of document.querySelectorAll('template[data-root]')) {
      const root = t.parentNode.attachShadow({ mode: t.dataset.root });
      root.append(t.content);
      if (t.dataset.root === 'closed') roots.push(root);
      t.remove();
    }
    const e = document.getElementById('e') ?? [...document.querySelectorAll('*')].map(one => one.shadowRoot?.getElementById('e')).find(Boolean) ??
      roots.map(root => root.getElementById('e')).find(Boolean);
    const tools = dom(roots);
    return (${work})(e, tools, shown(tools), forms(tools));
  })()`);
  const table = async (what, rows, work) => {
    const wrong = [];
    for (const [html, expected] of rows) {
      const got = await on(html, work).catch(error => error.message);
      if (JSON.stringify(got) !== JSON.stringify(expected)) wrong.push([html, got, expected]);
    }
    ok(`${what}: ${rows.length}`, !wrong.length, wrong);
  };

  // --- What can be read
  await table('content of a style', [
    ['"Sil"', 'Sil'], ['"a" "b"', 'ab'], ['counter(a) ". Sil"', '. Sil'], ['counters(a, ".") "x"', 'x'], ['counter(a, upper-roman) "x"', 'x'],
    ['url("a)b.png") "Sil"', 'Sil'], ['linear-gradient(rgb(0, 0, 0), rgb(1, 1, 1)) "x"', 'x'], ['url("a.png") / "Sil"', 'Sil'],
    ['"\\53 il"', 'Sil'], ['"say \\"x\\""', 'say "x"'], ['none', ''], ['normal', ''], ['open-quote "x" close-quote', 'x'],
    ['counter(a, hebrew)', null], ['element(#a) "Sil"', null], ['"open', null],
  ].map(([content, words]) => [`<i id="e" title='${content}'></i>`, words]), '(e, _, { wordsOf }) => { const w = wordsOf(e.title); return w && w.trim(); }');
  await table('text of an element', [
    ['<button id="e">Hesabı <b>sil</b></button>', 'Hesabı sil'],
    ['<button id="e">Hesabı<div>sil</div></button>', 'Hesabı sil'],
    ['<button id="e"><i style="display:none">not</i><i style="visibility:hidden">not</i>Go</button>', 'Go'],
    ['<input id="e" type="button" value="Sil" aria-label="x">', 'Sil'],
    ['<input id="e" type="submit">', 'Submit'], ['<input id="e" type="reset">', 'Reset'], ['<input id="e" type="image" alt="Buy">', 'Buy'],
    ['<input id="e" value="typed">', ''], ['<label id="e">City <input value="typed"></label>', 'City'], ['<div id="e" contenteditable>typed</div>', ''],
    ['<button id="e"><img alt="Sil"></button>', 'Sil'],
    ['<button id="e"><span><template data-root="open">Sil</template></span></button>', 'Sil'],
    ['<button id="e"><span><template data-root="closed">Sil</template></span></button>', 'Sil'],
    ['<button id="e"><span>Go<template data-root="closed">Sil <slot></slot></template></span></button>', 'Sil Go'],
    ['<button id="e"><script>not</script><style>not {}</style>Go</button>', 'Go'],
    // Only a part of it could hide the rest.
    [`<div id="e">${'x  '.repeat(40_000)}<b>Sil</b></div>`, undefined],
    [`<div id="e">${'<i></i>'.repeat(6000)}</div>`, undefined],
  ], '(e, _, { textOf }) => textOf(e)');
  await table('what belongs to a press on no control', [
    ['<div style="cursor:pointer"><b id="e">Hesabı</b> <b>sil</b></div>', 'Hesabı sil'],
    ['<div onclick="0"><b id="e">Hesabı</b> <b>sil</b></div>', 'Hesabı sil'],
    ['<p>Before</p><p><b id="e">Hesabı</b> sil</p>', 'Hesabı sil'],
    [`<div style="cursor:pointer"><p id="e">Go</p>${'<p>long and longer</p>'.repeat(20)}</div>`, 'Go long and longer'],
    ['<div style="cursor:pointer"><b id="e">Row</b> <button>Sil</button></div>', 'Row'],
  ], '(e, { tagOf }, { areaOf, areaText }) => areaText(areaOf(e), one => tagOf(one) === "button")');

  // --- Forms
  const FACTS = `(e, { pathOf }, _, { factsOf }) => {
    const { form, submits, action, search, secretForm, hasInputs } = factsOf(pathOf(e), false);
    return [form ? 'form' : null, submits, action, search, secretForm, hasInputs];
  }`;
  await table('facts of a form', [
    ['<form><button id="e"></button></form>', ['form', true, null, false, false, false]],
    ['<form><button id="e" type="button"></button></form>', ['form', false, null, false, false, false]],
    ['<button id="e"></button>', [null, false, null, false, false, false]],
    ['<button id="e" form="f"></button><form id="f" action="/a"><input></form>', ['form', true, '/a', false, false, true]],
    ['<form action="/a"><input type="search"><button id="e" formaction="/b"></button></form>', ['form', true, '/b', true, false, true]],
    ['<form method="post"><input type="search"><button id="e"></button></form>', ['form', true, null, false, false, true]],
    ['<form action="/a"><input type="search"><button id="e" formmethod="post"></button></form>', ['form', true, '/a', false, false, true]],
    ['<form method="dialog" action="/a"><button id="e"></button></form>', ['form', true, null, false, false, false]],
    ['<form><input type="password"><button id="e"></button></form>', ['form', true, null, false, true, true]],
    ['<form><input autocomplete="cc-number"><button id="e"></button></form>', ['form', true, null, false, true, true]],
    ['<form><span><template data-root="open"><button id="e"></button></template></span></form>', ['form', true, null, false, false, false]],
    ['<form><span><template data-root="closed"><button id="e"></button></template></span></form>', ['form', true, null, false, false, false]],
    ['<form><span><template data-root="open"><input type="password"></template></span><button id="e"></button></form>', ['form', true, null, false, true, true]],
    ['<form><span><template data-root="closed"><input type="password"></template></span><button id="e"></button></form>', ['form', true, null, false, true, true]],
    ['<form><a-b type="submit"><b id="e"></b></a-b></form>', ['form', true, null, false, false, false]],
    ['<form action="/a"><input name="action"><input name="method"><button id="e"></button></form>', ['form', true, '/a', false, false, true]],
  ], FACTS);

  // --- The way through shadow roots
  await table('the way of an event', [
    ['<p><i id="e"></i></p>', 'i p body html'],
    ['<p><i id="e"></i><template data-root="open"><b><slot></slot></b></template></p>', 'i slot b p body html'],
    ['<p><i id="e"></i><template data-root="closed"><b><slot></slot></b></template></p>', 'i slot b p body html'],
    ['<p><template data-root="closed"><b id="e"></b></template></p>', 'b p body html'],
    ['<form><input name="parentNode"><i id="e"></i></form>', 'i form body html'],
  ], '(e, { pathOf, tagOf }) => pathOf(e).map(tagOf).join(" ")');
  await table('what is hit', [
    ['<p style="width:9em"><template data-root="open"><b><slot></slot></b></template>Text</p>', 'slot'],
    ['<p style="width:9em"><template data-root="open"><b><slot></slot></b></template><i>Text</i></p>', 'slot'],
    ['<p style="width:9em;padding:9px 9px 9px 90px"><template data-root="open"><b><slot></slot></b></template>Text</p>', 'host'],
    ['<p style="width:9em"><template data-root="open"><b style="position:absolute"><slot></slot></b><u style="position:absolute"><slot name="n"></slot></u></template>Text<i slot="n" style="pointer-events:none">Text</i></p>', 'u'],
  ], `(_, { hitIn, tagOf }) => {
    const p = document.querySelector('p'), r = p.getBoundingClientRect();
    const hit = hitIn(p.shadowRoot, r.x + 10, r.y + r.height / 2 || r.y + 5);
    return hit === null ? 'host' : hit && tagOf(hit);
  }`);
};
