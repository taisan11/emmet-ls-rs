#!/usr/bin/env python3
"""End-to-end smoke test for emmet-ls-rs over LSP stdio."""
import json
import os
import subprocess
import sys
import tempfile

BIN = sys.argv[1]


class Client:
    def __init__(self, init_options=None):
        self.proc = subprocess.Popen(
            [BIN, "--stdio"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self._id = 0
        self.init_options = init_options or {}

    def send(self, msg):
        body = json.dumps(msg).encode()
        self.proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.proc.stdin.flush()

    def recv(self):
        headers = {}
        while True:
            line = self.proc.stdout.readline()
            if not line:
                raise RuntimeError("server closed: " + self.proc.stderr.read().decode())
            if line in (b"\r\n", b"\n"):
                break
            k, v = line.decode().split(":", 1)
            headers[k.strip().lower()] = v.strip()
        return json.loads(self.proc.stdout.read(int(headers["content-length"])))

    def request(self, method, params):
        self._id += 1
        mid = self._id
        self.send({"jsonrpc": "2.0", "id": mid, "method": method, "params": params})
        while True:
            msg = self.recv()
            if msg.get("id") == mid:
                return msg

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def initialize(self):
        r = self.request("initialize", {
            "processId": None,
            "rootUri": None,
            "capabilities": {},
            "initializationOptions": self.init_options,
        })
        self.notify("initialized", {})
        return r

    def complete(self, uri, language, text, line, character):
        self.notify("textDocument/didOpen", {
            "textDocument": {
                "uri": uri, "languageId": language, "version": 1, "text": text,
            }
        })
        r = self.request("textDocument/completion", {
            "textDocument": {"uri": uri},
            "position": {"line": line, "character": character},
        })
        return r

    def close(self):
        r = self.request("shutdown", None)
        self.notify("exit", None)
        self.proc.wait(timeout=5)
        return r


def check(name, cond, extra=""):
    status = "ok" if cond else "FAIL"
    print(f"[{status}] {name} {extra if not cond else ''}")
    if not cond:
        sys.exit(1)


# ---------------------------------------------------------------------------
# Session 1: defaults + settings
# ---------------------------------------------------------------------------
c = Client({"showSuggestionsAsSnippets": True, "showAbbreviationSuggestions": True})
r = c.initialize()
caps = r["result"]["capabilities"]
check("initialize: completionProvider", "completionProvider" in caps, str(r))
check("initialize: trigger chars", ">" in caps["completionProvider"]["triggerCharacters"], str(caps))
check("initialize: incremental sync", caps["textDocumentSync"] == 2, str(caps))

# HTML completion
uri = "file:///tmp/test.html"
c.notify("textDocument/didOpen", {
    "textDocument": {
        "uri": uri, "languageId": "html", "version": 1,
        "text": "<div>\n  ul>li.item$*3\n</div>",
    }
})
r = c.request("textDocument/completion", {
    "textDocument": {"uri": uri},
    "position": {"line": 1, "character": 15},
})
items = r["result"]["items"]
check("html completion: one item", len(items) == 1, str(items))
it = items[0]
check("html completion: label", it["label"] == "ul>li.item$*3", it["label"])
check("html completion: kind snippet", it["kind"] == 15, str(it["kind"]))
check("html completion: insert format", it["insertTextFormat"] == 2, str(it))
expected = "<ul>\n    <li class=\"item1\"></li>\n    <li class=\"item2\"></li>\n    <li class=\"item3\">$0</li>\n  </ul>"
check("html completion: text", it["textEdit"]["newText"] == expected, repr(it["textEdit"]["newText"]))
check("html completion: range", it["textEdit"]["range"] == {
    "start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 15}
}, str(it["textEdit"]["range"]))

# incremental didChange
c.notify("textDocument/didChange", {
    "textDocument": {"uri": uri, "version": 2},
    "contentChanges": [{
        "range": {"start": {"line": 1, "character": 15}, "end": {"line": 1, "character": 15}},
        "text": ">p",
    }],
})
r = c.request("textDocument/completion", {
    "textDocument": {"uri": uri},
    "position": {"line": 1, "character": 17},
})
check("didChange incremental: label", r["result"]["items"][0]["label"] == "ul>li.item$*3>p", str(r))

# inside a tag -> no completions
c.notify("textDocument/didChange", {
    "textDocument": {"uri": uri, "version": 3},
    "contentChanges": [{
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}},
        "text": "<div cla",
    }],
})
r = c.request("textDocument/completion", {
    "textDocument": {"uri": uri},
    "position": {"line": 0, "character": 9},
})
check("inside tag: null result", r.get("result") is None, str(r))

# data-driven snippet completion (a:link → href with ${0} field)
r = c.complete("file:///tmp/link.html", "html", "a:link", 0, 6)
new_text = r["result"]["items"][0]["textEdit"]["newText"]
check("a:link snippet fields", new_text == '<a href="http://$0"></a>', repr(new_text))

# expandAbbreviation (plain)
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "ul>li*2>a{Link $}",
    "language": "html",
    "options": {},
})
check("expandAbbreviation", r["result"] ==
      "<ul>\n\t<li><a href=\"\">Link 1</a></li>\n\t<li><a href=\"\">Link 2</a></li>\n</ul>",
      repr(r.get("result")))

# expandAbbreviation with snippet: true (tabstops kept)
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "a:link",
    "language": "html",
    "options": {"snippet": True},
})
check("expandAbbreviation snippet", r["result"] == '<a href="http://$0"></a>', repr(r.get("result")))

# expandAbbreviation: wrap with abbreviation (nvim-emmet sends options.text)
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "ul>li*2",
    "language": "html",
    "options": {"text": "one\ntwo"},
})
check("wrap: distribute lines", r["result"] ==
      "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>", repr(r.get("result")))
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "div>p",
    "language": "html",
    "options": {"text": "hello\nworld"},
})
check("wrap: single hole", r["result"] ==
      "<div>\n\t<p>hello\n\tworld</p>\n</div>", repr(r.get("result")))
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "ul>li*",
    "language": "html",
    "options": {"text": "one\ntwo"},
})
check("wrap: implicit repeater", r["result"] ==
      "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>", repr(r.get("result")))
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "ul>li*2{$#}",
    "language": "html",
    "options": {"text": "one\ntwo"},
})
check("wrap: $# marker", r["result"] ==
      "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>", repr(r.get("result")))
r = c.request("emmet/expandAbbreviation", {
    "abbreviation": "label>inp",
    "language": "html",
    "options": {"snippet": True},
})
check("label preprocessor", r["result"] ==
      '<label><input type="${1:text}" name="${1}">$0</label>', repr(r.get("result")))

# CSS completion
curi = "file:///tmp/test.css"
c.notify("textDocument/didOpen", {
    "textDocument": {
        "uri": curi, "languageId": "css", "version": 1,
        "text": "body {\n  m10\n}",
    }
})
r = c.request("textDocument/completion", {
    "textDocument": {"uri": curi},
    "position": {"line": 1, "character": 5},
})
items = r["result"]["items"]
check("css completion", items[0]["label"] == "m10" and items[0]["textEdit"]["newText"] == "margin: 10px;", str(items))

# CSS snippet data (bd → border with fields)
r = c.complete("file:///tmp/bd.css", "css", "bd", 0, 2)
check("css snippet bd", r["result"]["items"][0]["textEdit"]["newText"] == "border: ${1:1px} ${2:solid} ${3:#000};",
      str(r["result"]["items"]))

# CSS inside <style> in html
c.notify("textDocument/didOpen", {
    "textDocument": {
        "uri": "file:///tmp/style.html", "languageId": "html", "version": 1,
        "text": "<style>\n  d:ib\n</style>",
    }
})
r = c.request("textDocument/completion", {
    "textDocument": {"uri": "file:///tmp/style.html"},
    "position": {"line": 1, "character": 6},
})
check("css inside <style>", r["result"]["items"][0]["textEdit"]["newText"] == "display: inline-block;", str(r["result"]["items"]))

# JSX profile
r = c.complete("file:///tmp/App.tsx", "typescriptreact", "div>p", 0, 5)
check("jsx profile", r["result"]["items"][0]["textEdit"]["newText"] == "<div>\n\t<p />$0\n</div>",
      repr(r["result"]["items"][0]["textEdit"]["newText"]))

# abbreviation suggestions
r = c.complete("file:///tmp/sugg.html", "html", "inp", 0, 3)
labels = [i["label"] for i in r["result"]["items"]]
check("suggestions", any(l.startswith("input:") for l in labels), str(labels))

r = c.close()
check("shutdown", r.get("result") is None and "error" not in r, str(r))

# ---------------------------------------------------------------------------
# Session 2: extensionsPath (snippets.json + syntaxProfiles.json) + variables
# ---------------------------------------------------------------------------
with tempfile.TemporaryDirectory() as ext:
    with open(os.path.join(ext, "snippets.json"), "w") as f:
        json.dump({
            "variables": {"lang": "ja", "myvar": "wrapped"},
            "html": {
                "abbreviations": {"hero": "section.hero>h1{${myvar}}"},
                "snippets": {"mydiv": "<div class=\"x\">${0}</div>"},
            },
            "css": {
                "snippets": {"mycolor": "color: red;"},
            },
        }, f)
    with open(os.path.join(ext, "syntaxProfiles.json"), "w") as f:
        json.dump({"html": {"selfClosingStyle": "xhtml"}}, f)

    c2 = Client({
        "extensionsPath": [ext],
        "variables": {"lang": "fr"},
        "showSuggestionsAsSnippets": True,
        "preferences": {
            "bem.enabled": True,
            "stylesheet.intUnit": "rem",
        },
    })
    c2.initialize()

    # Custom abbreviation with variable substitution.
    r = c2.complete("file:///tmp/hero.html", "html", "hero", 0, 4)
    check("ext: custom abbreviation", r["result"]["items"][0]["textEdit"]["newText"] ==
          "<section class=\"hero\">\n\t<h1>wrapped$0</h1>\n</section>", str(r["result"]["items"]))

    # Custom raw snippet.
    r = c2.complete("file:///tmp/mydiv.html", "html", "mydiv", 0, 5)
    check("ext: custom raw snippet", r["result"]["items"][0]["textEdit"]["newText"] ==
          "<div class=\"x\">$0</div>", str(r["result"]["items"]))

    # initializationOptions.variables override snippets.json variables.
    r = c2.request("emmet/expandAbbreviation", {"abbreviation": "!", "language": "html"})
    check("ext: variables override", '<html lang="fr">' in r["result"], repr(r.get("result")))

    # syntaxProfiles.json: html now uses xhtml self-closing style.
    r = c2.request("emmet/expandAbbreviation", {"abbreviation": "br", "language": "html"})
    check("ext: syntaxProfiles.json", r["result"] == "<br />", repr(r.get("result")))

    # Custom CSS snippet.
    r = c2.request("emmet/expandAbbreviation", {"abbreviation": "mycolor", "language": "css"})
    check("ext: custom css snippet", r["result"] == "color: red;", repr(r.get("result")))

    # preferences: BEM transform.
    r = c2.request("emmet/expandAbbreviation", {"abbreviation": "div.b>div._m", "language": "html"})
    check("prefs: bem.enabled", r["result"] ==
          "<div class=\"b\">\n\t<div class=\"b b_m\"></div>\n</div>", repr(r.get("result")))

    # preferences: stylesheet.intUnit.
    r = c2.request("emmet/expandAbbreviation", {"abbreviation": "m10", "language": "css"})
    check("prefs: stylesheet.intUnit", r["result"] == "margin: 10rem;", repr(r.get("result")))

    c2.close()

print("ALL OK")
