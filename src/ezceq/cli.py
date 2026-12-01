"""Command-line JSON output for CEQ files."""

import argparse
import json
import sys
from pathlib import Path

from . import CeqError, readfile
from .dxf import companion_dxfs, link_dxf


def main() -> int:
    parser = argparse.ArgumentParser(
        prog="ezceq", description="Read BE-Bridge Ver.7.0 CEQ records."
    )
    parser.add_argument("file", type=Path)
    parser.add_argument("--encoding", choices=("cp932", "utf-8"), required=True)
    parser.add_argument(
        "--dxf",
        nargs="?",
        const=True,
        type=Path,
        metavar="PATH",
        help="link DXF placements (default path: same-name companion)",
    )
    args = parser.parse_args()
    try:
        doc = readfile(args.file, encoding=args.encoding)
        if args.dxf is None:
            output = doc.to_json()
        else:
            path = args.dxf
            if path is True:
                candidates = companion_dxfs(args.file)
                if len(candidates) > 1:
                    raise ValueError(
                        "multiple same-name DXFs found; specify --dxf PATH"
                    )
                path = next(iter(candidates), None)
            result = doc.to_dict()
            result["dxf"] = link_dxf(result, path)
            output = json.dumps(
                result, ensure_ascii=False, allow_nan=False, separators=(",", ":")
            )
    except (CeqError, OSError, ValueError, ImportError) as error:
        print(f"ezceq: {error}", file=sys.stderr)
        return 1
    sys.stdout.buffer.write(output.encode("utf-8") + b"\n")
    return 2 if doc.has_errors else 0
