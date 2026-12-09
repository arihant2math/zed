"""A minimal synchronous LSP client over stdio (stdlib only)."""

import json
import os
import queue
import subprocess
import threading
import time


class LspError(Exception):
    pass


class LspTimeout(Exception):
    pass


class LspClient:
    def __init__(self, argv, cwd, stderr_path, env=None):
        self.stderr_file = open(stderr_path, "wb")
        self.proc = subprocess.Popen(
            argv,
            cwd=cwd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.stderr_file,
            env=env,
        )
        self.next_id = 0
        self.lock = threading.Lock()
        self.responses = {}
        self.response_cv = threading.Condition(self.lock)
        self.notifications = queue.Queue()
        self.notification_log = []
        self.closed = False
        self.peak_rss_kb = 0
        self.rss_samples = []
        self.reader = threading.Thread(target=self._read_loop, daemon=True)
        self.reader.start()
        self.sampler = threading.Thread(target=self._sample_rss, daemon=True)
        self.sampler.start()

    def _sample_rss(self):
        start = time.monotonic()
        while not self.closed and self.proc.poll() is None:
            rss = self.rss_kb()
            if rss:
                self.peak_rss_kb = max(self.peak_rss_kb, rss)
                self.rss_samples.append((round(time.monotonic() - start, 2), rss))
            time.sleep(0.5)

    def rss_kb(self):
        return self._status_field("VmRSS:")

    def hwm_kb(self):
        return self._status_field("VmHWM:")

    def _status_field(self, field):
        try:
            with open(f"/proc/{self.proc.pid}/status") as f:
                for line in f:
                    if line.startswith(field):
                        return int(line.split()[1])
        except OSError:
            return None
        return None

    def _read_loop(self):
        out = self.proc.stdout
        while True:
            headers = {}
            while True:
                line = out.readline()
                if not line:
                    self._eof()
                    return
                line = line.strip()
                if not line:
                    break
                key, _, value = line.decode().partition(":")
                headers[key.strip().lower()] = value.strip()
            length = int(headers.get("content-length", 0))
            body = out.read(length)
            if len(body) < length:
                self._eof()
                return
            message = json.loads(body)
            self._dispatch(message)

    def _eof(self):
        with self.lock:
            self.closed = True
            self.response_cv.notify_all()
        self.notifications.put(None)

    def _dispatch(self, message):
        if "id" in message and "method" in message:
            self._answer_server_request(message)
        elif "id" in message:
            with self.lock:
                self.responses[message["id"]] = (time.monotonic(), message)
                self.response_cv.notify_all()
        else:
            entry = (time.monotonic(), message)
            self.notification_log.append(entry)
            self.notifications.put(entry)

    def _answer_server_request(self, message):
        method = message["method"]
        result = None
        if method == "workspace/configuration":
            result = [None for _ in message["params"].get("items", [])]
        elif method == "workspace/applyEdit":
            result = {"applied": False}
        self._send({"jsonrpc": "2.0", "id": message["id"], "result": result})

    def _send(self, message):
        body = json.dumps(message).encode()
        data = b"Content-Length: %d\r\n\r\n" % len(body) + body
        try:
            self.proc.stdin.write(data)
            self.proc.stdin.flush()
        except (BrokenPipeError, ValueError):
            pass

    def notify(self, method, params):
        self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def request_async(self, method, params):
        with self.lock:
            self.next_id += 1
            request_id = self.next_id
        self._send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        return request_id, time.monotonic()

    def wait_response(self, request_id, timeout):
        deadline = time.monotonic() + timeout
        with self.lock:
            while request_id not in self.responses:
                remaining = deadline - time.monotonic()
                if self.closed:
                    raise LspError("server exited")
                if remaining <= 0:
                    raise LspTimeout()
                self.response_cv.wait(remaining)
            return self.responses.pop(request_id)

    def request(self, method, params, timeout=30.0):
        """Returns (latency seconds, result); raises LspError for error responses."""
        request_id, sent = self.request_async(method, params)
        try:
            received, message = self.wait_response(request_id, timeout)
        except LspTimeout:
            self.notify("$/cancelRequest", {"id": request_id})
            raise
        if "error" in message:
            raise LspError(message["error"].get("message", str(message["error"])))
        return received - sent, message.get("result")

    def next_notification(self, timeout):
        try:
            return self.notifications.get(timeout=timeout)
        except queue.Empty:
            return None

    def shutdown(self, timeout=10.0):
        try:
            if not self.closed:
                self.request("shutdown", None, timeout=timeout)
                self.notify("exit", None)
        except (LspError, LspTimeout):
            pass
        try:
            self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
        self.closed = True
        self.stderr_file.close()
        return self.proc.returncode


def path_to_uri(path):
    from urllib.parse import quote

    return "file://" + quote(os.path.abspath(path))


def uri_to_path(uri):
    from urllib.parse import unquote, urlparse

    parsed = urlparse(uri)
    if parsed.scheme != "file":
        return uri
    return unquote(parsed.path)


def utf16_col(line_text, byte_or_char_col):
    """Converts a Python (code point) column into a UTF-16 column."""
    prefix = line_text[:byte_or_char_col]
    return len(prefix.encode("utf-16-le")) // 2
