import json
import socket
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

from mazzalab import ApiError, Client, Osc, decode_message, encode_message


class Handler(BaseHTTPRequestHandler):
    """Records requests and answers from a table of path to (status, body)."""

    requests = []
    answers = {}

    def _answer(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length).decode("utf-8") if length else ""
        Handler.requests.append((self.command, self.path, dict(self.headers), body))
        status, payload = Handler.answers.get(self.path, (200, {"ok": True}))
        data = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_GET = do_POST = _answer

    def log_message(self, *args):
        pass


class ClientTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), Handler)
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.url = "http://127.0.0.1:%d/" % cls.server.server_address[1]

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        Handler.requests = []
        Handler.answers = {}

    def test_reads_json_and_sends_the_passcode_as_a_bearer_token(self):
        Handler.answers["/api/access"] = (200, {"required": True, "following": False, "view": True, "control": True, "edit": False})
        access = Client(self.url, passcode="1234").access()
        self.assertTrue(access["control"])
        method, path, headers, _ = Handler.requests[0]
        self.assertEqual((method, path), ("GET", "/api/access"))
        self.assertEqual(headers["Authorization"], "Bearer 1234")

    def test_sends_no_authorization_without_a_passcode(self):
        Client(self.url).status()
        self.assertNotIn("Authorization", Handler.requests[0][2])

    def test_commands_are_posted_as_json(self):
        client = Client(self.url)
        client.go()
        client.go(list="list-1")
        client.start("a")
        client.stop_all()
        client.command("load", cue="b", time=1.5)
        bodies = [json.loads(request[3]) for request in Handler.requests]
        self.assertEqual(
            bodies,
            [
                {"command": "go"},
                {"command": "go", "list": "list-1"},
                {"command": "start", "cue": "a"},
                {"command": "stop_all"},
                {"command": "load", "cue": "b", "time": 1.5},
            ],
        )
        for method, path, headers, _ in Handler.requests:
            self.assertEqual((method, path), ("POST", "/api/command"))
            self.assertEqual(headers["Content-Type"], "application/json")

    def test_preflight_gives_the_issues(self):
        Handler.answers["/api/preflight"] = (200, {"issues": [{"severity": "error", "key": "no_file", "detail": ""}]})
        self.assertEqual(Client(self.url).preflight()[0]["key"], "no_file")

    def test_a_refusal_is_an_api_error_with_the_servers_words(self):
        Handler.answers["/api/command"] = (403, {"error": "not allowed with this passcode"})
        with self.assertRaises(ApiError) as caught:
            Client(self.url).panic()
        self.assertEqual(caught.exception.status, 403)
        self.assertEqual(str(caught.exception), "not allowed with this passcode")

    def test_wants_an_http_address(self):
        with self.assertRaises(ValueError):
            Client("show-machine:53080")


class OscTests(unittest.TestCase):
    def test_messages_round_trip(self):
        packet = encode_message("/cue/5/start", 3, 0.5, "two words", True, False)
        self.assertEqual(len(packet) % 4, 0)
        address, args = decode_message(packet)
        self.assertEqual(address, "/cue/5/start")
        self.assertEqual(args, [3, 0.5, "two words", True, False])

    def test_a_known_packet_is_written_byte_for_byte(self):
        self.assertEqual(encode_message("/go"), b"/go\x00,\x00\x00\x00")
        self.assertEqual(encode_message("/a", 1), b"/a\x00\x00,i\x00\x00\x00\x00\x00\x01")

    def test_refuses_what_is_not_an_address_or_an_argument(self):
        with self.assertRaises(ValueError):
            encode_message("go")
        with self.assertRaises(TypeError):
            encode_message("/go", object())

    def test_the_helpers_send_the_right_messages_over_udp(self):
        receiver = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        receiver.bind(("127.0.0.1", 0))
        receiver.settimeout(5)
        port = receiver.getsockname()[1]
        with Osc("127.0.0.1", port) as osc:
            osc.go()
            osc.stop()
            osc.panic()
            osc.cue_start("12.5")
            osc.cue_stop(3)
            osc.send("/cue/1/name", "Overture")
            received = [decode_message(receiver.recvfrom(1024)[0]) for _ in range(6)]
        receiver.close()
        self.assertEqual(
            received,
            [
                ("/go", []),
                ("/stop", []),
                ("/panic", []),
                ("/cue/12.5/start", []),
                ("/cue/3/stop", []),
                ("/cue/1/name", ["Overture"]),
            ],
        )


if __name__ == "__main__":
    unittest.main()
