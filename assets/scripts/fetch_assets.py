#!/usr/bin/env python3
"""Fetch equirectangular planetary textures into assets/textures/planetary/.

Stdlib-only. Idempotent via manifest sha256. Enforces JPEG/PNG magic bytes
(HTML body => delete file + mark failed). Timeout + 2 retries per URL.
Sources/licenses verified by curl GET on 2026-12-10 (HEAD lies on this host).
"""
import hashlib
import json
import sys
import time
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
ASSETS = HERE.parent
OUTDIR = ASSETS / "textures" / "planetary"
MANIFEST = OUTDIR / "manifest.json"

UA = {"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) orbiter-rs asset fetcher"}
TIMEOUT = 30
RETRIES = 2  # extra attempts after the first

SSS = "https://www.solarsystemscope.com/textures/download/"
SSS_SRC = "Solar System Scope (https://www.solarsystemscope.com/textures/)"
SSS_LIC = "CC-BY-4.0"

# file, url, source, license
ENTRIES = [
    ("mercury.jpg",            SSS + "2k_mercury.jpg",            SSS_SRC, SSS_LIC),
    ("venus_surface.jpg",      SSS + "2k_venus_surface.jpg",      SSS_SRC, SSS_LIC),
    ("earth_daymap.jpg",       SSS + "2k_earth_daymap.jpg",       SSS_SRC, SSS_LIC),
    ("earth_nightmap.jpg",     SSS + "2k_earth_nightmap.jpg",     SSS_SRC, SSS_LIC),
    ("earth_clouds.jpg",       SSS + "2k_earth_clouds.jpg",       SSS_SRC, SSS_LIC),
    ("mars.jpg",               SSS + "2k_mars.jpg",               SSS_SRC, SSS_LIC),
    ("jupiter.jpg",            SSS + "2k_jupiter.jpg",            SSS_SRC, SSS_LIC),
    ("saturn.jpg",             SSS + "2k_saturn.jpg",             SSS_SRC, SSS_LIC),
    ("saturn_ring_alpha.png",  SSS + "2k_saturn_ring_alpha.png",  SSS_SRC, SSS_LIC),
    ("uranus.jpg",             SSS + "2k_uranus.jpg",             SSS_SRC, SSS_LIC),
    ("neptune.jpg",            SSS + "2k_neptune.jpg",            SSS_SRC, SSS_LIC),
    ("sun.jpg",                SSS + "2k_sun.jpg",                SSS_SRC, SSS_LIC),
    ("moon.jpg",               SSS + "2k_moon.jpg",               SSS_SRC, SSS_LIC),
    ("stars_milky_way.jpg",    SSS + "2k_stars_milky_way.jpg",    SSS_SRC, SSS_LIC),
    ("stars.jpg",              SSS + "2k_stars.jpg",              SSS_SRC, SSS_LIC),
    # NASA-PD direct URLs: unreachable from this network (eoimages.gsfc.nasa.gov
    # and skymaps.gsfc.nasa.gov TCP-timeout; visibleearth api.php 301s to HTML).
    # Recorded as failed below so the manifest stays honest.
    ("nasa_blue_marble.jpg",
     "https://eoimages.gsfc.nasa.gov/images/imagerecords/73000/73751/world.topo.bathy.200407.3x5400x2700.jpg",
     "NASA GSFC Visible Earth (Blue Marble 2004 topo/bathy)", "NASA Public Domain"),
    ("nasa_earth_at_night.jpg",
     "https://eoimages.gsfc.nasa.gov/images/imagerecords/74000/74355/dnb_land_ocean_ice.2012.3600x1800.jpg",
     "NASA GSFC Visible Earth (Earth at Night, VIIRS DNB)", "NASA Public Domain"),
]

JPEG_MAGIC = b"\xff\xd8\xff"
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def kind_of(data: bytes) -> str:
    if data[:3] == JPEG_MAGIC:
        return "jpeg"
    if data[:8] == PNG_MAGIC:
        return "png"
    head = data[:512].lower()
    if b"<html" in head or b"<!doctype" in head:
        return "html"
    return "unknown"


def load_manifest() -> dict:
    if MANIFEST.exists():
        return json.loads(MANIFEST.read_text())
    return {"entries": {}}


def download(url: str) -> bytes:
    last = None
    for attempt in range(RETRIES + 1):
        try:
            req = urllib.request.Request(url, headers=UA)
            with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
                return r.read()
        except Exception as e:  # noqa: BLE001 - any network error => retry
            last = e
            if attempt < RETRIES:
                time.sleep(2 * (attempt + 1))
    raise last


def main() -> int:
    OUTDIR.mkdir(parents=True, exist_ok=True)
    man = load_manifest()
    entries = man["entries"]

    for fname, url, source, lic in ENTRIES:
        path = OUTDIR / fname
        rec = entries.get(fname, {})

        # idempotent: existing file whose sha256 matches manifest for same url
        if path.exists() and rec.get("url") == url and rec.get("sha256"):
            if sha256_bytes(path.read_bytes()) == rec["sha256"]:
                print(f"skip  {fname} (sha256 matches manifest)")
                continue

        print(f"fetch {fname} <- {url}")
        try:
            data = download(url)
        except Exception as e:  # noqa: BLE001
            print(f"  FAIL network: {type(e).__name__}: {str(e)[:120]}")
            entries[fname] = {"file": fname, "url": url, "source": source,
                              "license": lic, "sha256": None, "bytes": 0,
                              "fetched_at": None, "status": "failed",
                              "error": f"{type(e).__name__}: {str(e)[:160]}"}
            continue

        kind = kind_of(data)
        if kind not in ("jpeg", "png"):
            print(f"  FAIL not an image (kind={kind}, {len(data)} bytes) — deleted")
            if path.exists():
                path.unlink()
            entries[fname] = {"file": fname, "url": url, "source": source,
                              "license": lic, "sha256": None, "bytes": 0,
                              "fetched_at": None, "status": "failed",
                              "error": f"non-image body (kind={kind})"}
            continue

        path.write_bytes(data)
        entries[fname] = {"file": fname, "url": url, "source": source,
                          "license": lic, "sha256": sha256_bytes(data),
                          "bytes": len(data),
                          "fetched_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
                          "status": "ok", "kind": kind}
        print(f"  ok  {len(data)} bytes {kind}")

    man["entries"] = entries
    man["updated_at"] = datetime.now(timezone.utc).isoformat(timespec="seconds")
    MANIFEST.write_text(json.dumps(man, indent=2) + "\n")
    ok = sum(1 for e in entries.values() if e.get("status") == "ok")
    print(f"\nmanifest: {MANIFEST}  ok={ok} failed={sum(1 for e in entries.values() if e.get('status') != 'ok')}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
