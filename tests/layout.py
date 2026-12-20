"""Test drawer boundaries, preference changes, and keyboard navigation without a Windows host."""
from pathlib import Path
import os
from playwright.sync_api import sync_playwright
ui = Path(__file__).resolve().parents[1]/'ui'
html=(ui/'index.html').read_text(encoding='utf-8')
for name,path in [('CSS','style.css'),('ICONS','icons.js'),('APP','app.js'),('DESIGN','design.js'),('FEATURES','features.js')]:
    html=html.replace('/*'+name+'*/',(ui/path).read_text(encoding='utf-8'))
with sync_playwright() as pw:
    b=pw.chromium.launch(executable_path=os.getenv('CHROME'),args=['--no-sandbox'])
    for width,height,scale in [(1296,859,1),(1024,680,1.25),(820,560,1.5),(820,560,2)]:
        p=b.new_page(viewport=dict(width=width,height=height),device_scale_factor=scale)
        p.set_default_timeout(3000)
        errors=[]
        p.on('pageerror',lambda e: errors.append(str(e)))
        p.on('requestfailed',lambda r:errors.append(r.url))
        p.add_init_script('window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}')
        p.route('https://luma.invalid/',lambda r:r.fulfill(status=200,content_type='text/html; charset=utf-8',body=html))
        p.route('https://luma.invalid/art/*',lambda r:r.fulfill(path=ui/'art'/r.request.url.split('/')[-1]))
        p.goto('https://luma.invalid/')
        js=p.evaluate
        js("receive(['boot',0,{bg:'ocean',engine:'Яндекс',icons:true},null])")
        js("() => new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve())))")
        # Empty title strip: ordinary arrow on hover; native window commands still fire.
        drag = p.locator('#drag')
        drag.hover()
        assert js("getComputedStyle(document.querySelector('#drag')).cursor") == 'default'
        drag.dblclick()
        assert js("sent.some(v=>v[0]==='drag') && sent.some(v=>v[0]==='max')")
        # Hit-test actual resize handles, not the draggable strip beneath.
        for points, direction in [((width//2, 1), 'n'), ((1,1), 'nw'), ((width-2,1),'ne')]:
            x,y = points
            assert js("([x,y])=>getComputedStyle(document.elementFromPoint(x,y)).cursor", [x,y]) == direction+'-resize'
            p.mouse.click(x,y)
            assert js("sent.at(-1)")[:3] == ['resize',js('state.active'),direction]
        assert js("document.body.dataset.bg==='ocean'")
        # Pick the side from the actual trigger, not the shared panel name.
        right_setting = p.locator('header [data-panel=settings]')
        left_setting = p.locator('nav [data-panel=settings]')
        right_setting.click()
        js("Promise.all(document.getElementById('drawer').getAnimations().map(a=>a.finished))")
        assert js("Math.abs(document.getElementById('drawer').getBoundingClientRect().right - (innerWidth-4))") < 1
        assert js("sent.filter(v=>v[0]==='drawer').at(-1)[2]") == 'right'
        assert right_setting.get_attribute('aria-expanded') == 'true'
        assert left_setting.get_attribute('aria-expanded') == 'false'
        left_setting.click()
        js("Promise.all(document.getElementById('drawer').getAnimations().map(a=>a.finished))")
        assert js("Math.abs(document.getElementById('drawer').getBoundingClientRect().left - 60)") < 1
        assert js("sent.filter(v=>v[0]==='drawer').at(-1)[2]") == 'left'
        assert left_setting.get_attribute('aria-expanded') == 'true'
        assert right_setting.get_attribute('aria-expanded') == 'false'
        right_setting.click()
        p.get_by_role('button',name='Оформление и фоны').click()
        assert p.locator('#drawer').get_attribute('data-side') == 'right'
        p.keyboard.press('Escape')
        assert not p.locator('#drawer').is_visible()
        assert js("sent.filter(v=>v[0]==='drawer').at(-1)[2]") is None
        p.keyboard.press('Control+j')
        assert p.locator('#drawer').get_attribute('data-side') == 'right'
        p.keyboard.press('Control+h')
        assert p.locator('#drawer').get_attribute('data-side') == 'left'
        p.keyboard.press('Escape')
        p.click('header [data-panel=settings]')
        p.get_by_role('radio',name='Яндекс').focus()
        p.keyboard.press('ArrowRight')
        assert js("state.engine==='Google'")
        p.keyboard.press('ArrowLeft')
        assert js("state.engine==='Яндекс'")
        for key in ['settings','design','memory','share','privacy','profile','notes','tabs','extensions','downloads']:
            js("k=>{if(k==='privacy') go('https://example.org'); if(k==='share'){state.dir='C:/Sync';state.lastSync=42};openPanel(k)}",key)
            js("Promise.all(document.getElementById('drawer').getAnimations().map(a=>a.finished))")
            if key=='design':
                for theme in ['fjord','ember','silk','dusk','ocean','graphite','fjord']:
                    p.click(f'.gallery [data-value={theme}]')
                    assert js("document.body.dataset.bg")==theme
                p.locator('input[type=range]').focus()
                p.keyboard.press('Home')
                p.keyboard.press('ArrowRight')
                assert js('state.shade===1')
                js("state.shade=26;theme()")
            if os.getenv('CAPTURE') and width==1296 and key in ['design','settings','privacy','memory']:
                p.wait_for_timeout(330)
                p.locator('#drawer').screenshot(path=f"/tmp/{key}.png")
            problems=js("""() => {
              const c=document.getElementById('content'), bounds=c.getBoundingClientRect();
              const fail=[];
              if(c.scrollWidth>c.clientWidth) fail.push('content width');
              for(const n of c.querySelectorAll('button,.row,input,textarea,.rail,.choices,.gallery,[role=radio]')){
                if (!n.getClientRects().length) continue;
                const r=n.getBoundingClientRect();
                if(r.left<bounds.left-0.7||r.right>bounds.right+0.7)fail.push(n.outerHTML.slice(0,100));
                if(n.matches('button,.choices,.rail')&&n.scrollWidth>n.clientWidth+1)fail.push(n.textContent);
                if(n.matches('.rail')) {
                  let br=n.closest('button').getBoundingClientRect();
                  if(r.right>br.right||r.left<br.left||r.bottom>br.bottom||r.top<br.top)fail.push('switch');
                }
              }
              return fail;
            }""")
            assert not problems,(width,key,problems)
        # The sidebar can disappear without changing standard or vertical tabs.
        assert p.locator('#leftSidebar').is_visible()
        assert p.locator('[data-panel=chats]').count() == 0
        js("add();openPanel('settings', document.querySelector('nav [data-panel=settings]'))")
        p.get_by_role('switch',name='Левая боковая панель').click()
        assert not p.locator('#leftSidebar').is_visible()
        assert js("sent.filter(v=>v[0]==='leftSidebar').at(-1)[2]") is False
        assert p.locator('#drawer').get_attribute('data-side') =='right'
        assert js("document.getElementById('start').getBoundingClientRect().left") == 0
        assert p.locator('#strip .tab').count() >= 1
        p.get_by_role('button',name='Заметки').click()
        assert p.get_by_role('textbox',name='Ваши записи сохраняются автоматически').is_visible()
        js("openToolbarPanel('history')")
        js("Promise.all(document.getElementById('drawer').getAnimations().map(a=>a.finished))")
        assert js("document.getElementById('drawer').getBoundingClientRect().left") == 0
        js("openPanel('settings', document.querySelector('header [data-panel=settings]'))")
        p.get_by_role('switch',name='Вертикальные вкладки').click()
        assert js("document.getElementById('start').getBoundingClientRect().left") == 164
        assert js("document.getElementById('strip').getBoundingClientRect().left") == 0
        p.wait_for_function("() => sent.some(v=>v[0]==='save'&&v[2].leftSidebar===false&&v[2].vertical===true)")
        js("receive(['boot',0,sent.filter(v=>v[0]==='save').at(-1)[2],null])")
        assert not p.locator('#leftSidebar').is_visible()
        p.click('header [data-panel=settings]')
        p.get_by_role('switch',name='Левая боковая панель').click()
        assert p.locator('#leftSidebar').is_visible()
        assert js("document.getElementById('start').getBoundingClientRect().left") == 224
        assert js("sent.filter(v=>v[0]==='leftSidebar').at(-1)[2]") is True
        # Fast rail controls transfer keyboard focus and leave locations/drawers intact.
        collapse = p.get_by_role('button',name='Скрыть левую боковую панель')
        restore = p.get_by_role('button',name='Показать левую боковую панель')
        assert collapse.is_visible() and not restore.is_visible()
        assert js("document.getElementById('leftSidebar').contains(document.getElementById('hideLeftSidebar'))")
        side = p.locator('#drawer').get_attribute('data-side')
        count = js('state.tabs.length')
        collapse.focus()
        p.keyboard.press('Enter')
        assert restore.is_visible() and not collapse.is_visible()
        assert p.locator('#drawer').get_attribute('data-side') == side and p.locator('#drawer').is_visible()
        assert js("document.activeElement.id === 'showLeftSidebar'")
        assert js("document.getElementById('showLeftSidebar').getBoundingClientRect().right <= document.getElementById('tabs').getBoundingClientRect().left")
        assert js("document.getElementById('start').getBoundingClientRect().left") == 164
        assert js("state.tabs.length") == count
        p.keyboard.press('Space')
        assert collapse.is_visible() and not restore.is_visible()
        assert js("document.activeElement.id === 'hideLeftSidebar'")
        assert js("document.getElementById('start').getBoundingClientRect().left") == 224
        p.emulate_media(reduced_motion="reduce")
        js("add();openPanel('design')")
        p.locator("body.still").wait_for()
        # Poll through an explicitly evaluated function; Playwright's string retry may use eval,
        # which the shipped shell's Content Security Policy intentionally disallows.
        assert js("""async () => {
          const deadline=performance.now()+1500;
          while(document.getAnimations().some(a=>a.playState==='running')&&performance.now()<deadline)
            await new Promise(resolve=>setTimeout(resolve,16));
          return document.getAnimations().every(a=>a.playState!=='running');
        }""")
        assert not errors,errors
        print('Passed:',width,height,scale)
        p.close()
