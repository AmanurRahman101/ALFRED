"""Web tools: fetch a page's readable text + keyless DuckDuckGo search."""
from __future__ import annotations

import html as html_mod
import re
import urllib.parse
from html.parser import HTMLParser

import httpx

UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ALFRED/1.0"
FETCH_CAP = 12_000


class _TextExtractor(HTMLParser):
    SKIP = {"script", "style", "noscript", "svg", "head"}

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self._chunks: list[str] = []
        self._skip_depth = 0

    def handle_starttag(self, tag, attrs):
        if tag in self.SKIP:
            self._skip_depth += 1

    def handle_endtag(self, tag):
        if tag in self.SKIP and self._skip_depth:
            self._skip_depth -= 1
        if tag in ("p", "div", "li", "br", "h1", "h2", "h3", "h4", "tr"):
            self._chunks.append("\n")

    def handle_data(self, data):
        if not self._skip_depth and data.strip():
            self._chunks.append(data.strip() + " ")

    def text(self) -> str:
        raw = " ".join(self._chunks)
        return re.sub(r"\n{3,}", "\n\n", raw).strip()


def _extract_text(html: str) -> str:
    parser = _TextExtractor()
    try:
        parser.feed(html)
    except Exception:
        pass
    return parser.text() or html_mod.unescape(re.sub(r"<[^>]+>", " ", html))


def fetch_url(url: str) -> dict:
    url = (url or "").strip()
    if not re.match(r"^https?://", url):
        url = "https://" + url
    try:
        resp = httpx.get(url, headers={"User-Agent": UA}, timeout=25, follow_redirects=True)
    except Exception as exc:
        return {"error": f"Could not fetch {url}: {exc}"}
    if resp.status_code >= 400:
        return {"error": f"HTTP {resp.status_code} from {url}"}
    content_type = resp.headers.get("content-type", "")
    if "html" in content_type:
        body = _extract_text(resp.text)
    else:
        body = resp.text[:FETCH_CAP]
    return {"url": str(resp.url), "status": resp.status_code, "content": body[:FETCH_CAP]}


def web_search(query: str, max_results: int = 5) -> dict:
    query = (query or "").strip()
    if not query:
        return {"error": "Empty query."}
    max_results = max(1, min(int(max_results or 5), 10))
    try:
        resp = httpx.get(
            "https://html.duckduckgo.com/html/",
            params={"q": query},
            headers={"User-Agent": UA},
            timeout=25,
        )
    except Exception as exc:
        return {"error": f"Search request failed: {exc}"}

    results: list[dict] = []
    blocks = re.findall(r'class="result__body".*?(?=class="result__body"|$)', resp.text, re.S)
    for block in blocks[:max_results]:
        m = re.search(r'class="result__a"[^>]*href="([^"]+)"[^>]*>(.*?)</a>', block, re.S)
        if not m:
            continue
        href, title = m.group(1), re.sub(r"<[^>]+>", "", m.group(2)).strip()
        href = html_mod.unescape(href)
        if "uddg=" in href:  # DuckDuckGo redirect wrapper
            try:
                href = urllib.parse.unquote(href.split("uddg=")[1].split("&")[0])
            except Exception:
                pass
        snippet_m = re.search(r'class="result__snippet"[^>]*>(.*?)</a>', block, re.S)
        snippet = re.sub(r"<[^>]+>", "", snippet_m.group(1)).strip() if snippet_m else ""
        results.append({"title": html_mod.unescape(title), "url": href, "snippet": html_mod.unescape(snippet)[:300]})

    if not results:
        return {"query": query, "results": [], "note": "No results parsed — the search page may have changed or blocked us. Try fetch_url directly."}
    return {"query": query, "results": results}


SCHEMAS = [
    {
        "type": "function",
        "function": {
            "name": "web_search",
            "description": "Search the web (DuckDuckGo, no API key needed) and return titles, URLs and snippets.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "max_results": {"type": "integer", "description": "1-10 (default 5)."},
                },
                "required": ["query"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "fetch_url",
            "description": "Download a web page and return its readable text (scripts/styles stripped).",
            "parameters": {"type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"]},
        },
    },
]
