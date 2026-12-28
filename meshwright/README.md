# Meshwright

Meshwright builds 3D models from short Python scripts. It is made for AI assistants: the assistant writes a script, Meshwright builds the model, checks it and draws it from several sides, and the assistant fixes what it sees.

A script can make props, buildings, plants, terrain, creatures and people, with moving parts, rigs, animation and materials. The result is a glTF file (`.glb`), or a 3MF, STL or OBJ file for a 3D printer. The core is written in Rust and needs no graphics card. The same script with the same seed always gives the same file.

## Use it

Meshwright is part of [Gamewright](../README.md). `gw install` sets it up. It needs [uv](https://docs.astral.sh/uv/) or Python 3.12 or newer.

```sh
gw model guide                         # the guide, starting with the core
gw model build barrel.py               # writes the model, pictures and a report
gw model build barrel.py --style toon
gw model library search chest          # ready-made models to start from
gw model library add barrel.py         # keep yours
```

A script looks like this. There are more in [examples](examples).

```python
import meshwright as mw

def build(seed=0):
    wood = mw.material("oak", seed=seed)
    top = mw.box(1.2, 0.05, 0.7, material=wood, name="top").place("bottom", at=mw.Point(0, 0.7, 0))
    legs = [
        mw.box(0.07, 0.7, 0.07, material=wood, name=f"leg_{i}").place("bottom", at=mw.Point(x, 0, z))
        for i, (x, z) in enumerate([(-0.5, -0.27), (0.5, -0.27), (-0.5, 0.27), (0.5, 0.27)])
    ]
    return mw.asset("table", top, *legs)
```

`gw mcp` gives your assistant the same tools over MCP. Everything runs on your computer. No account is needed and nothing is sent anywhere.

Your library is in `~/.gamewright/models/library`. A folder called `library` in your project is used instead if there is one. Set `GW_MODELS` to keep it all somewhere else.

## People

`mw.person` makes adults, from 18 up. The body is smooth unless a script asks for `anatomy=True`.

## Folders

- `crates/meshwright-core` is the engine and `crates/meshwright-py` its Python binding.
- `python/meshwright` holds the scripting layer, the guide, the command line and the MCP server.
- `library` is the starter library, `looks` the catalogue of styles, `examples` the example scripts.
- `skills/meshwright` is a skill for assistants that read skills.
- `tools` has checks that open models in Godot, and `tools/godot` materials for it.

## Work on it

```sh
uv sync
uv run meshwright build examples/barrel.py
cargo test --release
uv run pytest
```

The guide in [docs/GUIDE.md](docs/GUIDE.md) is generated from `python/meshwright/guide`.

[Licence](../LICENSE.md) · [Parts made by others](../THIRD-PARTY.md)
