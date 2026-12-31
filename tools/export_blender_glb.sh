#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck source=tools/blender_env.sh
source "$ROOT/tools/blender_env.sh"

if [[ $# -lt 1 ]]; then
    echo "Usage: tools/export_blender_glb.sh path/to/model.blend --collection Body --output assets/models/vehicles/model.glb" >&2
    exit 2
fi
blend_path=$1
shift
if [[ "$blend_path" != /* ]]; then
    blend_path="$ROOT/$blend_path"
fi
racetral_blender \
    "$blend_path" \
    --python-exit-code 1 \
    --python "$ROOT/tools/blender/export_glb.py" \
    -- "$@"
