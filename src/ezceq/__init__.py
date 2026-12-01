"""Read BE-Bridge Ver.7.0 CEQ headers and component records."""

from os import PathLike
from pathlib import Path

from ._core import (
    CeqDocument,
    CeqError,
    InvalidHeaderError,
    UnsupportedVersionError,
    read_ceq,
)

__all__ = [
    "CeqDocument",
    "CeqError",
    "InvalidHeaderError",
    "UnsupportedVersionError",
    "read_ceq",
    "readfile",
]


def readfile(path: str | PathLike[str], *, encoding: str) -> CeqDocument:
    """Read a CEQ file using the same parser as read_ceq(bytes, ...)."""
    return read_ceq(Path(path).read_bytes(), encoding=encoding)
