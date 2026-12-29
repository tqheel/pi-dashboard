# pi-dashboard

A full-screen dashboard of configurable tiles, built for a Raspberry Pi connected to a TV.
It is a native program written in Rust with GTK 4, not a web page in a browser.

![A Matrix-style clock beside a dark weather panel with a radar map](docs/screenshot.png)

## Tiles

| Type | What it shows | Platforms |
|---|---|---|
| `clock` | Time and date over Matrix rain, with a new fun fact every 5 minutes | all |
| `weather` | Current conditions, details, forecast and animated radar (US only) | all |
| `web` | Any web page | Linux |

`clock` and `weather` are native ports of
[ascii_clock](https://github.com/tqheel/ascii_clock) and
[weather-widget](https://github.com/tqheel/weather-widget).

## Getting started

    git clone https://github.com/tqheel/pi-dashboard.git
    cd pi-dashboard
    make deps                    # install build requirements
    make run ARGS=--fullscreen   # build and start

The first build takes several minutes on a Raspberry Pi 5. Rust 1.85 or newer is required.

| Platform | Where to run `make` |
|---|---|
| Linux (Debian, Raspberry Pi OS) | any terminal |
| macOS | any terminal, with [Homebrew](https://brew.sh) |
| Windows | [MSYS2](https://www.msys2.org) UCRT64 shell, after `pacman -S make` |

Development and testing happen on a Raspberry Pi. **The macOS and Windows builds have not been
tried yet.**

`make install` adds the program to `~/.local`, with a menu entry on Linux. `make package`
creates an archive without the GTK libraries, so the target machine needs GTK 4 and libsoup 3
(and WebKitGTK 6.0 on Linux). `make help` lists everything.

## Keys

| Key | Action |
|---|---|
| F11 | Toggle full screen |
| Esc | Leave full screen |
| F5 | Refresh the weather and web tiles |
| Ctrl+Q | Quit |
| V | Continue the movie open in VLC here, or return it to VLC |
| Space | Pause or play the movie |
| Left, Right | Skip 10 seconds |
| Up, Down, M | Volume, mute |

## Movies

Open a movie in [VLC](https://www.videolan.org), then press V. VLC pauses, and the movie goes on
from the same place in the lower half of the tile with `movie = true`. Move the mouse over the
movie for playback controls. V, or the close button, leaves VLC paused at the new position.

This is Linux only. Audio and subtitle tracks chosen in VLC do not carry over. On a Raspberry Pi 5,
1080p H.264 plays without dropped frames.

## Configuration

    pi-dashboard [--fullscreen] [path/to/dashboard.toml]

Without a path it reads `~/.config/pi-dashboard/dashboard.toml` (`%LOCALAPPDATA%\pi-dashboard`
on Windows), then `dashboard.toml` in the current folder. Changes apply on restart.
[dashboard.toml](dashboard.toml) is a commented example.

    columns = 2
    rows = 1

    [[tile]]
    type = "clock"
    title = "Clock"
    column = 0
    row = 0

    [[tile]]
    type = "web"
    title = "Example"
    url = "https://example.com/"
    column = 1
    row = 0

Every tile takes `title`, `column` and `row`, plus optional `width` and `height` in grid cells.

| Tile | Setting | Default | Meaning |
|---|---|---|---|
| any one | `movie` | false | Show movies from VLC in the lower half |
| `clock` | `fps` | 30 | Animation frames per second |
| | `fun_facts` | true | Show fun facts |
| `weather` | `latitude`, `longitude` | from IP address | Location to show |
| | `place` | nearest city | Name to display when a location is set |
| | `refresh_minutes` | 15 | Time between weather updates |
| | `dark` | true | Dark theme |
| `web` | `url` | required | Page to show |
| | `refresh_minutes` | 0 (never) | Time between reloads |
| | `allow_location` | false | Let the page ask for your location |
| | `zoom` | 1.0 | Page zoom |

To keep your coordinates out of Git, put them in `dashboard.local.toml`, which is ignored, and
start the program with that path.

## Looking after the display

- **Screen off at night:** during the `[screen_off]` hours, the screen turns off after some
  minutes without keyboard or mouse input, and any input wakes it. This needs `swayidle`,
  `wlopm` and a Wayland desktop that supports them, such as labwc on Raspberry Pi OS. Some TVs
  show a "no signal" message instead of going dark, so test yours.
- **Dark weather theme:** no large bright areas that stay in one place.
- **Moving fun facts:** each one appears in a random place and colour.

## Data and privacy

No accounts or API keys are needed. The program contacts these services directly:

| Service | Used for |
|---|---|
| [ipapi.co](https://ipapi.co) | Approximate location from your IP address, unless one is configured |
| [Weather.gov](https://www.weather.gov/documentation/services-web-api) | Weather; receives the location |
| [RainViewer](https://www.rainviewer.com/api.html) | Radar images |
| [OpenStreetMap](https://www.openstreetmap.org/copyright) | Map, © OpenStreetMap contributors |
| [uselessfacts.jsph.pl](https://uselessfacts.jsph.pl) | Fun facts |

See [CHANGELOG.md](CHANGELOG.md) for what has changed.
