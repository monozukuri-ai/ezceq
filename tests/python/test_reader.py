import json
import subprocess
import sys
from pathlib import Path

import pytest

import ezceq

SAMPLE = Path(__file__).resolve().parents[2] / "samples/synthetic/mixed-v7.ceq"
EXPECTED = json.loads(SAMPLE.with_suffix(".expected.json").read_text(encoding="utf-8"))


def cli(path):
    # Exercise the installed entry point belonging to the running interpreter.
    return subprocess.run(
        [Path(sys.executable).with_name("ezceq"), path, "--encoding", "cp932"],
        capture_output=True,
        check=False,
    )


def test_same_document_from_bytes_path_and_cli(tmp_path):
    raw = SAMPLE.read_bytes()
    path = tmp_path / "部材表.ceq"
    path.write_bytes(raw)
    doc = ezceq.read_ceq(raw, encoding="cp932")
    result = doc.to_dict()
    assert (
        result
        == json.loads(doc.to_json())
        == ezceq.readfile(path, encoding="cp932").to_dict()
    )
    command = cli(path)
    assert command.returncode == 0 and command.stderr == b""
    assert json.loads(command.stdout.decode("utf-8")) == result
    assert result["header"] == EXPECTED["header"]
    assert result["actual_counts"] == {"D": 2, "P": 2}
    assert result["line_count"] == 153
    assert not doc.has_errors and not result["diagnostics"]
    assert len(result["parts"]) == len(EXPECTED["parts"])
    for part, expected in zip(result["parts"], EXPECTED["parts"]):
        assert all(part[key] == expected[key] for key in ("line", "id", "block"))
        span = part["byte_range"]
        assert doc.raw_record(part["line"]) == raw[span["start"] : span["end"]]
    with pytest.raises(KeyError):
        doc.raw_record(3)


def test_partial_file_keeps_diagnostic_json(tmp_path):
    lines = SAMPLE.read_bytes().splitlines(keepends=True)
    data = b"".join(lines[:-1])
    path = tmp_path / "partial.ceq"
    path.write_bytes(data)
    doc = ezceq.readfile(path, encoding="cp932")
    command = cli(path)
    assert command.returncode == 2
    result = json.loads(command.stdout)
    assert doc.has_errors and result == doc.to_dict()
    assert result["actual_counts"] == {"D": 1, "P": 2}
    assert result["unparsed_range"] == {
        "start": len(b"".join(lines[:115])),
        "end": len(data),
    }
    assert [(d["code"], d["line"]) for d in result["diagnostics"]] == [
        ("INCOMPLETE_RECORD", 116),
        ("COUNT_MISMATCH", 1),
    ]


def test_unknown_type_keeps_raw_bytes_and_warns(tmp_path):
    lines = SAMPLE.read_bytes().splitlines(keepends=True)
    lines[0] = lines[0].replace(b"D2P2", b"D2P1X1")
    lines[1] = b"X" + lines[1][1:]
    lines[3] = b"\x81\r\n"
    lines[105] = lines[105].replace(b"P00001", b"X00001")
    path = tmp_path / "unknown.ceq"
    path.write_bytes(b"".join(lines))
    doc = ezceq.readfile(path, encoding="cp932")
    command = cli(path)
    assert not doc.has_errors and command.returncode == 0
    result = doc.to_dict()
    assert json.loads(command.stdout) == result
    assert result["actual_counts"] == {"D": 2, "P": 1, "X": 1}
    assert result["parts"][0]["status"] == "unsupported_type"
    assert [d["code"] for d in result["diagnostics"]] == [
        "UNSUPPORTED_TYPE",
        "UNSUPPORTED_TARGET",
    ]
    assert (
        result["diagnostics"][1]["reference"]["unsupported_reason"]
        == "unsupported_type"
    )
    assert result["connections"] == []
    assert doc.raw_record(2) == b"".join(lines[1:39])


@pytest.mark.parametrize(
    ("data", "exception"),
    [
        (b"unrecognized", ezceq.InvalidHeaderError),
        (b"3,50,6.1,001,,,CAD\r\n", ezceq.UnsupportedVersionError),
    ],
)
def test_fatal_errors(tmp_path, data, exception):
    with pytest.raises(exception) as caught:
        ezceq.read_ceq(data, encoding="cp932")
    assert isinstance(caught.value, ezceq.CeqError)
    path = tmp_path / "invalid.ceq"
    path.write_bytes(data)
    result = cli(path)
    assert result.returncode == 1 and result.stdout == b""
    assert str(caught.value) in result.stderr.decode()


def test_missing_file(tmp_path):
    missing = tmp_path / "missing.ceq"
    with pytest.raises(FileNotFoundError):
        ezceq.readfile(missing, encoding="cp932")
    result = cli(missing)
    assert result.returncode == 1 and result.stdout == b"" and result.stderr


def test_explicit_encoding_and_decode_offsets():
    prefix = b"0,25,7.0,001,,"
    for encoding, name in [("cp932", "①髙﨑ｶﾅ"), ("utf-8", "送水管🍀")]:
        data = prefix + name.encode(encoding) + b",CAD\r\n"
        assert (
            ezceq.read_ceq(data, encoding=encoding).to_dict()["header"]["comment"]
            == name
        )
    private_bytes = b"\x80\xa0\xfd\xfe\xff"
    win = ezceq.read_ceq(prefix + private_bytes + b",", encoding="cp932")
    assert win.to_dict()["header"]["comment"] == private_bytes.decode("cp932")
    for encoding, invalid in [("cp932", b"\x81"), ("utf-8", b"\xff")]:
        with pytest.raises(ezceq.InvalidHeaderError, match=f"byte {len(prefix) + 1}:"):
            ezceq.read_ceq(prefix + b"A" + invalid + b",CAD", encoding=encoding)
    with pytest.raises(TypeError):
        ezceq.read_ceq(prefix + b",")
    with pytest.raises(ValueError, match="encoding"):
        ezceq.read_ceq(prefix + b",", encoding="unknown")


@pytest.mark.parametrize("name", ["mixed-v7", "fittings-v7"])
def test_part_table_matches_independent_examples(name):
    path = SAMPLE.with_name(f"{name}.ceq")
    expected = json.loads(
        path.with_suffix(".expected.json").read_text(encoding="utf-8")
    )
    doc = ezceq.readfile(path, encoding="cp932")
    table = doc.to_dict()
    command = cli(path)
    assert command.returncode == 0 and table["diagnostics"] == []
    assert json.loads(command.stdout) == json.loads(doc.to_json()) == table
    assert ezceq.read_ceq(path.read_bytes(), encoding="cp932").to_dict() == table
    assert table["unsupported_counts"] == {}
    assert table["port_slot_counts"] == expected["port_slot_counts"]
    assert table["connections"] == expected["connections"]
    assert len(table["parts"]) == len(expected["parts"])
    for part, want in zip(table["parts"], expected["parts"]):
        assert part["topology_status"] == "standard"
        assert len(part["ports"]) == 4
        active = [s for s in part["ports"] if s["state"] != "unused"]
        assert active == want["ports"]
        assert {k: part[k] for k in want if k != "ports"} == {
            k: v for k, v in want.items() if k != "ports"
        }
        for slot in part["ports"][len(active) :]:
            assert slot == {"n": slot["n"], "state": "unused"}
    if name == "mixed-v7":
        assert table["parts"][0]["slope"] == 0.01


def test_body_decoding_and_bad_port_survive_through_cli(tmp_path):
    lines = SAMPLE.read_bytes().splitlines(keepends=True)
    lines[3] = b"bad\x81\r\n"
    lines[29] = b"1e3,0,2000,P00009\r\n"
    path = tmp_path / "bad-port.ceq"
    path.write_bytes(b"".join(lines))
    doc = ezceq.readfile(path, encoding="cp932")
    cmd = cli(path)
    assert cmd.returncode == 2
    result = doc.to_dict()
    assert result == json.loads(cmd.stdout)
    assert result["actual_counts"] == {"P": 2, "D": 2}
    first = result["parts"][0]
    assert first["system"] is None and first["topology_status"] == "partial"
    assert first["ports"][0] == {"n": 1, "state": "invalid"}
    assert doc.raw_record(2) == b"".join(lines[1:39])
    assert [(d["code"], d["line"]) for d in result["diagnostics"]] == [
        ("INVALID_TEXT", 4),
        ("INVALID_FIELD", 30),
    ]
    assert result["connections"] == EXPECTED["connections"]
    utf8 = SAMPLE.read_bytes().decode("cp932").encode("utf-8")
    converted = ezceq.read_ceq(utf8, encoding="utf-8").to_dict()
    assert converted["diagnostics"] == []
    assert [p["system"] for p in converted["parts"]] == [
        "冷水送り",
        "空調給気",
        "冷水送り",
        "排気",
    ]


@pytest.mark.parametrize(
    ("line", "value", "code", "exit_status"),
    [
        (106, b"1000,0,2010,0", "ONE_WAY_REFERENCE", 0),
        (106, b"1000,0,2010.25,P00001", "COORDINATE_MISMATCH", 0),
        (107, b"1000,0,2010,P00001", "AMBIGUOUS_PORTS", 0),
        (31, b"1000,0,2010,P99999", "MISSING_TARGET", 2),
    ],
)
def test_unresolved_connection_keeps_reference_and_source_location(
    tmp_path, line, value, code, exit_status
):
    lines = SAMPLE.read_bytes().splitlines(keepends=True)
    lines[line - 1] = value + b"\r\n"
    raw = b"".join(lines)
    path = tmp_path / "reference.ceq"
    path.write_bytes(raw)
    doc = ezceq.read_ceq(raw, encoding="cp932")
    table = doc.to_dict()
    command = cli(path)
    assert command.returncode == exit_status
    assert table == json.loads(command.stdout) == json.loads(doc.to_json())
    assert not table["connections"]
    port = table["parts"][0]["ports"][1]
    diagnostic = next(d for d in table["diagnostics"] if d["line"] == 31)
    assert (diagnostic["code"], diagnostic["item"]) == (code, 30)
    span = diagnostic["byte_range"]
    assert raw[span["start"] : span["end"]] == lines[30]
    ref = diagnostic["reference"]
    assert ref["source"] == ["P00001", 2] and ref["target"] == port["target"]
    assert ref["target_line"] == (None if code == "MISSING_TARGET" else 78)
    if code == "COORDINATE_MISMATCH":
        assert ref["reverse_candidates"] == [
            {"port": 1, "line": 106, "same_xyz": False, "delta_xyz": [0, 0, 0.25]}
        ]
    if code == "AMBIGUOUS_PORTS":
        assert [p["line"] for p in ref["reverse_candidates"]] == [106, 107]
