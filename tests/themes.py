"""Verify built-in wallpaper gallery, local image decoding and private persistence."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ui = Path(__file__).resolve().parents[1] / 'ui'
html = (ui / 'index.html').read_text(encoding='utf-8')
for key, source in [('CSS','style.css'),('ICONS','icons.js'),('APP','app.js'),('DESIGN','design.js'),('FEATURES','features.js')]:
    html = html.replace('/*' + key + '*/', (ui / source).read_text(encoding='utf-8'))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    for private, width, scale in [(False, 1280, 1), (False, 820, 2), (True, 820, 2)]:
        page = browser.new_page(viewport={'width': width, 'height': 650}, device_scale_factor=scale, reduced_motion='reduce')
        errors, requested = [], set()
        page.on('pageerror', lambda error: errors.append(str(error)))
        page.on('requestfailed', lambda req: errors.append(req.url))
        page.on('request', lambda req: requested.add(req.url.rsplit('/', maxsplit=1)[-1]))
        page.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
        page.route('https://luma.invalid/', lambda r: r.fulfill(body=html, content_type='text/html; charset=utf-8'))
        page.route('https://luma.invalid/art/*', lambda r: r.fulfill(path=ui/'art'/r.request.url.split('/')[-1]))
        page.goto('https://luma.invalid/')
        page.evaluate("p => receive(['boot',0,null,{private:p}])", private)
        page.click('#custom')
        gallery = page.get_by_role('radiogroup', name='Фон новой вкладки')
        assert gallery.get_by_role('radio').count() == 8
        assert gallery.evaluate('(g) => g.scrollWidth <= g.clientWidth')
        assert page.get_by_role('button', name='Своё фото или видео').count() == (0 if private else 1)
        for key, name in [('aurora','Северное сияние'),('orbit','Орбита')]:
            button = gallery.get_by_role('radio', name=name)
            thumb = button.locator('.swatch')
            assert thumb.evaluate('(n) => getComputedStyle(n).backgroundImage').endswith(f'{key}-small.webp")')
            button.click()
            assert button.get_attribute('aria-checked') == 'true'
            assert page.locator('body').get_attribute('data-bg') == key
            assert page.locator('.wall').evaluate('(w) => getComputedStyle(w).backgroundImage').endswith(f'{key}.webp")')
            assert page.evaluate('async (key) => {const a=new Image();a.src=`/art/${key}.webp`;await a.decode();return a.naturalWidth>a.naturalHeight}', key)
        assert {'aurora.webp','orbit.webp','aurora-small.webp','orbit-small.webp'} <= requested
        page.evaluate('shutdown()')
        quit_message = page.evaluate("sent.filter(v=>v[0]==='quit').at(-1)")
        if private:
            assert quit_message[2] is None
            assert not page.evaluate("sent.some(v=>v[0]==='save')")
        else:
            assert quit_message[2]['bg'] == 'orbit'
        assert not errors, errors
        page.close()
        print(f'PASS width={width}, scale={scale}, private={private}')
    browser.close()
