#!/usr/bin/env python3
"""Build the whole site book as one self-contained HTML file.

    python3 tools/book_single_html.py [out.html]

Runs `mdbook build site` into a temporary directory and turns its
print.html (every chapter on one page) into a file that can be mailed
around and opened offline:

- stylesheets are inlined, with their fonts as data URIs;
- the SVG drawings are inlined as data URIs;
- every script is dropped (search, sidebar, theme switcher, and the
  print dialog print.html opens on load), so the file runs no code;
- the sidebar and menu bar are hidden, and a static table of contents
  built from site/src/SUMMARY.md goes at the top;
- a cover line names the commit and date it was built from.

Default output: site/book/granite-controller-book.html (site/book/ is
gitignored).
"""

import base64
import datetime
import html
import mimetypes
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
SITE = ROOT / "site"

# Dark-theme highlight sheets: the file is fixed to the light theme.
SKIP_CSS = ("tomorrow-night", "ayu-highlight")

EXTRA_CSS = """
/* single-file book: no sidebar, no menu bar, no page navigation */
#mdbook-sidebar, #mdbook-sidebar-resize-handle, #mdbook-menu-bar,
#mdbook-menu-bar-hover-placeholder, #mdbook-search-wrapper,
#mdbook-help-container, .nav-wrapper, .nav-wide-wrapper,
.sidebar-toggle-anchor { display: none !important; }
.page-wrapper { margin-inline-start: 0 !important; transform: none !important; }
main { padding-top: 2.5em; }
.book-cover { margin: 0 0 1em; }
.book-cover .meta { color: var(--fg); opacity: 0.7; font-size: 0.9em; }
nav.book-toc ol { list-style: none; padding-left: 0; margin: 0; }
nav.book-toc li { margin: 0.15em 0; }
nav.book-toc li.part { font-weight: 600; margin-top: 0.9em; }
nav.book-toc li.chapter { padding-left: 0.9em; }
nav.book-toc a { text-decoration: none; }
nav.book-toc h2 { margin-top: 0; }
/* Fixed contents column on the left, like the site's sidebar. */
@media screen and (min-width: 900px) {
  nav.book-toc { position: fixed; top: 0; left: 0; bottom: 0; width: 270px;
    overflow-y: auto; padding: 1.5em 1em 2em 1.5em; box-sizing: border-box;
    font-size: 0.9em; border-right: 1px solid rgba(0,0,0,0.12);
    background: var(--sidebar-bg, #f4f4f0); }
  nav.book-toc, nav.book-toc a, nav.book-toc h2 { color: var(--sidebar-fg, inherit); }
  nav.book-toc a:hover { color: var(--sidebar-active, inherit); }
  .page-wrapper { margin-inline-start: 270px !important; }
}
/* Title page: printed only; on screen the introduction's banner and
   the cover line do that job. */
.title-page { display: none; }
@media print {
  .title-page { display: block; text-align: center; padding-top: 32vh;
    break-after: page; }
  .title-page h1 { font-size: 2.6em; margin: 0 0 0.3em; }
  .title-page .sub { font-size: 1.2em; margin: 0 0 3em; }
  .title-page .meta { font-size: 0.85em; opacity: 0.7; }
  .book-cover { display: none; }
  nav.book-toc { break-after: page; }
  nav.book-toc a { color: inherit; }
  /* Keep small blocks whole and headings with what follows them. */
  pre, figure, .img-wrapper, img, tr, blockquote { break-inside: avoid; }
  h1, h2, h3, h4 { break-after: avoid; }
  /* Coloured table heads and the banner print as on screen. */
  * { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
  /* Links read as text on paper, but stay clickable in the PDF. */
  main a { color: inherit; text-decoration: none; }
}
"""


def data_uri(path: pathlib.Path) -> str:
    mime = mimetypes.guess_type(path.name)[0] or "application/octet-stream"
    if path.suffix == ".woff2":
        mime = "font/woff2"
    return f"data:{mime};base64," + base64.b64encode(path.read_bytes()).decode()


def inline_css(css_path: pathlib.Path) -> str:
    text = css_path.read_text(encoding="utf-8")

    def repl(m: re.Match) -> str:
        ref = m.group(2)
        if ref.startswith(("data:", "http:", "https:", "#")):
            return m.group(0)
        target = (css_path.parent / ref.split("?")[0].split("#")[0]).resolve()
        if not target.is_file():
            return m.group(0)
        return f"url('{data_uri(target)}')"

    return re.sub(r"url\((['\"]?)([^'\")]+)\1\)", repl, text)


def toc_html(h1_ids: list[str]) -> str:
    """Table of contents from SUMMARY.md, paired in order with the
    chapters' top-level headings in print.html."""
    entries = []  # (kind, title)
    for line in (SITE / "src" / "SUMMARY.md").read_text(encoding="utf-8").splitlines():
        m_part = re.match(r"^# (.+)$", line)
        m_chap = re.match(r"^\s*(?:- )?\[([^\]]+)\]\(([^)]+)\)", line)
        if m_part and line.strip() != "# Summary":
            entries.append(("part", m_part.group(1)))
        elif m_chap:
            entries.append(("chapter", m_chap.group(1)))
    chapters = [t for k, t in entries if k == "chapter"]
    if len(chapters) != len(h1_ids):
        sys.exit(f"SUMMARY has {len(chapters)} chapters but print.html has "
                 f"{len(h1_ids)} top-level headings; each chapter needs exactly one")
    ids = iter(h1_ids)
    items = []
    for kind, title in entries:
        if kind == "part":
            items.append(f'<li class="part">{html.escape(title)}</li>')
        else:
            items.append(f'<li class="chapter"><a href="#{next(ids)}">{html.escape(title)}</a></li>')
    return '<nav class="book-toc"><h2>Contents</h2><ol>' + "".join(items) + "</ol></nav>"


def main() -> None:
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else SITE / "book" / "granite-controller-book.html"
    with tempfile.TemporaryDirectory() as tmp:
        build = pathlib.Path(tmp)
        subprocess.run(["mdbook", "build", str(SITE), "-d", str(build)], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        page = (build / "print.html").read_text(encoding="utf-8")

        # Stylesheets -> <style>.
        def link(m: re.Match) -> str:
            tag = m.group(0)
            href = re.search(r'href="([^"]+)"', tag).group(1)
            if "stylesheet" not in tag:
                return ""  # favicons
            if href.startswith("http") or any(s in href for s in SKIP_CSS):
                return ""
            media = re.search(r'media="([^"]+)"', tag)
            attr = f' media="{media.group(1)}"' if media else ""
            return f"<style{attr}>\n{inline_css(build / href)}\n</style>"

        page = re.sub(r"<link\b[^>]*>", link, page)

        # The sidebar's toc.html frame and the print button point at
        # files that do not travel with the page.
        page = re.sub(r'<iframe\b[^>]*src="toc.html"[^>]*>.*?</iframe>', "", page, flags=re.S)
        page = re.sub(r'<a href="print.html"[^>]*>.*?</a>', "", page, flags=re.S)

        # Scripts out, all of them.
        page = re.sub(r"<script\b[^>]*>.*?</script>", "", page, flags=re.S)

        # Images -> data URIs.
        def img(m: re.Match) -> str:
            src = m.group(1)
            target = build / src
            return m.group(0).replace(src, data_uri(target)) if target.is_file() else m.group(0)

        page = re.sub(r'<img\b[^>]*\bsrc="(?!data:|https?:)([^"]+)"', img, page)

        # Fixed light theme, no sidebar.
        page = re.sub(r'<html([^>]*) class="[^"]*"', r'<html\1 class="light"', page, count=1)
        page = page.replace("</head>", f"<style>{EXTRA_CSS}</style>\n</head>", 1)

        # Cover and table of contents at the top of the content.
        h1_ids = re.findall(r'<h1 id="([^"]+)"', page)
        rev = subprocess.run(["git", "-C", str(ROOT), "describe", "--always", "--dirty"],
                             capture_output=True, text=True).stdout.strip()
        cover = ('<div class="book-cover"><p class="meta">Single-file edition, built '
                 f'{datetime.date.today().isoformat()} from commit {html.escape(rev)}.</p></div>')
        page = page.replace("<main>", "<main>\n" + cover, 1)
        title_page = ('<div class="title-page"><h1>Granite controller</h1>'
                      '<p class="sub">Installer and operator manual</p>'
                      f'<p class="meta">Built {datetime.date.today().isoformat()} from commit '
                      f'{html.escape(rev)}.</p></div>')
        page = re.sub(r"(<body[^>]*>)", lambda m: m.group(1) + title_page + toc_html(h1_ids),
                      page, count=1)

    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(page, encoding="utf-8")
    left = re.findall(r'(?:src|href)="(?!#|data:|https?:|mailto:)([^"]+)"', page)
    print(f"{out} ({out.stat().st_size // 1024} KB)")
    if left:
        print("warning: references to files that are not inlined:", sorted(set(left)))


if __name__ == "__main__":
    main()
