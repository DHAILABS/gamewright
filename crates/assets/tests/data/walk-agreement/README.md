# Walk agreement v1

Cells are zero-based [column, row]. Points are world [x, z] in **mm**, east and south positive. The origin is [0, 0]. Use walk.ground for all results, including the chamber. The aligned walk.scene draws the hill and the submerged deck bed. Bind walk-test to step 1500 mm, wade 600 mm and wade pace 450 per thousand. Cell [6, 0] takes pace 450, all other listed feet take 1000. Reject deep.ground with that binding. Its sole change sets cell [7, 0] standable under 601 mm of water.

| From | To | Legal | Reason |
|---|---|---|---|
| [0, 0] | [1, 0] | True | onto deck |
| [1, 0] | [2, 0] | True | dry tread over water |
| [2, 0] | [3, 0] | True | first stair |
| [3, 0] | [4, 0] | True | second stair |
| [4, 0] | [5, 0] | True | third stair |
| [6, 1] | [6, 0] | True | 600 mm wade |
| [6, 0] | [7, 0] | False | 601 mm blocked |
| [2, 1] | [1, 1] | False | blocked dry start |
| [1, 1] | [2, 1] | False | blocked dry end |
| [8, 0] | [9, 0] | True | 1500 up |
| [9, 0] | [8, 0] | True | 1500 down |
| [8, 2] | [9, 2] | True | level |
| [9, 2] | [9, 1] | False | blocked endpoint |
| [0, 2] | [1, 3] | True | only south route within step |
| [3, 2] | [4, 3] | False | neither standing route within step |
| [1, 3] | [0, 2] | True | only west route within step |
| [6, 2] | [7, 3] | True | both sides blocked, direct 1500 |
| [0, 0] | [1, 1] | True | both routes open |
| [8, 4] | [8, 4] | True | chamber |
| [8, 4] | [9, 4] | False | sealed wall |
| [0, 0] | [2, 0] | False | non-neighbours |
| [0, 5] | [1, 5] | False | 1501 up |
| [1, 5] | [0, 5] | False | 1501 down |
| [3, 2] | [2, 3] | False | standing side beyond step, other side blocked |

| Point mm | Cell | Height mm |
|---|---|---|
| [500, 500] | [0, 0] | 0 |
| [1200, 500] | [1, 0] | 350 |
| [2900, 500] | [2, 0] | 350 |
| [3100, 500] | [3, 0] | 600 |
| [4100, 500] | [4, 0] | 850 |
| [5100, 500] | [5, 0] | 1100 |
| [6500, 500] | [6, 0] | -600 |
| [8500, 4500] | [8, 4] | 2500 |
| [1000, 500] | [1, 0] | 350 |
| [500, 1000] | [0, 1] | 100 |
| [1000, 1000] | [1, 1] | 200 |
| [2000, 1500] | [1, 1] | 200 |
| [2500, 1000] | [2, 0] | 350 |
| [2000, 1000] | [1, 1] | 200 |
| [8000, 1000] | [8, 0] | 0 |
| [10000, 500] | [9, 0] | 1500 |
| [500, 6000] | [0, 5] | 0 |
| [7000, 3000] | [7, 3] | 1500 |
| [9000, 5000] | [8, 4] | 2500 |
| [9000, 4000] | [8, 4] | 2500 |
| [3000, 2000] | [3, 2] | 0 |
| [1000, 5500] | [1, 5] | 1501 |
