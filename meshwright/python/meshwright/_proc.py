"""Slice 23b: run the worker so that a timeout kills the script's whole process group.

The worker starts in its own session, so it leads a new process group holding everything the
script starts. On a timeout (or if the runner is interrupted) the whole group is killed and the
worker reaped.
"""

from __future__ import annotations

import os
import signal
import subprocess
import time
from typing import Sequence


def kill_group(proc: subprocess.Popen[str]) -> None:
    """Kill `proc`'s process group (it leads one) and `proc` itself."""
    if os.name != "posix":
        # Windows: the process and everything it started.
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
        proc.kill()
        return
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass
    try:
        proc.kill()
    except ProcessLookupError:
        pass


def run_in_group(cmd: Sequence[str], timeout: float | None) -> subprocess.CompletedProcess[str]:
    """Like `subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)`, but the child
    leads its own process group, which is killed as a whole on a timeout (or any interruption)."""
    posix = os.name == "posix"
    proc = subprocess.Popen(
        list(cmd),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=dict(os.environ, PYTHONUTF8="1"),
        start_new_session=posix,
    )
    try:
        out, err = proc.communicate(timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        if posix:
            # Slice 34: ask the worker for its stack first (faulthandler), so the timeout can name
            # the call that was running; then kill the group.
            try:
                os.kill(proc.pid, signal.SIGUSR1)
                time.sleep(0.3)
            except (ProcessLookupError, PermissionError):
                pass
        kill_group(proc)
        out, err = proc.communicate()
        exc.output, exc.stderr = out, err
        raise
    except BaseException:
        kill_group(proc)
        proc.wait()
        raise
    return subprocess.CompletedProcess(list(cmd), proc.returncode, out, err)
