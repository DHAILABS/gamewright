"""Low sapling for sheltered places beside the trail."""
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    crown = mw.tree("spruce", zone="lowland", age="sapling", form="plate",
                    site="woodland", height=1.85, seed=seed + 41, name="young_spruce")
    return mw.asset("young_spruce", crown, style="realistic", far="auto",
                    far_budget=96, collision="auto")
