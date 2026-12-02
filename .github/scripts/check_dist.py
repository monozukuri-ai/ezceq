"""Check release archives against the public checkout before publishing them."""

import argparse
import hashlib
import re
import subprocess
import tarfile
import zipfile
from email.parser import BytesParser
from pathlib import Path

import tomllib
from packaging.tags import parse_tag
from packaging.utils import parse_wheel_filename
from packaging.version import Version

ROOT = Path(__file__).resolve().parents[2]
LICENSES = ("LICENSE", "THIRD_PARTY_NOTICES.txt")
PLATFORMS = {
    "linux-x86_64": r"manylinux_2_28_x86_64",
    "linux-aarch64": r"manylinux_2_28_aarch64",
    "macos-x86_64": r"macosx_\d+_\d+_x86_64",
    "macos-arm64": r"macosx_\d+_\d+_arm64",
    "windows-x86_64": r"win_amd64",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_wheel(path, version, tracked):
    name, release, _, tags = parse_wheel_filename(path.name)
    require(name == "ezceq" and release == Version(version), path.name)
    require(all((t.interpreter, t.abi) == ("cp310", "abi3") for t in tags), path.name)
    targets = [
        target
        for target, pattern in PLATFORMS.items()
        if all(re.fullmatch(pattern, t.platform) for t in tags)
    ]
    require(len(targets) == 1, f"unexpected wheel platform: {path.name}")
    info = f"ezceq-{release}.dist-info/"
    with zipfile.ZipFile(path) as wheel:
        metadata = BytesParser().parsebytes(wheel.read(info + "METADATA"))
        require(
            metadata["Name"] == name and Version(metadata["Version"]) == release,
            path.name,
        )
        require(metadata["License-Expression"] == "MIT", path.name)
        wheel_info = BytesParser().parsebytes(wheel.read(info + "WHEEL"))
        declared_tags = set().union(
            *(parse_tag(t) for t in wheel_info.get_all("Tag", []))
        )
        require(declared_tags == tags, f"wheel tags differ from filename: {path.name}")
        package_files = {
            p.removeprefix("src/") for p in tracked if p.startswith("src/ezceq/")
        }
        members = set(wheel.namelist())
        require(package_files <= members, f"missing Python package files: {path.name}")
        require(
            info + "sboms/ezceq-python.cyclonedx.json" in members,
            f"missing SBOM: {path.name}",
        )
        for filename in LICENSES:
            require(
                wheel.read(info + "licenses/" + filename)
                == (ROOT / filename).read_bytes(),
                filename,
            )
        extension = ".pyd" if targets[0] == "windows-x86_64" else ".so"
        native = members - package_files - {p for p in members if p.startswith(info)}
        require(
            len(native) == 1
            and re.fullmatch(
                r"ezceq/_core(?:\.[\w-]+)*" + re.escape(extension), next(iter(native))
            ),
            f"unexpected native extension or extra files in {path.name}: {sorted(native)}",
        )
    return targets[0]


def check_tar(path, prefix, tracked, crate):
    with tarfile.open(path) as archive:
        files = set()
        for item in archive:
            if item.isdir():
                continue
            require(item.isfile() and item.name.startswith(prefix + "/"), item.name)
            rel = item.name[len(prefix) + 1 :]
            require(
                ".internal" not in Path(rel).parts,
                f"private archive member: {item.name}",
            )
            require(rel in tracked, f"unexpected archive member: {item.name}")
            files.add(rel)
        required = {"Cargo.toml", "Cargo.lock", "LICENSE", "README.md"}
        if crate:
            required.add("src/lib.rs")
        else:
            required.update({"pyproject.toml", "src/ezceq/py.typed", *LICENSES})
        require(required <= files, f"{path.name} missing {sorted(required - files)}")
        for filename in ("LICENSE",) if crate else LICENSES:
            require(
                archive.extractfile(prefix + "/" + filename).read()
                == (ROOT / filename).read_bytes(),
                filename,
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"][
        "version"
    ]
    sdist = "ezceq-" + str(Version(version))
    crate = "ezceq-core-" + version
    tracked = set(
        subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT)
        .decode()
        .split("\0")
    )
    core_files = {
        p.removeprefix("crates/ezceq-core/")
        for p in tracked
        if p.startswith("crates/ezceq-core/")
    }
    check_tar(
        args.directory / (crate + ".crate"),
        crate,
        core_files | {".cargo_vcs_info.json", "Cargo.toml.orig", "Cargo.lock"},
        True,
    )
    check_tar(
        args.directory / (sdist + ".tar.gz"), sdist, tracked | {"PKG-INFO"}, False
    )
    wheels = sorted(args.directory.glob("*.whl"))
    targets = [check_wheel(path, version, tracked) for path in wheels]
    require(
        len(targets) == len(PLATFORMS) and set(targets) == set(PLATFORMS),
        f"unexpected wheel set: {targets}",
    )
    expected = {p.name for p in wheels} | {crate + ".crate", sdist + ".tar.gz"}
    require(
        {p.name for p in args.directory.iterdir()} == expected,
        "unexpected release files",
    )
    checksums = "".join(
        f"{hashlib.sha256((args.directory / name).read_bytes()).hexdigest()}  {name}\n"
        for name in sorted(expected)
    )
    (args.directory / "SHA256SUMS").write_text(checksums, encoding="ascii")


if __name__ == "__main__":
    main()
