"""Narrow windswept spruce for the upper edge of the forest."""
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    crown = mw.tree("spruce", zone="mountain", form="brush", age="mature",
                    site="edge", height=13.8, seed=seed + 17, name="ridge_spruce")
    return mw.asset("ridge_spruce", crown, style="realistic", far="auto",
                    far_budget=260, collision="auto")
