#!/usr/bin/env python3
"""Performance and memory benchmark for emmet-ls-rs over LSP stdio.

Measures:
  - completion / expandAbbreviation round-trip latency (p50, p95, p99, mean)
  - incremental didChange throughput
  - behaviour on large documents
  - server process RSS (resident set size) at each phase and peak

Usage: python3 scripts/bench.py [path-to-binary] [iterations]
"""
import json
import subprocess
import sys
import threading
import time

BIN = sys.argv[1] if len(sys.argv) > 1 else "./target/release/emmet-ls-rs"
N = int(sys.argv[2]) if len(sys.argv) > 2 else 2000


def rss_kb(pid):
    try:
        out = subprocess.run(
            ["ps", "-o", "rss=", "-p", str(pid)],
            capture_output=True, text=True, check=False,
        ).stdout.strip()
        return int(out) if out else 0
    except Exception:
        return 0


class Client:
    def __init__(self):
        self.proc = subprocess.Popen(
            [BIN, "--stdio"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self._id = 0
        self.peak_rss = 0
        self._stop = threading.Event()
        self._sampler = threading.Thread(target=self._sample, daemon=True)
        self._sampler.start()

    def _sample(self):
        while not self._stop.is_set():
            r = rss_kb(self.proc.pid)
            if r > self.peak_rss:
                self.peak_rss = r
            self._stop.wait(0.02)

    def rss(self):
        r = rss_kb(self.proc.pid)
        if r > self.peak_rss:
            self.peak_rss = r
        return r

    def send(self, msg):
        body = json.dumps(msg).encode()
        self.proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)

    def flush(self):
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
        self.flush()
        while True:
            msg = self.recv()
            if msg.get("id") == mid:
                return msg

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def initialize(self):
        r = self.request("initialize", {
            "processId": None, "rootUri": None, "capabilities": {},
            "initializationOptions": {"showSuggestionsAsSnippets": True},
        })
        self.notify("initialized", {})
        self.flush()
        return r

    def close(self):
        self._stop.set()
        try:
            self.request("shutdown", None)
            self.notify("exit", None)
            self.flush()
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()


def percentile(sorted_lat, p):
    if not sorted_lat:
        return 0.0
    k = min(len(sorted_lat) - 1, int(round((p / 100.0) * (len(sorted_lat) - 1))))
    return sorted_lat[k]


def report(name, lat_ms):
    lat = sorted(lat_ms)
    mean = sum(lat) / len(lat)
    print(f"  {name:<34} n={len(lat):<5} mean={mean * 1e6:7.1f}us  "
          f"p50={percentile(lat, 50) * 1e6:7.1f}us  "
          f"p95={percentile(lat, 95) * 1e6:7.1f}us  "
          f"p99={percentile(lat, 99) * 1e6:7.1f}us  "
          f"throughput={1 / mean:9.0f} req/s")


def main():
    print(f"binary: {BIN}   iterations: {N}")
    print("=" * 108)
    c = Client()
    # Let the process start and settle, then sample before any message.
    time.sleep(0.05)
    rss_startup = c.rss()
    print(f"RSS at startup (before initialize): {rss_startup / 1024:.1f} MiB")
    c.initialize()
    rss_after_init = c.rss()
    print(f"RSS after initialize: {rss_after_init / 1024:.1f} MiB")

    # --- realistic document: abbreviation at top + 2000 lines of HTML + abbreviation at bottom ---
    lines = []
    for i in range(2000):
        lines.append(f'  <div class="row row-{i}"><span>item {i}</span></div>')
    doc = "ul>li.item$*3\n" + "\n".join(lines) + "\n  ul>li.item$*3"
    uri = "file:///tmp/bench.html"
    c.notify("textDocument/didOpen", {
        "textDocument": {"uri": uri, "languageId": "html", "version": 1, "text": doc},
    })
    c.flush()
    c.rss()
    rss_after_doc = c.rss()
    print(f"RSS after didOpen ({len(doc) / 1024:.0f} KiB doc): {rss_after_doc / 1024:.1f} MiB")

    # --- completion latency (last line, abbreviation `ul>li.item$*3`) ---
    lat = []
    line = len(lines) + 1
    char = len("  ul>li.item$*3")
    for _ in range(N):
        t0 = time.perf_counter()
        r = c.request("textDocument/completion", {
            "textDocument": {"uri": uri},
            "position": {"line": line, "character": char},
        })
        lat.append(time.perf_counter() - t0)
        assert r["result"]["items"], r
    report("completion (html, 2000-line doc)", lat)

    # --- completion at the top of the document (position-mapping cost) ---
    lat = []
    for _ in range(N):
        t0 = time.perf_counter()
        r = c.request("textDocument/completion", {
            "textDocument": {"uri": uri},
            "position": {"line": 0, "character": 13},
        })
        lat.append(time.perf_counter() - t0)
        assert r["result"]["items"], r
    report("completion (html, line 0)", lat)

    # --- CSS completion ---
    css_uri = "file:///tmp/bench.css"
    c.notify("textDocument/didOpen", {
        "textDocument": {
            "uri": css_uri, "languageId": "css", "version": 1,
            "text": "body {\n  m10\n}",
        },
    })
    c.flush()
    lat = []
    for _ in range(N):
        t0 = time.perf_counter()
        c.request("textDocument/completion", {
            "textDocument": {"uri": css_uri},
            "position": {"line": 1, "character": 5},
        })
        lat.append(time.perf_counter() - t0)
    report("completion (css m10)", lat)

    # --- expandAbbreviation (boilerplate `!` is the heaviest common case) ---
    lat = []
    for _ in range(N):
        t0 = time.perf_counter()
        r = c.request("emmet/expandAbbreviation", {
            "abbreviation": "!", "language": "html", "options": {},
        })
        lat.append(time.perf_counter() - t0)
        assert r["result"], r
    report("expandAbbreviation (!)", lat)

    lat = []
    for _ in range(N):
        t0 = time.perf_counter()
        c.request("emmet/expandAbbreviation", {
            "abbreviation": "ul>li.item$*3>a{Item $}",
            "language": "html",
            "options": {"text": "one\ntwo\nthree"},
        })
        lat.append(time.perf_counter() - t0)
    report("expandAbbreviation (wrap, 3 lines)", lat)

    # --- incremental didChange throughput (notifications, batched) ---
    batch = 500
    edits = 10
    t0 = time.perf_counter()
    for round_ in range(edits):
        for j in range(batch):
            c.notify("textDocument/didChange", {
                "textDocument": {"uri": uri, "version": 2 + round_ * batch + j},
                "contentChanges": [{
                    "range": {"start": {"line": line, "character": char},
                              "end": {"line": line, "character": char}},
                    "text": "x" if j % 2 == 0 else "",
                }],
            })
        # Barrier: a completion request after each batch.
        c.request("textDocument/completion", {
            "textDocument": {"uri": uri},
            "position": {"line": line, "character": char},
        })
    dt = time.perf_counter() - t0
    total = batch * edits
    print(f"  {'incremental didChange (batched)':<34} n={total:<5} "
          f"throughput={total / dt:9.0f} edits/s")
    rss_after_load = c.rss()
    print(f"RSS after load: {rss_after_load / 1024:.1f} MiB")

    # --- large document: 20k lines (~950 KiB) ---
    big_lines = [f'  <div class="row"><span>item {i}</span></div>' for i in range(20000)]
    big_doc = "\n".join(big_lines) + "\n  ul>li.item$*3"
    big_uri = "file:///tmp/big.html"
    c.notify("textDocument/didOpen", {
        "textDocument": {"uri": big_uri, "languageId": "html", "version": 1, "text": big_doc},
    })
    c.flush()
    rss_big = c.rss()
    print(f"RSS after 20k-line doc didOpen ({len(big_doc) / 1024:.0f} KiB): {rss_big / 1024:.1f} MiB")
    lat = []
    for _ in range(max(100, N // 4)):
        t0 = time.perf_counter()
        r = c.request("textDocument/completion", {
            "textDocument": {"uri": big_uri},
            "position": {"line": 20000, "character": len("  ul>li.item$*3")},
        })
        lat.append(time.perf_counter() - t0)
        assert r["result"]["items"], r
    report("completion (html, 20k-line doc)", lat)

    # --- large document: incremental edit + completion (index invalidation) ---
    lat = []
    for i in range(max(50, N // 10)):
        t0 = time.perf_counter()
        c.notify("textDocument/didChange", {
            "textDocument": {"uri": big_uri, "version": 10 + i},
            "contentChanges": [{
                "range": {"start": {"line": 20000, "character": 16},
                          "end": {"line": 20000, "character": 16}},
                "text": "x" if i % 2 == 0 else "",
            }],
        })
        c.request("textDocument/completion", {
            "textDocument": {"uri": big_uri},
            "position": {"line": 20000, "character": 16},
        })
        lat.append(time.perf_counter() - t0)
    report("didChange+completion (20k lines)", lat)

    peak = c.peak_rss
    c.close()
    print("-" * 108)
    print(f"peak RSS (sampled): {peak / 1024:.1f} MiB")
    print("done")


if __name__ == "__main__":
    main()
