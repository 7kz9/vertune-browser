"""Offline VPN drawer IPC contract. All URLs are synthetic and intercepted locally."""
import json
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ui = Path(__file__).resolve().parents[1] / 'ui'
html = (ui / 'index.html').read_text(encoding='utf-8')
for slot, name in [('APP','app.js'),('FEATURES','features.js'),('DESIGN','design.js'),
                   ('CSS','style.css'),('ICONS','icons.js')]:
    html = html.replace('/*' + slot + '*/', (ui / name).read_text(encoding='utf-8'))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv('CHROME'), args=['--no-sandbox'])
    page = browser.new_page(viewport={'width': 830, 'height': 820}, reduced_motion='reduce')
    page.set_default_timeout(3000)
    page.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
    errors = []
    page.on('pageerror', lambda e: errors.append(str(e)))
    def resource(r):
        if r.request.url == 'https://shell.invalid/':
            r.fulfill(body=html, content_type='text/html; charset=utf-8')
        elif r.request.url.startswith('https://shell.invalid/art/'):
            r.fulfill(path=ui/'art'/r.request.url.split('/')[-1])
        else:
            raise AssertionError('Unexpected network request')
    page.route('**/*', resource)
    page.goto('https://shell.invalid/')
    js = page.evaluate
    initial = dict(locations=[], selected=None, route='allTunnel', directDomains=[],
                   coreReady=False, phase='off', error=None, hasSubscription=False)
    payload = initial.copy()

    def status(**changes):
        payload.update(changes)
        js("v => receive(['vpnStatus',0,v])", payload)

    def opened():
        page.locator('header [data-panel=settings]').click()
        page.locator('#content').get_by_role('button', name='VPN браузера · VLESS').click()

    def last():
        return js('sent.at(-1)')

    js("receive(['boot',0,null,null]); sent=[]")
    assert not js("sent.some(x => x[0].startsWith('vpn'))")
    opened()
    assert last() == ['vpnStatus', 0, None]
    status()
    assert page.locator('#vpnPhase').inner_text() == 'VPN: Выключен'
    assert page.locator('#vpnConnect').is_disabled() and page.locator('#vpnRefresh').is_disabled()
    assert page.locator('#vpnInput').get_attribute('type') == 'password'
    with page.expect_file_chooser() as picker:
        page.locator('#vpnImportConfig').click()
    local_config = '{ "outbounds": [] }'
    picker.value.set_files({'name':'test.json','mimeType':'application/json','buffer':local_config.encode()})
    page.wait_for_function("sent.some(x => x[0] === 'vpnImport')")
    assert last() == ['vpnImport', 0, {'input':local_config,'sendDeviceId':False,'fallbackDns':False}]
    assert page.locator('#vpnRefresh').is_disabled()
    js("sent=[]")
    status()
    secret = 'https://subscription.invalid/sub/fixture-only-do-not-use'
    page.locator('#vpnInput').fill('http://subscription.invalid/invalid')
    page.locator('#vpnImport').click()
    assert not js("sent.some(x => x[0] === 'vpnImport')")
    page.locator('#vpnInput').fill(secret)
    page.locator('#vpnInput').press('Enter')
    assert last() == ['vpnImport', 0, {'input':secret,'sendDeviceId':False,'fallbackDns':False}]
    assert not page.locator('#vpnDeviceId').is_checked()
    status(error='Провайдер запросил идентификатор устройства (HWID). Включите отправку ID и повторите импорт.')
    assert '(HWID)' in page.locator('#vpnError').inner_text()
    status(error='[SUB-403] Сервер отказал в доступе. Проверьте подписку или регистрацию устройства.', lastIdRequested=True)
    assert '[SUB-403]' in page.locator('#vpnError').inner_text()
    for message in ['[SUB-LINKS] В списке ссылок нет поддерживаемых профилей VLESS.',
                    '[SUB-JSON] В ответе JSON нет поддерживаемых профилей VLESS/TCP/REALITY.']:
        status(error=message)
        assert page.locator('#vpnError').inner_text() == message
    assert page.get_by_text('Последняя попытка: отправка ID была выбрана.').is_visible()

    page.locator('#vpnDeviceId').check()
    page.locator('#vpnFallbackDns').check()
    page.locator('#vpnInput').fill(secret)
    page.locator('#vpnImport').click()
    assert last() == ['vpnImport', 0, {'input':secret,'sendDeviceId':True,'fallbackDns':True}]
    assert page.locator('#vpnInput').input_value() == ''
    status(phase='loading')
    assert page.locator('#vpnImport').is_disabled()
    status(phase='ready', locations=[{'label': '🇦🇹 Вена'}, {'label':'Осло'}, {'label':secret}],
           selected=0, hasSubscription=True)
    loc = page.locator('#vpnLocation')
    assert loc.locator('.vpn-location-name').all_text_contents() == ['Вена', 'Осло', 'Локация 3']
    assert loc.locator('.vpn-location-tile').first.inner_text() == 'AT'
    assert page.locator('#vpnConnect').bounding_box()['y'] < loc.bounding_box()['y']
    assert page.locator('#vpnDisconnect').bounding_box()['y'] < loc.bounding_box()['y']
    assert not page.locator('#vpnElapsed').is_visible()
    assert page.locator('#vpnConnect').is_disabled()
    status(coreReady=True, bundledCore='26.11.9')
    assert page.locator('#vpnCore').inner_text() == 'Xray-core 26.11.9 в комплекте'
    assert page.locator('#vpnChooseCore').is_hidden() and page.locator('#vpnConnect').is_enabled()
    status(coreReady=False, bundledCore=None)
    page.locator('#vpnChooseCore').click()
    assert last() == ['vpnChooseCore',0,None]
    status(coreReady=True)
    loc.get_by_role('radio', name='🇦🇹 Вена').focus()
    page.keyboard.press('ArrowDown')
    page.locator('#vpnRoute').select_option('domesticDirect')
    page.locator('#vpnExceptions summary').click()
    page.locator('#vpnDomains').fill('direct.invalid\nanother.invalid')
    status()
    assert loc.locator('input:checked').input_value() == '1' and page.locator('#vpnRoute').input_value() == 'domesticDirect'
    assert page.locator('#vpnDomains').input_value().endswith('another.invalid')
    page.locator('#vpnConnect').click()
    assert last() == ['vpnConnect',0,{'index':1,'route':'domesticDirect','directDomains':['direct.invalid','another.invalid']}]
    assert 'Включён для вкладок' not in page.locator('#vpnPhase').inner_text()
    status(phase='active', selected=1, route='domesticDirect', directDomains=['direct.invalid','another.invalid'], connectedSeconds=3661, error=None)
    assert page.locator('#vpnPhase').inner_text() == 'VPN: Включён для вкладок'
    assert page.locator('#vpnActiveScope').is_visible()
    assert loc.get_by_role('radio', name='Осло').is_enabled() and page.locator('#vpnForget').is_disabled()
    assert page.locator('#vpnActiveLocation').inner_text() == 'Локация: Осло'
    assert page.locator('#vpnElapsed').inner_text() == '01:01:01'
    page.set_viewport_size({'width': 350, 'height': 655})
    assert js("() => { const p = document.getElementById('content'); return p.scrollWidth <= p.clientWidth + 1; }")
    if os.getenv('VPN_UI_PREVIEW'):
        page.locator('#drawer').screenshot(path=os.environ['VPN_UI_PREVIEW'])
    page.set_viewport_size({'width': 830, 'height': 820})
    assert loc.locator('.is-active').inner_text().strip() == 'Осло'
    loc.get_by_role('radio', name='🇦🇹 Вена').check()
    status(connectedSeconds=3662)
    assert page.locator('#vpnActiveLocation').inner_text() == 'Локация: Осло'
    assert page.locator('#vpnElapsed').inner_text() == '01:01:02'
    assert loc.locator('input:checked').input_value() == '0'
    page.get_by_role('button', name='Переключить локацию или маршрут').click()
    assert last()[:2] == ['vpnConnect',0] and last()[2]['index'] == 0
    status(phase='active', selected=0, connectedSeconds=0)
    assert page.locator('#vpnActiveLocation').inner_text() == 'Локация: Вена'
    assert page.locator('#vpnElapsed').inner_text() == '00:00:00'
    status(phase='blocked', error=secret)
    assert 'заблокирован' in page.locator('#vpnPhase').inner_text()
    assert not page.locator('#vpnElapsed').is_visible()
    assert not page.locator('#vpnActiveLocation').is_visible()
    assert secret not in page.content()
    page.locator('#vpnDisconnect').click()
    assert last() == ['vpnDisconnect',0,None]
    status(phase='ready',error=None)
    page.locator('#vpnDeviceId').check()
    page.locator('#vpnFallbackDns').check()
    page.locator('#vpnRefresh').click()
    assert last() == ['vpnRefresh',0,{'sendDeviceId':True,'fallbackDns':True}]
    status()
    page.locator('#vpnRoute').select_option('domesticTunnel')
    page.locator('#vpnConnect').click()
    assert last()[2]['route'] == 'domesticTunnel'
    status()
    page.locator('#vpnForget').click()
    assert not js("sent.some(x=>x[0]==='vpnForget')")
    page.locator('#vpnForget').click()
    assert last() == ['vpnForget',0,None]
    status(**initial)
    page.locator('#vpnInput').fill(secret)
    page.locator('#dismiss').click()
    assert not page.locator('#vpnInput').count()
    opened()
    assert not page.locator('#vpnInput').input_value()
    status()
    js("shutdown()")
    assert secret not in json.dumps(js("sent.filter(x=>['quit','save','share'].includes(x[0]))"))
    # Accidental entry of a single VLESS key in the omnibox must never become a search query.
    page.locator('#dismiss').click()
    key = 'vless://00000000-0000-4000-8000-000000000001@fixture.invalid:443#Fixture'
    page.locator('#address').fill(key)
    page.locator('#address').press('Enter')
    assert page.locator('#vpnInput').input_value() == key
    assert not js("s=>sent.some(x=>x[0] !== 'vpnImport' && JSON.stringify(x).includes(encodeURIComponent(s)))", key)
    status()
    page.locator('#vpnImport').click()
    assert last() == ['vpnImport',0,{'input':key,'sendDeviceId':False,'fallbackDns':False}]
    # Rebuild just the active tab through the new context. Disconnect must require a gesture.
    js("""go('https://tab.invalid/'); splitId=9; sleeping.add(2); loading.add(2); live.add(2);
       failedTabs.add(state.active); sent=[]; receive(['vpnResetTabs',0,{reload:true}])""")
    assert js("sent.filter(x=>x[0]==='show')") == [['show',1,'https://tab.invalid/']]
    assert js("live.size===1 && live.has(state.active) && !splitId && !loading.size && !sleeping.size && !failedTabs.size")
    js("sent=[]; receive(['vpnResetTabs',0,{reload:false}])")
    assert not js("sent.some(x=>['show','go','close','reload'].includes(x[0]))")
    assert page.locator('#vpnPaused').is_visible() and 'обычную сеть' in page.locator('#vpnPaused').inner_text()
    page.locator('#reload').click()
    assert js("sent.some(x=>x[0]==='show' && x[2]==='https://tab.invalid/')")
    assert page.locator('#vpnPaused').is_hidden()
    for flag in ['private', 'safe']:
        js("k=>{receive(['boot',0,null,{[k]:true}]);sent=[]}",flag)
        page.locator('header [data-panel=settings]').click()
        assert not page.get_by_role('button', name='VPN браузера · VLESS').count()
        js("openPanel('vpn'); receive(['vpnStatus',0,{phase:'active'}])")
        assert not page.locator('#vpnInput').count()
        assert not js("sent.some(x=>x[0].startsWith('vpn'))")
        page.locator('#dismiss').click()
    assert not errors,errors
    browser.close()
    print('PASS: offline VPN drawer, multi-location import/route, status, redaction, reset, private/safe')
