# The Second Moon

[Watch the film and explore the portrait](https://gamewright.app/second-moon/) · [Download the compact reel](media/second-moon-small.mp4) · [Compare the two faces](media/second-moon-face.jpg) · [Production API](PRODUCTION.md)

![Torvald leaning into his spell at the tower window](media/second-moon.jpg)

Torvald follows a diagram from an open grimoire. A ring of light lifts from his worktable. He unrolls a brass-mounted manuscript and reads the last instruction, releasing a mechanical moth.

## Where the face comes from

![Meshwright geometry at left and the dressed character at right](media/second-moon-face.jpg)

The [character cook](../games/tower/tower.py) uses `mw.person` with an age of 90, target stature of 3.02 m, weight −0.48 and hunch 1.42. Regional controls lengthen the torso, neck, arms and fingers, narrow the limbs, reduce head size and change the nose, ears and cheekbones. In the working pose, the upper chest rises more than 24 cm above the base of his head. A five-link spine bends around the ribs. Leg and arm solves preserve link lengths, while the upper body extends as the spell rises.

The left image uses the source GLB with its original eye parts in the Gamewright lighting rig. The right image uses the same body mesh plus a custom eye assembly, moving lids, additional creases, brows, spectacles, strands of hair, beard, cap and clothes. The cook also shades facial hollows and changes vertex colours. The [comparison script](../games/tower/compare.py) checks exact equality of the 34,909 base positions, vertex normals and 58,624 body triangles before rendering the pair. These counts cover the body, including the head. The finished face is stylized.

## Reproduce the film

The [tower](../games/tower/) reuses the Meshwright GLB reader from Lowline and the mesh builders from Vesper Optics. The command below assumes the installed Meshwright wheel from [the earlier cook](LOWLINE.md), a Python environment with NumPy, SciPy and Pillow, URW Bookman Light Italic and Noto Sans Runic fonts, an ffmpeg build with libx264 and AAC, and a Vulkan adapter. Run from the repository root.

```sh
export PYTHONPATH="$PWD/captures/lowline-env/mw"
python=captures/lowline-env/bin/python
"$python" games/tower/tower.py captures/tower
bash games/tower/capture.sh
"$python" games/tower/check.py captures/tower
"$python" games/tower/compare.py captures/tower
```

The cook writes the source GLB, indexed meshes, surface recipe, script, camera rails and pose and sound assets under `captures/tower`. The native [player](../tools/world-viewer/examples/tower.rs) produces a 1920×1080 film and a 1280×720 copy. For stills alone, run

```sh
tools/world-viewer/target/debug/examples/tower --shots 1.3,5.2,8.8,11.4,17.7,21.4,23.4,26.2
```

The 535,912-triangle scene uses a 56-joint source rig. The remaining palette slots animate scroll spindles, 29 strips of vellum, orbital rings and the moth. [Motion checks](../games/tower/check.py) cover 841 pose samples including the end pose, the 49.6 cm open spindle spacing, index effector alignment, the shoulder arch and stereo output. Finger positions and the page curl are authored. Neither contact friction nor a cloth solver drives the scroll.

The [sound cook](../games/tower/music.py) generates bowed harmonics, ticking, flame noise, glass strikes, quill scratches, paper and flapping wings. Timeline cues play the effects at a point above the desk. The audio mixer uses a stone chamber with a wooden floor and an absorptive ceiling.
