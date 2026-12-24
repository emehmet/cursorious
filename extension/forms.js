// What the form around an element would do with a press or with Return.

/** Handed over as text, with what `dom()` gives. `way` is the element and all around it. */
export function forms(dom) {
  const { is, isForm, read, pathOf, fieldsOf, deep, ownerOf } = dom;

  /** The one a field belongs to. A shadow root hides that from the field, but not from who looks. */
  const formOf = e => {
    const own = isForm(e) ? e : e.form;
    return isForm(own) ? own : pathOf(e).find(isForm) ?? null;
  };
  /**
   * A button in the shadow root of a component does not send the form around it by
   * itself, but that is what the component is for. One of the type "button" is not.
   */
  const isSubmit = e =>
    (is(e, 'button, input') && /^(submit|image)$/.test(e.type) && !!formOf(e)) ||
    (dom.tagOf(e).includes('-') && is(e, '[type="submit" i]') && !!formOf(e));

  const isInput = e =>
    is(e, 'textarea') ||
    (is(e, 'input') && !/^(checkbox|radio|button|submit|reset|image|file|range|color|hidden)$/.test(e.type));
  /** The guard knows more of them, but it can be hindered. */
  const isSecret = e =>
    isInput(e) &&
    (/^\s*password\s*$/i.test(read(e, 'type')) ||
      /(^|\s)(current-password|new-password|one-time-code|cc-\S+)(\s|$)/i.test(read(e, 'autocomplete')) ||
      !['none', '', undefined].includes(getComputedStyle(e).webkitTextSecurity));

  /** The fields that are used together with this element. */
  const fieldsBeside = (form, of) => {
    const all = deep(ownerOf(of), 'input, textarea');
    if (form) return all.filter(e => formOf(e) === form);
    return all.filter(e => !formOf(e) && e.checkVisibility({ visibilityProperty: true }));
  };

  /** What would happen on this way. */
  const factsOf = (way, isKey) => {
    const form = way.map(e => (is(e, 'button, input, select, textarea, output, fieldset, object') ? formOf(e) : null)).find(Boolean) ??
      way.find(isForm) ?? null;
    const button = way.find(isSubmit) ?? (form && [...fieldsOf(form)].find(isSubmit)) ?? null;
    const get = name => (button && read(button, `form${name}`)) ?? (form && read(form, name));
    const isDialog = /^\s*dialog\s*$/i.test(get('method'));
    const submits = way.some(isSubmit);
    const isSearch = e => is(e, 'input[type="search" i], search, [role~="searchbox" i], [role~="search" i]');
    const address = !isDialog && (submits || isKey) && form && get('action');
    const fields = fieldsBeside(form, way[0]);
    return {
      form, submits,
      /** Where it is sent, unless that is the page itself. */
      action: address ? address : null,
      search: !!form && !isDialog && !/^\s*post\s*$/i.test(get('method')) && [...way, ...fieldsOf(form)].some(isSearch),
      secretForm: fields.some(isSecret),
      hasInputs: fields.some(isInput),
    };
  };
  return { formOf, isSubmit, isInput, isSecret, fieldsBeside, factsOf };
}
