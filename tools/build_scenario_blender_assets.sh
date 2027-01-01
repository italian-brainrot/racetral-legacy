#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck source=tools/blender_env.sh
source "$ROOT/tools/blender_env.sh"
for script in \
    build_scenario_sedan.py \
    build_scenario_dragster.py \
    build_scenario_tank.py; do
    racetral_blender \
        --factory-startup \
        --python-exit-code 1 \
        --python "$ROOT/tools/blender/$script"
done
