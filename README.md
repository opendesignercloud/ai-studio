# AI Studio

A small desktop app for prompting AI models. Type a prompt, pick a model, and get back
**SVG**, **images** or **video**. It is a generator, not an editor: results are saved to
your folders and can be opened in whatever editor you like.

Made by [Open Designer Cloud](https://opendesignercloud.com). More at
[opendesignercloud.com/ai-studio](https://opendesignercloud.com/ai-studio).

## Features

- **Image tab:** Google Gemini image models. *Nano Banana 3 (SVG)* returns an editable, layered SVG;
  the other Nano Banana models return PNG or JPG. Local models through [Ollama](https://ollama.com)
  can write SVG too.
- **Video tab:** Gemini Omni 1.2 Flash. Text to video, image to video, or edit and extend a short clip.
- **Audio tab:** Gemini 3.8 Flash TTS (30 voices) for speech, Lyria 3.5 and Lyria 3 Clip for music. Plays in the app; open the file in SoundCraft (macOS).
- **Stock:** opens the Open Designer Cloud stock library (photos, vectors, video, audio) in your browser, for reference files.
- Aspect ratio, video length and resolution pickers, style presets, negative prompt and batch count.
- A history strip of everything you generated. Right-click a thumbnail to move it to the Trash.
- A reference image can be attached to a prompt.

## Install

Download the build for your system from the
[Releases](https://github.com/opendesignercloud/ai-studio/releases) page.

| System | File | Notes |
| --- | --- | --- |
| macOS | `AI-Studio-<version>-macos.dmg` | Universal (Apple silicon and Intel). The app is not notarized: the first time, right-click it and choose **Open**, or run `xattr -dr com.apple.quarantine "/Applications/AI Studio.app"`. |
| Windows | `AI-Studio-<version>-windows-x64.zip` | Unzip and run `AI Studio.exe`. Windows SmartScreen may warn about an unrecognized app. |
| Linux | `AI-Studio-<version>-linux-x64.tar.gz` | Needs GTK 3. Run `./ai-studio`. |

## First run

1. Click the gear icon and paste your [Google Gemini API key](https://aistudio.google.com/apikey).
2. Type a prompt and press **Generate** (or ⌘/Ctrl + Return).

The key is saved in plain text in the app's settings file (owner-readable only on macOS and Linux):

- macOS: `~/Library/Application Support/AI Studio/settings.json`
- Windows: `%APPDATA%\AI Studio\settings.json`
- Linux: `~/.config/AI Studio/settings.json`

Generated files go to `Pictures/AI Studio` (images and SVG) `Movies/AI Studio` (video) and `Music/AI Studio` (audio).

Gemini API use is billed by Google. Video is billed per second of output, audio per song or per second of speech.

## Build from source

You need a recent stable [Rust](https://rustup.rs). On Linux also install the GTK 3 and X11/Wayland
development packages (on Debian or Ubuntu: `libgtk-3-dev libxkbcommon-dev libwayland-dev`).

```sh
cargo run --release
```

To make the macOS app and disk image: `scripts/package-macos.sh`.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you state otherwise, any contribution you submit for inclusion in this
project is dual licensed as above, with no additional terms or conditions.

The Open Designer Cloud name and logo (`assets/`) are not covered by these licenses.
