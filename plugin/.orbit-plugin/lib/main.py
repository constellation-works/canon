"""Entry point for bin/canon-orbit: put lib/ on the path, then hand over to the package.

Run with `python3 -B -I`, which leaves the script's own directory off sys.path, so the path is
set here, explicitly.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from canon_orbit.cli import main  # noqa: E402

if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
