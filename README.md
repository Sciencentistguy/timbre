# Timbre

A system-wide parametric equaliser for macOS, in the spirit of [Easy Effects](https://github.com/wwmm/easyeffects).

<img src="docs/images/editor.png" alt="The editor: a response curve with numbered handles over a live spectrum, and controls for each band below" width="810">

## Features

- **As many bands as you like**, each a bell, shelf, pass, notch, resonance, or all-pass filter, with mute and solo.
- **Edit on the graph**, over a live spectrum. Drag a handle to change its frequency and gain, or hold Option to change Q.
  Double-click empty space to add a band.
- **Easy Effects presets** can be opened and saved. Both of its main filter modes, `RLC (BT)` and `APO (DR)`, use the same
  formulas, so a preset sounds the same.
- **Unused bands stay out of the way.** They are small dots on the graph, and importing a preset leaves them out.
- **AutoEq and Equalizer APO** files can be imported.
- **Shift-click Bypass** to compare the equalised and original sound at the same loudness.
- **A preset manager** to add, rename, and delete presets.
- **Separate settings for the left and right channels**, if you want them.
- **Clipping prevention** lowers the level by as much as the bands could raise it.
- **Settings for each output device.** Timbre remembers the preset and any changes for each one, and switches when you
  change output, even if a device moves to another USB port. New devices start out flat, and Timbre leaves their audio
  alone until you change something.
- **No driver.** Timbre uses macOS's own audio taps, so there is nothing to install as an administrator, your output device
  stays selected, and the volume keys keep working. If Timbre quits or crashes, sound goes back to normal.

## Installation

Timbre needs macOS 15 or later.

### From source

You need Swift 6.2 or later, for which the Command Line Tools are enough, and [Rust](https://rustup.rs) 1.88 or later.

```sh
scripts/bundle.sh                # builds build/Timbre.app
```

### With Nix

```sh
nix build                        # builds result/Applications/Timbre.app
```

With nix-darwin, add the flake as an input and `inputs.timbre.packages.aarch64-darwin.timbre` to
`environment.systemPackages`.

### Permissions

On first launch, macOS will ask whether Timbre may record system audio. Timbre has to receive the audio in order to change
it, but never stores it and makes no network requests. You can change this later in System Settings › Privacy & Security ›
Screen & System Audio Recording.

Builds are signed ad hoc, so macOS will ask again after each new build. To avoid that, set `CODESIGN_IDENTITY` to one of
your own certificates when running `scripts/bundle.sh`.

## Limitations

- Audio is delayed by at least one audio buffer, which is about 11 ms at 48 kHz with macOS's usual 512 frames.
- Only the first stream of an output device is equalised. That is all of it for most devices, but some interfaces with many
  outputs have several streams.
- Multi-Output Devices made in Audio MIDI Setup are not supported.
- Another app that taps and mutes the same device, such as a second equaliser, may conflict with Timbre.
- Easy Effects reads only the first 32 bands of a preset.
- Of Easy Effects' filters, the ladder types are not supported, and the BWC, LRX, and MT modes are replaced with
  `RLC (BT)`. Importing a preset tells you what changed.

## Development

```sh
nix develop                      # provides Rust, if you do not have it
scripts/swiftpm.sh test          # tests the app
cd Sources/CEngine
cargo test                       # tests the engine
cargo test --release speed -- --ignored --nocapture
```

The app has some options for development:

| Option | Effect |
| --- | --- |
| `--device UID` | Equalises that device rather than the default output |
| `--render-previews FOLDER` | Renders the editor to PNG files, then quits |
| `--diagnose FILE` | Boosts 1 kHz by 12 dB for ten seconds while recording the engine's state and levels, then quits |

Start it with `open -n build/Timbre.app --args …`, as macOS otherwise attributes the audio permission to your terminal.

### Design

`CEngine` is a Rust library that does everything with audio. Swift calls it through a C header, and passes settings as JSON.
`scripts/swiftpm.sh` builds it before running SwiftPM, so use that rather than `swift build`.

- `session.rs` taps what other processes play to a device, muting the original, and joins the tap to the device in a private
  aggregate device. One callback then receives the audio and plays the result, on the device's own clock.
- `engine.rs` decides when a session should exist. It follows the default device and its sample rate, restarts stalled
  audio, and closes the session when nothing is playing, so that the Mac can sleep, or when the settings are flat. All of
  this is on one thread, as Core Audio's functions can block.
- `processor.rs` runs on the audio thread, without locks or allocation. New coefficients arrive through a triple buffer,
  along with buffers for however many bands there are, and are interpolated over 20 ms to avoid clicks.
- `filter.rs` designs the filters, and `preset.rs` reads and writes preset files.
- `permission.rs` uses a private interface to check for permission, as macOS otherwise gives silence without an error. If
  the interface disappears, Timbre assumes that it has permission.

`Timbre` is the SwiftUI app. `EqualiserStore` holds its state, and `DeviceProfiles` what each device last used. The engine waits for a
new device's settings before touching its audio.

## Credits

The `RLC (BT)` filters follow the design of [LSP Plugins](https://lsp-plug.in), which Easy Effects uses. The `APO (DR)`
filters come from Robert Bristow-Johnson's Audio EQ Cookbook.

## Licence

[GPL-3.0-only](LICENCE)
