# meshwright style: flat colours

Plain flat colours, low-poly. Read this beside the purpose's reference. In it: looks/shape; the style's checks.

---

# Looks: House Looks, the Catalogue, and Dials

**Use this when** a request names a look ("storybook", "gritty", "cute toon"), a critique names a
look property ("too saturated", "lines too thick"), or you want a look between or beyond the styles.
**If you were given a house look, use it and choose no look yourself:** `look="house"` or
`look=mw.look.load("looks/house.json")`.

Otherwise call `looks("warm storybook")`, read the labels and pictures, and pick the nearest:
`mw.asset(..., look="storybook")`. Built in: `flat`, `toon`, `painted`, `realistic`, `storybook`, `gritty`,
`clean_toy`, `ink_wash`, `poster`, `pastel_toon`, `weathered_realistic`, `moody_painted`.
In a script `look=` wins over `style=`; a build's `style=` or `look=` wins over both.

**Make it look older:** in `realistic` and `painted`, material `wear=`, `grime=` and coatings
(`realistic`); in `flat` and `toon`, which show no material wear, a look's `age` dial
(`look=mw.look("toon", age=0.8)`); in `neutral`, geometry (`chip`, dents; `export`).

Turn a look only if needed, with a broad dial (0..1; `mw.look(...)` returns a `Look`, `mw.look.mix("toon", "painted", 0.4)`
goes 40% of the way): `realism` (cel bands and ink at 0, full surface detail at 1), `age` (new to
ancient: wear, grime, dust, moss, fading), `stylise` (warm light, edge highlights, brushwork). Leaving
dials alone is always right. A fine dial (`guide(topic="looks/fine")`) set after a broad one overrides that dial alone.

*This pack takes the sections `shape` of this chapter; the rest (`lab`, `sliders`, `fine`, `house`): `guide(topic="looks/<section>")` or `guide(topic="looks")`.*

## Shape dials

Five dials change the model, not its paint; 0 (the default) leaves the script as written:

```python
look=mw.look("flat", softness=0.9, chunkiness=0.8, faceting=0.15)  # a toy
look=mw.look("painted", wobble=0.7, age=0.65)                       # an heirloom
```

- `wobble`: nothing straight; posts lean, edges bow, boards stack unevenly. Touching parts still
  touch, hinges and sockets move with their parts, nothing leaves the ground. Hand-made, wonky.
- `chunkiness`: thin parts (straps, rods, legs, rims) thicken; what rests on them moves out
  with them. Toy, sturdy.
- `softness`: real rounded bevels on hard edges. Toy, soft.
- `faceting`: fewer sides on round parts, flat shading. Low-poly.
- `detail_scale`: fewer, bigger repeated pieces (boards, rivets) over the same span.

They keep the budget and the checks: a part a dial would pull off what it touched stays as
made, listed in `report["shape"]["kept_parts"]`; `report["shape"]` says what each dial did.
Assets with a walk clip take no wobble. `mw.look.shape_dials()` lists them; `--render "dial:
wobble"` shows five steps. Broad dials leave them alone.

---

# Style Checks

- `off_palette`: Use a palette colour name (or add the colour to the palette). (`shapes/palettes`)
- `faceted_curve`: Raise `detail` or `sides` on that curved part. (`curves`)
