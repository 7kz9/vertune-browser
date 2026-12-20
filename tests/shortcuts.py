"""Embedded-shell Ctrl+W regression (Chromium; native IPC is simulated)."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ui=Path(__file__).resolve().parents[1]/'ui'
html=(ui/'index.html').read_text(encoding='utf-8')
for slot,name in [('CSS','style.css'),('ICONS','icons.js'),('APP','app.js'),('DESIGN','design.js'),('FEATURES','features.js')]:
    html=html.replace('/*'+slot+'*/',(ui/name).read_text(encoding='utf-8'))
with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.getenv('CHROME'),args=['--no-sandbox'])
    p=browser.new_page()
    errors=[]
    p.on('pageerror',lambda error:errors.append(str(error)))
    p.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
    p.route('https://vertune.invalid/',lambda r:r.fulfill(body=html,content_type='text/html; charset=utf-8'))
    p.route('https://vertune.invalid/art/*',lambda r:r.fulfill(path=ui/'art'/r.request.url.split('/')[-1]))
    p.goto('https://vertune.invalid/')
    p.evaluate("receive(['boot',0,null,null]);go('https://one.test');add('https://two.test')")
    p.wait_for_function("sent.some(v=>v[0]==='mounted')")
    p.evaluate("sent=[];receive(['closeActiveTab',state.active,state.active+99])")
    assert p.evaluate("state.tabs.length===2 && !sent.length")
    p.evaluate("window.closedId=state.active;receive(['closeActiveTab',state.active,state.active])")
    assert p.evaluate("state.tabs.length===1 && current().url.includes('one.test') && sent.some(v=>v[0]==='close'&&v[1]===closedId)")
    p.evaluate("""sent=[];document.dispatchEvent(new KeyboardEvent('keydown',{
      code:'KeyW',ctrlKey:true,repeat:true,cancelable:true
    }));document.dispatchEvent(new KeyboardEvent('keydown',{
      code:'KeyW',ctrlKey:true,altKey:true,cancelable:true
    }));""")
    assert p.evaluate("state.tabs.length===1 && current().url.includes('one.test') && !sent.length")
    p.evaluate("""window.firstId=state.active; document.dispatchEvent(new KeyboardEvent('keydown',{
      code:'KeyW',ctrlKey:true,cancelable:true
    }));""")
    assert p.evaluate("state.tabs.length===1 && current().url==='' && sent.some(v=>v[0]==='close'&&v[1]===firstId) && !sent.some(v=>v[0]==='quit')")
    assert not errors,errors
    print('Ctrl+W shell: validated native message, stale guard, no repeats, modifier safety, last tab stays open')
    browser.close()
