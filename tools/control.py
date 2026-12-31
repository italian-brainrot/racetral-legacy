#!/usr/bin/env python3
"""Send one command to a running Racetral local control socket.

Usage:
    python3 tools/control.py /tmp/racetral.sock status
    python3 tools/control.py /tmp/racetral.sock throttle 1
    python3 tools/control.py /tmp/racetral.sock screenshot /tmp/view.png
"""

from __future__ import annotations

import socket
import sys


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__.strip(), file=sys.stderr)
        return 2

    socket_path, *command_parts = sys.argv[1:]
    command = " ".join(command_parts)
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            # Large stacks and soft meshes can take longer to acknowledge than
            # a single driving command. The server uses a matching timeout.
            client.settimeout(35.0)
            client.connect(socket_path)
            client.sendall((command + "\n").encode())
            response = client.makefile("rb").readline().decode().strip()
    except (OSError, UnicodeError) as error:
        print(f"control error: {error}", file=sys.stderr)
        return 1

    print(response)
    return 0 if response.startswith("ok") else 1


if __name__ == "__main__":
    raise SystemExit(main())
