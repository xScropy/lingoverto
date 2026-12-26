# Offline languages

All 18 languages can work without internet. You choose which ones to download, and you can add or remove them at any time.

Each pack contains a **dictionary** (translations, definitions, phonetics, word forms) and a **sentence translator** in both directions.

## Which packs do I need?

| You want to translate | Download |
|---|---|
| Between Arabic, English and French | **Arabic, English, French** |
| Between English and another language, such as Spanish | The pack of that language |
| Between Arabic or French and another language | **Arabic, English, French** and the pack of that language |
| Between two other languages, such as Spanish and German | Both packs |

**Recommended for most people:** *Arabic, English, French*, plus the language you read or study most. Every language you haven't downloaded still works online.

## All packs

<!-- packs:start -->
| Language | Size | File |
|---|---|---|
| Arabic, English, French (start with this one) | 221 MB | [Lingoverto-1.0.0-offline-pack.zip](https://github.com/xScropy/lingoverto/releases/download/v1.0.0/Lingoverto-1.0.0-offline-pack.zip) |
| Chinese | 116 MB | [offline-chinese.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-chinese.zip) |
| Dutch | 78 MB | [offline-dutch.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-dutch.zip) |
| German | 99 MB | [offline-german.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-german.zip) |
| Hindi | 42 MB | [offline-hindi.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-hindi.zip) |
| Indonesian | 39 MB | [offline-indonesian.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-indonesian.zip) |
| Italian | 89 MB | [offline-italian.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-italian.zip) |
| Japanese | 109 MB | [offline-japanese.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-japanese.zip) |
| Korean | 91 MB | [offline-korean.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-korean.zip) |
| Persian | 38 MB | [offline-persian.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-persian.zip) |
| Polish | 95 MB | [offline-polish.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-polish.zip) |
| Portuguese | 80 MB | [offline-portuguese.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-portuguese.zip) |
| Russian | 99 MB | [offline-russian.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-russian.zip) |
| Spanish | 95 MB | [offline-spanish.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-spanish.zip) |
| Turkish | 59 MB | [offline-turkish.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-turkish.zip) |
| Urdu | 53 MB | [offline-urdu.zip](https://github.com/xScropy/lingoverto/releases/download/offline-1/offline-urdu.zip) |
<!-- packs:end -->

All of them are on the [offline packs page](https://github.com/xScropy/lingoverto/releases/tag/offline-1). The first one belongs to [version 1.0.0](https://github.com/xScropy/lingoverto/releases/tag/v1.0.0).

## Add a language inside the app

This is the easiest way.

1. Open Lingoverto and press the settings button.
2. Go to **Offline languages**.
3. Press **Download** next to a language.

The language works offline as soon as it says **Works offline**. You don't need to restart. If you press **Stop** or lose your connection, press **Download** again and it continues where it stopped.

<img src="images/offline.png" alt="The list of offline languages in Settings" width="460">

## Add a language from a file

Use this for a computer without internet, or if you prefer to download with your browser.

1. Download the zip file of the language from the table above. Don't unpack it.
2. Click the Lingoverto icon near the clock, so that its window stays open.
3. Drop the zip file on the window, or go to **Settings → Offline languages** and press **choose the file**.

Lingoverto checks that the file is complete and unchanged before installing it.

## Add a language by hand

1. Quit Lingoverto: right-click its icon near the clock and choose **Quit**.
2. Extract the zip file to the place that holds your `Lingoverto` folder, so that both folders merge.
3. Start Lingoverto again.

With Spanish added, the folder looks like this:

```
Lingoverto
├── Lingoverto.exe
├── dict.db              Arabic, English, French dictionary
├── packs
│   └── es.db            Spanish dictionary
└── models               sentence translators, one folder per direction
    ├── enar, aren       English to Arabic, Arabic to English
    ├── enfr, fren
    └── enes, esen
```

## Remove a language

**Settings → Offline languages → Remove.** The language then works online again.

## Good to know

- Sentences between two languages other than English go through English. Small differences in meaning can get lost on the way.
- The packs come from Wiktionary, WikDict and Mozilla's Firefox translation models. Their size and quality vary: Spanish, German, Russian and Chinese have some of the largest dictionaries, and Urdu, Persian and Indonesian the smallest.
- Downloading a pack sends none of your text. The files come from this project's GitHub page.
- The files have their own licences, listed in [CREDITS.txt](../CREDITS.txt).
