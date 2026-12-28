"""The guide's served text never starts inside a source's header comment.

The core's header quotes `<!-- local-only -->`; a pattern that stopped at the first `-->` served the comment's tail
("`, so the hosted service can drop it.\\n-->") at the top of `guide()`, locally and hosted (found by the web session,
6 December, on 2026.12.06.3).
"""

from __future__ import annotations

import pytest

from meshwright._guides import CHAPTERS, body, guide_text


@pytest.mark.parametrize("topic", ["core", *CHAPTERS])
def test_each_body_starts_with_its_heading(topic: str) -> None:
    text = body(topic)
    assert text.startswith("# "), text[:80]
    assert "-->" not in text.split("\n", 1)[0]


@pytest.mark.parametrize("hosted", [False, True])
@pytest.mark.parametrize("topic", [None, "all", *CHAPTERS])
def test_served_guide_starts_cleanly(topic: str | None, hosted: bool) -> None:
    text = guide_text(topic, hosted=hosted).lstrip()
    assert text.startswith(("# ", "<!-- Generated")), text[:80]
    assert "so the hosted service can drop it." not in text.split("\n# ", 1)[0]
