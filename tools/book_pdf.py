#!/usr/bin/env python3
"""Build the whole site book as a PDF.

    python3 tools/book_pdf.py [out.pdf]

Builds the single-file HTML book (tools/book_single_html.py) and prints
it with headless Chromium from the Playwright container image (podman),
A4, with the book title and page numbers in the footer. Nothing is
installed: a small Node script inside the image drives Chromium over its
DevTools protocol (Node 22 has WebSocket built in).

The print layout lives in the HTML file's print stylesheet
(book_single_html.py, PRINT_CSS): a title page, the contents on their
own page, every chapter on a new page, tables and code blocks kept in
one piece where they fit.

Default output: site/book/granite-controller-book.pdf (site/book/ is
gitignored).
"""

import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
IMAGE = "mcr.microsoft.com/playwright:v1.49.1-noble"

# Runs inside the container: start Chromium with a debugging port, load
# the page, print it to /w/book.pdf.
PRINT_JS = r"""
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');

const dir = fs.readdirSync('/ms-playwright').find(d => /^chromium-\d+$/.test(d));
const chrome = path.join('/ms-playwright', dir, 'chrome-linux', 'chrome');
const proc = spawn(chrome, ['--headless', '--no-sandbox', '--disable-gpu',
  '--remote-debugging-port=9222', 'about:blank'], { stdio: 'ignore' });

const sleep = ms => new Promise(r => setTimeout(r, ms));

async function target() {
  for (let i = 0; i < 100; i++) {
    try {
      const list = await (await fetch('http://127.0.0.1:9222/json/list')).json();
      const page = list.find(t => t.type === 'page');
      if (page) return page.webSocketDebuggerUrl;
    } catch (e) { /* not up yet */ }
    await sleep(100);
  }
  throw new Error('chromium did not come up');
}

(async () => {
  const ws = new WebSocket(await target());
  await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
  let next = 1;
  const waiting = new Map();
  const events = [];
  ws.onmessage = m => {
    const msg = JSON.parse(m.data);
    if (msg.id && waiting.has(msg.id)) {
      const { ok, fail } = waiting.get(msg.id);
      waiting.delete(msg.id);
      msg.error ? fail(new Error(JSON.stringify(msg.error))) : ok(msg.result);
    } else if (msg.method) {
      events.push(msg.method);
    }
  };
  const send = (method, params = {}) => new Promise((ok, fail) => {
    const id = next++;
    waiting.set(id, { ok, fail });
    ws.send(JSON.stringify({ id, method, params }));
  });

  await send('Page.enable');
  await send('Page.navigate', { url: 'file:///w/book.html' });
  for (let i = 0; i < 300 && !events.includes('Page.loadEventFired'); i++) await sleep(100);
  // Fonts are inlined; give them a moment to be laid out.
  await sleep(1000);

  const footer = `<div style="width:100%;font-size:8px;font-family:sans-serif;
      color:#666;padding:0 16mm;display:flex;justify-content:space-between">
      <span>Granite controller</span>
      <span><span class="pageNumber"></span> / <span class="totalPages"></span></span>
    </div>`;
  const pdf = await send('Page.printToPDF', {
    paperWidth: 8.27, paperHeight: 11.69,          // A4 in inches
    marginTop: 0.6, marginBottom: 0.7, marginLeft: 0.6, marginRight: 0.6,
    printBackground: true,
    displayHeaderFooter: true,
    headerTemplate: '<div></div>',
    footerTemplate: footer,
    preferCSSPageSize: false,
  });
  fs.writeFileSync('/w/book.pdf', Buffer.from(pdf.data, 'base64'));
  ws.close();
  proc.kill();
  process.exit(0);
})().catch(e => { console.error(e); proc.kill(); process.exit(1); });
"""


def main() -> None:
    out = (pathlib.Path(sys.argv[1]) if len(sys.argv) > 1
           else ROOT / "site" / "book" / "granite-controller-book.pdf").resolve()
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        subprocess.run([sys.executable, str(ROOT / "tools" / "book_single_html.py"),
                        str(work / "book.html")], check=True, stdout=subprocess.DEVNULL)
        (work / "print.js").write_text(PRINT_JS, encoding="utf-8")
        subprocess.run(["podman", "run", "--rm", "-v", f"{work}:/w:Z", IMAGE,
                        "node", "/w/print.js"], check=True)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes((work / "book.pdf").read_bytes())
    print(f"{out} ({out.stat().st_size // 1024} KB)")


if __name__ == "__main__":
    main()
