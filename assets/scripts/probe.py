# Probe candidate PD texture URLs: HEAD/GET range, report status+type+size
import urllib.request, ssl, json

CANDS = {
 # USGS Astrogeology (PD)
 "usgs_moon": "https://planetarymaps.usgs.gov/cgi-bin/getMap.cgi?map=moon/LRO_LOLA_LOL_2_PAFoV_20130916_C47812&mimetype=image_jpeg",
 "usgs_mars": "https://planetarymaps.usgs.gov/cgi-bin/getMap.cgi?map=mars/MARS_MARS_MER_20190626_A51309&mimetype=image_jpeg",
 "usgs_mercury_a": "https://planetarymaps.usgs.gov/cgi-bin/getMap.cgi?map=mercury/MER_MESSENGER_MDIS_BASIN_BASIN_BDR_20220708_A87201&mimetype=image_jpeg",
 "usgs_mercury_b": "https://astrogeology.usgs.gov/files/dataset/mercury/mosaic/mess_mdis_bdr_250m_global.jpg",
 "usgs_venus": "https://planetarymaps.usgs.gov/cgi-bin/getMap.cgi?map=venus/MAG_LMT_RADAR_RIGHT&mimetype=image_jpeg",
 "usgs_venus_b": "https://astrogeology.usgs.gov/search/map/venus/magellan/mag_lmt_radar_right",
 # NASA visibleearth pages (to harvest image urls)
 "ve_bmn": "https://visibleearth.nasa.gov/collection/1484/blue-marble",
 "ve_bmn_ng": "https://visibleearth.nasa.gov/collection/1609/blue-marble-next-generation-w-topography-bathymetry-and-ice-cover",
 "ve_night": "https://visibleearth.nasa.gov/collection/1607/earth-at-night-nasa-black-marple",
 "ve_night2": "https://visibleearth.nasa.gov/collection/1943 earth-at-night",
 "ve_clouds": "https://visibleearth.nasa.gov/collection/1549/blue-marble-next-generation",
 # known-ish direct NASA jpgs
 "nasa_jupiter": "https://photojournal.jsc.nasa.gov/jpeg/PIA17558.jpg",
 "nasa_neptune": "https://photojournal.jsc.nasa.gov/jpeg/PIA19184.jpg",
 # solarsystemscope
 "sss_textures": "https://www.solarsystemscope.com/textures/",
 "sss_license": "https://www.solarsystemscope.com/textures/#license",
 # astropedia sample thumbs (PD? check page)
 "ap_mercury": "https://astropedia.astrogeology.usgs.gov/download/Mercury/GlobalReliefMap/Mercury_Equirectangular_1024.jpg",
 "ap_venus": "https://astropedia.astrogeology.usgs.gov/download/Venus/MagellanUtopiaPlainEquirectangular/MagellanUtopiaPlainEquirectangular_2048.jpg",
 "ap_moon": "https://astropedia.astrogeology.usgs.gov/download/Moon/Basemap/Alpha96EquirectangularSimple_2048.jpg",
}

def probe(name, url):
    try:
        req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) asset-probe"})
        with urllib.request.urlopen(req, timeout=25) as r:
            data = r.read(4096)
            ct = r.headers.get("Content-Type", "?")
            cl = r.headers.get("Content-Length", "?")
            magic = data[:8].hex()
            kind = "HTML" if b"<html" in data[:500].lower() or b"<!doctype" in data[:200].lower() else ("JPEG" if data[:3] == b"\xff\xd8\xff" else ("PNG" if data[:8] == b"\x89PNG\r\n\x1a\n" else "BIN"))
            print(f"{name}\t{r.status}\tct={ct[:40]}\tlen={cl}\tkind={kind}")
    except Exception as e:
        print(f"{name}\tERR\t{type(e).__name__}: {str(e)[:90]}")

for n, u in CANDS.items():
    probe(n, u)
