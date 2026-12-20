"""Run with Playwright for Python. CHROME may point to a local Chromium binary."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
ui = Path(__file__).resolve().parents[1] / "ui"
html = (ui/"index.html").read_text(encoding="utf-8")
for name,path in [('CSS','style.css'),('ICONS','icons.js'),('APP','app.js'),('DESIGN','design.js'),('FEATURES','features.js')]:
    html = html.replace('/*'+name+'*/',(ui/path).read_text(encoding="utf-8"))
with sync_playwright() as pw:
    b=pw.chromium.launch(executable_path=os.getenv('CHROME'),args=['--no-sandbox'])
    p=b.new_page(viewport={"width":1360,"height":840})
    errors=[]
    p.on('pageerror',lambda e: errors.append(str(e)))
    p.on('console',lambda msg: print(msg.text) if msg.type=='error' else None)
    p.set_default_timeout(2500)
    p.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
    p.route('https://luma.invalid/',lambda r:r.fulfill(status=200,content_type='text/html; charset=utf-8',body=html))
    p.route("https://luma.invalid/art/*", lambda r:r.fulfill(path=ui/'art'/r.request.url.split('/')[-1]))
    p.goto('https://luma.invalid/')
    js=p.evaluate
    assert js("sent.at(-1)[0]")=="ready",errors
    js("receive(['boot',0,null,null])")
    js("() => new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve())))")
    assert js("sent.some(v=>v[0]==='mounted')")
    assert p.locator('header').is_visible()
    assert p.locator('#search').is_visible()
    assert p.locator('.tile').count()==10
    assert p.title() == 'Vertune'
    assert p.locator('.brand').inner_text() == 'Vertune'
    assert p.locator('.tile .badge.monogram').count() >= 9
    assert js("['youtube','github','telegram','spotify','wikipedia','reddit','twitch','figma','notion','googledrive','gmail','vk','pinterest'].every(name=>!Object.hasOwn(glyphs,name))")
    assert js("state.tiles.find(t=>t.name==='YouTube').url") == 'https://www.youtube.com/'
    assert p.get_by_role('button',name='YouTube').count() == 1
    p.mouse.move(1,1)
    js("document.querySelector('.brand img').decode()")
    p.wait_for_timeout(650)
    if os.getenv('PREVIEW'):p.screenshot(path=os.getenv('PREVIEW'))
    assert js("destination('пример.рф')")=="https://xn--e1afmkfd.xn--p1ai/"
    assert js("destination('localhost:8080/a')")=="http://localhost:8080/a"
    assert js("destination('javascript:alert(1)')").startswith('https://duckduckgo.com/')
    p.fill('#q','rust webview')
    p.press('#q','Enter')
    assert js("sent.at(-1)[2]")=="https://duckduckgo.com/?q=rust%20webview"
    js("receive(['done',1,current().url]);receive(['title',1,'<script>'])")
    p.click('#star')
    p.click('#new')
    p.click('#tabs')
    assert p.locator('.row').count()==2
    p.click('#dismiss')
    p.click('.add')
    p.fill('[placeholder="Название сайта"]','Rust')
    p.fill('[placeholder="Адрес сайта"]','rust-lang.org')
    p.click('text=Сохранить')
    assert p.locator('.tile').count()==11
    p.click('text=Работа')
    p.click('text=Добавить сайт')
    p.fill('[placeholder="Адрес сайта"]','docs.rs')
    p.click('text=Сохранить')
    assert js('folder.items.length')==5
    p.click('#dismiss')
    p.click('[data-panel=notes]')
    p.fill('#notes','Заметка')
    p.click('#custom')
    p.get_by_role('radio',name='Дюны').click()
    assert js("state.bg==='ember'")
    p.get_by_role("switch",name="Анимации интерфейса").click()
    assert js("document.body.classList.contains('still')")
    p.get_by_role("switch",name="Анимации интерфейса").click()
    p.get_by_role('button',name='Все настройки').click()
    p.get_by_role('radio',name='Google').click()
    p.click('#dismiss')
    p.wait_for_timeout(275)
    saved=js("sent.filter(v=>v[0]==='save').at(-1)[2]")
    assert saved['notes']=='Заметка' and len(saved['history'])==len(saved['favorites'])==1
    js("s=>{sent=[];receive(['boot',0,s,null])}",saved)
    assert js("sent.filter(v=>v[0]==='show').length")==1
    assert js('destination("test query")').startswith('https://www.google.com/')
    p.click('#tabs')
    p.locator('.row button').first.click()
    assert js('state.active')==1
    p.click('#tabs')
    p.locator('.row button').nth(1).click()
    assert js('state.tabs.length')==1
    p.set_viewport_size(dict(width=820,height=560))
    assert js("document.querySelector('header').scrollWidth<=820")
    js("receive(['shortcut',0,84])")
    assert js("state.tabs.length")==2
    assert p.locator('#strip .tab').count()==2
    p.locator('.tab').first.click(button='right')
    p.fill('[placeholder="Название группы"]','Мои сайты')
    p.click('text=Добавить в новую группу')
    assert p.locator('.bundle').count()==1
    p.locator('.bundle').first.click()
    assert p.locator('.tab').count()==1
    p.locator('.bundle').first.click()
    first=js('state.tabs[0].id')
    p.locator('.tab').first.drag_to(p.locator('.tab').last)
    assert js('state.tabs[1].id')==first
    p.click('#shield')
    p.get_by_role('switch',name='Блокировка рекламы').click()
    assert not js('state.block')
    p.click('#dismiss')
    p.click('[data-panel=downloads]')
    p.fill('[placeholder="Прямая ссылка на файл"]','https://example.org/a.zip')
    p.click('text=Скачать · до 4 потоков')
    assert js("sent.some(v=>v[0]==='fetch')")
    js("receive(['jobs',0,[{id:'d0',bytes:4096,total:8192,status:'active',path:'a.zip',lanes:4}]])")
    p.click('[title="Пауза"]')
    assert js("sent.some(v=>v[0]==='control'&&v[2].action==='pause')")
    p.click('#dismiss')
    p.click('#new')
    p.click('.add')
    p.click('text=Создать папку')
    p.fill('[placeholder="Название папки"]','Тест')
    p.click('text=Сохранить')
    p.click('text=Тест')
    assert p.locator('#heading').text_content()=='Тест'
    p.click('#dismiss')
    js("go('https://example.org/'); receive(['done',current().id,current().url])")
    p.click('#shield')
    p.get_by_role('radiogroup',name='Камера').get_by_role('radio',name='Запретить').click()
    assert js("sent.filter(v=>v[0]==='policy').at(-1)[2].sites['https://example.org'].camera")=='deny'
    p.click('#new')
    p.click('[data-panel=memory]')
    js("receive(['memory',0,{bytes:104857600,processes:4}])")
    assert '100.0' in p.inner_text('#ram')
    js("state.tabs.filter(t=>t.url).forEach(t=>receive(['tabAudio',t.id,false]))")
    p.click('text=Приостановить фоновые')
    js("const req=sent.filter(v=>v[0]==='sleep').at(-1); receive(['sleeping',req[1],true,req[3]])")
    assert p.locator('.tab.sleep').count()==1
    p.click('.tab.sleep')
    assert p.locator('.tab.sleep').count()==0
    p.click('[data-panel=extensions]')
    js("receive(['manifest',0,{name:'Demo',path:'C:/demo',permissions:['storage']}])")
    p.click('#extConfirm')
    assert js("sent.at(-1)[2].action")=='add'
    js("receive(['extensions',0,[{name:'Demo',id:'1',enabled:true}]])")
    p.click('[title="Отключить"]')
    assert js("sent.at(-1)[2].enabled")==False
    js("openPanel('share')")
    p.fill('#content input','C:/Sync')
    p.click('text=Синхронизировать сейчас')
    assert js("Object.keys(sent.at(-1)[2].data).sort()")==['marks','prefs']
    js("receive(['shared',0,{marks:{'https://a.org/':{time:5,value:'Test'}},prefs:{}}])")
    assert js("state.favorites.some(f=>f.url==='https://a.org/')")
    p.click('text=Автосинхронизация каждые 5 минут')
    p.click('#dismiss')
    js('autoSync()')
    assert js("sent.at(-1)[0]")== 'share'
    js("add('https://example.org/restored')")
    p.keyboard.press('Control+w')
    p.keyboard.press('Control+Shift+t')
    assert js("current().url==='https://example.org/restored'")
    p.click('#private')
    assert js("sent.at(-1)[0]")=='incognito'
    js("sent=[];receive(['boot',0,null,{private:true}]);go('example.com');receive(['done',current().id,current().url])")
    p.wait_for_timeout(300)
    assert js("state.history.length===0 && !sent.some(v=>v[0]==='save')")
    js("receive(['boot',0,{tabs:Array.from({length:100},(_,i)=>({id:i+1,url:'https://example.org/'+i,title:'Tab '+i})),active:1},null])")
    js("window.beforeTabs=[...document.querySelectorAll('.tab')];receive(['title',50,'Changed'])")
    assert js("beforeTabs.filter(n=>n.isConnected).length===99")
    assert js("closedTabs.length") == 0
    js("openPanel('tabs')")
    p.fill('#findTab','Changed')
    assert p.locator('#content .row:visible').count()==1
    p.click('#dismiss')
    p.locator('.tab').first.click(button='right')
    p.click('text=Закрепить вкладку')
    assert js("state.tabs[0].pinned")
    js("openPanel('settings')")
    p.click('text=Вертикальные вкладки')
    assert js("document.body.classList.contains('vertical')")
    p.click('#quit')
    assert js("sent.at(-1)[0]")=='quit'
    # Failed WebView creation must preserve the address, even after blur and tab switches.
    js("receive(['boot',0,null,null]);go('https://example.org/retry');receive(['pageError',current().id,'ошибка WebView2'])")
    assert p.locator('#retryPage').is_visible()
    assert p.locator('#address').input_value() == 'https://example.org/retry'
    old=js('state.active')
    p.click('#new')
    assert not p.locator('#retryPage').is_visible()
    js("id=>select(state.tabs.find(t=>t.id===id))",old)
    assert p.locator('#retryPage').is_visible()
    js("sent=[]")
    p.click('#retryPage')
    assert js("sent.some(v=>v[0]==='go'&&v[2]==='https://example.org/retry')")
    assert not p.locator('#retryPage').is_visible()
    js("receive(['url',current().id,'https://example.org/redirected'])")
    assert p.locator('#address').input_value() == 'https://example.org/redirected'
    p.fill('#address','unsubmitted draft')
    js("receive(['url',current().id,'https://example.org/redirected-again'])")
    assert p.locator('#address').input_value() == 'unsubmitted draft'
    p.press('#address','Escape')
    assert p.locator('#address').input_value() == 'https://example.org/redirected-again'
    p.click('#new')
    js("id=>receive(['url',id,'https://example.org/background'])",old)
    assert p.locator('#address').input_value() == ''
    # A damaged saved session can open safely without overwriting the user's file.
    js("""sent=[];receive(['boot',0,{tabs:[null,{id:5,url:'https://example.org/ok',title:'OK',group:'work'},
      {id:5,url:'https://example.org/duplicate'},{id:7,url:'not-a-url'}],active:5},null])""")
    p.wait_for_function("sent.some(v=>v[0]==='mounted')")
    assert p.locator('#recoveryNotice').is_visible()
    assert js("state.tabs.length===1 && current().id===5 && current().group==='work'")
    p.click('#new')
    p.click('#quit')
    p.wait_for_timeout(250)
    assert js("!sent.some(v=>v[0]==='save') && sent.some(v=>v[0]==='quit'&&v[2]===null)")
    js("sent=[];receive(['boot',0,{tabs:[],tiles:[null],profile:42},null])")
    p.wait_for_function("sent.some(v=>v[0]==='mounted')")
    assert p.locator('#search').is_visible() and p.locator('#recoveryNotice').is_visible()
    assert p.locator('.tile').count()==10
    js("receive(['boot',0,{tabs:[{id:7,url:'https://example.org/ok',title:'OK',group:'work'}],active:7},null])")
    assert not p.locator('#recoveryNotice').is_visible()
    assert js("current().group==='work'")
    # Cosmetic rules: a picker candidate cannot persist without trusted confirmation.
    js("receive(['boot',0,null,null]);go('https://example.org/ads');openPanel('privacy',$('shield'))")
    js("""([cmd,id,v,gen])=>receive(['cosmeticRules',id,{host:'example.org',selectors:['.old-ad']},gen])""",
       js("sent.filter(v=>v[0]==='cosmeticList').at(-1)"))
    p.get_by_role('button',name='Выбрать элемент на странице').click()
    pick=js("sent.filter(v=>v[0]==='cosmeticPick').at(-1)")
    assert p.locator('#cosmeticPickerStatus').is_visible()
    js("([cmd,id,v,g])=>receive(['cosmeticCandidate',id,{host:'example.org',selector:'.candidate'},g-1])",pick)
    assert not p.locator('#drawer').is_visible()
    js("([cmd,id,v,g])=>receive(['cosmeticCandidate',id,{host:'example.org',selector:'.candidate'},g])",pick)
    assert p.locator('#drawer').is_visible()
    assert js("!sent.some(v=>v[0]==='cosmeticAdd')")
    p.get_by_role('button',name='Предпросмотр').click()
    preview=js("sent.filter(v=>v[0]==='cosmeticPreview').at(-1)")
    assert preview[2]=={'host':'example.org','selector':'.candidate'}
    assert p.get_by_role('button',name='Предпросмотр').is_disabled()
    js("([cmd,id,v,g])=>receive(['cosmeticPreviewed',id,v,g])",preview)
    assert p.get_by_text('Предпросмотр активен только в этой вкладке.').is_visible()
    assert js("!sent.some(v=>v[0]==='cosmeticAdd')")
    p.get_by_role('button',name='Отменить предпросмотр').click()
    assert js("sent.filter(v=>v[0]==='cosmeticPreviewClear').at(-1)[3]")==preview[3]
    assert p.get_by_role('button',name='Предпросмотр').is_enabled()
    p.get_by_role('button',name='Предпросмотр').click()
    preview=js("sent.filter(v=>v[0]==='cosmeticPreview').at(-1)")
    js("([cmd,id,v,g])=>receive(['cosmeticPreviewed',id,v,g])",preview)
    p.get_by_role('button',name='Подтвердить скрытие').click()
    req=js("sent.filter(v=>v[0]==='cosmeticAdd').at(-1)")
    assert req[2]=={'host':'example.org','selector':'.candidate'}
    assert js("sent.filter(v=>['cosmeticPreviewClear','cosmeticAdd'].includes(v[0])).slice(-2).map(v=>v[0])")==['cosmeticPreviewClear','cosmeticAdd']
    js("([cmd,id,v,g])=>receive(['cosmeticRules',id,{host:'example.org',selectors:['.old-ad','.candidate']},g])",req)
    p.get_by_role('button',name='Удалить правило .candidate').click()
    req=js("sent.filter(v=>v[0]==='cosmeticRemove').at(-1)")
    js("([cmd,id,v,g])=>receive(['cosmeticRules',id,{host:'example.org',selectors:['.old-ad']},g])",req)
    p.get_by_role('button',name='Вернуть удалённое правило').click()
    req=js("sent.filter(v=>v[0]==='cosmeticAdd').at(-1)")
    js("([cmd,id,v,g])=>receive(['cosmeticRules',id,{host:'example.org',selectors:['.old-ad','.candidate']},g])",req)
    assert req[2]['selector']=='.candidate'
    p.get_by_role('textbox',name='CSS-селектор для скрытия').fill('x { color:red }')
    p.get_by_role('button',name='Добавить правило скрытия').click()
    assert js("sent.filter(v=>v[0]==='cosmeticAdd').at(-1)")==req
    p.get_by_role('textbox',name='CSS-селектор для скрытия').fill('.manual > iframe')
    p.get_by_role('button',name='Добавить правило скрытия').click()
    req=js("sent.filter(v=>v[0]==='cosmeticAdd').at(-1)")
    assert req[2]['selector']=='.manual > iframe'
    js("([cmd,id,v,g])=>receive(['cosmeticRules',id,{host:'example.org',selectors:['.old-ad','.candidate','.manual > iframe']},g])",req)
    p.get_by_role('textbox',name='CSS-селектор для скрытия').fill('.temporary')
    p.get_by_role('button',name='Предпросмотр').click()
    preview=js("sent.filter(v=>v[0]==='cosmeticPreview').at(-1)")
    p.keyboard.press('Escape')
    js("([cmd,id,v,g])=>receive(['cosmeticPreviewed',id,v,g])",preview)
    assert js("sent.filter(v=>v[0]==='cosmeticPreviewClear').at(-1)[3]")==preview[3]
    assert not p.get_by_text('Предпросмотр активен только в этой вкладке.').count()
    js("receive(['boot',0,null,{private:true}]);go('example.org');openPanel('privacy',$('shield'));sent=[]")
    assert not p.get_by_role('button',name='Выбрать элемент на странице').count()
    # Shield distinguishes network filtering from manual visual rules and site exceptions.
    js("receive(['boot',0,null,null]);go('https://example.org/ad');openPanel('privacy',$('shield'))")
    status = p.locator('#blockStatus')
    assert status.text_content() == 'Сетевая блокировка включена для этой страницы'
    assert p.locator('#shield').get_attribute('aria-label').startswith('Сетевая блокировка включена')
    exception = p.get_by_role('switch',name='Исключение из блокировки')
    exception.click()
    assert status.text_content() == 'Сетевая блокировка отключена для этой страницы'
    assert js("sent.filter(v=>v[0]==='policy').at(-1)[2].exceptions") == ['https://example.org']
    assert js("sent.at(-1)[0]") == 'reload'
    toggle = p.get_by_role('switch',name='Блокировка рекламы')
    toggle.click()
    assert status.text_content() == 'Сетевая блокировка выключена'
    assert not p.locator('#restoreBlock').is_visible()
    toggle.click()
    assert status.text_content() == 'Сетевая блокировка отключена для этой страницы'
    p.locator('#restoreBlock').click()
    assert status.text_content() == 'Сетевая блокировка включена для этой страницы'
    assert exception.get_attribute('aria-checked') == 'false'
    assert js("sent.filter(v=>v[0]==='policy').at(-1)[2].exceptions") == []
    assert js("sent.at(-1)[0]") == 'reload'
    assert p.get_by_text('Ручные CSS-правила',exact=False).count() == 1
    assert p.get_by_text('внутри видео может оставаться',exact=False).count() == 1
    js("receive(['blockingStats',state.active, {network:3, automatic:2}, blockedStatsSerial])")
    assert p.locator('#blockedCount').text_content() == 'Запросов остановлено в этой вкладке · 3'
    assert p.locator('#automaticCount').text_content() == 'Элементов под автоскрытием на странице · 2'
    js("receive(['blockingStats',state.active+1, {network:99, automatic:99}, blockedStatsSerial])")
    js("receive(['blockingStats',state.active, {network:99, automatic:99}, blockedStatsSerial-1])")
    assert p.locator('#blockedCount').text_content().endswith(' · 3')
    assert p.locator('#automaticCount').text_content().endswith(' · 2')
    js("state.exceptions=['https://example.org'];go('https://news.example.org/');openPanel('privacy',$('shield'))")
    assert status.text_content() == 'Сетевая блокировка включена для этой страницы'
    # Autoscroll begins on middle-button press; suppress only that default.
    js("receive(['boot',0,null,null]);add();add();sent=[]")
    for vertical in [False, True]:
        js("v=>{state.vertical=v;axis()}",vertical)
        tab=p.locator('#strip .tab').first
        before=js('state.tabs.length')
        victim=tab.get_attribute('data-id')
        assert tab.evaluate("e=>e.dispatchEvent(new MouseEvent('mousedown',{button:1,bubbles:true,cancelable:true}))") is False
        assert tab.evaluate("e=>e.dispatchEvent(new MouseEvent('mousedown',{button:0,bubbles:true,cancelable:true}))") is True
        assert js('state.tabs.length')==before
        tab.click(button='middle')
        assert js('state.tabs.length')==before-1
        assert js("id=>sent.filter(e=>e[0]==='close'&&e[1]===Number(id)).length",victim)==1
    # Native downloads report progress via the toolbar without moving focus/opening a drawer.
    js("receive(['boot',0,null,null]);sent=[]")
    p.locator('#address').focus()
    assert js("sent=[];receive(['downloadStarted',current().id,null]);sent.at(-1)[0]") == 'downloadList'
    assert not p.locator('#drawer').is_visible()
    assert js("document.activeElement.id") == 'address'
    js("receive(['jobs',0,[{id:'w0',status:'active',bytes:5,total:20},{id:'w1',status:'paused',bytes:5,total:20}]])")
    button = p.get_by_role('button',name='Загрузки',exact=True)
    assert button.get_attribute('data-active-downloads') == '1'
    assert p.locator('#downloadStatus').text_content() == 'Активных загрузок: 1'
    assert js("badgeTimer !== undefined")
    assert js("document.activeElement.id") == 'address'
    button.click()
    assert p.locator('#drawer').is_visible() and p.locator('#jobs').count() == 1
    assert js("badgeTimer === undefined")
    p.click('#dismiss')
    assert js("badgeTimer !== undefined")
    assert js("sent=[];receive(['download',current().id,{ok:true}]);sent.at(-1)[0]") == 'downloadList'
    js("receive(['jobs',0,[{id:'w0',status:'complete',bytes:20,total:20}]])")
    assert button.get_attribute('data-active-downloads') is None
    assert js("badgeTimer === undefined")
    assert not p.locator('#drawer').is_visible()
    # Click-away works on the start surface, preserves interior actions and side switches.
    js("receive(['boot',0,null,null]);sent=[]")
    p.click('header [data-panel=settings]')
    assert p.locator('#drawer').is_visible()
    p.locator('#drawer .head h2').click()
    assert p.locator('#drawer').is_visible()
    p.click('nav [data-panel=settings]')
    assert p.locator('#drawer').get_attribute('data-side') == 'left'
    p.mouse.click(650, 200, button='right')
    assert p.locator('#drawer').is_visible()
    p.mouse.click(650, 200)
    assert not p.locator('#drawer').is_visible()
    assert js("sent.filter(v=>v[0]==='drawer').at(-1)[2]") is None
    p.click('header [data-panel=settings]')
    p.locator('#address').click()
    assert not p.locator('#drawer').is_visible()
    assert js('document.activeElement.id') == 'address'
    p.click('header [data-panel=settings]')
    prior = js("sent.filter(v=>v[0]==='drawer').at(-1)[3]")
    js("openPanel('design')")
    js("serial=>receive(['drawerOutside',current().id,null,serial])",prior)
    assert p.locator('#drawer').is_visible()
    js("receive(['drawerOutside',current().id,null,drawerGeneration])")
    assert not p.locator('#drawer').is_visible()
    assert not errors,errors
    print('UI tests passed')
