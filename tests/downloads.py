"""Download drawer regressions; native transfer execution is separately tested in Rust."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ui = Path(__file__).resolve().parents[1] / 'ui'
html = (ui / 'index.html').read_text(encoding='utf-8')
for key, file in [('CSS', 'style.css'), ('ICONS', 'icons.js'), ('APP', 'app.js'), ('DESIGN', 'design.js'), ('FEATURES', 'features.js')]:
    html = html.replace('/*' + key + '*/', (ui / file).read_text(encoding='utf-8'))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    page = browser.new_page(viewport={'width': 1360, 'height': 840})
    page.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
    page.route('**/*', lambda r: r.fulfill(status=200, content_type='text/html; charset=utf-8', body=html)
               if r.request.url == 'https://luma.invalid/' else r.abort())
    page.goto('https://luma.invalid/')
    js = page.evaluate
    js("receive(['boot',0,null,null]);openToolbarPanel('downloads')")
    field = page.get_by_placeholder('Прямая ссылка на файл')
    field.fill('https://fixture.test/file.txt')
    page.get_by_text('Скачать с докачкой', exact=True).click()
    field.fill('https://other.test/typed-but-not-submitted')
    key = js('state.pending[0].key')
    js("k=>receive(['refreshJobs',0,null,k])", key)
    retry = page.get_by_text('Продолжить · fixture.test', exact=True)
    assert retry.is_visible() and field.input_value() == 'https://other.test/typed-but-not-submitted'
    retry.click()
    assert retry.count() == 0 and field.input_value() == 'https://other.test/typed-but-not-submitted'
    assert js("sent.filter(x=>x[0]==='fetch').length") == 2
    js("k=>receive(['refreshJobs',0,k,k])", key)
    assert retry.count() == 0 and js('state.pending.length') == 0
    js("""window.fixture={id:'d0',path:'Vertune-file.txt',status:'active',bytes:10,total:50};
        receive(['jobs',0,[fixture]]);""")
    pause = page.get_by_title('Пауза', exact=True)
    pause.focus()
    js("window.original=document.activeElement;receive(['jobs',0,[{...fixture}]])")
    assert js('document.activeElement===original && original.isConnected')
    js("fixture.bytes=25;receive(['jobs',0,[fixture]])")
    assert js("document.activeElement.title==='Пауза' && document.querySelector('#jobs progress').value===25")
    js("fixture.status='paused';receive(['jobs',0,[fixture]])")
    assert js("document.activeElement.title==='Продолжить'")
    page.keyboard.press('Enter')
    assert js("sent.some(x=>x[0]==='control' && x[2].id==='d0' && x[2].action==='resume')")
    js("fixture.status='complete';receive(['jobs',0,[fixture]])")
    assert js("document.activeElement.id==='downloadLink'")
    assert field.input_value() == 'https://other.test/typed-but-not-submitted'
    browser.close()
print('Download drawer retry/input and polling focus regressions passed')
