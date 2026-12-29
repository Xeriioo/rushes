# Rushes

A film and series app for Linux and Wayland. It plays what is on a [Silo](https://github.com/Silo-Server/silo-server) server and what is in your own folders, in one library.

![A film playing](docs/img/player.jpg)

- One picture fills the window. The library opens in a drawer over it, and the film goes on in a corner while you look for the next one.
- Direct play with hardware decoding, or a quality the server converts to. Versions, audio tracks, subtitles and their style, sound, picture, speed, chapters.
- Your place, marks and ratings are those of Silo, on every device. Films can be kept on the PC and watched without the server.
- Requests, collections, calendar, history.
- Folders of this PC are scanned, named through Silo or a TMDB key, and never changed.
- Mouse, keyboard, media keys and game controllers. In French and English.

![The settings of the player](docs/img/settings.jpg)

## Install

Arch: `cd packaging/arch && makepkg -si`.

Flatpak: `flatpak-builder --user --install --install-deps-from=flathub build packaging/flatpak.yml`.

It needs a Vulkan driver and Mesa. NVIDIA was not tried.

## Build

`scripts/setup.sh` installs the system packages of Debian, then `cargo run --release -p rushes [file or folder]`.

`crates/mock-silo` is a fake server to work without a real one: `cargo run -p mock-silo -- --port 4300`.

`docs/video.md` says how frames go from mpv to the window without a copy, `docs/silo.md` how the server is used, `design/DESIGN.md` how it should look.

## Licence

AGPL-3.0-or-later. What was borrowed is listed in [THIRD_PARTY.md](THIRD_PARTY.md).

The film in the captures is [Tears of Steel](https://mango.blender.org), © Blender Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
