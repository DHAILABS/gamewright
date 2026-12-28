"""The worker's memory limit, and which kind holds on this kernel (slice 38, item 1).

Slice 35 put the 2 GiB limit on `RLIMIT_DATA` (memory a build writes) with a wide address-space
backstop, so thread stacks and allocator arenas that are only reserved no longer count. The hosted
service runs the worker under gVisor, which does not enforce `RLIMIT_DATA`: a script filling 3 GiB
grew until the container's 2 GiB cap killed it, and the user lost the worker's own out-of-memory
error. So after setting `RLIMIT_DATA` the worker probes whether it holds: a private writable
anonymous mapping larger than the limit, never touched, must be refused. Where it is not, the worker
falls back to `RLIMIT_AS` at the same 2 GiB (as before slice 35), which gVisor does enforce, and caps
glibc's malloc arenas so reserved address space stays small.

`MESHWRIGHT_MEMORY_PROBE=holds|fails` forces the probe's answer (for tests; gVisor is not on every
machine).
"""

from __future__ import annotations

import mmap
import os
import resource
from typing import Any, Callable

PROBE_ENV = "MESHWRIGHT_MEMORY_PROBE"
# How far past the limit the probe's mapping reaches.
_PROBE_MARGIN = 256 * 1024 * 1024
# glibc's mallopt parameter M_ARENA_MAX, and the arenas allowed under the address-space limit.
_M_ARENA_MAX = -8
_ARENAS_UNDER_AS = 2


def data_limit_holds(limit: int) -> bool:
    """True when the kernel refuses a private writable mapping larger than `limit` (so
    `RLIMIT_DATA`, already set to `limit`, is enforced). The mapping is never touched."""
    forced = os.environ.get(PROBE_ENV, "").strip().lower()
    if forced in ("holds", "data"):
        return True
    if forced in ("fails", "address_space", "as"):
        return False
    flags = getattr(mmap, "MAP_PRIVATE", 0) | getattr(mmap, "MAP_ANONYMOUS", 0x20)
    prot = getattr(mmap, "PROT_READ", 1) | getattr(mmap, "PROT_WRITE", 2)
    try:
        m = mmap.mmap(-1, limit + _PROBE_MARGIN, flags=flags, prot=prot)
    except OSError:
        # ENOMEM is the limit at work; another refusal says nothing about it, so trust the limit.
        return True
    except (OverflowError, ValueError):
        return True
    m.close()
    return False


def _cap_malloc_arenas() -> None:
    try:
        import ctypes

        libc = ctypes.CDLL(None)
        libc.mallopt(_M_ARENA_MAX, _ARENAS_UNDER_AS)
    except (OSError, AttributeError, TypeError):
        pass


def apply_memory_limit(
    limit: int,
    backstop: int,
    lower_limit: Callable[[int, int], None],
) -> dict[str, Any]:
    """Set the limit and answer `{"kind": "data" | "address_space", "bytes": limit}`."""
    lower_limit(resource.RLIMIT_DATA, limit)
    if data_limit_holds(limit):
        lower_limit(resource.RLIMIT_AS, backstop)
        return {"kind": "data", "bytes": limit}
    _cap_malloc_arenas()
    lower_limit(resource.RLIMIT_AS, limit)
    return {"kind": "address_space", "bytes": limit}
