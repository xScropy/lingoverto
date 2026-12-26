# Install guide

- [Which file do I need?](#which-file-do-i-need)
- [Install](#install)
- [Open the app](#open-the-app)
- [Add offline languages](#add-offline-languages)
- [First translation](#first-translation)
- [Add a DeepL key](#add-a-deepl-key-optional)
- [Update or remove](#update-or-remove)
- [Something doesn't work](#something-doesnt-work)

## Which file do I need?

All files are on the [latest release](https://github.com/xScropy/lingoverto/releases/latest) page, under **Assets**.

| File | Choose it if |
|---|---|
| `Lingoverto.exe` | You want the small program. It works online at once, and you can download offline languages inside it. **Recommended.** |
| `Lingoverto-…-full.zip` | You want Arabic, English and French offline from the start |

You need Windows 10 or 11, 64-bit. Windows 11 already includes WebView2, which draws the window. If Windows 10 reports that it is missing, install it from [Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/).

## Install

**`Lingoverto.exe`:** make a folder you will keep, such as `Documents\Lingoverto`, and move the file into it. The program keeps its settings and offline languages in the same folder.

**`Lingoverto-…-full.zip`:** right-click it, choose **Extract All**, and pick a place you will keep. Don't start the program from inside the zip file.

There is no installer, and administrator rights aren't needed. Don't put the program in `Program Files`: Windows doesn't let it save anything there.

## Open the app

Double-click `Lingoverto.exe`. If Windows shows "Windows protected your PC", choose **More info**, then **Run anyway**. This appears for new programs without a paid signature.

The first time, choose your languages, whether to use online translation, and whether to start with Windows. After that the program waits in the tray, near the clock. Click its icon to open the window. If you don't see the icon, press the small arrow **^** beside the clock.

## Add offline languages

Open **Settings → Offline languages** and press **Download** next to each language you want. It works without internet as soon as it says **Works offline**.

The [offline guide](OFFLINE.md) lists all packs with their sizes, recommends which ones to choose, and shows how to add them from a file or by hand.

## First translation

1. Select a word or sentence in any program.
2. Hold <kbd>Ctrl</kbd> and press <kbd>C</kbd> twice, quickly.
3. The translation opens beside your mouse. <kbd>Esc</kbd> closes it.

To translate a file, click the tray icon first, so that the window stays open, then drop a PDF, Word (.docx) or text file on it. The translation is saved next to your file, for example `Report.ar.docx`. Your original is never changed.

## Add a DeepL key (optional)

1. Create a free account on [DeepL API Free](https://www.deepl.com/pro-api). DeepL may ask for a payment card to confirm who you are.
2. Copy the API key from your account page.
3. In Lingoverto, open **Settings → Online**, paste the key and press **Save key**.

The key is encrypted with your Windows account and stays on your computer.

## Update or remove

**Update:** quit Lingoverto, then replace the old `Lingoverto.exe` with the new one. Your settings and offline languages stay as they are.

**Remove:** turn off **Start with Windows** in Settings, quit Lingoverto, and delete its folder.

## Something doesn't work

| Problem | Try this |
|---|---|
| Nothing happens after Ctrl+C+C | Check that the tray icon is there. Press C twice within half a second while holding Ctrl. Programs running as administrator block the shortcut. |
| "No text was copied" | The program you are in didn't copy anything. Select the text again. Pictures and some protected PDFs can't be copied. |
| "To translate this without internet, download …" | Press **Offline languages** and download them, or press **Use online**. |
| A language download stops | Press **Download** again. It continues where it stopped. |
| "Free daily limit is used up" | Wait until tomorrow, or add a DeepL key. |
| The wrong language was detected | Single words can belong to several languages. Choose the language at the top left. |
| No sound for a language | Turn on online translation, or add a voice in Windows: **Settings → Time & language → Speech**. |
| "This PDF has no readable text" | It is a scan. Convert it with an OCR program first. |

Still stuck? [Open an issue](https://github.com/xScropy/lingoverto/issues) and describe what you did and what you saw.
