"""Checks Focus + shield lifecycle + native geometry IPC without Windows; no real website traffic."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parents[1]
ui = root / 'ui'
sleep_available = "case 'tabAudio':" in (ui / 'features.js').read_text(encoding='utf-8')
assert sleep_available, "The combined regression must include native tab sleep events."
html = (ui / 'index.html').read_text(encoding='utf-8')
for slot, name in [('CSS', 'style.css'), ('ICONS', 'icons.js'), ('APP', 'app.js'),
                   ('DESIGN', 'design.js'), ('FEATURES', 'features.js')]:
    html = html.replace('/*' + slot + '*/', (ui / name).read_text(encoding='utf-8'))
state = {'vertical': True, 'leftSidebar': True, 'active': 1, 'tabs': [
    {'id': 1, 'url': 'https://one.invalid/', 'title': 'First fixture'},
    {'id': 2, 'url': 'https://two.invalid/', 'title': 'Second fixture'}]}
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get('CHROME'), args=['--no-sandbox'])
    for width, scale in [(1024, 1.25), (820, 1.5)]:
        page = browser.new_page(viewport={'width': width, 'height': 650},
                                device_scale_factor=scale, reduced_motion='reduce')
        page.set_default_timeout(3000)
        errors = []
        page.on('pageerror', lambda e: errors.append(str(e)))
        page.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
        page.route('https://luma.invalid/', lambda r: r.fulfill(
            body=html, content_type='text/html; charset=utf-8'))
        page.route('https://luma.invalid/art/*', lambda r: r.fulfill(path=ui/'art'/r.request.url.split('/')[-1]))
        page.goto('https://luma.invalid/')
        run = page.evaluate
        last = lambda cmd: run('k => sent.filter(msg => msg[0]===k).at(-1)', cmd)
        run('s => receive(["boot",0,s,null])', state)
        assert page.locator('body').get_attribute('data-chrome') == 'graphite'
        assert last('vertical')[2] is True

        sleep_pending = None
        if sleep_available:
            # Load the other tab once; ask it to suspend while it's in the background.
            page.locator('#strip .tab[data-id="2"]').click()
            run('receive(["done",2,"https://two.invalid/"]); receive(["tabAudio",2,false])')
            page.locator('#strip .tab[data-id="1"]').click()
            page.click('nav [data-panel=memory]')
            page.get_by_role('button', name='Приостановить фоновые', exact=True).click()
            sleep_pending = last('sleep')
            assert sleep_pending[1] == 2 and isinstance(sleep_pending[3], int)
            page.keyboard.press('Escape')

        # Leave native work outstanding when the keyboard switches presentation.
        page.click('#shield')
        drawer = page.locator('#drawer')
        assert drawer.get_attribute('data-side') == 'right' and drawer.is_visible()
        assert last('drawer')[2] == 'right'
        first = last('blocked')
        listing = last('cosmeticList')
        assert first[1] == listing[1] == 1
        run('([_, id, v, token]) => receive(["cosmeticRules",id,{host:"one.invalid",selectors:[]},token])', listing)
        page.get_by_role('textbox', name='CSS-селектор для скрытия').fill('.one-ad')
        page.get_by_role('button', name='Предпросмотр', exact=True).click()
        pending = last('cosmeticPreview')
        run('([_,id,v,g])=>receive(["cosmeticPreviewed",id,v,g])', pending)
        assert page.get_by_text('Предпросмотр активен только в этой вкладке.').is_visible()

        page.keyboard.press('Control+Shift+F')
        assert page.locator('#leaveFocus').is_visible() and not drawer.is_visible()
        assert not page.locator('#strip').is_visible()
        assert last('vertical')[2] is False and last('drawer')[2] is None
        assert last('cosmeticPreviewClear')[3] == pending[3]
        assert run('state.vertical') is True  # UI mode didn't overwrite user's tabs preference.

        # Tab search must remain functional with the strip gone, while delayed replies
        # belong to the old site. Closing that drawer must release the native clip.
        page.keyboard.press('Control+Shift+A')
        page.locator('#findTab').fill('Second')
        page.keyboard.press('ArrowDown')
        page.keyboard.press('Enter')
        assert run('state.active') == 2 and not drawer.is_visible()
        assert last('drawer')[2] is None
        if sleep_pending:
            run('([_,id,v,g])=>receive(["sleeping",id,true,g])', sleep_pending)
            assert run('!sleeping.has(2)')
            assert last('show')[1] == 2
        page.click('#shield')
        second = last('blocked')
        assert second[1] == 2
        run('([_,id,v,g])=>receive(["blockingStats",id,{network:8,automatic:3},g])', second)
        counts = lambda: (page.locator('#blockedCount').inner_text(), page.locator('#automaticCount').inner_text())
        current_text = counts()
        assert current_text[0].endswith(' · 8') and current_text[1].endswith(' · 3')
        run('([_,id,v,g])=>receive(["blockingStats",id,{network:77,automatic:66},g])', first)
        assert counts() == current_text
        run('([_,id,v,g])=>receive(["cosmeticPreviewed",id,v,g])', pending)
        assert not page.get_by_text('Предпросмотр активен только в этой вкладке.').is_visible()

        # Escape while Focus and then leave Focus using the real button. Both drawer
        # sides should still be tied to the input that opened them, at fractional DPI.
        page.keyboard.press('Escape')
        page.click('#leaveFocus')
        assert not page.locator('#leaveFocus').is_visible() and last('vertical')[2] is True
        assert page.locator('#strip').get_attribute('aria-orientation') == 'vertical'
        for selector, side in [('nav [data-panel=settings]', 'left'), ('header [data-panel=settings]', 'right')]:
            page.click(selector)
            assert drawer.get_attribute('data-side') == side and last('drawer')[2] == side
            page.keyboard.press('Escape')
            assert not drawer.is_visible() and last('drawer')[2] is None
        assert not errors, errors
        print(f'PASS Graphite/Focus + shield + drawer{" + sleep race" if sleep_available else ""} at {width}px/{scale}x DPI')
        page.close()
    browser.close()
