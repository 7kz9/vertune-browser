import json, os
from pathlib import Path
from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parents[1]
engine = (root / 'src/engine.rs').read_text()
picker = (root / 'src/element_picker.js').read_text()
automatic_rules = [
    line for line in (root / 'src/automatic_cosmetic.txt').read_text().splitlines()
    if line and not line.startswith('#')
]
automatic_count = engine.split('pub fn cosmetic_count(', 1)[1].split('r#"', 1)[1].split('"#;', 1)[0]
shell = (root / 'ui/features.js').read_text()
url = 'https://cosmetic.fixture./'
html = '''<style>#layered.specific { display:block !important }</style>
<button id="selected">Pick me</button>
<div class="promo" id="inline" style="display:block!important">Inline</div>
<div class="promo" id="ordinary">Ordinary</div>
<div id="layered" class="specific">External CSS</div>
<div hidden><div id="already">No visual effect</div></div>
<ins class="adsbygoogle" data-ad-client="ca-pub-123" data-ad-slot="123" id="ad">Ad slot</ins>
<article class="ad sponsored" id="keep-article">Editorial content</article>
<ins class="adsbygoogle" id="keep-ins">Generic styling only</ins>
<iframe id="keep-frame" src="https://googleads.g.doubleclick.net.example.test/pagead/view"></iframe>
<iframe id="late-frame" src="about:blank"></iframe>'''

def expr(marker, **args):
    start = engine.index('r#"(({{host,' + marker) + 3
    raw = engine[start:].split('"#);', 1)[0]
    return raw.replace('{{', '{').replace('}}', '}').replace('{args}', json.dumps(args))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    p = browser.new_page()
    p.route('**/*', lambda r: r.fulfill(body=html if r.request.url == url else '', content_type='text/html'))
    p.goto(url)
    cdp = p.context.new_cdp_session(p)
    frame = cdp.send('Page.getFrameTree')['frameTree']['frame']['id']
    world = cdp.send('Page.createIsolatedWorld', {'frameId':frame,'worldName':'VertuneCosmetic'})['executionContextId']
    def run(script):
        output = cdp.send('Runtime.evaluate', {'contextId':world,'expression':script,'returnByValue':True})
        assert 'exceptionDetails' not in output, output
        return output['result'].get('value')
    def preview(selector, generation):
        return run(expr('address,selector', host='cosmetic.fixture', address=url, selector=selector, generation=generation))
    def apply(selectors, generation, automatic=(), origin=url.rstrip('/')):
        return run(expr('selectors', host='cosmetic.fixture', origin=origin, selectors=selectors, automatic=automatic, generation=generation))
    normalize = shell[shell.index('const cosmeticHost = '):].split('function cosmeticSend',1)[0]
    assert p.evaluate("url => { const mode={};const state={active:1};const failedTabs=new Set();const current=()=>({url});" + normalize + " return cosmeticHost();}", url) == 'cosmetic.fixture'
    run("void Promise.resolve(("+picker+")({host:'cosmetic.fixture',generation:1})).then(x=>globalThis.result=x)")
    p.locator('#selected').click()
    assert run('globalThis.result') == '#selected'
    assert preview('#not-found', 1) is False
    assert preview('#already', 2) is False
    assert preview('.promo', 3) is False
    assert p.locator('#inline').is_visible() and p.locator('#ordinary').is_visible()
    assert preview('#layered', 4) is True
    assert not p.locator('#layered').is_visible()
    run("dispatchEvent(new PageTransitionEvent('pagehide'))")
    assert p.locator('#layered').is_visible()
    apply(['#ordinary', '#layered'], 1)
    assert not p.locator('#ordinary').is_visible() and not p.locator('#layered').is_visible()
    apply([], 2)
    assert p.locator('#ordinary').is_visible() and p.locator('#layered').is_visible()
    assert p.locator('#inline').get_attribute('style') == 'display:block!important'
    apply(['#ordinary'], 3, automatic_rules)
    assert p.locator('#ad').is_hidden() and p.locator('#ordinary').is_hidden()
    assert p.locator('#keep-ins').is_visible() and p.locator('#keep-article').is_visible()
    assert p.locator('#keep-frame').is_visible() and p.locator('#late-frame').is_visible()
    assert run(automatic_count) == 1  # A personal rule must not inflate this count.
    p.evaluate("""() => {
        const late = document.createElement('ins');
        late.className = 'adsbygoogle';
        late.setAttribute('data-ad-client', 'ca-pub-345');
        late.setAttribute('data-ad-slot', '678');
        late.id = 'late-ad';
        late.textContent = 'Late-slot';
        document.body.append(late);
        document.getElementById('late-frame').src = '//tpc.googlesyndication.com/safeframe/1/frame.html';
    }""")
    assert p.locator('#late-ad').is_hidden() and p.locator('#late-frame').is_hidden()
    assert p.locator('#keep-frame').is_visible() and p.locator('#keep-article').is_visible()
    assert run(automatic_count) == 3
    apply([], 4)
    apply([], 3, automatic_rules)  # Delayed old rule update cannot undo the exception.
    apply([], 5, automatic_rules, origin='https://cosmetic.fixture.:8443')
    assert p.locator('#ad').is_visible() and p.locator('#ordinary').is_visible()
    assert p.locator('#late-ad').is_visible() and p.locator('#late-frame').is_visible()
    assert run(automatic_count) == 0
    browser.close()
print('Cosmetic preview, automatic late matches, exceptions and trailing-dot regressions passed')
