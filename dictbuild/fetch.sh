set -u
# Downloads the original dictionaries and models. Run from Git Bash.
cd "$(dirname "$0")/.."
mkdir -p data/raw/{kaikki,wikdict,freedict-ea/x,freedict-ae/x,npm} data/models/{enar,aren,enfr,fren}
cd data/raw
g(){ curl -fL --retry 5 --retry-delay 3 -C - -sS -o "$2" "$1" && echo "ok $2 $(stat -c %s "$2")" || echo "FAIL $2"; }
B=https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data/models
m(){ for f in lex.50.50.$2.s2t.bin model.$2.intgemm.alphas.bin vocab.$2.spm; do g $B/$1/exported/$f.gz ../models/$2/$f.gz && gunzip -f ../models/$2/$f.gz; done; }
g https://registry.npmjs.org/@browsermt/bergamot-translator/-/bergamot-translator-0.4.9.tgz npm/bergamot.tgz
m en-ar/retrain_base-memory_G3CmhwG_TZext3cys-udHg enar
m ar-en/retrain_base-memory_X9fDxFreTOCslPKzb1CXTg aren
m en-fr/retrain_hr_NLIxDbE1TBGyOTI-zwZagw enfr
m fr-en/retrain_hr_EFgIftH_RrCyzl5gjemVNg fren
g https://download.freedict.org/dictionaries/eng-ara/0.6.3/freedict-eng-ara-0.6.3.src.tar.xz freedict-ea/a.tar.xz
g https://download.freedict.org/dictionaries/ara-eng/0.6.3/freedict-ara-eng-0.6.3.src.tar.xz freedict-ae/a.tar.xz
g https://download.wikdict.com/dictionaries/sqlite/2/en-fr.sqlite3 wikdict/en-fr.sqlite3
g https://download.wikdict.com/dictionaries/sqlite/2/fr-en.sqlite3 wikdict/fr-en.sqlite3
tar -xJf freedict-ea/a.tar.xz -C freedict-ea/x && tar -xJf freedict-ae/a.tar.xz -C freedict-ae/x
for l in Arabic French English; do g https://kaikki.org/dictionary/$l/kaikki.org-dictionary-$l.jsonl.gz kaikki/$l.jsonl.gz; done
echo done
