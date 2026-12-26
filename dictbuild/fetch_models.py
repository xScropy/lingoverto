"""Downloads Mozilla's current sentence models into data/models/<pair>/.

Usage: python dictbuild/fetch_models.py [language codes, default: all 18 languages]
"""
import concurrent.futures as cf, gzip, json, pathlib, sys, time, urllib.request

BASE = "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data"
LANGS = "ar fr zh es de pt ru ja ko it tr hi ur fa id nl pl".split()
OUT = pathlib.Path(__file__).resolve().parent.parent / "data" / "models"


def get(path):
    for attempt in range(4):
        try:
            with urllib.request.urlopen(f"{BASE}/{path}", timeout=60) as r:
                return r.read()
        except OSError:
            if attempt == 3:
                raise
            time.sleep(2 + attempt * 3)


def best(entries):
    """The released model that needs the least memory without being the smallest kind, if there is one."""
    released = [e for e in entries if str(e.get("releaseStatus") or "").startswith("Release")]
    order = {"base-memory": 0, "base": 1, "tiny": 2}
    return min(released, key=lambda e: order.get(e["architecture"], 9))


def fetch(pair, entry):
    folder = OUT / pair.replace("-", "")
    folder.mkdir(parents=True, exist_ok=True)
    for f in entry["files"].values():
        target = folder / f["path"].rsplit("/", 1)[1].removesuffix(".gz")
        if not target.exists():
            data = get(f["path"])
            part = target.with_suffix(".part")
            part.write_bytes(gzip.decompress(data) if f["path"].endswith(".gz") else data)
            part.replace(target)
    return pair, entry["architecture"], sum(p.stat().st_size for p in folder.iterdir()) // 1_000_000


if __name__ == "__main__":
    models = json.loads(get("db/models.json"))["models"]
    pairs = [p for l in (sys.argv[1:] or LANGS) if l != "en" for p in (f"en-{l}", f"{l}-en")]
    with cf.ThreadPoolExecutor(4) as pool:
        for pair, kind, size in pool.map(lambda p: fetch(p, best(models[p])), pairs):
            print(f"{pair}: {kind}, {size} MB", flush=True)
