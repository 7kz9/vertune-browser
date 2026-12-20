"""Embedded-shell history regression using a real same-document browser navigation.

Native WebView2 IPC is simulated after observing callbacks in Chromium.
"""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ui = Path(__file__).resolve().parents[1] / 'ui'
html = (ui / 'index.html').read_text(encoding='utf-8')
for slot, name in [('CSS', 'style.css'), ('ICONS', 'icons.js'), ('APP', 'app.js'),
                   ('DESIGN', 'design.js'), ('FEATURES', 'features.js')]:
    html = html.replace('/*' + slot + '*/', (ui / name).read_text(encoding='utf-8'))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    p = browser.new_page()
    errors = []
    p.on('pageerror', lambda error: errors.append(str(error)))
    p.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
    p.route('https://vertune.invalid/', lambda r: r.fulfill(
        body=html, content_type='text/html; charset=utf-8'))
    p.route('https://vertune.invalid/art/*', lambda r: r.fulfill(
        path=ui / 'art' / r.request.url.split('/')[-1]))
    p.goto('https://vertune.invalid/')
    p.evaluate("receive(['boot',0,null,null]);go('https://site.test/start');")
    p.evaluate("receive(['url',state.active,'https://site.test/start',false]);")
    assert p.evaluate("state.history.length===0")
    p.evaluate("receive(['done',state.active,'https://site.test/start']);")
    assert p.evaluate("state.history.length===1")

    site = browser.new_page()
    site.route('https://site.test/**', lambda r: r.fulfill(
        body="""<title>Start</title><button onclick="history.pushState({},'', '/article');document.title='Article'">Article</button>""",
        content_type='text/html'))
    loads = []
    site.on('load', lambda *args: loads.append(1))
    site.goto('https://site.test/start')
    site.locator('button').click()
    assert len(loads) == 1 and site.url == 'https://site.test/article'
    p.evaluate("""url=>{
        receive(['url',state.active,url,true]);
        receive(['title',state.active,'Article']);
        openToolbarPanel('history');
    }""", site.url)
    assert p.evaluate("current().url.endsWith('/article') && $('address').value.endsWith('/article')")
    assert p.evaluate("state.history.map(h=>h.url).join()") == \
           'https://site.test/article,https://site.test/start'
    assert 'Article' in p.locator('#content').inner_text()

    # A same-document change followed by a finish for the same URL is not a second row.
    p.evaluate("receive(['done',state.active,current().url]);")
    assert p.evaluate("state.history.length===2")
    p.evaluate("""receive(['url',state.active,'https://site.test/article#top',true]);
    receive(['url',state.active,'https://site.test/article',true]);""")
    assert p.evaluate("state.history[0].url") == 'https://site.test/article'

    p.evaluate("""receive(['boot',0,null,{private:true}]);sent=[];
        go('https://site.test/start');
        receive(['done',state.active,'https://site.test/start']);
        receive(['url',state.active,'https://site.test/article',true]);
        shutdown();""")
    assert p.evaluate("current().url.endsWith('/article') && !state.history.length")
    assert p.evaluate("!sent.some(x=>x[0]==='save') && sent.some(x=>x[0]==='quit'&&x[2]===null)")
    assert not errors, errors
    browser.close()
    print('History: new documents, SPA and fragment changes, no duplicates, private isolation')
