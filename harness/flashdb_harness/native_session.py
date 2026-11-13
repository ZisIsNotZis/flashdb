"""Blocking JSONL client for the local native session, with owned-process abort.

Calls do not retry: a failed/unknown write outcome must be inspected by the caller.
The common benchmark pacer supplies deadlines independently of this transport.
"""
from __future__ import annotations

import json
import pathlib
import subprocess

MAX_INPUT = 4 * 1024 * 1024 + 65_536
MAX_OUTPUT = 20 * 1024 * 1024


class NativeSessionError(RuntimeError):
    def __init__(self, response):
        self.response = response
        super().__init__(str(response))


class NativeSession:
    def __init__(self, executable, instance, stderr_path, *options):
        self.stderr_path = pathlib.Path(stderr_path)
        self.stderr = self.stderr_path.open("wb")
        try:
            self.process = subprocess.Popen(
                [str(executable), str(instance), *options], stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=self.stderr,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except BaseException:
            self.stderr.close()
            raise

    def call(self, command):
        data = json.dumps(command, ensure_ascii=False, separators=(",", ":")).encode("utf-8") + b"\n"
        if len(data) > MAX_INPUT:
            raise ValueError("native session frame exceeds limit")
        self.process.stdin.write(data)
        self.process.stdin.flush()
        response = self.process.stdout.readline(MAX_OUTPUT + 1)
        if len(response) > MAX_OUTPUT or not response.endswith(b"\n"):
            raise NativeSessionError({"message": "missing or oversized native response",
                                      "requires_reopen": True, "outcome": "unknown"})
        response = json.loads(response)
        if not response.get("ok"):
            raise NativeSessionError(response)
        return response["result"]

    def abort(self):
        if self.process.poll() is None:
            self.process.kill()

    def close(self):
        try:
            self.process.stdin.close()
            try:
                status = self.process.wait(timeout=30)
            except subprocess.TimeoutExpired:
                self.abort()
                self.process.wait(timeout=30)
                raise
            if status:
                raise NativeSessionError({"message": "native session exited with error",
                                          "exit_code": status, "requires_reopen": True})
        finally:
            self.process.stdout.close()
            self.stderr.close()

    def __enter__(self):
        return self

    def __exit__(self, kind, value, trace):
        if kind is None:
            self.close()
        else:
            self.abort()
            try:
                self.process.wait(timeout=30)
            finally:
                self.process.stdin.close()
                self.process.stdout.close()
                self.stderr.close()
