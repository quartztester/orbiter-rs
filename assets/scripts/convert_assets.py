#!/usr/bin/env python3
"""Verify fetched textures decode + have expected equirectangular dims.

Stdlib-only verification: baseline-JPEG SOF marker parse for width/height,
PNG IHDR read. Conversion to PNG uses Pillow if importable; otherwise each
entry is recorded needs_pillow and originals are kept untouched.
Updates manifest.json in place under each entry's "convert" key.
"""
import json
import struct
import sys
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUTDIR = HERE.parent / "textures" / "planetary"
MANIFEST = OUTDIR / "manifest.json"
PNGDIR = OUTDIR / "png"

# expected equirectangular 2:1 (saturn ring strip is the exception)
EXPECT_2TO1 = True


def jpeg_dims(data: bytes):
    """Parse baseline/progressive JPEG SOFn for (w, h). Stdlib only."""
    if data[:3] != b"\xff\xd8\xff":
        return None
    i = 2
    n = len(data)
    while i < n - 9:
        if data[i] != 0xFF:
            i += 1
            continue
        marker = data[i + 1]
        if marker in (0xD8, 0x01) or 0xD0 <= marker <= 0xD7:
            i += 2
            continue
        if marker == 0xFF:
            i += 1
            continue
        seglen = struct.unpack(">H", data[i + 2:i + 4])[0]
        if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC):
            h, w = struct.unpack(">HH", data[i + 5:i + 9])
            return (w, h)
        if marker == 0xDA:  # SOS: compressed data follows, stop
            return None
        i += 2 + seglen
    return None


def png_dims(data: bytes):
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    w, h = struct.unpack(">II", data[16:24])
    return (w, h)


def main() -> int:
    man = json.loads(MANIFEST.read_text())
    try:
        from PIL import Image  # noqa: F401
        have_pil = True
    except ImportError:
        have_pil = False
    if have_pil:
        PNGDIR.mkdir(exist_ok=True)

    for fname, rec in man["entries"].items():
        if rec.get("status") != "ok":
            rec["convert"] = {"verified": False, "note": "not fetched (see status/error)"}
            continue
        path = OUTDIR / fname
        data = path.read_bytes()
        dims = png_dims(data) if fname.endswith(".png") else jpeg_dims(data)
        conv = {"verified": dims is not None}
        if dims is None:
            conv["note"] = "header parse failed — file does not decode as jpeg/png"
        else:
            w, h = dims
            conv.update(width=w, height=h, ratio=round(w / h, 3),
                        equirect_2to1=(h > 0 and abs(w / h - 2.0) < 0.01))
            if have_pil and not fname.endswith(".png"):
                from PIL import Image
                out = PNGDIR / (fname.rsplit(".", 1)[0] + ".png")
                Image.open(path).convert("RGB").save(out, "PNG")
                conv["png"] = str(out.relative_to(OUTDIR.parent.parent))
            elif have_pil:
                conv["png"] = "already png"
            else:
                conv["needs_pillow"] = True
        rec["convert"] = conv
        tag = f"{dims[0]}x{dims[1]}" if dims else "PARSE-FAIL"
        print(f"{fname:26} {tag:12} {conv.get('png') or ('needs_pillow' if have_pil is False and dims else conv.get('note',''))}")

    man["updated_at"] = datetime.now(timezone.utc).isoformat(timespec="seconds")
    MANIFEST.write_text(json.dumps(man, indent=2) + "\n")
    print(f"\nmanifest updated: {MANIFEST}  (pillow={'yes' if have_pil else 'NO — needs_pillow recorded'})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
