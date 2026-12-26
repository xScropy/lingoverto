"""Zips data/packs/<code>.db and its models into dist/packs, and lists the packs in app/packs.json.

The checksums in packs.json are built into the program, which installs nothing else.
Usage: python dictbuild/make_packs.py <release tag, e.g. offline-1> [language codes, default: all built ones]
"""
import hashlib, json, pathlib, sys, zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
DATA, OUT, LIST = ROOT / "data", ROOT / "dist" / "packs", ROOT / "app" / "packs.json"
NAMES = dict(zh="chinese", es="spanish", de="german", pt="portuguese", ru="russian", ja="japanese", ko="korean", it="italian",
             tr="turkish", hi="hindi", ur="urdu", fa="persian", id="indonesian", nl="dutch", pl="polish")


def build(code, tag):
    files = [(DATA / "packs" / f"{code}.db", f"packs/{code}.db")]
    for pair in (f"en{code}", f"{code}en"):
        found = sorted((DATA / "models" / pair).glob("*"))
        kinds = {f.name.split(".")[0] for f in found}
        assert {"model", "lex"} <= kinds and (kinds & {"vocab"} or {"srcvocab", "trgvocab"} <= kinds), f"{pair} is incomplete"
        files += [(f, f"models/{pair}/{f.name}") for f in found]
    files += [(ROOT / n, n) for n in ("CREDITS.txt", "LICENSE-DICTIONARY.txt")]
    target = OUT / f"offline-{NAMES[code]}.zip"
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for path, name in files:
            # A fixed date makes equal content give an equal file.
            info = zipfile.ZipInfo(f"Lingoverto/{name}", (2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, path.read_bytes())
    with target.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    return dict(code=code, file=f"{tag}/{target.name}", size=target.stat().st_size, sha256=digest)


if __name__ == "__main__":
    tag = sys.argv[1]
    OUT.mkdir(parents=True, exist_ok=True)
    known = {p["code"]: p for p in json.loads(LIST.read_text())}
    for code in sys.argv[2:] or NAMES:
        if (DATA / "packs" / f"{code}.db").exists():
            known[code] = build(code, tag)
            print(f"{known[code]['file']}: {known[code]['size'] / 1e6:.0f} MB", flush=True)
    order = ["base", *NAMES]
    LIST.write_text(json.dumps([known[c] for c in order if c in known], indent=1) + "\n")
