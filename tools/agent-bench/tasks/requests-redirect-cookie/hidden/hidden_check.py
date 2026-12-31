"""Cookies over redirects, against servers of this program's own."""

import sys
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

sys.path.insert(0, "src")
import requests

seen = []


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        seen.append((self.server.server_port, self.path, self.headers.get("Cookie")))
        if self.path == "/away":
            self.send_response(302)
            # The same server under another name: another site for cookies.
            self.send_header("Location", f"http://localhost:{self.server.server_port}/end")
        elif self.path in ("/login", "/again"):
            self.send_response(302)
            self.send_header("Set-Cookie", "sid=new; Path=/")
            self.send_header("Location", "/end")
        else:
            self.send_response(200)
        self.send_header("Content-Length", "0")
        self.end_headers()

    do_POST = do_GET

    def log_message(self, *args):
        pass


server = HTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{server.server_port}"


def sent(url, cookies=None, method="GET"):
    seen.clear()
    with requests.Session() as session:
        session.trust_env = False
        for name, value in (cookies or {}).items():
            session.cookies.set(name, value, domain="127.0.0.1", path="/")
        assert session.request(method, url, timeout=20).status_code == 200
        kept = {c.name: c.value for c in session.cookies}
    return [dict(p.split("=") for p in c.split("; ")) if c else {} for _, _, c in seen], kept


assert sent(base + "/login") == ([{}, {"sid": "new"}], {"sid": "new"})
assert sent(base + "/login", {"sid": "old", "lang": "en"}) == (
    [{"sid": "old", "lang": "en"}, {"sid": "new", "lang": "en"}],
    {"sid": "new", "lang": "en"},
)
assert sent(base + "/login", {"sid": "old"}, "POST")[0][1] == {"sid": "new"}
# A cookie of one site is not sent to another one.
assert sent(base + "/away", {"sid": "old"})[0] == [{"sid": "old"}, {}]
server.shutdown()
