"""Link parsed CEQ records to selectable INSERT instances in a cad2d-ir drawing."""

from collections import Counter, defaultdict
from os import PathLike
from pathlib import Path
from typing import Any
from urllib.parse import quote

from ._geometry import IDENTITY, compose, insert_matrix, outline_bounds, union_bounds


def companion_dxfs(ceq: Path) -> list[Path]:
    """Find same-name DXFs, including upper-case extensions from Windows CADs."""
    return sorted(
        p
        for p in ceq.parent.iterdir()
        if p.stem.casefold() == ceq.stem.casefold()
        and p.suffix.casefold() == ".dxf"
        and p.is_file()
    )


def link_dxf(ceq: dict[str, Any], path: str | PathLike[str] | None) -> dict[str, Any]:
    """Link a CEQ to_dict() result to a DXF. A missing companion retains all CEQ rows."""
    if path is None or not Path(path).exists():
        return link_ir(ceq, None)
    try:
        from cad2d_ir import convert_dxf_file_to_ir
    except ModuleNotFoundError as error:
        if error.name != "cad2d_ir":
            raise
        raise ImportError("DXF import requires the 'ezceq[dxf]' extra") from error
    result = convert_dxf_file_to_ir(Path(path))
    links = link_ir(ceq, result.document)
    links["diagnostics"].extend(d.as_dict() for d in result.diagnostics)
    return links


def part_indices_for_entity(links: dict[str, Any], entity_path: str) -> list[int]:
    """Resolve a picked IR entity path to the nearest CEQ placement's part candidates."""
    path = entity_path
    while path:
        placement = links["placements"].get(path)
        if placement is not None:
            return placement["part_indices"]
        path = path.rpartition("/")[0]
    return []


def _index_drawing(ir, blocks, by_name):
    placements = {}
    incomplete_bounds = set()
    annotations = []
    unmatched_inserts = []
    diagnostics = []
    # Iterators preserve drawing order and visit only instantiated definitions.
    # Paths distinguish children of the same definition under different INSERTs.
    spaces = [("", ir.get("entities", []))]
    for layout in ir.get("layouts", []):
        spaces.append(("@" + quote(layout["name"], safe="") + "/", layout["entities"]))
    for prefix, entities in spaces:
        stack = [(iter(entities), prefix, IDENTITY, frozenset(), ())]
        while stack:
            children, prefix, matrix, ancestors, owners = stack[-1]
            entity = next(children, None)
            if entity is None:
                stack.pop()
                continue
            path = prefix + entity["id"]
            kind = entity["kind"]
            if kind != "INSERT":
                if not owners:
                    if kind in ("TEXT", "MTEXT", "DIMENSION"):
                        annotations.append({"path": path, "kind": kind})
                    continue
                bounds = outline_bounds(entity, matrix)
                if bounds is None:
                    incomplete_bounds.update(owners)
                else:
                    for owner in owners:
                        placement = placements[owner]
                        placement["bounds_xy"] = union_bounds(
                            placement["bounds_xy"], bounds
                        )
                continue

            name = entity["block"]
            key = name.casefold()
            block = blocks.get(key)
            if block is None:
                unmatched_inserts.append(
                    {"path": path, "block": name, "reason": "missing_definition"}
                )
                incomplete_bounds.update(owners)
                continue
            if key in ancestors:
                diagnostics.append(
                    {"code": "CYCLIC_BLOCK", "severity": "warning", "path": path}
                )
                incomplete_bounds.update(owners)
                continue
            transform = compose(matrix, insert_matrix(entity, block))
            indices = by_name.get(key)
            if indices:
                placements[path] = {
                    "block": name,
                    "part_indices": indices,
                    "transform_xy": transform,
                    "bounds_xy": None,
                }
                owners = (*owners, path)
            else:
                unmatched_inserts.append(
                    {"path": path, "block": name, "reason": "no_ceq_part"}
                )
            stack.append(
                (
                    iter(block["entities"]),
                    path + "/",
                    transform,
                    ancestors | {key},
                    owners,
                )
            )

    for path in incomplete_bounds:
        placements[path]["bounds_xy"] = None
    return placements, annotations, unmatched_inserts, diagnostics


def link_ir(ceq: dict[str, Any], ir: dict[str, Any] | None) -> dict[str, Any]:
    """Link parts in input order to instances of full block names in a DXF-derived IR."""
    drawing = ir or {}
    blocks = {}
    for name, block in drawing.get("tables", {}).get("blocks", {}).items():
        key = name.casefold()
        if key in blocks:
            raise ValueError(f"ambiguous DXF BLOCK definition: {name}")
        blocks[key] = block
    by_name = defaultdict(list)
    for index, part in enumerate(ceq["parts"]):
        by_name[part["block"].casefold()].append(index)

    placements, annotations, unmatched_inserts, diagnostics = _index_drawing(
        drawing, blocks, by_name
    )
    by_block = defaultdict(list)
    for path, placement in placements.items():
        by_block[placement["block"].casefold()].append(path)
    parts = []
    for part in ceq["parts"]:
        name = part["block"].casefold()
        instances = by_block[name]
        if ir is None:
            status = "missing_dxf"
        elif name not in blocks:
            status = "missing_definition"
        elif not instances:
            status = "definition_only"
        elif len(by_name[name]) > 1:
            status = "ambiguous_part"
        elif len(instances) > 1:
            status = "multiple_placements"
        else:
            status = "matched"
        parts.append(
            {
                "id": part["id"],
                "block": part["block"],
                "line": part["line"],
                "placement_ids": instances,
                "status": status,
            }
        )
    counts = Counter(row["status"] for row in parts)
    return {
        "status": "missing_dxf" if ir is None else "loaded",
        "part_count": len(parts),
        "matched_parts": counts["matched"] + counts["multiple_placements"],
        "matched_inserts": sum(
            len(p["part_indices"]) == 1 for p in placements.values()
        ),
        "part_status_counts": dict(counts),
        "parts": parts,
        "placements": placements,
        "annotation_count": len(annotations),
        "annotations": annotations,
        "unmatched_inserts": unmatched_inserts,
        "diagnostics": diagnostics,
    }
