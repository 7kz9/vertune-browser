(({host, generation}) => {
  if (location.hostname.toLowerCase().replace(/\.$/, '') !== host || !document.documentElement) return null;
  const previous = globalThis.__vertunePicker;
  if (previous?.generation >= generation) return null;
  previous?.finish(null);
  const token = /^-?[a-zA-Z_][a-zA-Z_0-9-]{0,62}$/;
  function selector(node) {
    if (!(node instanceof Element) || node === document.body || node === document.documentElement ||
        node.getRootNode() !== document || node.namespaceURI !== 'http://www.w3.org/1999/xhtml') return null;
    const matches = text => {
      if (text.length > 200) return false;
      const found = document.querySelectorAll(text);
      return found.length === 1 && found[0] === node;
    };
    if (token.test(node.id) && matches('#' + node.id)) return '#' + node.id;
    for (const cls of Array.from(node.classList).slice(0, 12)) {
      if (token.test(cls) && matches(node.localName + '.' + cls)) return node.localName + '.' + cls;
    }
    const parts = [];
    let item = node;
    while (item && item !== document.documentElement && parts.length < 6) {
      if (!token.test(item.localName)) return null;
      let index = 1;
      for (let sibling = item.previousElementSibling; sibling; sibling = sibling.previousElementSibling)
        if (sibling.localName === item.localName) index++;
      if (index > 9999) return null;
      parts.unshift(item.localName + ':nth-of-type(' + index + ')');
      const path = parts.join(' > ');
      if (matches(path)) return path;
      item = item.parentElement;
    }
    return null;
  }
  return new Promise(resolve => {
    const box = document.createElement('div');
    box.setAttribute('aria-hidden', 'true');
    const style = {
      position:'fixed', zIndex:'2147483647', pointerEvents:'none', boxSizing:'border-box',
      border:'2px solid #78f3b2', background:'rgba(53,231,141,.13)', top:'0',left:'0',
    };
    for (const [k,v] of Object.entries(style)) box.style[k]=v;
    document.documentElement.append(box);
    const handler = event => {
      if (!event.isTrusted) return;
      const node = document.elementFromPoint(event.clientX,event.clientY);
      if (!node || node === document.body || node === document.documentElement) {
        box.style.display='none';
        return;
      }
      const r=node.getBoundingClientRect();
      box.style.display='block';
      box.style.transform='translate('+r.left+'px,'+r.top+'px)';
      box.style.width=r.width+'px';box.style.height=r.height+'px';
    };
    const click = event => {
      if (!event.isTrusted || event.button !== 0) return;
      event.preventDefault();event.stopImmediatePropagation();
      let result = null;
      try { result = selector(document.elementFromPoint(event.clientX,event.clientY)); } catch {}
      finish(result);
    };
    const press = event => {
      if (!event.isTrusted || event.key !== 'Escape') return;
      event.preventDefault();event.stopImmediatePropagation();finish(null);
    };
    const finish = result => {
      clearTimeout(timer);
      box.remove();
      window.removeEventListener('pointermove',handler,true);
      window.removeEventListener('click',click,true);
      window.removeEventListener('keydown',press,true);
      if (globalThis.__vertunePicker?.generation === generation)
        globalThis.__vertunePicker={generation,finish:()=>{}};
      resolve(result);
    };
    const timer=setTimeout(()=>finish(null),30000);
    globalThis.__vertunePicker={generation,finish};
    window.addEventListener('pointermove',handler,true);
    window.addEventListener('click',click,true);
    window.addEventListener('keydown',press,true);
  });
})
