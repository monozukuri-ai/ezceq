import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

import ezceq
from ezceq.dxf import link_dxf, link_ir, part_indices_for_entity

SAMPLE = Path(__file__).resolve().parents[2] / "samples/synthetic/mixed-v7.ceq"
EXPECTED = json.loads(SAMPLE.with_suffix(".expected.json").read_text(encoding="utf-8"))


@pytest.fixture
def ceq():
    return ezceq.readfile(SAMPLE, encoding="cp932").to_dict()


def cli(ceq_path, *args):
    return subprocess.run(
        [
            Path(sys.executable).with_name("ezceq"),
            ceq_path,
            "--encoding",
            "cp932",
            *args,
        ],
        capture_output=True,
        check=False,
    )


def test_synthetic_dxf_file_and_cli(ceq, tmp_path):
    cad = pytest.importorskip("cad2d_ir")
    dxf = SAMPLE.with_suffix(".dxf")
    linked = link_dxf(ceq, dxf)
    expected = EXPECTED["dxf"]
    for key in ("matched_parts", "matched_inserts", "annotation_count"):
        assert linked[key] == expected[key]
    assert linked["part_count"] == len(ceq["parts"]) == 4
    assert linked["part_status_counts"] == {"matched": 4}
    drawing = cad.convert_dxf_file_to_ir(dxf).document
    for insert in drawing["entities"]:
        path = insert["id"]
        if insert["kind"] == "TEXT":
            assert linked["annotations"] == [{"path": path, "kind": "TEXT"}]
            assert part_indices_for_entity(linked, path) == []
            continue
        [index] = part_indices_for_entity(linked, path)
        part = ceq["parts"][index]
        assert part["block"] == insert["block"]
        assert linked["parts"][index]["placement_ids"] == [path]
        for child in drawing["tables"]["blocks"][insert["block"]]["entities"]:
            assert part_indices_for_entity(linked, path + "/" + child["id"]) == [index]
        if part["id"] == expected["rotated_part"]:
            assert insert["rotation"] == expected["rotation_degrees"]
            assert (
                linked["placements"][path]["bounds_xy"]
                == expected["rotated_outline_bounds_xy"]
            )
            assert part["system"] == "空調給気"
    path = tmp_path / "設備.ceq"
    shutil.copyfile(SAMPLE, path)
    shutil.copyfile(dxf, path.with_suffix(".DXF"))
    for args in (("--dxf",), ("--dxf", str(dxf))):
        command = cli(path, *args)
        assert command.returncode == 0, command.stderr
        assert json.loads(command.stdout) == {**ceq, "dxf": linked}


def test_optional_missing_companion_and_ambiguous_filename(ceq, tmp_path):
    path = tmp_path / "missing.ceq"
    shutil.copyfile(SAMPLE, path)
    no_dxf = cli(path, "--dxf")
    assert no_dxf.returncode == 0
    report = link_dxf(ceq, path.with_suffix(".DXF"))
    assert json.loads(no_dxf.stdout) == {**ceq, "dxf": report}
    assert report["status"] == "missing_dxf"
    assert report["part_status_counts"] == {"missing_dxf": 4}
    assert not report["placements"]
    # The CEQ exit status and already parsed records survive optional DXF linking.
    path.write_bytes(b"".join(SAMPLE.read_bytes().splitlines(keepends=True)[:-1]))
    partial = cli(path, "--dxf")
    assert partial.returncode == 2
    assert json.loads(partial.stdout)["dxf"]["part_count"] == 3
    path.with_suffix(".dxf").touch()
    second = path.with_name("MISSING.DXF")
    if second.exists():
        return  # A second case-only filename cannot be represented on this filesystem.
    second.touch()
    command = cli(path, "--dxf")
    assert command.returncode == 1 and b"multiple same-name DXFs" in command.stderr


def insert(entity_id, block, xy=(0, 0), **fields):
    return {
        "id": entity_id,
        "kind": "INSERT",
        "block": block,
        "insert": list(xy),
        **fields,
    }


def test_repeated_definitions_nested_placement_and_sheet_selection(ceq):
    pipe, duct, reducer, round_duct = [p["block"] for p in ceq["parts"]]
    line = {"kind": "LINE", "id": "Edge", "p1": [10, 20], "p2": [13, 24]}
    sheet = {"name": "A/B", "entities": [insert("Pick", pipe, [50, 50])]}
    wrong_name = round_duct[:-1] + "1"  # same CEQ short ID, different export suffix
    drawing = {
        "tables": {
            "blocks": {
                pipe: {"base_point": [10, 20], "entities": [line]},
                duct: {"entities": []},
                wrong_name: {"entities": []},
                "wrapper": {
                    "entities": [insert("Inner", pipe.lower(), [2, 4], scale=[-2, 3])]
                },
            }
        },
        "entities": [
            insert("Pick", "wrapper", [100, 200], rotation=90),
            insert("Other", wrong_name),
            insert("Dangling", reducer),
        ],
        "layouts": [sheet],
    }
    linked = link_ir(ceq, drawing)
    assert linked["part_status_counts"] == {
        "multiple_placements": 1,
        "definition_only": 1,
        "missing_definition": 2,
    }
    assert (linked["matched_parts"], linked["matched_inserts"]) == (1, 2)
    model, paper = linked["parts"][0]["placement_ids"]
    assert (model, paper) == ("Pick/Inner", "@A%2FB/Pick")
    assert part_indices_for_entity(linked, model + "/Edge") == [0]
    assert linked["placements"][model]["bounds_xy"] == [[84, 196], [96, 202]]
    assert linked["placements"][paper]["bounds_xy"] == [[50, 50], [53, 54]]
    assert part_indices_for_entity(linked, paper + "/Edge") == [0]
    assert part_indices_for_entity(linked, "Other") == []
    assert {item["path"]: item["reason"] for item in linked["unmatched_inserts"]} == {
        "Pick": "no_ceq_part",
        "Other": "no_ceq_part",
        "Dangling": "missing_definition",
    }


def test_ambiguous_ceq_rows_and_incomplete_ir_bounds(ceq):
    part = dict(ceq["parts"][0], line=154)
    doc = {"parts": [*ceq["parts"], part]}
    name = part["block"]
    block = {
        "entities": [
            {"id": "L", "kind": "LINE", "p1": [0, 0], "p2": [1, 1]},
            {"id": "T", "kind": "TEXT"},
        ]
    }
    drawing = {"tables": {"blocks": {name: block}}, "entities": [insert("I", name)]}
    linked = link_ir(doc, drawing)
    assert linked["matched_parts"] == linked["matched_inserts"] == 0
    assert linked["part_status_counts"]["ambiguous_part"] == 2
    assert part_indices_for_entity(linked, "I/T") == [0, 4]
    assert linked["annotation_count"] == 0
    assert linked["placements"]["I"]["bounds_xy"] is None


def test_transformed_arc_bounds_and_cyclic_reference(ceq):
    name = ceq["parts"][0]["block"]
    block = {
        "entities": [
            {
                "id": "Arc",
                "kind": "ARC",
                "center": [0, 0],
                "radius": 2,
                "start_angle": 0,
                "end_angle": 90,
            }
        ]
    }
    drawing = {
        "tables": {"blocks": {name: block}},
        "entities": [insert("I", name, transform=[-2, 0, 0, 3, 10, 5])],
    }
    linked = link_ir(ceq, drawing)
    lo, hi = linked["placements"]["I"]["bounds_xy"]
    assert lo == pytest.approx([6, 5]) and hi == pytest.approx([10, 11])
    block["entities"].append(insert("Loop", name))
    linked = link_ir(ceq, drawing)
    assert linked["matched_inserts"] == 1
    assert linked["placements"]["I"]["bounds_xy"] is None
    assert linked["diagnostics"] == [
        {"code": "CYCLIC_BLOCK", "severity": "warning", "path": "I/Loop"}
    ]
