<p align="center">
  <img src="docs/images/banner.png" alt="Lingoverto: translate any selected text in Windows with Ctrl+C+C" width="100%">
</p>

<p align="center">
  <a href="https://github.com/xScropy/lingoverto/releases/latest"><img src="https://img.shields.io/github/v/release/xScropy/lingoverto?label=download&color=0f625a" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0f625a" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/made%20with-Rust-b7410e" alt="Made with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-444" alt="MIT licence"></a>
</p>

<p align="center">
  <b><a href="https://github.com/xScropy/lingoverto/releases/latest">Download</a></b> ·
  <a href="docs/INSTALL.md">Install guide</a> ·
  <a href="#how-to-use-it">How to use it</a> ·
  <a href="#languages">Languages</a> ·
  <a href="#privacy">Privacy</a>
</p>

Select text in any program, hold <kbd>Ctrl</kbd> and press <kbd>C</kbd> twice. The translation opens beside your mouse.

Arabic, English and French work **without internet**, from a dictionary with 1.1 million translations and the same sentence models Firefox uses. Fifteen more languages work online. No account, no ads, no tracking.

<p align="center">
  <img src="docs/images/demo.gif" alt="Selecting a sentence and pressing Ctrl+C+C opens its translation" width="820">
</p>

## What you get

- **Real dictionary entries**, not just one word: meanings, phonetics, examples, and Arabic with full vowel marks. It understands joined and inflected forms such as والكتاب and يكتبون.
- **A second opinion.** With online translation on, every offline answer is compared with an online service. You see whether they agree, and both answers when they don't.
- **Pronunciation by real people.** Separate British and American recordings for many English words, and a natural voice for everything else.
- **PDF and Word files.** Drop a file on the window to read it side by side with its translation. A translated Word file is saved next to the original, with its headings, tables and images.
- **Your favourite dictionaries, one click away:** Oxford, Cambridge, Collins, Merriam-Webster, American Heritage, Almaany, Reverso, Larousse, WordReference, Wiktionary, YouGlish, Google Translate and DeepL.
- **Small.** One 9 MB program written in Rust that waits quietly in the tray.

<table>
  <tr>
    <td width="33%"><img src="docs/images/word.png" alt="The English word freedom translated into Arabic"></td>
    <td width="33%"><img src="docs/images/arabic.png" alt="An Arabic word translated into English"></td>
    <td width="33%"><img src="docs/images/spanish.png" alt="The English word house translated into Spanish, with US and UK pronunciation"></td>
  </tr>
  <tr>
    <td align="center">English to Arabic, offline</td>
    <td align="center">Finds كتاب inside والكتاب</td>
    <td align="center">Spanish online, US and UK recordings</td>
  </tr>
</table>

### Documents

<img src="docs/images/document.png" alt="A rental agreement shown side by side in English and Arabic">

### Make it yours

Five themes, six colours, four text sizes, three window widths and five Arabic fonts.

<img src="docs/images/themes.png" alt="The same translation in the light, sepia, dark and black themes">

## Install

1. Download **`Lingoverto-…-full.zip`** from the [latest release](https://github.com/xScropy/lingoverto/releases/latest). It contains everything, including the offline dictionary.
2. Right-click the file, choose **Extract All**, and put the folder where you want to keep it.
3. Open the folder and start **`Lingoverto.exe`**.

Windows may show a blue "Windows protected your PC" window, because the program is new and not signed with a paid certificate. Choose **More info**, then **Run anyway**. If you prefer, [build it yourself](#build-it-yourself).

### Add the offline dictionary later

Took the small **program-only** download? Lingoverto then works online, and you can add the offline files at any time:

1. Quit Lingoverto: right-click its icon near the clock and choose **Quit**.
2. Download **`Lingoverto-…-offline-pack.zip`** from the same release page.
3. Extract it to the place where you extracted the program, so that both `Lingoverto` folders merge.
4. Check that the folder looks like this, then start Lingoverto again:

```
Lingoverto
├── Lingoverto.exe
├── dict.db          the dictionary
└── models           the sentence models
    ├── aren
    ├── enar
    ├── enfr
    └── fren
```

**Settings → Offline files** tells you whether both parts were found. The [install guide](docs/INSTALL.md) has more detail, updating, removing and solutions to common problems.

## How to use it

| To do this | Do that |
|---|---|
| Translate anything | Select it, hold <kbd>Ctrl</kbd>, press <kbd>C</kbd> <kbd>C</kbd> |
| Open the window yourself | Click the Lingoverto icon near the clock |
| Close it | <kbd>Esc</kbd>, or click somewhere else |
| Keep it open | Press the pin |
| Translate a file | Drop a PDF, Word (.docx) or text file on the window, or press the page button |
| Hear a word | Press the speaker, or **US** and **UK** under an English word |
| Translate back | Press the two arrows |
| Choose your languages, theme and size | Press the settings button |

## Languages

| | |
|---|---|
| **Offline and online** | Arabic, English, French |
| **Online only** | Chinese, Dutch, German, Hindi, Indonesian, Italian, Japanese, Korean, Persian, Polish, Portuguese, Russian, Spanish, Turkish, Urdu |

The free online service, MyMemory, allows about 5,000 characters a day. For more, and for better sentences, add your own free [DeepL API key](https://www.deepl.com/pro-api) in Settings (500,000 characters a month).

## Privacy

- **Online translation off:** your text never leaves your computer.
- **Online translation on:** the text you look up is sent to MyMemory (or DeepL, with your key), Wiktionary and dictionaryapi.dev, and to Google Translate when you press the speaker. Don't use the shortcut on passwords.
- Lingoverto only reacts to Ctrl+C pressed twice. It doesn't record keys and has no analytics.
- WebView2, the Windows component that draws the window, may contact Microsoft on its own to check your Windows account sign-in. That doesn't include your text.

## Good to know

- Machine translation makes mistakes. Have important documents checked by a person.
- Scanned PDFs are pictures and can't be read yet. The layout of a PDF isn't kept; its text goes into a new Word file.
- The first offline sentence takes 2 to 4 seconds while the model loads, and the ones after it a fraction of a second. The models use up to about 1.3 GB of memory while working, and free it after two minutes.
- The Google voice is an unofficial service and may stop working. Recordings and Windows voices don't depend on it.

## Build it yourself

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
git clone https://github.com/xScropy/lingoverto
cd lingoverto
cargo test
cargo run -p lingoverto
```

For the offline files, extract the offline pack and move `dict.db` and `models` into a folder named `data`. To build the dictionary from its original sources instead (about 800 MB to download), run this in Git Bash:

```bash
bash dictbuild/fetch.sh
cargo run --profile tool -p dictbuild -- data/raw data/dict.db
```

`package.ps1` creates the same zip files as the releases.

| Folder | What it holds |
|---|---|
| `app/` | The program: shortcut, tray, dictionary lookup, online services, documents, speech |
| `app/ui/` | The window, in plain HTML, CSS and JavaScript |
| `dictbuild/` | Turns Wiktionary, WikDict and FreeDict into `dict.db` |
| `norm/` | Spelling rules for Arabic, English and French, shared by both |

## Contributing

Bug reports, wrong translations and new ideas are welcome in the [issues](https://github.com/xScropy/lingoverto/issues). For code, please run `cargo test` before opening a pull request.

If Lingoverto saves you time, a star helps other people find it.

## Licence and credits

The code is under the [MIT licence](LICENSE). The dictionary file is under [GPL 3.0](LICENSE-DICTIONARY.txt), and the sentence models and their engine are under the Mozilla Public License 2.0.

Lingoverto stands on the work of [Wiktionary](https://en.wiktionary.org), [kaikki.org](https://kaikki.org), [WikDict](https://www.wikdict.com), [FreeDict](https://freedict.org), [Mozilla](https://github.com/mozilla/translations) and [Bergamot](https://browser.mt). Details are in [CREDITS.txt](CREDITS.txt).
