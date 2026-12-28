"""Old pine with a high, open canopy for the lake shore."""
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    crown = mw.tree("scots_pine", age="veteran", site="open",
                    height=14.5, seed=seed + 73, name="basin_pine")
    return mw.asset("basin_pine", crown, style="realistic", far="auto",
                    far_budget=240, collision="auto")
