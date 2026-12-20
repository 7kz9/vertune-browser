"""Drive the real embedded shell while simulating WebView2 audio/suspend IPC."""
import os
from pathlib import Path

from playwright.sync_api import sync_playwright

ui = Path(__file__).resolve().parents[1] / "ui"
html = (ui / "index.html").read_text(encoding="utf-8")
for slot, name in [
    ("CSS", "style.css"), ("ICONS", "icons.js"), ("APP", "app.js"),
    ("DESIGN", "design.js"), ("FEATURES", "features.js"),
]:
    html = html.replace("/*" + slot + "*/", (ui / name).read_text(encoding="utf-8"))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv("CHROME"), args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1360, "height": 840})
    page.set_default_timeout(2500)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.add_init_script("window.sent=[];window.ipc={postMessage:s=>sent.push(JSON.parse(s))}")
    page.route("https://luma.invalid/", lambda r: r.fulfill(
        body=html, content_type="text/html; charset=utf-8"))
    page.route("https://luma.invalid/art/*", lambda r: r.fulfill(
        path=ui / "art" / r.request.url.split("/")[-1]))
    page.goto("https://luma.invalid/")
    js = page.evaluate

    js("""() => {
      receive(['boot',0,null,{}]);
      add('https://Music.example./playlist'); receive(['tabAudio',2,true]);
      add('https://call.example/watch'); receive(['tabAudio',3,false]);
      add('https://sub.call.example/watch'); receive(['tabAudio',4,false]);
      add('https://old-runtime.example/'); receive(['tabAudio',5,null]);
      add('https://active.example/'); receive(['tabAudio',6,false]);
    }""")
    audio_tab = page.locator('#strip .tab[data-id="2"]')
    assert "Воспроизводится звук" in audio_tab.get_attribute("title")
    assert audio_tab.locator('i').inner_text() == "♪"

    page.locator('#strip .tab[data-id="3"]').click(button="right")
    page.get_by_role("button", name="Никогда не усыплять этот сайт").click()
    assert js("sent.filter(e=>e[0]==='sleepPolicy').at(-1)[2]") == ["call.example"]
    page.wait_for_function("() => sent.some(e=>e[0]==='save' && e[2].sleepExceptions.includes('call.example'))")

    # Deliberately keep timing logic deterministic and exercise the real bulk
    # button separately. Unknown audio is protected even without an exception.
    js("""() => {
      state.eco=true; state.delay='0';
      for(const id of [2,3,4,5]) lastUsed.set(id, Date.now()-600000);
      autoSleep();
    }""")
    assert js("sent.filter(e=>e[0]==='sleep')") == []
    page.click("[data-panel=memory]")
    assert page.get_by_text("Сон отключён для сайта · https://call.example/watch").is_visible()
    assert page.get_by_text("Воспроизводится звук · https://Music.example./playlist").is_visible()
    assert page.get_by_text("Звуковая активность неизвестна · https://old-runtime.example/").is_visible()
    page.get_by_role("button", name="Приостановить фоновые").click()
    assert js("sent.filter(e=>e[0]==='sleep').map(e=>e[1])") == [4]
    # Duplicate clicks and out-of-order results must not affect tab state.
    page.get_by_role("button", name="Приостановить фоновые").click()
    assert js("sent.filter(e=>e[0]==='sleep').length") == 1
    js("""() => {
      const [,id,,serial]=sent.find(e=>e[0]==='sleep');
      receive(['sleeping',id,true,serial+1]);
    }""")
    silent = page.locator('#strip .tab[data-id="4"]')
    assert "sleep" not in silent.get_attribute("class").split()
    js("""() => {
      const [,id,,serial]=sent.find(e=>e[0]==='sleep');
      receive(['sleeping',id,true,serial]);
    }""")
    assert "sleep" in silent.get_attribute("class").split()
    js("receive(['woke',4,null])")
    assert "sleep" not in silent.get_attribute("class").split()
    page.get_by_role("button", name="Разрешить сон: call.example").click()
    assert js("sent.filter(e=>e[0]==='sleepPolicy').at(-1)[2]") == []

    # When audio stops, give the background page a fresh timeout rather than
    # sleeping it immediately between tracks.
    page.click("#dismiss")
    js("""() => {
      splitId=4; state.delay='5'; state.eco=false; sent.length=0;
      receive(['tabAudio',2,false]); autoSleep();
    }""")
    assert js("sent.filter(e=>e[0]==='sleep').map(e=>e[1])") == [3]
    assert "Воспроизводится звук" not in audio_tab.get_attribute("title")

    # Restore a profile with mixed or malformed settings. Do not copy any
    # site's exceptions into a private or recovery session.
    js("""() => {
      const patch={sleepExceptions:['call.example','call.example','bad/path',42]};
      receive(['boot',0,patch,{}]);
      add('https://call.example/watch');
    }""")
    assert js("state.sleepExceptions") == ["call.example"]
    page.locator('#strip .tab').last.click(button="right")
    assert page.get_by_role("button", name="Разрешить сон для этого сайта").is_visible()
    page.click("#dismiss")
    for mode in ["private", "safe"]:
        js("""mode => {
          sent.length=0;
          receive(['boot',0,{sleepExceptions:['sensitive.example']},{[mode]:true}]);
          add('https://sensitive.example/');
          receive(['tabAudio',current().id,true]);
        }""", mode)
        page.locator('#strip .tab').last.click(button="right")
        assert page.get_by_role("button", name="Никогда не усыплять этот сайт").count() == 0
        assert js("state.sleepExceptions.length") == 0
        assert js("sent.filter(e=>['sleepPolicy','save'].includes(e[0]))") == []
        page.click("#dismiss")
    assert not errors, errors
    print("Tab sleep: native state injection, safe timer, exact exceptions, wake and private semantics")
    browser.close()
