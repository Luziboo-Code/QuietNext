#!/usr/bin/env python3
"""Package a QuietNext external extension.

A .qxext file is a ZIP archive with:
  manifest.json          format/abi/id/name/version/description/ui/library map
  bin/<platform library> Rust cdylib implementing Extension ABI v1
  assets/…               optional bundled resources (engine binaries, NNUE …)
  README.txt             optional human-readable notes

Usage:
  python extensions/package_qxext.py --manifest extensions/xiangqi/manifest.json \
      --library bin/quietnext_xiangqi_qext.dll=extensions/xiangqi/target/release/quietnext_xiangqi_qext.dll \
      --asset engine/pikafish.nnue=extensions/xiangqi/engine/pikafish.nnue \
      --out extensions/xiangqi/dist/QuietNext-Xiangqi-1.1.0.qxext
"""
import argparse
import pathlib
import zipfile


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--library", action="append", required=True, help="archive path=local path")
    ap.add_argument("--asset", action="append", default=[], help="archive path=local path")
    ap.add_argument("--out", required=True)
    ap.add_argument("--readme", default="")
    args = ap.parse_args()

    manifest = pathlib.Path(args.manifest)
    out = pathlib.Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        z.write(manifest, "manifest.json")
        for spec in [*args.library, *args.asset]:
            arc, local = spec.split("=", 1)
            local = pathlib.Path(local)
            if not local.is_file():
                raise SystemExit(f"missing input file: {local}")
            z.write(local, arc)
        if args.readme:
            z.write(pathlib.Path(args.readme), "README.txt")
    print(f"packed {out} ({out.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
