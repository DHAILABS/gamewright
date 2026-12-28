"""Observe a windowed game joining a real local server while loading the scene."""
import argparse
import hmac
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import time


def check(game, shattered=False):
    seen = set()
    key = secrets.token_hex(32)
    env = dict(os.environ, GW_KINGDOM_KEY=key, GW_KINGDOM_PLAYER="19")
    host = subprocess.Popen([game, "--serve", "127.0.0.1:0"], env=env,
                            stdout=subprocess.PIPE, text=True)
    try:
        addr, port = host.stdout.readline().strip().split(":")
        server = (addr, int(port))
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as relay:
            relay.bind(("127.0.0.1", 0))
            relay.settimeout(0.05)
            env["GW_KINGDOM_SERVER"] = "127.0.0.1:" + str(relay.getsockname()[1])
            game_proc = subprocess.Popen([game, "--quality", "low", "--smoke-window"],
                                         stdout=subprocess.PIPE, text=True, env=env)
            client = None
            queries, replies = [], []
            start = time.monotonic()
            try:
                while game_proc.poll() is None:
                    if time.monotonic() - start > 90:
                        raise TimeoutError("join timeout")
                    try:
                        data, sender = relay.recvfrom(1500)
                    except TimeoutError:
                        continue
                    if shattered:
                        if len(data) <= 40 or b'"serial":' in data or data[:24] in seen:
                            raise ValueError("invalid or reused private packet")
                        seen.add(data[:24])
                        serial = int.from_bytes(data[16:24], "big")
                    else:
                        body, tag = data[:-32], data[-32:]
                        if not hmac.compare_digest(hmac.digest(key.encode(), body, "sha256"), tag):
                            raise ValueError("unexpected datagram")
                        msg = json.loads(body)
                        if msg["id"] != 19:
                            raise ValueError("unexpected player")
                        serial = msg["serial"]
                    if sender == server:
                        replies.append(serial)
                        relay.sendto(data, client)
                    else:
                        if client is not None and client != sender:
                            raise ValueError("client changed during startup")
                        client = sender
                        queries.append((serial, time.monotonic() - start))
                        relay.sendto(data, server)
                if game_proc.returncode:
                    raise RuntimeError("window failed")
                result = json.load(game_proc.stdout)
            finally:
                if game_proc.poll() is None:
                    game_proc.kill()
                game_proc.wait()
            # Three game frames could call Client.pump at most three times.
            if len(set(replies)) < 5 or result["presented"] != 3 or not queries:
                raise ValueError("missing service during preparation")
            return dict(window=result, requests=len(queries), responses=len(replies),
                        first_ms=round(queries[0][1] * 1000, 1),
                        last_ms=round(queries[-1][1] * 1000, 1))
    finally:
        host.kill()
        host.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("--shattered", action="store_true")
    args = parser.parse_args()
    print(json.dumps(check(args.game.resolve(), args.shattered)))
