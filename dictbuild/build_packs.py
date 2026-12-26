"""Builds data/packs/<code>.db for every language outside dict.db.

Downloads each source, uses it and deletes it, so that it needs little disk space.
Usage: python dictbuild/build_packs.py [language codes, default: all 15]
"""
import pathlib, subprocess, sys, urllib.error, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
RAW, PACKS = ROOT / "data" / "raw", ROOT / "data" / "packs"
TOOL = ROOT / "target" / "tool" / "dictbuild.exe"
NAMES = dict(zh="Chinese", es="Spanish", de="German", pt="Portuguese", ru="Russian", ja="Japanese", ko="Korean", it="Italian",
             tr="Turkish", hi="Hindi", ur="Urdu", fa="Persian", id="Indonesian", nl="Dutch", pl="Polish")


def fetch(url, target):
    if not target.exists():
        part = target.with_suffix(".part")
        subprocess.run(["curl", "-fL", "--retry", "6", "--retry-delay", "3", "-C", "-", "-sS", "-o", str(part), url], check=True)
        part.replace(target)
    return target


def kaikki(name):
    return fetch(f"https://kaikki.org/dictionary/{name}/kaikki.org-dictionary-{name}.jsonl.gz", RAW / f"{name}.jsonl.gz")


def wikdict(pair):
    url = f"https://download.wikdict.com/dictionaries/sqlite/2/{pair}.sqlite3"
    try:
        urllib.request.urlopen(urllib.request.Request(url, method="HEAD"), timeout=30).close()
    except urllib.error.HTTPError:
        return None  # not every pair exists
    return fetch(url, RAW / f"{pair}.sqlite3")


if __name__ == "__main__":
    RAW.mkdir(parents=True, exist_ok=True)
    codes = sys.argv[1:] or list(NAMES)
    if not all((PACKS / f"{c}.part").exists() or (PACKS / f"{c}.db").exists() for c in codes):
        english = kaikki("English")
        subprocess.run([TOOL, "english", english, PACKS], check=True)
        english.unlink()
    for c in codes:
        if (PACKS / f"{c}.db").exists():
            continue
        files = [kaikki(NAMES[c]), *filter(None, (wikdict(f"en-{c}"), wikdict(f"{c}-en")))]
        subprocess.run([TOOL, "pack", c, PACKS, *files], check=True)
        for f in files:
            f.unlink()
