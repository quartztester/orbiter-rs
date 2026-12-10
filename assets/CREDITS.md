# Asset credits

## Solar System Scope texture pack (CC-BY-4.0)

All files in `textures/planetary/` except any NASA entries come from
"Solar Textures" by In-the-Sky (Solar System Scope),
https://www.solarsystemscope.com/textures/ — licensed CC-BY-4.0.

Required attribution line (reproduce verbatim in any redistribution):

> Textures by Solar System Scope [https://www.solarsystemscope.com/textures/], licensed under CC-BY 4.0.

Files (2048x1024 equirectangular unless noted): `mercury.jpg`,
`venus_surface.jpg`, `earth_daymap.jpg`, `earth_nightmap.jpg`,
`earth_clouds.jpg`, `mars.jpg`, `jupiter.jpg`, `saturn.jpg`,
`saturn_ring_alpha.png` (2048x125 strip), `uranus.jpg`, `neptune.jpg`,
`sun.jpg`, `moon.jpg`, `stars_milky_way.jpg`, `stars.jpg`. PNG derivatives in
`textures/planetary/png/` inherit the same license.

Per the source page: "Textures in this pack are based on NASA elevation and
imagery data" (Messenger, Viking, Cassini, Hubble imagery). Note from source:
some unmapped regions are filled with fictional terrain; colors are
deliberately saturated.

## NASA Public Domain sources (attempted, currently unreachable)

Intended NASA-PD equirectangular maps, both NASA Public Domain
(imaging of NASA missions is not copyrightable; courtesy NASA when used):

- Blue Marble 2004 (topo/bathy):
  `https://eoimages.gsfc.nasa.gov/images/imagerecords/73000/73751/world.topo.bathy.200407.3x5400x2700.jpg`
- Earth at Night (VIIRS DNB land/ocean/ice):
  `https://eoimages.gsfc.nasa.gov/images/imagerecords/74000/74355/dnb_land_ocean_ice.2012.3600x1800.jpg`

Status: `eoimages.gsfc.nasa.gov` and `skymaps.gsfc.nasa.gov` TCP-timeout from
the build network as of 2026-12-10; `visibleearth.nasa.gov/api.php` 301s to
HTML. Entries stay `status: failed` in `textures/planetary/manifest.json`;
`fetch_assets.py` retries them on every run. Earth day/night/clouds coverage
is provided by the CC-BY Solar System Scope pack in the meantime.

## Regenerating

```
python3 assets/scripts/fetch_assets.py     # download + manifest (idempotent)
python3 assets/scripts/convert_assets.py   # verify dims + JPEG->PNG via Pillow
```
