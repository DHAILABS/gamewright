# Frozen copies of the web session's scripts

Engine tests must not read `web/`: the web session changes its scripts as it works, and on 6 December its
skeleton warrior (feet planted in db9505f) made a slice 9c test fail on main. These are the versions the tests
were written against, with the pictures they use:

- `skeleton_warrior.py`: `web/frontend/scripts/assets/skeleton_warrior.py` at db9505f^ (feet still dip below the
  ground in the lunges, which `test_slice9c_rig_and_checks.py` expects to be reported).
- `stone_ruin.py`: `web/frontend/scripts/assets/stone_ruin.py` at e979f72 (the arch resting on the wall), used by
  `test_slice9b_web.py`.
- `rusty_drum.py`: `web/frontend/scripts/assets/rusty_drum.py` at 4d5648f (the hosted test of deformers and
  scatter on v2026.12.06.7, whose stems were reported hidden), used by `test_slice23b_findings.py`.
- `stream_ford.py`: `web/frontend/scripts/assets/stream_ford.py` at 71cd71d (the hosted test of terrain on
  v2026.12.06.8, which raises its tile by hand), used by `test_slice23b_terrain.py`.
- `horned_owl.py` and `knights_helmet.py`: `web/frontend/scripts/assets/` at 893279b (the hosted tests of fur,
  hair and feather cards on slice 24; the helmet still carries its work-arounds, `mw.allow("hidden_parts", ...)`
  and `groom(along=)`, which `test_slice24b_findings.py` removes by string swaps).
- `trophy_stand.py`: `web/frontend/scripts/assets/trophy_stand.py` at 1658272 (the tin box pushed against the
  plinth so the zoo of separate things passed), `espresso_machine.py` at cdf3800 (polished steel with a cloudy
  layer instead of chrome) and `alchemists_still.py` at 86e9830 (frosted glass tinted amber to show the syrup):
  the carousel findings of slice 32b, used by `test_slice32b_findings.py`, which also builds them without their
  work-arounds.
- `mountain_stream.py`, `fruit_cart.py` and `mushroom_house.py`: `web/frontend/scripts/assets/` at 86e9830 (the
  web session's carousel assets on v2026.12.06.10, with their work-arounds: the stream's two paths stopping at
  the banks, its cliff cut square at the tile's edge with `taper=False` and its tile raised by hand; the cart's
  fruit heaped with negative spacing), used by `test_slice23c_scatter.py` and `test_slice23c_terrain.py`.
- `chrome_kitchen.py` and `castle_gate.py`: `web/video/assets/` at 10cf8dd and f51f84c (the film's set pieces on
  v2026.12.06.11, film findings 1, with their work-arounds: the kitchen allows `hidden_parts` and `glow_unlit`, the
  castle allows `sunk_too_deep` for its moat), used by `test_slice35_large_sets.py`, which also builds them without
  the work-arounds.
- `watermill.py`: `web/frontend/scripts/assets/watermill.py` at 86e9830 (the web session's carousel asset on
  v2026.12.06.10, findings 3, with its work-arounds: turned lathe sacks for `mw.stuffed`, which slumped to half
  their height). Slice 34 tests (`test_slice34_frozen.py`) build it, and build it, the knight's helmet, the fruit
  cart and the alchemist's still without their work-arounds (`slice34_variants.py`).
- `textures/`: `web/frontend/scripts/assets/textures/` as of 6 December.

Never update these to follow the web session; add a new frozen copy for a new test instead.
