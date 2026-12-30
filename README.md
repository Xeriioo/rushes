<p align="center">
  <img src="data/io.github.xeriioo.Rushes.svg" alt="" width="76" height="76" />
</p>

<h1 align="center">Rushes</h1>

<p align="center">Films and series on Linux, from your Silo server and from the folders of your PC.</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#watching">Watching</a> ·
  <a href="#with-silo">Silo</a> ·
  <a href="#films-on-this-pc">Local files</a> ·
  <a href="#keyboard">Keyboard</a> ·
  <a href="#development">Development</a>
</p>

<p align="center">
  <img src="docs/img/rushes.webp" alt="Going through a row of posters, starting a film, sending it to the corner of the window, opening another title, and bringing the film back" width="100%" />
</p>

One picture fills the window and the library slides over it. Start a film and it takes the whole window. Press `R` and it shrinks to a corner, still playing, while you look for the next one.

Rushes is a native app for Wayland, written in Rust with [GPUI](https://github.com/zed-industries/gpui), the toolkit of the Zed editor. Films are played by [mpv](https://mpv.io), and their frames go from the decoder to the window without leaving the graphics card.

## Install

There are no ready-made packages yet: both are built from a checkout.

On Arch:

```sh
cd packaging/arch && makepkg -si
```

With Flatpak:

```sh
flatpak-builder --user --install --install-deps-from=flathub build packaging/flatpak.yml
```

The Flatpak builds, but nobody has used it yet.

You need a Wayland session, a Vulkan driver and Mesa. Rushes is used on AMD and Intel graphics. NVIDIA has not been tried.

## Watching

<p align="center">
  <img src="docs/img/player.jpg" alt="Sintel playing, with subtitles and the settings of the player open" width="80%" />
</p>

Files play as they are, with hardware decoding when the graphics card has it. When it does not, or when you pick a lower quality, Silo converts the film.

The player lets you change the version, the audio track, the subtitles and their font, size, colour and position, the picture, the speed and the sound output. Subtitles can be shifted when they are late. `X` saves the image on screen to your pictures folder.

HDR films are converted to SDR. There is no HDR output yet.

## With Silo

<p align="center">
  <img src="docs/img/title.jpg" alt="The page of Sprite Fright, with its scenes below" width="80%" />
</p>

Sign in with a code or a password to [your server](https://github.com/Silo-Server/silo-server). Rushes keeps a copy of the catalogue, so pages open and search answers without waiting for the network. Your place in a film, your marks and your ratings are the ones on the server, and follow you to its other apps.

You can also:

- keep films on the PC and watch them without the server;
- request a film, or the missing seasons of a series, and follow the download;
- browse collections, the calendar of releases and your history;
- watch with other people on the same server, in a room opened with `T`.

## Films on this PC

Add a folder and Rushes finds the films and series in it. Their names and posters come from Silo, or from TMDB with your own key. A match that is wrong can be corrected by hand.

Rushes never renames, moves or deletes your files.

To open a single file or a folder without adding it:

```sh
rushes ~/Videos/film.mkv
```

## Keyboard

Everything can be reached with the keyboard, the mouse or a game controller. The full list is under `?` in the player.

| Key | |
| --- | --- |
| `Ctrl` `K` | Search everywhere |
| `Space` | Play, pause |
| `←` `→` | Back, forward 10 seconds |
| `↓` | Scenes or episodes |
| `C` | Audio and subtitles |
| `Q` | Quality |
| `R` | Shrink to a corner |
| `Ctrl` `R` | Bring the film back |
| `F` | Full screen |

The interface is in English and French, light or dark.

## Development

On Debian, `scripts/setup.sh` installs the system packages and the toolchain. Then:

```sh
cargo run --release -p rushes
```

No server at hand? `mock-silo` pretends to be one:

```sh
cargo run -p mock-silo -- --port 4300
```

[docs/video.md](docs/video.md) explains how frames reach the window, [docs/silo.md](docs/silo.md) how the server is used, and [design/DESIGN.md](design/DESIGN.md) how the app should look and move.

## License

[AGPL-3.0-or-later](LICENSE). Code from others is listed in [THIRD_PARTY.md](THIRD_PARTY.md).

The films in the pictures are the open movies of the Blender Foundation and [Blender Studio](https://studio.blender.org/films/), shared under Creative Commons Attribution: Sintel, Tears of Steel, Sprite Fright, Cosmos Laundromat, Charge, Spring, Wing It!, Big Buck Bunny and Elephants Dream.
