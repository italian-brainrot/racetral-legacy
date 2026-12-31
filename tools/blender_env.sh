#!/usr/bin/env bash
# Shared Blender launcher.  Some distro Blender packages omit NumPy from their
# isolated Python path even when the system Python has it.  Use Blender's own
# NumPy when available, otherwise expose the system site-packages explicitly.

racetral_blender() {
    if ! command -v blender >/dev/null 2>&1; then
        echo "Blender is required to build or export 3D assets" >&2
        return 1
    fi

    if blender -b --factory-startup --python-exit-code 1 --python-expr 'import numpy' >/dev/null 2>&1; then
        blender -b "$@"
        return $?
    fi

    if ! python3 -c 'import numpy' >/dev/null 2>&1; then
        echo "Blender's glTF exporter needs NumPy; install it for Blender or system Python" >&2
        return 1
    fi
    local numpy_root
    numpy_root=$(python3 -c 'import numpy, pathlib; print(pathlib.Path(numpy.__file__).resolve().parent.parent)')
    export PYTHONPATH="${numpy_root}${PYTHONPATH:+:${PYTHONPATH}}"
    blender -b --python-use-system-env "$@"
}
