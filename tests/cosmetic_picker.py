"""Chromium picker test; simulate WebView2's control flow using local page routes."""
from pathlib import Path
import os
from playwright.sync_api import sync_playwright
js=(Path(__file__).resolve().parents[1]/'src'/'element_picker.js').read_text()
site="https://picker.example/"
page='''<div><button id="sponsorBox" style="position:absolute;left:100px;top:50px;width:200px;height:60px;transform:translate(20px,12px)">Test</button></div><div><span class="repeated">A</span><span class="repeated">B</span></div>'''
with sync_playwright() as pw:
    b=pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    p=b.new_page()
    p.route(site,lambda r:r.fulfill(body=page,content_type='text/html'))
    p.goto(site)
    run=lambda gen:p.evaluate(f"() => {{ window.picked='waiting'; ({js})({{host:'picker.example',generation:{gen}}}).then(v=>window.picked=v); }}")
    run(1)
    p.evaluate("document.getElementById('sponsorBox').click()")
    assert p.evaluate("picked") == 'waiting'
    p.locator('#sponsorBox').click()
    assert p.evaluate("picked") == '#sponsorBox'
    run(2)
    p.locator('span').nth(1).click()
    assert p.evaluate("picked") == 'span:nth-of-type(2)'
    run(3)
    p.keyboard.press('Escape')
    assert p.evaluate("picked") is None
    run(4)
    p.evaluate('window.__vertunePicker.finish(null)')
    assert p.evaluate("picked") is None
    cdp=p.context.new_cdp_session(p)
    frame=cdp.send('Page.getFrameTree')['frameTree']['frame']['id']
    world=lambda:cdp.send('Page.createIsolatedWorld',{'frameId':frame,'worldName':'VertuneCosmetic'})['executionContextId']
    old=world()
    cdp.send('Runtime.evaluate',{'contextId':old,'expression':"globalThis.onlyIsolated = 'only';"})
    same=world()
    out=cdp.send('Runtime.evaluate',{'contextId':same,'expression':"globalThis.onlyIsolated",'returnByValue':True})
    assert out['result']['value']=='only'
    assert p.evaluate("typeof globalThis.onlyIsolated") == 'undefined'
    # Actual apply script from native source, evaluated in the named context.
    src=(Path(__file__).resolve().parents[1]/'src'/'engine.rs').read_text()
    expr=src[src.index('r#"(({{host,selectors,generation'):].split('"#);',1)[0][3:]
    import json
    def apply(host, selectors, generation):
        script=expr.replace('{{','{').replace('}}','}').replace('{args}',json.dumps(dict(host=host,origin=site.rstrip('/'),selectors=selectors,generation=generation)))
        ret=cdp.send('Runtime.evaluate',{'contextId':world(),'expression':script,'returnByValue':True})
        assert 'exceptionDetails' not in ret,ret
    apply('wrong.example',['#sponsorBox'],1)
    assert p.locator('#sponsorBox').is_visible()
    apply('picker.example',['#sponsorBox'],2)
    assert not p.locator('#sponsorBox').is_visible()
    apply('picker.example',[],1)
    assert not p.locator('#sponsorBox').is_visible()
    apply('picker.example',[],3)
    assert p.locator('#sponsorBox').is_visible()
    print('CDP: named context kept isolated, exact host apply, generation order, reversible same document.')
    print('Picker: translated element, synthetic click ignored, duplicate class path, Escape, explicit cancellation')
    b.close()
