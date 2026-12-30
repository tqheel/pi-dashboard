# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Movies: V continues the movie that is open in VLC in the lower half of the tile with
  `movie = true`, with on-screen controls and hotkeys. V again returns it to VLC (Linux only).
- `[screen_off]` turns an unused screen off during set hours (Linux only).
- Dark theme for the weather tile, including the map. On by default; `dark = false` disables it.

### Changed

- Each fun fact appears in a random place and colour, to go easier on the display.
- The Linux menu entry starts in full screen.
- Starting the dashboard while it is running brings the open window forward.

## [0.1.0] - 2026-12-29

### Added

- Dashboard window with a configurable tile grid, read from `dashboard.toml`.
- `clock` tile: block-font time and date over Matrix rain, with a fun fact every 5 minutes.
  Ported from `ascii_clock`.
- `weather` tile: current conditions, detail cards, 7-period forecast and animated radar.
  Ported from `weather-widget`, with these differences:
  - Radar uses zoom 7 tiles, which removes the "Zoom Level Not Supported" labels.
  - Pressure shows real station history; the placeholder UV card is gone.
- `web` tile showing any URL (Linux only).
- Full screen mode without borders, gaps or titles (F11 or `--fullscreen`).
- Makefile for Linux, macOS and Windows (MSYS2).
