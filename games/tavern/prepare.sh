#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export PYTHONPATH="$PWD/captures/lowline-env/mw:$PWD/captures/tavern-deps${PYTHONPATH:+:$PYTHONPATH}"
export OPENBLAS_NUM_THREADS=1
python=${PYTHON:-captures/lowline-env/bin/python}
mkdir -p captures/tavern
for stage in cook hall voice; do
    "$python" "games/tavern/$stage.py" captures/tavern
done
