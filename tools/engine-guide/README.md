# Gamewright comparison guide

Open [the HTML file](../../docs/gamewright-comparison.html) directly in a
browser. The table, preset catalog, images and typeface work offline.
Recordings use the adjacent `docs/media` directory. Local evidence links open files in the checkout.

Run `python3 -B tools/engine-guide/build.py` from the repository root to
regenerate the file with the Python standard library. Supply `--site PATH`
to also write a static directory with `index.html` and the four recordings.

For another audit, review the following together.

1. Update the [feature ledger](../../docs/godot-parity.csv) and the matching
   descriptions in `features.psv`. Each ledger ID needs one comparison row.
2. Review the document links in `references.py`, the counts and the evidence notes in `build.py`. The builder
   checks row coverage, local evidence paths and the preset count.
3. Adjust the dated descriptions, filter definitions and counts in
   `page.html` and `app.js`. Rebuild and check search, navigation,
   disclosures, media and the saved HTML at wide and narrow widths.

The four stills come from the Gamewright reels. The project mark lives in
`mark.svg`. The guide credits the [Godot logo](https://github.com/godotengine/godot/blob/master/misc/logo/LICENSE.txt),
the [Unity mark](https://simpleicons.org/?q=unity) and [Inter](https://rsms.me/inter/).
The [font license](Inter-license.txt) is also embedded in the HTML.
