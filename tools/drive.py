#!/usr/bin/env python3
"""Line-oriented client for world_viewer::drive. See docs/DRIVE.md."""
import argparse
import json
import os
import socket
import subprocess
import sys
from contextlib import contextmanager


class Client:
    def __init__(self, reader, writer):
        self.reader = reader
        self.writer = writer
        self.sequence = 0

    def send(self, request):
        self.sequence += 1
        message = {"v": 1, "id": self.sequence, **request}
        data = json.dumps(message, ensure_ascii=False, allow_nan=False).encode()
        if len(data) > 65536:
            raise ValueError("request exceeds 65536 bytes")
        self.writer.write(data + b"\n")
        self.writer.flush()
        return message["id"]

    def receive(self):
        line = self.reader.readline(1048578)
        if not line:
            raise EOFError("game disconnected")
        if not line.endswith(b"\n") or len(line) > 1048577:
            raise ValueError("bad reply length")
        reply = json.loads(line)
        if reply.get("v") != 1 or "id" not in reply:
            raise ValueError("expected a v1 reply")
        return reply

    def call(self, cmd, **fields):
        expected = self.send({"cmd": cmd, **fields})
        reply = self.receive()
        if reply["id"] != expected:
            raise ValueError("unexpected id, use send and receive for concurrent requests")
        return reply


@contextmanager
def connect(path):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stream:
        stream.connect(path)
        with stream.makefile("rb") as reader, stream.makefile("wb") as writer:
            yield Client(reader, writer)


@contextmanager
def launch(command):
    with subprocess.Popen(command, env=dict(os.environ, GW_DRIVE="stdio"),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as game:
        try:
            yield Client(game.stdout, game.stdin)
        finally:
            game.stdin.close()
            try:
                game.wait(timeout=1)
            except subprocess.TimeoutExpired:
                game.terminate()
                try:
                    game.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    game.kill()


def main():
    parser = argparse.ArgumentParser(description="Send one JSON request per stdin line")
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--socket", metavar="PATH")
    target.add_argument("--game", nargs=argparse.REMAINDER, help="run a private stdio child until EOF")
    args = parser.parse_args()
    if not args.socket and not args.game:
        parser.error("expected a socket path or game command")
    failed = False
    with (connect(args.socket) if args.socket else launch(args.game)) as client:
        for line in sys.stdin:
            if line.strip():
                reply = client.call(**json.loads(line))
                print(json.dumps(reply, ensure_ascii=False), flush=True)
                failed |= not reply["ok"]
    return int(failed)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (EOFError, OSError, ValueError, TypeError) as error:
        sys.exit(f"drive: {error}")
