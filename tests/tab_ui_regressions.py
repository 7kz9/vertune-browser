"""Wheel, tab search focus, and context-drawer side regressions in the embedded shell."""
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
    p = browser.new_page(viewport={'width': 1024, 'height': 680})
    errors = []
    p.on('pageerror', lambda error: errors.append(str(error)))
    p.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
    p.route('https://luma.invalid/', lambda r: r.fulfill(body=html, content_type='text/html; charset=utf-8'))
    p.route('https://luma.invalid/art/*', lambda r: r.fulfill(path=ui / 'art' / r.request.url.split('/')[-1]))
    p.goto('https://luma.invalid/')

    # Use real wheel input. A long vertical rail must scroll down, and the same
    # input must continue to pan the overflow in the standard horizontal mode.
    p.evaluate("""receive(['boot',0,{vertical:true,tabs:Array.from({length:40},
      (_,i)=>({id:i+1,url:'',title:'Tab '+i})),active:1},null])""")
    p.locator('#strip').hover()
    assert p.locator('#strip').get_attribute('aria-orientation') == 'vertical'
    assert p.evaluate("$('strip').scrollHeight > $('strip').clientHeight && $('strip').scrollTop === 0")
    p.mouse.wheel(0, 480)
    p.wait_for_function("() => document.getElementById('strip').scrollTop > 0", timeout=2500)
    p.click('header [data-panel=settings]')
    p.get_by_role('switch', name='Вертикальные вкладки').click()
    p.click('#dismiss')
    assert p.locator('#strip').get_attribute('aria-orientation') == 'horizontal'
    p.locator('#strip').hover()
    p.mouse.wheel(0, 480)
    p.wait_for_function("() => document.getElementById('strip').scrollLeft > 0", timeout=2500)

    p.evaluate("""receive(['boot',0,{tabs:Array.from({length:5},(_,i)=>
      ({id:i+1,url:'https://example.test/'+i,title:'Tab '+i})),active:1},null])""")
    p.click('#tabs')
    search = p.locator('#findTab')
    search.fill('Tab')
    search.press('Home')
    search.press('Shift+ArrowRight')
    p.evaluate("window.originalSearch=$('findTab');receive(['title',2,'Tab B (updated)'])")
    assert p.evaluate("""document.activeElement === originalSearch &&
      $('findTab').selectionStart === 0 && $('findTab').selectionEnd === 1""")
    assert p.get_by_role('button', name='Tab B (updated)', exact=True).is_visible()

    # Title changes should not steal focus while using the keyboard to choose a row,
    # even when the focused row is the one whose title changes.
    p.get_by_role('button', name='Tab B (updated)', exact=True).focus()
    p.evaluate("window.originalRowButton=document.activeElement;receive(['title',2,'Tab B (renamed)'])")
    assert p.evaluate("document.activeElement === originalRowButton")
    assert p.get_by_role('button', name='Tab B (renamed)', exact=True).is_visible()
    search.fill('renamed')
    assert p.locator('#tabResults .row:visible').count() == 1
    search.press('Enter')
    assert p.evaluate("state.active === 2")
    assert not p.locator('#drawer').is_visible()

    # Native clip IPC and shell placement must agree on both sides, and a
    # keyboard context-menu invocation uses the target rather than fake x=0.
    left = p.locator('#strip .tab').first
    right = p.locator('#strip .tab').last
    for target, side in [(left, 'left'), (right, 'right')]:
        target.scroll_into_view_if_needed()
        box = target.bounding_box()
        assert ('right' if box['x'] + box['width'] / 2 > 512 else 'left') == side
        target.click(button='right')
        assert p.locator('#drawer').get_attribute('data-side') == side
        assert p.evaluate("sent.filter(v=>v[0]==='drawer').at(-1)[2]") == side
        p.click('#dismiss')
    right.dispatch_event('contextmenu', {'button': 0, 'clientX': 0})
    assert p.locator('#drawer').get_attribute('data-side') == 'right'
    p.click('#dismiss')

    # Top toolbar and left rail buttons preserve their own sides.
    p.click('header [data-panel=settings]')
    assert p.locator('#drawer').get_attribute('data-side') == 'right'
    p.click('nav [data-panel=settings]')
    assert p.locator('#drawer').get_attribute('data-side') == 'left'
    p.click('#dismiss')

    # Start-page tile editors also open on the side of invocation.
    p.click('#new')
    for target, side in [(p.locator('.tile').first, 'left'), (p.locator('.tile:not(.add)').nth(4), 'right')]:
        box = target.bounding_box()
        assert ('right' if box['x'] + box['width'] / 2 > 512 else 'left') == side
        target.click(button='right')
        assert p.locator('#drawer').get_attribute('data-side') == side
        p.click('#dismiss')

    assert not errors, errors
    print('Tab UI regressions: wheel axes, search focus and selection, context drawer sides')
    browser.close()
