"""Check Chromium fetch behavior of the synthetic network-block response using loopback only.
This does not validate WebView2's interception runtime itself.
"""
from pathlib import Path
import os, threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from playwright.sync_api import sync_playwright
src=(Path(__file__).resolve().parents[1]/'src'/'engine.rs').read_text()
import re
header=re.search(r'w!\("(Cache-Control: no-store[^"\n]*)"\)',src).group(1)
BLOCK_HEADERS=dict(line.split(': ',1) for line in header.split(r'\r\n') if line)
class Handler(BaseHTTPRequestHandler):
 def do_GET(self):
  self.send_response(200);self.send_header("Content-Type","text/html");self.end_headers();self.wfile.write(b'<title>Vertune request fixture</title>')
 def do_HEAD(self):
  self.send_response(204)
  self.send_header('Cache-Control','no-store')
  if self.path=='/protected':
   for name,value in BLOCK_HEADERS.items(): self.send_header(name,value)
  self.end_headers()
 def log_message(self,*a): pass
page=ThreadingHTTPServer(('127.0.0.1',0),Handler)
target=ThreadingHTTPServer(('127.0.0.1',0),Handler)
for server in (page,target):threading.Thread(target=server.serve_forever,daemon=True).start()
try:
 with sync_playwright() as pw:
  b=pw.chromium.launch(executable_path=os.getenv('CHROME'),args=['--no-sandbox'])
  p=b.new_page(); p.goto('http://127.0.0.1:%s/'%page.server_port)
  actual=p.evaluate("""async port => {
     const probe=async path=>{try {return (await fetch('http://127.0.0.1:'+port+'/'+path,{method:'HEAD',mode:'no-cors'})).type} catch(err){return err.name}};
     return [await probe('old'),await probe('protected')];
  }""",target.server_port)
  print(actual); assert actual==['opaque','TypeError']
  b.close()
finally:
 for server in (page,target):server.shutdown()
