"""Graphite, Focus, dedicated tab switcher and compact downloads shell regression."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ui = Path(__file__).resolve().parents[1] / 'ui'
html = (ui / 'index.html').read_text(encoding='utf-8')
for key, path in [('CSS', 'style.css'), ('ICONS', 'icons.js'), ('APP', 'app.js'), ('DESIGN', 'design.js'), ('FEATURES', 'features.js')]:
    html = html.replace('/*' + key + '*/', (ui / path).read_text(encoding='utf-8'))
fixtures = [
    {'id': i + 1, 'title': 'Тема ' + str(i), 'url': 'https://fixture.test/' + str(i)}
    for i in range(1, 13)
]

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    for width, scale in [(1360, 1), (820, 1.5)]:
        page = browser.new_page(viewport={'width': width, 'height': 820}, device_scale_factor=scale,
                                reduced_motion='reduce')
        errors = []
        page.on('pageerror', lambda error: errors.append(str(error)))
        page.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
        page.route('https://luma.invalid/', lambda r: r.fulfill(body=html, content_type='text/html; charset=utf-8'))
        page.route('https://luma.invalid/art/*', lambda r: r.fulfill(path=ui/'art'/r.request.url.split('/')[-1]))
        page.goto('https://luma.invalid/')
        page.evaluate("""tabs => receive(['boot',0,{tabs:[{id:1,title:'',url:''},...tabs],active:1},null])""", fixtures)
        assert page.locator('body').get_attribute('data-chrome') == 'graphite'
        assert page.locator('#strip').is_visible()
        assert page.locator('#strip .tab.selected').evaluate("(t) => getComputedStyle(t, '::before').height") == '2px'
        assert page.locator('#leaveFocus').is_hidden()
        page.locator('#custom').click()
        appearance = page.get_by_role('radiogroup', name='Оформление браузера')
        appearance.get_by_role('radio', name='Классика').click()
        assert page.locator('body').get_attribute('data-chrome') == 'classic'
        assert page.locator('body').get_attribute('data-bg') == 'fjord'
        appearance.get_by_role('radio', name='Графит').click()
        focus_switch = page.get_by_role('switch', name='Режим «Фокус»')
        focus_switch.click()
        assert focus_switch.get_attribute('aria-checked') == 'true'
        assert page.locator('#strip').is_hidden()
        page.locator('#dismiss').click()
        page.locator('#leaveFocus').click()
        assert page.locator('#strip').is_visible()
        if width == 1360 and os.getenv('PREVIEW_GRAPHITE'):
            page.locator('.brand img').evaluate('img => img.decode()')
            page.screenshot(path=os.environ['PREVIEW_GRAPHITE'])
        page.keyboard.press('Control+Shift+F')
        assert page.locator('#leaveFocus').is_visible()
        assert page.locator('#tabControlLabel').inner_text() == 'Вкладки'
        assert page.locator('#focusCaption').inner_text() == 'Новая вкладка'
        assert page.locator('#strip').is_hidden() and page.locator('#count').inner_text() == '13'
        if width == 1360 and os.getenv('PREVIEW_FOCUS'):
            page.mouse.move(14, 150)
            page.screenshot(path=os.environ['PREVIEW_FOCUS'])
        page.keyboard.press('Control+Shift+A')
        query = page.locator('#findTab')
        assert query.evaluate('(q) => document.activeElement === q')
        query.fill('Тема 12')
        assert page.locator('#tabResults .row:visible').count() == 1
        query.press('ArrowDown')
        assert page.evaluate("document.activeElement.textContent === 'Тема 12'")
        page.keyboard.press('ArrowUp')
        assert query.evaluate('(q) => document.activeElement === q')
        page.keyboard.press('Escape')
        assert page.locator('#drawer').is_hidden()
        assert page.locator('#tabs').evaluate('(b) => document.activeElement === b')
        page.locator('#tabs').click()
        query.fill('Тема 12')
        query.press('Enter')
        assert page.locator('#drawer').is_hidden()
        assert page.evaluate("current().url === 'https://fixture.test/12'")
        assert page.locator('#focusCaption').inner_text() == 'Тема 12'
        page.locator('#hideLeftSidebar').click()
        assert page.locator('#showLeftSidebar').is_visible()
        page.locator('#showLeftSidebar').click()
        assert page.locator('#hideLeftSidebar').is_visible()
        page.locator('#downloadsButton').click()
        assert page.locator('#drawer').get_attribute('data-side') == 'right'
        page.evaluate("""receive(['jobs',0,[{id:'one', path:'C:/demo/file.zip',
                         status:'complete',total:100,bytes:100}]])""")
        assert page.locator('#jobs strong').inner_text() == 'file.zip'
        assert page.locator('#jobs strong').get_attribute('title') == 'file.zip'
        assert page.evaluate("document.querySelector('#jobs').getBoundingClientRect().top < document.querySelector('#downloadLink').getBoundingClientRect().top")
        assert page.locator('#content').evaluate('(b) => b.scrollWidth <= b.clientWidth')
        page.mouse.click(width // 3, 560)
        assert page.locator('#drawer').is_hidden()
        page.locator('#leaveFocus').click()
        assert page.locator('#strip').is_visible()
        assert page.locator('#strip .tab.selected .label').inner_text() == 'Тема 12'
        assert page.evaluate("""() => {
            const rail = document.querySelector('#strip').getBoundingClientRect();
            const tab = document.querySelector('#strip .tab.selected').getBoundingClientRect();
            return Math.ceil(tab.right) <= Math.ceil(rail.right);
        }""")
        page.locator('header [data-panel=settings]').click()
        page.get_by_role('switch', name='Вертикальные вкладки').click()
        assert page.locator('#strip').get_attribute('aria-orientation') == 'vertical'
        page.evaluate("receive(['shortcut',state.active,70,true])")
        assert page.locator('#strip').is_hidden()
        assert page.evaluate("sent.filter(x=>x[0]==='vertical').at(-1)[2] === false")
        page.locator('#leaveFocus').click()
        assert page.locator('#strip').get_attribute('aria-orientation') == 'vertical'
        assert page.evaluate("sent.filter(x=>x[0]==='vertical').at(-1)[2] === true")
        page.evaluate("toggleFocusMode(); shutdown()")
        assert page.evaluate("!Object.hasOwn(sent.at(-1)[2], 'focusTabs') && sent.at(-1)[2].vertical")
        assert not errors, errors
        page.close()
        print(f'PASS Graphite, Focus, downloads: {width}px @ {scale}×')
    browser.close()
